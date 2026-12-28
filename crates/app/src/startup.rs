//! "Start with Windows": the command to store, and what to make of what is
//! stored. All pure. `crates/win/src/ui/startup.rs` reads and writes the registry.

/// The entry's name under the `Run` key.
pub const VALUE_NAME: &str = "Apocra";
/// A `Run` value may be no longer than this, in UTF-16 units.
pub const MAX_COMMAND_UNITS: usize = 260;

// The format of `StartupApproved` is undocumented. These are the values seen for
// "disabled". Anything else counts as enabled, and it is only ever read.
const APPROVAL_LEN: usize = 12;
const DISABLED: [u8; 3] = [0x01, 0x03, 0x07];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupState {
    Off,
    On,
    /// There is an entry, and Windows Settings or Task Manager turned it off.
    DisabledInWindows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    TooLong,
    /// Empty, or has a character no Windows path can have.
    BadPath,
}

impl CommandError {
    /// For the Settings page.
    pub fn message(self) -> &'static str {
        match self {
            CommandError::TooLong => {
                "Apocra's path is too long for Windows to start it at sign-in. Move it to a shorter one."
            }
            CommandError::BadPath => "Apocra's path can't be used to start it at sign-in.",
        }
    }
}

/// `path` in quotes, so that it is one argument. A backslash before a quote
/// escapes it, so any at the end are doubled.
fn quote(path: &str) -> Result<String, CommandError> {
    if path.is_empty() || path.contains(['"', '\0']) {
        return Err(CommandError::BadPath);
    }
    let trailing = path.len() - path.trim_end_matches('\\').len();
    Ok(format!("\"{path}{}\"", "\\".repeat(trailing)))
}

fn limited(command: String) -> Result<String, CommandError> {
    if command.encode_utf16().count() > MAX_COMMAND_UNITS {
        return Err(CommandError::TooLong);
    }
    Ok(command)
}

/// The command that starts `exe` in the tray, on `data_dir` if one is in use.
pub fn command(exe: &str, data_dir: Option<&str>) -> Result<String, CommandError> {
    let mut out = format!("{} --tray", quote(exe)?);
    if let Some(dir) = data_dir {
        out.push_str(" --data-dir ");
        out.push_str(&quote(dir)?);
    }
    limited(out)
}

/// A command's exe and the rest. `None` unless it starts with a quoted path, as
/// everything written here does.
fn split(command: &str) -> Option<(&str, &str)> {
    let (exe, rest) = command.strip_prefix('"')?.split_once('"')?;
    let valid_boundary = rest.is_empty() || rest.starts_with([' ', '\t']);
    (!exe.is_empty() && valid_boundary).then_some((exe, rest))
}

/// The exe a stored command starts.
pub fn stored_exe(command: &str) -> Option<&str> {
    split(command).map(|(exe, _)| exe)
}

fn disabled_in_windows(approval: Option<&[u8]>) -> bool {
    approval.is_some_and(|bytes| {
        bytes.len() == APPROVAL_LEN && DISABLED.contains(&bytes[0]) && bytes[1..4] == [0, 0, 0]
    })
}

/// What the toggle shows, from the `Run` value and its `StartupApproved` value.
pub fn state(value: Option<&str>, approval: Option<&[u8]>) -> StartupState {
    match value {
        None => StartupState::Off,
        Some(_) if disabled_in_windows(approval) => StartupState::DisabledInWindows,
        Some(_) => StartupState::On,
    }
}

/// Whether a stored exe's path can be judged at all: a plain absolute path on a
/// drive. Not one with variables, which Windows would expand first, nor a share,
/// which may only be out of reach.
fn can_be_judged(path: &str) -> bool {
    let bytes = path.as_bytes();
    matches!(bytes, [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()) && !path.contains('%')
}

/// The command to store at launch in place of one whose exe is gone. An entry
/// whose exe still exists is never taken over. The stored arguments are kept, so
/// a copy run on another data folder can't redirect the entry.
pub fn repair(
    value: Option<&str>,
    approval: Option<&[u8]>,
    exe: &str,
    is_missing: impl FnOnce(&str) -> bool,
) -> Option<String> {
    if state(value, approval) != StartupState::On {
        return None;
    }
    let (stored, rest) = split(value?)?;
    if stored == exe || !can_be_judged(stored) || !is_missing(stored) {
        return None;
    }
    limited(format!("{}{rest}", quote(exe).ok()?)).ok()
}
