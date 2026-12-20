//! Command-line options with Windows' default vault location.

use apocra_app::{Options as AppOptions, resolve_default_vault};
use std::path::PathBuf;

pub type Options = AppOptions;

pub fn from_args() -> Options {
    AppOptions::from_args(|| {
        let base = std::env::var_os("APPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from);
        // Keep checking the former Latchkey directory so existing vaults remain reachable.
        resolve_default_vault(
            base.join("Apocra").join("vault.db"),
            base.join("Latchkey").join("vault.db"),
        )
    })
}
