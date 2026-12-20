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

/// Picks the default vault path without stranding an existing vault from the
/// former Latchkey product name. Uses `preferred` unless only `legacy` exists.
pub fn resolve_default_vault(preferred: PathBuf, legacy: PathBuf) -> PathBuf {
    if !preferred.exists() && legacy.exists() {
        legacy
    } else {
        preferred
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_default_vault;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "apocra-options-test-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolve_default_vault_prefers_new_path_when_it_exists() {
        let dir = temp_dir("both");
        let preferred = dir.join("Apocra").join("vault.db");
        let legacy = dir.join("Latchkey").join("vault.db");
        std::fs::create_dir_all(preferred.parent().unwrap()).unwrap();
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&preferred, b"new").unwrap();
        std::fs::write(&legacy, b"old").unwrap();

        assert_eq!(resolve_default_vault(preferred.clone(), legacy), preferred);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_default_vault_falls_back_to_legacy_when_only_legacy_exists() {
        let dir = temp_dir("legacy");
        let preferred = dir.join("Apocra").join("vault.db");
        let legacy = dir.join("Latchkey").join("vault.db");
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&legacy, b"old").unwrap();

        assert_eq!(resolve_default_vault(preferred, legacy.clone()), legacy);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_default_vault_uses_new_path_when_neither_exists() {
        let dir = temp_dir("neither");
        let preferred = dir.join("Apocra").join("vault.db");
        let legacy = dir.join("Latchkey").join("vault.db");

        assert_eq!(resolve_default_vault(preferred.clone(), legacy), preferred);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
