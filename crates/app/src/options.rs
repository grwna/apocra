//! Command-line options parsing. Default vault paths remain per platform.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub vault: PathBuf,
    pub start_in_tray: bool,
    /// Open a terminal showing what the app is doing.
    pub debug: bool,
    /// Also save that log to a file.
    pub log_file: Option<PathBuf>,
}

fn absolute(path: &OsStr) -> PathBuf {
    std::path::absolute(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path))
}

impl Options {
    /// Parses process arguments (excluding argv[0]), using `default_vault` when
    /// `--vault` is not supplied.
    pub fn from_args(default_vault: impl FnOnce() -> PathBuf) -> Self {
        Self::parse(std::env::args_os().skip(1), default_vault)
    }

    /// Parses an iterator of arguments (excluding argv[0]).
    pub fn parse<I>(args: I, default_vault: impl FnOnce() -> PathBuf) -> Self
    where
        I: IntoIterator<Item = OsString>,
    {
        let mut vault = None;
        let mut start_in_tray = false;
        let mut debug = false;
        let mut log_file = None;

        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "--vault" {
                vault = args.next().map(|p| absolute(&p));
            } else if arg == "--tray" {
                start_in_tray = true;
            } else if arg == "--debug" {
                debug = true;
            } else if arg == "--log-file" {
                log_file = args.next().map(|p| absolute(&p));
                debug = true;
            }
        }

        let vault = vault.unwrap_or_else(default_vault);
        Self {
            vault,
            start_in_tray,
            debug,
            log_file,
        }
    }
}
