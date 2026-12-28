use apocra_app::apocra::{Profiles, Vault};
use apocra_app::{
    Cleared, Controller, Platform, ReleaseInfo, Timer, UpdateDecision, UpdateState, Version,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "apocra-update-test-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct FakePlatform {
    now: u64,
}

impl Platform for FakePlatform {
    fn now_ms(&self) -> u64 {
        self.now
    }

    fn set_timer(&self, _timer: Timer, _delay: Duration) {}

    fn cancel_timer(&self, _timer: Timer) {}

    fn copy_secret(&self, _secret: &[u8]) -> Result<(), &'static str> {
        Ok(())
    }

    fn copy_value(&self, _what: &'static str, _value: &[u8]) -> Result<(), &'static str> {
        Ok(())
    }

    fn clear_clipboard_if_ours(&self) -> Cleared {
        Cleared::Done
    }
}

fn newer_release(tag: &str, version: Version) -> ReleaseInfo {
    ReleaseInfo {
        version,
        tag: tag.to_owned(),
        html_url: format!("https://github.com/grwna/password-manager/releases/tag/{tag}"),
        asset_name: format!("apocra-{tag}-windows-x86_64.exe"),
        asset_url: format!(
            "https://github.com/grwna/password-manager/releases/download/{tag}/apocra-{tag}-windows-x86_64.exe"
        ),
        asset_size: 1024,
        checksums_url: format!(
            "https://github.com/grwna/password-manager/releases/download/{tag}/SHA256SUMS.txt"
        ),
        checksums_size: 96,
    }
}

fn bump_patch(v: Version) -> Version {
    Version {
        major: v.major,
        minor: v.minor,
        patch: v.patch + 1,
    }
}

#[test]
fn profiles_mode_persists_update_preferences_across_restarts() {
    let tmp = TempDir::new("persist");
    let store = Profiles::new(&tmp.0);
    let mut ctrl = Controller::with_profiles(store.clone(), 0).unwrap();

    assert!(ctrl.update_check_enabled());
    assert!(ctrl.should_check_update_on_launch());

    let next_ver = bump_patch(Version::current());
    let next_tag = format!("v{next_ver}");
    let rel = newer_release(&next_tag, next_ver);

    let decision = ctrl.on_update_check_result(Ok(rel.clone()), false);
    assert_eq!(decision, UpdateDecision::Prompt(rel.clone()));
    assert_eq!(ctrl.pending_update(), Some(&rel));

    ctrl.skip_update_version(next_ver);
    assert_eq!(ctrl.pending_update(), None);

    ctrl.set_update_check_enabled(false);
    assert!(!ctrl.should_check_update_on_launch());
    drop(ctrl);

    // Reload from disk.
    let mut reloaded = Controller::with_profiles(store, 0).unwrap();
    assert!(!reloaded.update_check_enabled());
    assert!(!reloaded.should_check_update_on_launch());
    assert_eq!(
        UpdateState::load(&tmp.0.join("update-state.txt")),
        UpdateState {
            enabled: false,
            skipped_version: Some(next_ver),
        }
    );

    // On-launch check is suppressed for skipped version, manual check still prompts.
    assert_eq!(
        reloaded.on_update_check_result(Ok(rel.clone()), false),
        UpdateDecision::SilentIgnore
    );
    assert_eq!(
        reloaded.on_update_check_result(Ok(rel.clone()), true),
        UpdateDecision::Prompt(rel.clone())
    );
}

#[test]
fn lock_and_shutdown_clear_pending_update_but_preserve_session_dismissal() {
    let tmp = TempDir::new("lock");
    let vault_path = tmp.0.join("vault.db");
    let vault = Vault::create(&vault_path, b"master-pass").unwrap();
    let mut ctrl = Controller::new(Some(vault), 0);
    ctrl.set_update_state_dir(&tmp.0);
    let platform = FakePlatform { now: 100 };

    let next_ver = bump_patch(Version::current());
    let rel = newer_release(&format!("v{next_ver}"), next_ver);

    assert_eq!(
        ctrl.on_update_check_result(Ok(rel.clone()), false),
        UpdateDecision::Prompt(rel.clone())
    );
    assert_eq!(ctrl.pending_update(), Some(&rel));

    // Locking clears the pending prompt.
    assert!(ctrl.lock(&platform));
    assert_eq!(ctrl.pending_update(), None);

    // Another launch-style check still prompts until dismissed or skipped.
    assert_eq!(
        ctrl.on_update_check_result(Ok(rel.clone()), false),
        UpdateDecision::Prompt(rel.clone())
    );

    // Remind me later dismisses for the rest of the session, even across lock/shutdown.
    ctrl.remind_update_later();
    assert_eq!(ctrl.pending_update(), None);
    let _ = ctrl.lock(&platform);
    ctrl.shutdown(&platform);

    assert_eq!(
        ctrl.on_update_check_result(Ok(rel.clone()), false),
        UpdateDecision::SilentIgnore
    );
    // Manual check ignores session dismissal.
    assert_eq!(
        ctrl.on_update_check_result(Ok(rel.clone()), true),
        UpdateDecision::Prompt(rel)
    );
}
