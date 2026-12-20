//! Parser for Apocra's four-column CSV import format.
//!
//! Built without an external CSV crate so every copy of plaintext stays in
//! [`SecretBuf`] or [`Zeroizing`] and error values never echo file content.

use crate::SecretBuf;
use std::fmt;
use zeroize::{Zeroize, Zeroizing};

/// Maximum accepted import file size (1 MiB).
pub const MAX_IMPORT_BYTES: usize = 1024 * 1024;
/// Maximum accepted number of non-blank data rows.
pub const MAX_IMPORT_ROWS: usize = 5000;

const EXPECTED_COLUMNS: [&str; 4] = ["platform", "email", "username", "password"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Platform,
    Email,
    Username,
    Password,
}

impl Column {
    fn from_header(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "platform" => Some(Column::Platform),
            "email" => Some(Column::Email),
            "username" => Some(Column::Username),
            "password" => Some(Column::Password),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Column::Platform => "platform",
            Column::Email => "email",
            Column::Username => "username",
            Column::Password => "password",
        }
    }

    fn all() -> [Column; 4] {
        [
            Column::Platform,
            Column::Email,
            Column::Username,
            Column::Password,
        ]
    }
}

/// One validated row parsed from a CSV import file.
pub struct ImportRow {
    pub platform: Zeroizing<String>,
    pub email: Zeroizing<String>,
    pub username: Zeroizing<String>,
    pub password: SecretBuf,
}

impl fmt::Debug for ImportRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportRow")
            .field("platform", &"<redacted>")
            .field("email", &"<redacted>")
            .field("username", &"<redacted>")
            .field("password", &self.password)
            .finish()
    }
}

/// Category of a CSV import problem. None of these carry file content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    FileTooLarge,
    TooManyRows,
    InvalidUtf8,
    EmptyFile,
    InvalidHeader,
    MissingColumn,
    UnknownColumn,
    DuplicateColumn,
    WrongColumnCount,
    UnclosedQuote,
    StrayQuote,
    MissingValue,
}

/// A single error found while parsing a CSV import file.
/// Deliberately contains no text from the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Problem {
    /// 1-based line number (0 for whole-file errors such as size or encoding).
    pub line: usize,
    /// Fixed column name when applicable.
    pub column: Option<&'static str>,
    pub kind: ProblemKind,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let loc = if self.line == 0 {
            "File".to_owned()
        } else {
            format!("Line {}", self.line)
        };
        let msg = match self.kind {
            ProblemKind::FileTooLarge => "exceeds the 1 MiB limit",
            ProblemKind::TooManyRows => "exceeds the 5000 row limit",
            ProblemKind::InvalidUtf8 => "is not valid UTF-8",
            ProblemKind::EmptyFile => "is empty",
            ProblemKind::InvalidHeader => {
                "header must have exactly 4 columns: platform, email, username, password"
            }
            ProblemKind::MissingColumn => "is missing a required header column",
            ProblemKind::UnknownColumn => "contains an unknown header column",
            ProblemKind::DuplicateColumn => "contains a duplicate header column",
            ProblemKind::WrongColumnCount => "must have exactly 4 values",
            ProblemKind::UnclosedQuote => "has an unclosed quote",
            ProblemKind::StrayQuote => "has an unexpected quote",
            ProblemKind::MissingValue => "is missing a required value",
        };
        match self.column {
            Some(col) => write!(f, "{loc}, column {col}: {msg}."),
            None => write!(f, "{loc}: {msg}."),
        }
    }
}

