//! Command-line options.

use std::path::{Path, PathBuf};

pub struct Options {
    pub vault: PathBuf,
    pub start_in_tray: bool,
    /// Open a terminal showing what the app is doing.
    pub debug: bool,
    /// Also save that log to a file.
    pub log_file: Option<PathBuf>,
}

fn absolute(path: &std::ffi::OsStr) -> PathBuf {
    std::path::absolute(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path))
}

impl Options {
    pub fn from_args() -> Self {
        let mut vault = None;
        let mut start_in_tray = false;
        let mut debug = false;
        let mut log_file = None;

        let mut args = std::env::args_os().skip(1);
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

        let vault = vault.unwrap_or_else(|| {
            let base =
                std::env::var_os("APPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from);
            base.join("Latchkey").join("vault.db")
        });
        Self {
            vault,
            start_in_tray,
            debug,
            log_file,
        }
    }
}
