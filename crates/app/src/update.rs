//! Pure update-check logic: version parsing, bounded GitHub Release JSON
//! parsing, URL validation, FIPS 180-4 SHA-256 verification, `SHA256SUMS.txt`
//! parsing, state persistence, and prompt decision rules.
//!
//! No OS calls and no networking live here so everything runs in Linux unit
//! tests with zero external dependencies.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

pub const REPO_OWNER: &str = "grwna";
pub const REPO_NAME: &str = "password-manager";
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/grwna/password-manager/releases/latest";
pub const CHECKSUMS_ASSET: &str = "SHA256SUMS.txt";
pub const MAX_RELEASE_JSON_BYTES: usize = 128 * 1024;
pub const MAX_CHECKSUMS_BYTES: usize = 16 * 1024;
pub const MAX_BINARY_BYTES: u64 = 64 * 1024 * 1024;

/// A strict `MAJOR.MINOR.PATCH` release version (pre-releases are rejected).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Parses `MAJOR.MINOR.PATCH` with an optional single leading `v`.
    /// Rejects pre-release suffixes, build metadata, extra segments, and
    /// non-ASCII-digit components.
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        let s = s.strip_prefix('v').unwrap_or(s);
        let mut parts = s.split('.');
        let major = parse_component(parts.next()?)?;
        let minor = parse_component(parts.next()?)?;
        let patch = parse_component(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }

    /// The version compiled into this crate.
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("CARGO_PKG_VERSION must be MAJOR.MINOR.PATCH")
    }
}

fn parse_component(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Validated metadata for the latest stable GitHub release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: Version,
    pub tag: String,
    pub html_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub checksums_url: String,
    pub checksums_size: u64,
}

/// Parses a GitHub Releases API JSON response against the hardcoded repository
/// URL prefixes.
pub fn parse_release_json(body: &[u8]) -> Result<ReleaseInfo, &'static str> {
    let html_prefix = format!("https://github.com/{REPO_OWNER}/{REPO_NAME}/releases/tag/");
    let download_prefix = format!("https://github.com/{REPO_OWNER}/{REPO_NAME}/releases/download/");
    parse_release_json_with_prefix(body, &download_prefix, &html_prefix)
}

/// Parses a GitHub Releases API JSON response, enforcing size limits, required
/// assets, and allowed URL prefixes.
pub fn parse_release_json_with_prefix(
    body: &[u8],
    allowed_download_prefix: &str,
    allowed_html_prefix: &str,
) -> Result<ReleaseInfo, &'static str> {
    if body.len() > MAX_RELEASE_JSON_BYTES {
        return Err("release response too large");
    }
    let text = std::str::from_utf8(body).map_err(|_| "invalid utf-8 in release response")?;
    let mut parser = JsonParser::new(text);
    parser.skip_ws();
    if !parser.consume_byte(b'{') {
        return Err("release response is not a json object");
    }

    let mut tag_name: Option<String> = None;
    let mut html_url: Option<String> = None;
    let mut draft = false;
    let mut prerelease = false;
    let mut assets: Vec<RawAsset> = Vec::new();

    parser.skip_ws();
    if !parser.consume_byte(b'}') {
        loop {
            parser.skip_ws();
            let key = parser.parse_string()?;
            parser.skip_ws();
            if !parser.consume_byte(b':') {
                return Err("expected colon in json object");
            }
            parser.skip_ws();
            match key.as_str() {
                "tag_name" => tag_name = Some(parser.parse_string()?),
                "html_url" => html_url = Some(parser.parse_string()?),
                "draft" => draft = parser.parse_bool()?,
                "prerelease" => prerelease = parser.parse_bool()?,
                "assets" => assets = parser.parse_assets()?,
                _ => parser.skip_value()?,
            }
            parser.skip_ws();
            if parser.consume_byte(b',') {
                continue;
            }
            if parser.consume_byte(b'}') {
                break;
            }
            return Err("expected comma or closing brace in json object");
        }
    }

    if draft {
        return Err("release is a draft");
    }
    if prerelease {
        return Err("release is a prerelease");
    }

    let tag = tag_name.ok_or("missing tag_name")?;
    let version = Version::parse(&tag).ok_or("invalid release tag")?;
    let html_url = html_url.ok_or("missing html_url")?;
    let expected_html_url = format!("{allowed_html_prefix}{tag}");
    if html_url != expected_html_url {
        return Err("untrusted release html_url");
    }

    let expected_binary = format!("apocra-{tag}-windows-x86_64.exe");
    let mut binary: Option<RawAsset> = None;
    let mut checksums: Option<RawAsset> = None;
    for asset in assets {
        if asset.name == expected_binary {
            binary = Some(asset);
        } else if asset.name == CHECKSUMS_ASSET {
            checksums = Some(asset);
        }
    }

    let binary = binary.ok_or("missing binary asset")?;
    let checksums = checksums.ok_or("missing checksums asset")?;

    let expected_download_base = format!("{allowed_download_prefix}{tag}/");
    let expected_asset_url = format!("{expected_download_base}{expected_binary}");
    let expected_checksums_url = format!("{expected_download_base}{CHECKSUMS_ASSET}");
    if binary.url != expected_asset_url || checksums.url != expected_checksums_url {
        return Err("untrusted asset download url");
    }
    if binary.size == 0 || binary.size > MAX_BINARY_BYTES {
        return Err("invalid binary asset size");
    }
    if checksums.size == 0 || checksums.size > MAX_CHECKSUMS_BYTES as u64 {
        return Err("invalid checksums asset size");
    }

    Ok(ReleaseInfo {
        version,
        tag,
        html_url,
        asset_name: binary.name,
        asset_url: binary.url,
        asset_size: binary.size,
        checksums_url: checksums.url,
        checksums_size: checksums.size,
    })
}