/// Parses an Apocra CSV file into validated rows.
///
/// Rejects the entire file if any problem is found. Errors never contain any
/// text or values from `bytes`.
pub fn parse(bytes: &[u8]) -> Result<Vec<ImportRow>, Vec<Problem>> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(vec![Problem {
            line: 0,
            column: None,
            kind: ProblemKind::FileTooLarge,
        }]);
    }

    let without_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = match std::str::from_utf8(without_bom) {
        Ok(s) => s,
        Err(_) => {
            return Err(vec![Problem {
                line: 0,
                column: None,
                kind: ProblemKind::InvalidUtf8,
            }]);
        }
    };

    let mut pos = 0usize;
    let mut line = 1usize;
    let mut problems: Vec<Problem> = Vec::new();

    // Find the header line (skipping leading blank lines).
    let (header_line, header_slice) = loop {
        match next_raw_line(text, &mut pos, &mut line) {
            None => {
                return Err(vec![Problem {
                    line: 0,
                    column: None,
                    kind: ProblemKind::EmptyFile,
                }]);
            }
            Some((lno, s)) if s.trim().is_empty() => {
                let _ = lno;
                continue;
            }
            Some(pair) => break pair,
        }
    };

    let sep = detect_separator(header_slice);
    let header_fields = match parse_record(header_slice, sep, &mut 0, &mut 0, header_line, true) {
        Ok(fields) => fields,
        Err(kind) => {
            return Err(vec![Problem {
                line: header_line,
                column: None,
                kind,
            }]);
        }
    };

    let columns = parse_header(header_line, &header_fields, &mut problems);
    let Some(columns) = columns else {
        return Err(problems);
    };

    let mut rows = Vec::new();
    while pos < text.len() {
        let start_line = line;
        if skip_if_blank_line(text, &mut pos, &mut line) {
            continue;
        }
        let fields = match parse_record_from(text, &mut pos, &mut line, sep, start_line) {
            Ok(f) => f,
            Err(kind) => {
                problems.push(Problem {
                    line: start_line,
                    column: None,
                    kind,
                });
                // Advance to the next line boundary so we can report more issues.
                skip_to_next_line(text, &mut pos, &mut line);
                continue;
            }
        };

        if fields.len() != EXPECTED_COLUMNS.len() {
            problems.push(Problem {
                line: start_line,
                column: None,
                kind: ProblemKind::WrongColumnCount,
            });
            continue;
        }

        if rows.len() >= MAX_IMPORT_ROWS {
            problems.push(Problem {
                line: start_line,
                column: None,
                kind: ProblemKind::TooManyRows,
            });
            break;
        }

        let mut platform = Zeroizing::new(String::new());
        let mut email = Zeroizing::new(String::new());
        let mut username = Zeroizing::new(String::new());
        let mut password = SecretBuf::zeroed(0);

        for (idx, field) in fields.into_iter().enumerate() {
            match columns[idx] {
                Column::Platform => {
                    *platform = field.trim().to_owned();
                }
                Column::Email => {
                    *email = field.trim().to_owned();
                }
                Column::Username => {
                    *username = field.trim().to_owned();
                }
                Column::Password => {
                    password = SecretBuf::from_slice(field.as_bytes());
                }
            }
        }

        let mut row_ok = true;
        if platform.is_empty() {
            problems.push(Problem {
                line: start_line,
                column: Some("platform"),
                kind: ProblemKind::MissingValue,
            });
            row_ok = false;
        }
        if password.is_empty() {
            problems.push(Problem {
                line: start_line,
                column: Some("password"),
                kind: ProblemKind::MissingValue,
            });
            row_ok = false;
        }
        if row_ok {
            rows.push(ImportRow {
                platform,
                email,
                username,
                password,
            });
        }
    }

    if !problems.is_empty() {
        Err(problems)
    } else {
        Ok(rows)
    }
}

fn detect_separator(header: &str) -> u8 {
    let mut commas = 0usize;
    let mut semis = 0usize;
    let mut in_quotes = false;
    for b in header.bytes() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b',' if !in_quotes => commas += 1,
            b';' if !in_quotes => semis += 1,
            _ => {}
        }
    }
    if semis > commas { b';' } else { b',' }
}

