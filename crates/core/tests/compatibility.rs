//! Vaults made by v0.1.0, saved before later changes, must keep opening.
//! `v010-exe.vault` was made by the Windows build through its UI; the others by
//! the core. They are named `.vault` because `*.db` files are ignored here.

use apocra::{CloseAction, SecretLevel, Settings, ThemeChoice, Vault};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const MASTER: &[u8] = b"fixture master password";

struct Scratch(PathBuf);

impl Scratch {
    /// A copy, since opening a vault may write to it.
    fn new(fixture: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "apocra-compat-{}-{}-{fixture}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(fixture);
        std::fs::copy(from, dir.join("vault.db")).unwrap();
        Self(dir)
    }

    fn unlocked(&self, master: &[u8]) -> Vault {
        let mut vault = Vault::open(&self.0.join("vault.db")).unwrap();
        vault.unlock(master).unwrap();
        vault
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn empty_v010_vault_opens() {
    let scratch = Scratch::new("v010-empty.vault");
    let vault = scratch.unlocked(MASTER);
    assert!(vault.accounts().is_empty() && vault.secrets().is_empty());
    assert_eq!(vault.settings().unwrap(), Settings::default());
}

#[test]
fn populated_v010_vault_keeps_every_entry() {
    let scratch = Scratch::new("v010-populated.vault");
    let mut vault = scratch.unlocked(MASTER);
    assert_eq!(vault.accounts().len(), 1);
    let account = vault.accounts()[0].clone();
    assert_eq!(account.platform.as_str(), "GitHub");
    assert_eq!(account.email.as_str(), "fixture@example.test");
    assert_eq!(account.tags.len(), 1);
    vault
        .with_password(&account.id, 0, |p| assert_eq!(p, b"fixture-password"))
        .unwrap();
    let secret = vault.secrets()[0].clone();
    assert_eq!(secret.level, SecretLevel::Hidden);
    assert_eq!(
        vault.reveal_secret(&secret.id).unwrap().as_slice(),
        b"fixture-secret"
    );
}

#[test]
fn v010_settings_and_preferences_survive() {
    let scratch = Scratch::new("v010-settings.vault");
    let vault = scratch.unlocked(MASTER);
    let settings = vault.settings().unwrap();
    assert_eq!(settings.auto_lock_secs, 60);
    assert_eq!(settings.plaintext_cache_secs, 2);
    assert_eq!(settings.clipboard_clear_secs, 10);
    assert_eq!(vault.ui_prefs().theme, ThemeChoice::Dark);
    assert_eq!(vault.ui_prefs().close_action, CloseAction::Quit);
    assert!(!vault.ui_prefs().compact, "a two-byte record");
    assert!(vault.os_lock().unwrap(), "no record means on");
}

#[test]
fn new_settings_leave_v010_settings_alone() {
    let scratch = Scratch::new("v010-settings.vault");
    let mut vault = scratch.unlocked(MASTER);
    let (settings, mut prefs) = (vault.settings().unwrap(), vault.ui_prefs());
    vault.set_os_lock(false).unwrap();
    prefs.compact = true;
    vault.set_ui_prefs(prefs).unwrap();
    drop(vault);

    let vault = scratch.unlocked(MASTER);
    assert_eq!(vault.settings().unwrap(), settings);
    assert_eq!(vault.ui_prefs(), prefs);
    assert!(!vault.os_lock().unwrap());
}

#[test]
fn vault_made_by_the_released_exe_opens() {
    let scratch = Scratch::new("v010-exe.vault");
    let vault = scratch.unlocked(b"probe-master-1");
    assert_eq!(vault.accounts().len(), 1);
}