struct RawAsset {
    name: String,
    url: String,
    size: u64,
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn consume_byte(&mut self, expected: u8) -> bool {
        if self.peek() == Some(expected) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, &'static str> {
        if !self.consume_byte(b'"') {
            return Err("expected json string");
        }
        let mut out = String::new();
        loop {
            let b = self.next_byte().ok_or("unterminated json string")?;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.next_byte().ok_or("unterminated json escape")?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if !self.consume_byte(b'\\') || !self.consume_byte(b'u') {
                                    return Err("missing low surrogate in json string");
                                }
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("invalid low surrogate in json string");
                                }
                                let scalar = 0x10000
                                    + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                let ch = char::from_u32(scalar).ok_or("invalid unicode scalar")?;
                                out.push(ch);
                            } else {
                                let ch =
                                    char::from_u32(code as u32).ok_or("invalid unicode escape")?;
                                out.push(ch);
                            }
                        }
                        _ => return Err("invalid json escape"),
                    }
                }
                0x00..=0x1F => return Err("unescaped control character in json string"),
                _ if b < 0x80 => out.push(b as char),
                _ => {
                    // Valid UTF-8 multi-byte sequence already verified on input.
                    let start = self.pos - 1;
                    let width = if b & 0xE0 == 0xC0 {
                        2
                    } else if b & 0xF0 == 0xE0 {
                        3
                    } else {
                        4
                    };
                    let end = start + width;
                    if end > self.bytes.len() {
                        return Err("truncated utf-8 in json string");
                    }
                    let s = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|_| "invalid utf-8 in json string")?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, &'static str> {
        let mut val = 0u16;
        for _ in 0..4 {
            let b = self.next_byte().ok_or("truncated unicode escape")?;
            let digit = hex_nibble(b).ok_or("invalid hex digit in unicode escape")?;
            val = (val << 4) | u16::from(digit);
        }
        Ok(val)
    }

    fn parse_bool(&mut self) -> Result<bool, &'static str> {
        match self.peek() {
            Some(b't') => {
                self.consume_literal(b"true")?;
                Ok(true)
            }
            Some(b'f') => {
                self.consume_literal(b"false")?;
                Ok(false)
            }
            _ => Err("expected json boolean"),
        }
    }

    fn parse_u64(&mut self) -> Result<u64, &'static str> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err("expected json integer");
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid json integer")?;
        s.parse::<u64>().map_err(|_| "json integer overflow")
    }

    fn parse_assets(&mut self) -> Result<Vec<RawAsset>, &'static str> {
        if !self.consume_byte(b'[') {
            return Err("assets field is not an array");
        }
        let mut out = Vec::new();
        self.skip_ws();
        if self.consume_byte(b']') {
            return Ok(out);
        }
        loop {
            self.skip_ws();
            if !self.consume_byte(b'{') {
                return Err("asset entry is not an object");
            }
            let mut name: Option<String> = None;
            let mut url: Option<String> = None;
            let mut size: Option<u64> = None;
            self.skip_ws();
            if !self.consume_byte(b'}') {
                loop {
                    self.skip_ws();
                    let key = self.parse_string()?;
                    self.skip_ws();
                    if !self.consume_byte(b':') {
                        return Err("expected colon in asset object");
                    }
                    self.skip_ws();
                    match key.as_str() {
                        "name" => name = Some(self.parse_string()?),
                        "browser_download_url" => url = Some(self.parse_string()?),
                        "size" => size = Some(self.parse_u64()?),
                        _ => self.skip_value()?,
                    }
                    self.skip_ws();
                    if self.consume_byte(b',') {
                        continue;
                    }
                    if self.consume_byte(b'}') {
                        break;
                    }
                    return Err("expected comma or closing brace in asset object");
                }
            }
            if let (Some(name), Some(url), Some(size)) = (name, url, size) {
                out.push(RawAsset { name, url, size });
            }
            self.skip_ws();
            if self.consume_byte(b',') {
                continue;
            }
            if self.consume_byte(b']') {
                break;
            }
            return Err("expected comma or closing bracket in assets array");
        }
        Ok(out)
    }

    fn skip_value(&mut self) -> Result<(), &'static str> {
        self.skip_value_depth(0)
    }

    fn skip_value_depth(&mut self, depth: usize) -> Result<(), &'static str> {
        if depth > 64 {
            return Err("json nesting too deep");
        }
        self.skip_ws();
        match self.peek().ok_or("unexpected end of json")? {
            b'"' => {
                let _ = self.parse_string()?;
                Ok(())
            }
            b'{' => {
                self.pos += 1;
                self.skip_ws();
                if self.consume_byte(b'}') {
                    return Ok(());
                }
                loop {
                    self.skip_ws();
                    let _ = self.parse_string()?;
                    self.skip_ws();
                    if !self.consume_byte(b':') {
                        return Err("expected colon in skipped object");
                    }
                    self.skip_value_depth(depth + 1)?;
                    self.skip_ws();
                    if self.consume_byte(b',') {
                        continue;
                    }
                    if self.consume_byte(b'}') {
                        return Ok(());
                    }
                    return Err("expected comma or closing brace in skipped object");
                }
            }
            b'[' => {
                self.pos += 1;
                self.skip_ws();
                if self.consume_byte(b']') {
                    return Ok(());
                }
                loop {
                    self.skip_value_depth(depth + 1)?;
                    self.skip_ws();
                    if self.consume_byte(b',') {
                        continue;
                    }
                    if self.consume_byte(b']') {
                        return Ok(());
                    }
                    return Err("expected comma or closing bracket in skipped array");
                }
            }
            b't' => self.consume_literal(b"true"),
            b'f' => self.consume_literal(b"false"),
            b'n' => self.consume_literal(b"null"),
            b'-' | b'0'..=b'9' => {
                if self.peek() == Some(b'-') {
                    self.pos += 1;
                }
                let start = self.pos;
                while let Some(b) = self.peek() {
                    if b.is_ascii_digit() {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.pos == start {
                    return Err("invalid json number");
                }
                if self.consume_byte(b'.') {
                    while let Some(b) = self.peek() {
                        if b.is_ascii_digit() {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                }
                if matches!(self.peek(), Some(b'e' | b'E')) {
                    self.pos += 1;
                    if matches!(self.peek(), Some(b'+' | b'-')) {
                        self.pos += 1;
                    }
                    while let Some(b) = self.peek() {
                        if b.is_ascii_digit() {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                }
                Ok(())
            }
            _ => Err("unexpected token in json"),
        }
    }

    fn consume_literal(&mut self, lit: &[u8]) -> Result<(), &'static str> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err("invalid json literal")
        }
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parses a `SHA256SUMS.txt` file and returns the normalized lowercase
/// 64-character SHA-256 hex digest matching `expected_filename`.
///
/// Accepts both `<64-hex>  <filename>` and `<64-hex> *<filename>`.
pub fn parse_sha256sums(text: &str, expected_filename: &str) -> Option<String> {
    if text.len() > MAX_CHECKSUMS_BYTES {
        return None;
    }
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let (hash, rest) = if let Some(pair) = line.split_once("  ") {
            pair
        } else if let Some(pair) = line.split_once(" *") {
            pair
        } else {
            continue;
        };
        if hash.len() != 64 || !hash.bytes().all(|b| hex_nibble(b).is_some()) {
            continue;
        }
        if rest == expected_filename {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Pure-Rust streaming FIPS 180-4 SHA-256 hasher.
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use fmt::Write;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

/// Non-secret local update-check preference stored in `update-state.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateState {
    pub enabled: bool,
    pub skipped_version: Option<Version>,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            enabled: true,
            skipped_version: None,
        }
    }
}

impl UpdateState {
    /// Reads `update-state.txt`. Missing or corrupt files safely fall back to
    /// [`UpdateState::default`].
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        if text.len() > 1024 {
            return Self::default();
        }
        let mut enabled = None;
        let mut skipped_version = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Self::default();
            };
            match key.trim() {
                "enabled" => match value.trim() {
                    "true" => enabled = Some(true),
                    "false" => enabled = Some(false),
                    _ => return Self::default(),
                },
                "skipped" => {
                    let v = value.trim();
                    if !v.is_empty() {
                        match Version::parse(v) {
                            Some(ver) => skipped_version = Some(ver),
                            None => return Self::default(),
                        }
                    }
                }
                _ => return Self::default(),
            }
        }
        Self {
            enabled: enabled.unwrap_or(true),
            skipped_version,
        }
    }

    /// Writes `update-state.txt` atomically via a temporary file and rename.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut body = String::new();
        body.push_str(if self.enabled {
            "enabled=true\n"
        } else {
            "enabled=false\n"
        });
        if let Some(ver) = self.skipped_version {
            body.push_str(&format!("skipped={ver}\n"));
        }
        let tmp = path.with_extension("txt.tmp");
        fs::write(&tmp, body.as_bytes())?;
        fs::rename(&tmp, path)
    }
}