fn parse_header(
    line: usize,
    fields: &[Zeroizing<String>],
    problems: &mut Vec<Problem>,
) -> Option<[Column; 4]> {
    let mut seen = [false; 4];
    let mut parsed: Vec<Column> = Vec::with_capacity(fields.len());
    let mut ok = true;

    for raw in fields {
        match Column::from_header(raw) {
            None => {
                problems.push(Problem {
                    line,
                    column: None,
                    kind: ProblemKind::UnknownColumn,
                });
                ok = false;
            }
            Some(col) => {
                let idx = col as usize;
                if seen[idx] {
                    problems.push(Problem {
                        line,
                        column: Some(col.as_str()),
                        kind: ProblemKind::DuplicateColumn,
                    });
                    ok = false;
                } else {
                    seen[idx] = true;
                    parsed.push(col);
                }
            }
        }
    }

    for col in Column::all() {
        if !seen[col as usize] {
            problems.push(Problem {
                line,
                column: Some(col.as_str()),
                kind: ProblemKind::MissingColumn,
            });
            ok = false;
        }
    }

    if fields.len() != EXPECTED_COLUMNS.len() && ok {
        problems.push(Problem {
            line,
            column: None,
            kind: ProblemKind::InvalidHeader,
        });
        ok = false;
    }

    if ok && parsed.len() == 4 {
        Some([parsed[0], parsed[1], parsed[2], parsed[3]])
    } else {
        None
    }
}

fn next_raw_line<'a>(text: &'a str, pos: &mut usize, line: &mut usize) -> Option<(usize, &'a str)> {
    if *pos >= text.len() {
        return None;
    }
    let start_line = *line;
    let start = *pos;
    let bytes = text.as_bytes();
    while *pos < bytes.len() && bytes[*pos] != b'\n' && bytes[*pos] != b'\r' {
        *pos += 1;
    }
    let end = *pos;
    if *pos < bytes.len() {
        if bytes[*pos] == b'\r' {
            *pos += 1;
            if *pos < bytes.len() && bytes[*pos] == b'\n' {
                *pos += 1;
            }
        } else if bytes[*pos] == b'\n' {
            *pos += 1;
        }
        *line += 1;
    }
    Some((start_line, &text[start..end]))
}

fn skip_if_blank_line(text: &str, pos: &mut usize, line: &mut usize) -> bool {
    let bytes = text.as_bytes();
    let mut scan = *pos;
    while scan < bytes.len() && (bytes[scan] == b' ' || bytes[scan] == b'\t') {
        scan += 1;
    }
    if scan >= bytes.len() {
        *pos = scan;
        return true;
    }
    if bytes[scan] == b'\r' {
        *pos = scan + 1;
        if *pos < bytes.len() && bytes[*pos] == b'\n' {
            *pos += 1;
        }
        *line += 1;
        return true;
    }
    if bytes[scan] == b'\n' {
        *pos = scan + 1;
        *line += 1;
        return true;
    }
    false
}

fn skip_to_next_line(text: &str, pos: &mut usize, line: &mut usize) {
    let bytes = text.as_bytes();
    while *pos < bytes.len() {
        match bytes[*pos] {
            b'\r' => {
                *pos += 1;
                if *pos < bytes.len() && bytes[*pos] == b'\n' {
                    *pos += 1;
                }
                *line += 1;
                return;
            }
            b'\n' => {
                *pos += 1;
                *line += 1;
                return;
            }
            _ => *pos += 1,
        }
    }
}

fn parse_record(
    text: &str,
    sep: u8,
    pos: &mut usize,
    line: &mut usize,
    _start_line: usize,
    single_line: bool,
) -> Result<Vec<Zeroizing<String>>, ProblemKind> {
    if single_line {
        let mut p = 0usize;
        let mut l = 1usize;
        parse_record_from(text, &mut p, &mut l, sep, _start_line)
    } else {
        parse_record_from(text, pos, line, sep, _start_line)
    }
}

