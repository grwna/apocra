//! Command-line options parsing. The default data directory is per platform.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Where vaults live, and so which mode the app runs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// `--vault`: one vault, without profiles.
    Vault(PathBuf),
    /// The data directory that holds the profiles.
    DataDir(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub location: Location,
    /// `--data-dir` was given, so starting at sign-in must give it too.
    pub data_dir_given: bool,
    pub start_in_tray: bool,
    /// Open or toggle the tray popup (on launch or when activating an existing instance).
    pub open_popup: bool,
    /// Open a terminal showing what the app is doing.
    pub debug: bool,
    /// Also save that log to a file.
    pub log_file: Option<PathBuf>,
}

/// As much of an unknown argument as the error repeats.
const SHOWN_ARG_CHARS: usize = 60;

fn absolute(path: &OsStr) -> PathBuf {
    std::path::absolute(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path))
}

/// A path option's value. It must be there: falling back to the default would
/// open someone's real data in the middle of a test.
fn required(value: Option<OsString>, missing: &'static str) -> Result<PathBuf, &'static str> {
    match value {
        Some(v) if !v.is_empty() && !v.to_string_lossy().starts_with("--") => Ok(absolute(&v)),
        _ => Err(missing),
    }
}

/// The error for an argument that isn't an option. Ignoring it could open the
/// real data in place of what was asked for.
fn not_an_option(arg: &OsStr) -> String {
    let text = arg.to_string_lossy();
    if ["--vault=", "--data-dir=", "--log-file="]
        .iter()
        .any(|joined| text.starts_with(joined))
    {
        return "Put a space, not =, between an option and its path.".to_owned();
    }
    let mut shown: String = text.chars().take(SHOWN_ARG_CHARS).collect();
    if text.chars().count() > SHOWN_ARG_CHARS {
        shown.push('\u{2026}');
    }
    format!(
        "Unknown option \"{shown}\". Nothing was opened.\n\n\
         The options are --vault <path>, --data-dir <path>, --tray, --popup, --debug and \
         --log-file <path>. Put quotes around a path that has spaces."
    )
}

impl Options {
    /// Parses process arguments (excluding argv[0]), using `default_data_dir`
    /// unless `--vault` or `--data-dir` is given.
    pub fn from_args(default_data_dir: impl FnOnce() -> PathBuf) -> Result<Self, String> {
        Self::parse(std::env::args_os().skip(1), default_data_dir)
    }

    /// Parses an iterator of arguments (excluding argv[0]). `--vault` wins over
    /// `--data-dir`. An unknown argument is an error. Errors are meant to be
    /// shown to the user.
    pub fn parse<I>(args: I, default_data_dir: impl FnOnce() -> PathBuf) -> Result<Self, String>
    where
        I: IntoIterator<Item = OsString>,
    {
        let mut vault = None;
        let mut data_dir = None;
        let mut start_in_tray = false;
        let mut open_popup = false;
        let mut debug = false;
        let mut log_file = None;

        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "--vault" {
                vault = Some(required(
                    args.next(),
                    "--vault needs a file path after it.",
                )?);
            } else if arg == "--data-dir" {
                let dir = required(args.next(), "--data-dir needs a folder path after it.")?;
                // Without any trailing separator, which would name another instance.
                data_dir = Some(dir.components().collect::<PathBuf>());
            } else if arg == "--tray" {
                start_in_tray = true;
            } else if arg == "--popup" {
                open_popup = true;
                start_in_tray = true;
            } else if arg == "--debug" {
                debug = true;
            } else if arg == "--log-file" {
                // Otherwise it would swallow a following --data-dir.
                log_file = Some(required(
                    args.next(),
                    "--log-file needs a file path after it.",
                )?);
                debug = true;
            } else {
                return Err(not_an_option(&arg));
            }
        }

        let data_dir_given = data_dir.is_some();
        let location = match vault {
            Some(vault) => Location::Vault(vault),
            None => Location::DataDir(data_dir.unwrap_or_else(default_data_dir)),
        };
        Ok(Self {
            location,
            data_dir_given,
            start_in_tray,
            open_popup,
            debug,
            log_file,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_flag_sets_open_popup_and_start_in_tray() {
        let default = || PathBuf::from("/tmp/apocra-default");
        let plain = Options::parse(Vec::<OsString>::new(), default).unwrap();
        assert!(!plain.open_popup);
        assert!(!plain.start_in_tray);

        let popup = Options::parse([OsString::from("--popup")], default).unwrap();
        assert!(popup.open_popup);
        assert!(popup.start_in_tray);
    }
}