/// Action the UI should take after an update check finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateDecision {
    SilentIgnore,
    UpToDate,
    ShowError(&'static str),
    Prompt(ReleaseInfo),
}

/// Decides how to handle the result of an update check.
pub fn evaluate(
    current: Version,
    fetched: Result<ReleaseInfo, &'static str>,
    state: &UpdateState,
    dismissed_this_session: bool,
    manual: bool,
) -> UpdateDecision {
    let release = match fetched {
        Ok(r) => r,
        Err(_) => {
            return if manual {
                UpdateDecision::ShowError("Could not check for updates.")
            } else {
                UpdateDecision::SilentIgnore
            };
        }
    };
    if release.version <= current {
        return if manual {
            UpdateDecision::UpToDate
        } else {
            UpdateDecision::SilentIgnore
        };
    }
    if !manual && (dismissed_this_session || state.skipped_version == Some(release.version)) {
        return UpdateDecision::SilentIgnore;
    }
    UpdateDecision::Prompt(release)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_json(tag: &str, html_url: &str, bin_url: &str, sum_url: &str) -> String {
        format!(
            r#"{{
  "tag_name": "{tag}",
  "html_url": "{html_url}",
  "draft": false,
  "prerelease": false,
  "assets": [
    {{
      "name": "OFL.txt",
      "browser_download_url": "https://github.com/grwna/password-manager/releases/download/{tag}/OFL.txt",
      "size": 4388,
      "uploader": {{"login": "bot", "tags": [1, 2, 3]}}
    }},
    {{
      "name": "apocra-{tag}-windows-x86_64.exe",
      "browser_download_url": "{bin_url}",
      "size": 1048576
    }},
    {{
      "name": "SHA256SUMS.txt",
      "browser_download_url": "{sum_url}",
      "size": 128
    }}
  ],
  "body": "Notes with \"quotes\", slashes \\/ and unicode \u00e9 \uD83D\uDE00."
}}"#
        )
    }

    #[test]
    fn version_parse_and_ordering() {
        assert_eq!(
            Version::parse("v1.2.3"),
            Some(Version {
                major: 1,
                minor: 2,
                patch: 3
            })
        );
        assert_eq!(
            Version::parse("0.10.2"),
            Some(Version {
                major: 0,
                minor: 10,
                patch: 2
            })
        );
        assert_eq!(Version::parse("v1.2.3-rc1"), None);
        assert_eq!(Version::parse("1.2.3+build.1"), None);
        assert_eq!(Version::parse("1.2"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert_eq!(Version::parse("vv1.2.3"), None);
        assert_eq!(Version::parse(""), None);
        assert_eq!(Version::parse("1.a.3"), None);
        assert!(Version::parse("0.10.0").unwrap() > Version::parse("0.9.9").unwrap());
        assert!(Version::parse("1.0.0").unwrap() > Version::parse("0.99.99").unwrap());
        assert_eq!(Version::parse("v2.3.4").unwrap().to_string(), "2.3.4");
    }

    #[test]
    fn parse_release_json_accepts_valid_payload() {
        let json = sample_json(
            "v0.2.0",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
        );
        let info = parse_release_json(json.as_bytes()).unwrap();
        assert_eq!(info.version, Version::parse("0.2.0").unwrap());
        assert_eq!(info.tag, "v0.2.0");
        assert_eq!(info.asset_name, "apocra-v0.2.0-windows-x86_64.exe");
        assert_eq!(info.asset_size, 1_048_576);
        assert_eq!(info.checksums_size, 128);
    }

    #[test]
    fn parse_release_json_rejects_oversized_prerelease_missing_and_hostile_urls() {
        let too_big = vec![b' '; MAX_RELEASE_JSON_BYTES + 1];
        assert!(parse_release_json(&too_big).is_err());

        let pre = sample_json(
            "v0.2.0-rc1",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0-rc1",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0-rc1/apocra-v0.2.0-rc1-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0-rc1/SHA256SUMS.txt",
        );
        assert!(parse_release_json(pre.as_bytes()).is_err());

        let bad_html = sample_json(
            "v0.2.0",
            "https://evil.example/releases/tag/v0.2.0",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
        );
        assert!(parse_release_json(bad_html.as_bytes()).is_err());

        let bad_bin = sample_json(
            "v0.2.0",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0",
            "https://evil.example/apocra-v0.2.0-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
        );
        assert!(parse_release_json(bad_bin.as_bytes()).is_err());

        let wrong_tag_url = sample_json(
            "v0.2.0",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0",
            "https://github.com/grwna/password-manager/releases/download/v0.1.0/apocra-v0.2.0-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
        );
        assert!(parse_release_json(wrong_tag_url.as_bytes()).is_err());

        let missing_sum = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/grwna/password-manager/releases/tag/v0.2.0",
            "assets": [{
                "name": "apocra-v0.2.0-windows-x86_64.exe",
                "browser_download_url": "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe",
                "size": 100
            }]
        }"#;
        assert!(parse_release_json(missing_sum.as_bytes()).is_err());
    }

    #[test]
    fn parse_release_json_rejects_draft_prerelease_and_url_tricks() {
        let draft_json = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/grwna/password-manager/releases/tag/v0.2.0",
            "draft": true,
            "prerelease": false,
            "assets": [
                {
                    "name": "apocra-v0.2.0-windows-x86_64.exe",
                    "browser_download_url": "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe",
                    "size": 100
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
                    "size": 64
                }
            ]
        }"#;
        assert!(parse_release_json(draft_json.as_bytes()).is_err());

        let prerelease_json = draft_json
            .replace("\"draft\": true", "\"draft\": false")
            .replace("\"prerelease\": false", "\"prerelease\": true");
        assert!(parse_release_json(prerelease_json.as_bytes()).is_err());

        let traversal_bin = sample_json(
            "v0.2.0",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/../v0.1.0/apocra-v0.2.0-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
        );
        assert!(parse_release_json(traversal_bin.as_bytes()).is_err());

        let traversal_html = sample_json(
            "v0.2.0",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0/../v0.1.0",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
        );
        assert!(parse_release_json(traversal_html.as_bytes()).is_err());

        let query_bin = sample_json(
            "v0.2.0",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe?x=1",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
        );
        assert!(parse_release_json(query_bin.as_bytes()).is_err());

        let fragment_sum = sample_json(
            "v0.2.0",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt#frag",
        );
        assert!(parse_release_json(fragment_sum.as_bytes()).is_err());

        let query_html = sample_json(
            "v0.2.0",
            "https://github.com/grwna/password-manager/releases/tag/v0.2.0?redirect=evil",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe",
            "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt",
        );
        assert!(parse_release_json(query_html.as_bytes()).is_err());
    }

    #[test]
    fn parse_release_json_with_prefix_supports_loopback() {
        let json = sample_json(
            "v0.2.0",
            "http://127.0.0.1:8080/tag/v0.2.0",
            "http://127.0.0.1:8080/dl/v0.2.0/apocra-v0.2.0-windows-x86_64.exe",
            "http://127.0.0.1:8080/dl/v0.2.0/SHA256SUMS.txt",
        );
        let info = parse_release_json_with_prefix(
            json.as_bytes(),
            "http://127.0.0.1:8080/dl/",
            "http://127.0.0.1:8080/tag/",
        )
        .unwrap();
        assert_eq!(info.version, Version::parse("0.2.0").unwrap());
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        let hash = |bytes: &[u8]| {
            let mut h = Sha256::new();
            h.update(bytes);
            h.finalize_hex()
        };
        assert_eq!(
            hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let mut million = Sha256::new();
        let chunk = [b'a'; 1000];
        for _ in 0..1000 {
            million.update(&chunk);
        }
        assert_eq!(
            million.finalize_hex(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn parse_sha256sums_handles_text_binary_and_rejects_invalid() {
        let digest = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        let lower = digest.to_ascii_lowercase();
        let text = format!("{digest}  apocra-v0.2.0-windows-x86_64.exe\n");
        assert_eq!(
            parse_sha256sums(&text, "apocra-v0.2.0-windows-x86_64.exe"),
            Some(lower.clone())
        );

        let binary = format!("{lower} *apocra-v0.2.0-windows-x86_64.exe\r\n");
        assert_eq!(
            parse_sha256sums(&binary, "apocra-v0.2.0-windows-x86_64.exe"),
            Some(lower)
        );
        assert_eq!(parse_sha256sums(&binary, "other.exe"), None);
        assert_eq!(
            parse_sha256sums(
                "not-a-hash  apocra-v0.2.0-windows-x86_64.exe\n",
                "apocra-v0.2.0-windows-x86_64.exe"
            ),
            None
        );
        assert_eq!(
            parse_sha256sums(
                "zzzz16bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  a.exe\n",
                "a.exe"
            ),
            None
        );
    }

    #[test]
    fn update_state_round_trip_and_corrupt_fallback() {
        let dir = std::env::temp_dir().join(format!("apocra-update-state-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("update-state.txt");

        assert_eq!(UpdateState::load(&path), UpdateState::default());

        let state = UpdateState {
            enabled: false,
            skipped_version: Some(Version::parse("0.2.0").unwrap()),
        };
        state.save(&path).unwrap();
        assert_eq!(UpdateState::load(&path), state);

        fs::write(&path, "garbled content\n").unwrap();
        assert_eq!(UpdateState::load(&path), UpdateState::default());

        fs::write(&path, "enabled=maybe\n").unwrap();
        assert_eq!(UpdateState::load(&path), UpdateState::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn evaluate_decision_matrix() {
        let v1 = Version::parse("0.1.0").unwrap();
        let v2 = Version::parse("0.2.0").unwrap();
        let rel = ReleaseInfo {
            version: v2,
            tag: "v0.2.0".to_owned(),
            html_url: "https://github.com/grwna/password-manager/releases/tag/v0.2.0".to_owned(),
            asset_name: "apocra-v0.2.0-windows-x86_64.exe".to_owned(),
            asset_url: "https://github.com/grwna/password-manager/releases/download/v0.2.0/apocra-v0.2.0-windows-x86_64.exe".to_owned(),
            asset_size: 100,
            checksums_url: "https://github.com/grwna/password-manager/releases/download/v0.2.0/SHA256SUMS.txt".to_owned(),
            checksums_size: 64,
        };
        let default = UpdateState::default();

        // Offline / error.
        assert_eq!(
            evaluate(v1, Err("offline"), &default, false, false),
            UpdateDecision::SilentIgnore
        );
        assert_eq!(
            evaluate(v1, Err("offline"), &default, false, true),
            UpdateDecision::ShowError("Could not check for updates.")
        );

        // Up to date.
        assert_eq!(
            evaluate(v2, Ok(rel.clone()), &default, false, false),
            UpdateDecision::SilentIgnore
        );
        assert_eq!(
            evaluate(v2, Ok(rel.clone()), &default, false, true),
            UpdateDecision::UpToDate
        );

        // Newer version available.
        assert_eq!(
            evaluate(v1, Ok(rel.clone()), &default, false, false),
            UpdateDecision::Prompt(rel.clone())
        );

        // Skipped version suppressed on launch, shown on manual check.
        let skipped = UpdateState {
            enabled: true,
            skipped_version: Some(v2),
        };
        assert_eq!(
            evaluate(v1, Ok(rel.clone()), &skipped, false, false),
            UpdateDecision::SilentIgnore
        );
        assert_eq!(
            evaluate(v1, Ok(rel.clone()), &skipped, false, true),
            UpdateDecision::Prompt(rel.clone())
        );

        // Remind me later suppressed on launch, shown on manual check.
        assert_eq!(
            evaluate(v1, Ok(rel.clone()), &default, true, false),
            UpdateDecision::SilentIgnore
        );
        assert_eq!(
            evaluate(v1, Ok(rel.clone()), &default, true, true),
            UpdateDecision::Prompt(rel)
        );
    }
}