fn parse_record_from(
    text: &str,
    pos: &mut usize,
    line: &mut usize,
    sep: u8,
    _start_line: usize,
) -> Result<Vec<Zeroizing<String>>, ProblemKind> {
    let bytes = text.as_bytes();
    let mut fields: Vec<Zeroizing<String>> = Vec::with_capacity(4);

    loop {
        if *pos < bytes.len() && bytes[*pos] == b'"' {
            // Quoted field.
            *pos += 1;
            let mut value = Zeroizing::new(Vec::new());
            let mut closed = false;
            while *pos < bytes.len() {
                let b = bytes[*pos];
                if b == b'"' {
                    if *pos + 1 < bytes.len() && bytes[*pos + 1] == b'"' {
                        value.push(b'"');
                        *pos += 2;
                    } else {
                        *pos += 1;
                        closed = true;
                        break;
                    }
                } else {
                    if b == b'\n' {
                        *line += 1;
                    } else if b == b'\r' {
                        if *pos + 1 < bytes.len() && bytes[*pos + 1] == b'\n' {
                            value.push(b'\r');
                            value.push(b'\n');
                            *pos += 2;
                            *line += 1;
                            continue;
                        }
                        *line += 1;
                    }
                    value.push(b);
                    *pos += 1;
                }
            }
            if !closed {
                value.zeroize();
                return Err(ProblemKind::UnclosedQuote);
            }
            let s = String::from_utf8(std::mem::take(&mut *value))
                .map_err(|_| ProblemKind::InvalidUtf8)?;
            fields.push(Zeroizing::new(s));

            if *pos >= bytes.len() {
                break;
            }
            match bytes[*pos] {
                b if b == sep => {
                    *pos += 1;
                }
                b'\r' => {
                    *pos += 1;
                    if *pos < bytes.len() && bytes[*pos] == b'\n' {
                        *pos += 1;
                    }
                    *line += 1;
                    break;
                }
                b'\n' => {
                    *pos += 1;
                    *line += 1;
                    break;
                }
                _ => return Err(ProblemKind::StrayQuote),
            }
        } else {
            // Unquoted field.
            let start = *pos;
            while *pos < bytes.len() {
                let b = bytes[*pos];
                if b == sep || b == b'\n' || b == b'\r' {
                    break;
                }
                if b == b'"' {
                    return Err(ProblemKind::StrayQuote);
                }
                *pos += 1;
            }
            fields.push(Zeroizing::new(text[start..*pos].to_owned()));

            if *pos >= bytes.len() {
                break;
            }
            match bytes[*pos] {
                b if b == sep => {
                    *pos += 1;
                }
                b'\r' => {
                    *pos += 1;
                    if *pos < bytes.len() && bytes[*pos] == b'\n' {
                        *pos += 1;
                    }
                    *line += 1;
                    break;
                }
                b'\n' => {
                    *pos += 1;
                    *line += 1;
                    break;
                }
                _ => unreachable!(),
            }
        }
    }

    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_comma_and_semicolon_csv_in_any_header_order() {
        let csv = b"Password,USERNAME,Email,Platform\nsecret,alice,a@x.com,GitHub\n";
        let rows = parse(csv).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].platform.as_str(), "GitHub");
        assert_eq!(rows[0].email.as_str(), "a@x.com");
        assert_eq!(rows[0].username.as_str(), "alice");
        assert_eq!(rows[0].password.as_slice(), b"secret");

        let semi = b"platform;email;username;password\r\nBank;;alice01;\"has;semi and \"\"quotes\"\"\"\r\n";
        let rows = parse(semi).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].platform.as_str(), "Bank");
        assert_eq!(rows[0].email.as_str(), "");
        assert_eq!(rows[0].username.as_str(), "alice01");
        assert_eq!(rows[0].password.as_slice(), b"has;semi and \"quotes\"");
    }

    #[test]
    fn accepts_utf8_bom_and_rejects_invalid_utf8() {
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(b"platform,email,username,password\nGitHub,a@x.com,,pw\n");
        let rows = parse(&with_bom).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].platform.as_str(), "GitHub");

        let bad = [0xFF, 0xFE, 0x00, 0x01];
        let problems = parse(&bad).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].kind, ProblemKind::InvalidUtf8);
        assert_eq!(problems[0].line, 0);
    }

    #[test]
    fn preserves_spaces_in_password_and_trims_other_fields() {
        let csv =
            b"platform,email,username,password\n  GitHub  ,  a@x.com  ,  alice  ,  keep spaces  \n";
        let rows = parse(csv).unwrap();
        assert_eq!(rows[0].platform.as_str(), "GitHub");
        assert_eq!(rows[0].email.as_str(), "a@x.com");
        assert_eq!(rows[0].username.as_str(), "alice");
        assert_eq!(rows[0].password.as_slice(), b"  keep spaces  ");
    }

    #[test]
    fn ignores_blank_lines_and_handles_multiline_quoted_passwords() {
        let csv =
            b"\nplatform,email,username,password\n\n   \nGitHub,a@x.com,,\"line1\nline2\"\n\n";
        let rows = parse(csv).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].password.as_slice(), b"line1\nline2");
    }

    #[test]
    fn reports_every_problem_kind_without_leaking_file_values() {
        // FileTooLarge
        let big = vec![b'a'; MAX_IMPORT_BYTES + 1];
        assert_eq!(parse(&big).unwrap_err()[0].kind, ProblemKind::FileTooLarge);

        // TooManyRows
        let mut many = String::from("platform,email,username,password\n");
        for i in 0..=MAX_IMPORT_ROWS {
            many.push_str(&format!("P{i},e{i}@x.com,u{i},pw{i}\n"));
        }
        assert_eq!(
            parse(many.as_bytes()).unwrap_err()[0].kind,
            ProblemKind::TooManyRows
        );

        // EmptyFile
        assert_eq!(
            parse(b"   \n\r\n").unwrap_err()[0].kind,
            ProblemKind::EmptyFile
        );

        // UnknownColumn and MissingColumn (and never leak unknown header text)
        let secret_col = "CANARY_COL_NAME";
        let probs =
            parse(format!("platform,email,username,{secret_col}\n").as_bytes()).unwrap_err();
        assert!(probs.iter().any(|p| p.kind == ProblemKind::UnknownColumn));
        assert!(
            probs
                .iter()
                .any(|p| p.kind == ProblemKind::MissingColumn && p.column == Some("password"))
        );
        for p in &probs {
            assert!(!p.to_string().contains(secret_col));
        }

        // DuplicateColumn
        let probs = parse(b"platform,platform,email,username,password\n").unwrap_err();
        assert!(probs.iter().any(|p| p.kind == ProblemKind::DuplicateColumn));

        // WrongColumnCount (and never leak row values)
        let secret_val = "CANARY_ROW_SECRET";
        let probs = parse(
            format!("platform,email,username,password\nGitHub,a@x.com,{secret_val}\n").as_bytes(),
        )
        .unwrap_err();
        assert_eq!(probs[0].kind, ProblemKind::WrongColumnCount);
        assert_eq!(probs[0].line, 2);
        assert!(!probs[0].to_string().contains(secret_val));

        // UnclosedQuote
        let probs = parse(
            format!("platform,email,username,password\nGitHub,a@x.com,,\"{secret_val}\n")
                .as_bytes(),
        )
        .unwrap_err();
        assert_eq!(probs[0].kind, ProblemKind::UnclosedQuote);
        assert!(!probs[0].to_string().contains(secret_val));

        // StrayQuote inside unquoted field and after closing quote
        let probs = parse(
            format!("platform,email,username,password\nGitHub,a@x.com,,foo\"{secret_val}\n")
                .as_bytes(),
        )
        .unwrap_err();
        assert_eq!(probs[0].kind, ProblemKind::StrayQuote);
        assert!(!probs[0].to_string().contains(secret_val));

        let probs = parse(
            format!("platform,email,username,password\nGitHub,a@x.com,,\"foo\"{secret_val}\n")
                .as_bytes(),
        )
        .unwrap_err();
        assert_eq!(probs[0].kind, ProblemKind::StrayQuote);
        assert!(!probs[0].to_string().contains(secret_val));

        // MissingValue for platform and password
        let probs = parse(b"platform,email,username,password\n,a@x.com,,\n").unwrap_err();
        assert!(
            probs
                .iter()
                .any(|p| p.kind == ProblemKind::MissingValue && p.column == Some("platform"))
        );
        assert!(
            probs
                .iter()
                .any(|p| p.kind == ProblemKind::MissingValue && p.column == Some("password"))
        );
    }
}
