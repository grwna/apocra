# CSV import

Status: done (interactive file-dialog, delete/keep, and auto-lock-during-dialog checks await user verification). Build after [connected accounts](archive/connected-accounts.md); see the
[roadmap](roadmap.md).

> **Implementing agent:** updating the docs and the changelog is part of this task.

## Goal

Add many accounts at once by writing them in a CSV file, which is faster than
entering each one in the app.

## Non-goals

- Reading browser or other password managers' exports.
- [Tags](../design-decisions.md#csv-import-does-not-import-tags).
- Exporting, updating existing accounts, or merging backups.

## The file

```csv
platform,email,username,password
GitHub,a@x.com,alice,correct-horse
Bank,,alice01,"has,comma and ""quotes"""
```

- The first line is a header with exactly these four names, in any order, ignoring
  case. A missing or unknown column is an error.
- UTF-8, with or without a byte order mark. Other encodings are rejected.
- Separator: comma or semicolon, taken from the header line. Some spreadsheet
  apps write semicolons, depending on regional settings.
- Standard quoting: quote a value containing the separator, a quote or a line
  break, and double any quote inside it. A quote elsewhere is an error.
- Blank lines are ignored. Every other row has exactly four values.
- `platform` and `password` are required; `email` and `username` may be empty.
- Passwords are kept exactly, including spaces. The other values are trimmed.
- At most 1 MiB and 5000 rows.

## Behaviour

1. Settings → General → **Import from CSV** (main window only, unlocked). The page
   shows the header line, says the file holds passwords in plain text, and has
   **Choose file**.
2. The whole file is checked before anything changes. If any row is invalid,
   **nothing is imported**: show the first 10 problems by line number and column
   name, never a value.
3. Otherwise show a preview: "Add 40 accounts, skip 3 that already exist", listing
   the skipped ones by platform and email or username. **Import** / **Cancel**.
4. A row is skipped if it breaks the
   [duplicate rule](archive/connected-accounts.md#duplicates) against the vault or an
   earlier row. Nothing is overwritten and passwords are not compared, so a
   changed password in the file has no effect.
5. Platforms and emails take the existing spelling, or else the first in the file.
6. All accounts are added in one transaction. Then offer **Delete the file** /
   **Keep** (default Keep), saying that deleting does not securely erase it and
   that synced folders may keep copies.

Because existing accounts are skipped, adding rows to the file and importing it
again adds only the new ones.

## Decisions

| Question | Choice | Why |
|---|---|---|
| Which files | Latchkey's own four columns | The file is written by hand |
| Invalid row | Import nothing | Fix and run again, with no guessing about what went in |
| Extra column or unquoted comma | Error | Silently shifting values could store the wrong password |
| Parser | Small one in the core, tested | No dependency, and every copy of the plaintext is under our control |

## Design

- **Core, new `import.rs`:** `parse(bytes: &[u8]) -> Result<Vec<Row>, Vec<Problem>>`
  with passwords in `SecretBuf`; `Problem` carries a line, column and kind, no
  text from the file.
- **`vault.rs`:** `plan_import(&rows) -> ImportPlan` and `import(rows)`, using the
  same validation, spelling adoption and change tracking as `add_account`. One
  transaction; recheck duplicates inside it.
- **Wiping:** read into a `SecretBuf`; wipe the buffers and rows on finishing,
  Cancel, leaving the page, lock, and when the window is hidden.
- **File dialog:** `GetOpenFileNameW` (a `windows-sys` feature, not a new
  dependency). Auto-lock can fire while it is open: check the app is still unlocked
  and on this page before reading the file.
- **Ids:** 206–212; `Page::Import`.
- **Observability:** `ImportFinished { added, skipped }` and
  `ImportRejected { problems }`. Never the path or any value.

## Impact

- **Security:** a plaintext password file exists on disk while the user uses this.
  Latchkey cannot protect it; say so in the app and the README.
- **File format:** unchanged. **Dependencies:** none.

## Testing

Core: quoting, both separators, byte order mark, bad encoding, every error kind,
spaces in passwords, duplicates within the file and against the vault, nothing
written on any error, no problem message containing a value. Observability:
canaries for imported values. By hand: the dialog, delete and keep, lock while the
dialog is open. Ask before the end-to-end run.

## Documentation updates

`../../README.md` (format with an example, the plain-text warning, and that
spreadsheet apps may alter values such as leading zeros), changelog,
`../security.md`, knowledge base (code-map, core-api, ui, flows, observability),
`../design-decisions.md`.
