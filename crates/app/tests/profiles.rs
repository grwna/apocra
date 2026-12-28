//! Profiles through the controller, with a fake platform.

use apocra::crypto::KdfParams;
use apocra::{
    AccountDraft, CloseAction, ProfileId, Profiles, Rename, Settings, ThemeChoice, UiPrefs,
};
use apocra_app::text::break_long_words;
use apocra_app::{
    BackAction, Cleared, Controller, Page, Platform, ProfileStatus, Replacing, SettingsSection,
    Timer, UiPrefChange, UnlockOutcome,
};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const FAST: KdfParams = KdfParams {
    m_kib: 8 * 1024,
    t: 1,
    p: 1,
};
const PW: &[u8] = b"correct-horse";

struct Fake {
    clears: Cell<u32>,
    busy: Cell<bool>,
}

impl Platform for Fake {
    fn now_ms(&self) -> u64 {
        0
    }
    fn set_timer(&self, _: Timer, _: Duration) {}
    fn cancel_timer(&self, _: Timer) {}
    fn copy_secret(&self, _: &[u8]) -> Result<(), &'static str> {
        Ok(())
    }
    fn clear_clipboard_if_ours(&self) -> Cleared {
        self.clears.set(self.clears.get() + 1);
        if self.busy.get() {
            Cleared::Busy
        } else {
            Cleared::Done
        }
    }
}

struct Env {
    dir: PathBuf,
    os: Fake,
}

impl Env {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "apocra-app-profiles-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let os = Fake {
            clears: Cell::new(0),
            busy: Cell::new(false),
        };
        Self { dir, os }
    }

    fn store(&self) -> Profiles {
        Profiles::new(&self.dir).with_kdf(FAST)
    }

    fn start(&self) -> Controller {
        Controller::with_profiles(self.store(), 0).unwrap()
    }

    /// Starts with these profiles, all with the password `PW`.
    fn with(&self, names: &[&str]) -> Controller {
        for name in names {
            self.store().create(name, PW, None).unwrap();
        }
        self.start()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn unlock(ctrl: &mut Controller, password: &[u8]) -> UnlockOutcome {
    let requested = ctrl.generation();
    let key = ctrl.unlock_request().unwrap().derive(password);
    ctrl.finish_unlock(requested, key)
}

fn selected(ctrl: &Controller) -> &str {
    &ctrl.selected_profile().unwrap().name
}

fn id_of(ctrl: &Controller, name: &str) -> ProfileId {
    ctrl.profiles().iter().find(|p| p.name == name).unwrap().id
}

fn add_account(ctrl: &mut Controller, platform: &str) {
    let draft = AccountDraft {
        platform,
        email: "",
        username: "",
        password: Some(b"pw"),
        tags: &[platform],
    };
    assert!(ctrl.save_account(None, draft, Rename::default()).unwrap());
}

/// Keeps a vault listed but impossible to open until dropped.
#[cfg(windows)]
fn hold_unopenable(vault: &std::path::Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(vault)
        .unwrap()
}

/// Keeps a vault listed but impossible to open until dropped.
#[cfg(not(windows))]
fn hold_unopenable(vault: &std::path::Path) -> impl Drop {
    struct Hold(PathBuf);
    impl Drop for Hold {
        fn drop(&mut self) {
            std::fs::remove_dir(&self.0).unwrap();
        }
    }
    // SQLite can't open a journal that is a folder.
    let mut journal = vault.as_os_str().to_owned();
    journal.push("-journal");
    std::fs::create_dir(&journal).unwrap();
    Hold(journal.into())
}

#[test]
fn single_vault_mode_has_no_profiles() {
    let ctrl = Controller::new(None, 0);
    assert!(!ctrl.uses_profiles());
    assert!(ctrl.profiles().is_empty());
    assert_eq!(ctrl.profile_home(), None);
}

#[test]
fn first_run_creates_unlocks_and_is_remembered() {
    let env = Env::new();
    let mut ctrl = env.start();
    assert_eq!(ctrl.profile_status(), Some(&ProfileStatus::NoProfiles));
    assert_eq!(ctrl.profile_home(), Some(Page::Setup));
    assert_eq!(ctrl.create_profile("Alice", PW, PW, None), Ok(None));
    assert!(!ctrl.is_locked());
    assert_eq!(selected(&ctrl), "Alice");

    let again = env.start();
    assert_eq!(selected(&again), "Alice");
    assert!(again.is_locked());
    assert_eq!(again.profile_home(), Some(Page::Unlock));
}

#[test]
fn a_refused_create_changes_nothing() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice"]);
    assert!(ctrl.create_profile("Bob", PW, b"different", None).is_err());
    assert!(ctrl.create_profile("alice", PW, PW, None).is_err());
    assert!(
        ctrl.create_profile("Bob", b"short", b"short", None)
            .is_err()
    );
    assert_eq!(ctrl.profiles().len(), 1);
    assert!(ctrl.is_locked());
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert!(
        ctrl.create_profile("Bob", PW, PW, None).is_err(),
        "only while locked"
    );
}

#[test]
fn profiles_keep_accounts_tags_settings_and_preferences_apart() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    add_account(&mut ctrl, "alice-site");
    let changed = Settings {
        auto_lock_secs: 60,
        ..Settings::default()
    };
    ctrl.set_settings(changed, &env.os).unwrap();
    ctrl.update_ui_pref(UiPrefChange::Theme(ThemeChoice::Dark))
        .unwrap();
    ctrl.update_ui_pref(UiPrefChange::CloseAction(CloseAction::Quit))
        .unwrap();
    let (alice, bob) = (id_of(&ctrl, "Alice"), id_of(&ctrl, "Bob"));
    assert!(!ctrl.select_profile(bob), "switching is lock, then pick");
    ctrl.lock(&env.os);

    assert!(ctrl.select_profile(bob));
    assert_eq!(
        ctrl.ui_prefs().close_action,
        CloseAction::Quit,
        "Bob's wait for Bob's unlock"
    );
    // The same password on both works and reveals nothing.
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert!(ctrl.accounts().is_empty() && ctrl.tags().is_empty());
    assert!(ctrl.platforms().is_empty());
    assert_eq!(ctrl.settings(), Some(Settings::default()));
    assert_eq!(ctrl.ui_prefs(), UiPrefs::default());
    ctrl.lock(&env.os);

    assert!(ctrl.select_profile(alice));
    assert_eq!(
        ctrl.ui_prefs(),
        UiPrefs::default(),
        "Bob was the last unlocked"
    );
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::Dark);
    assert_eq!(ctrl.ui_prefs().close_action, CloseAction::Quit);
    assert_eq!(ctrl.accounts().len(), 1);
    assert_eq!(ctrl.settings(), Some(changed));
}

#[test]
fn only_a_successful_unlock_is_remembered() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    ctrl.select_profile(id_of(&ctrl, "Bob"));
    assert_eq!(selected(&env.start()), "Alice");
    assert!(matches!(
        unlock(&mut ctrl, b"wrong-password"),
        UnlockOutcome::Failed(_)
    ));
    assert_eq!(selected(&env.start()), "Alice");
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert_eq!(selected(&env.start()), "Bob");
}

#[test]
fn a_key_derived_for_another_profile_is_dropped() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    let requested = ctrl.generation();
    let key = ctrl.unlock_request().unwrap().derive(PW);
    ctrl.select_profile(id_of(&ctrl, "Bob"));
    assert_eq!(ctrl.finish_unlock(requested, key), UnlockOutcome::Stale);
    assert!(ctrl.is_locked());
}

#[test]
fn a_pending_clipboard_clear_survives_a_switch() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    add_account(&mut ctrl, "site");
    let account = ctrl.accounts()[0].id;
    ctrl.copy_password(&env.os, &account);
    env.os.busy.set(true);
    ctrl.lock(&env.os);
    assert!(ctrl.is_clip_pending());
    ctrl.select_profile(id_of(&ctrl, "Bob"));
    assert!(ctrl.is_clip_pending());
    env.os.busy.set(false);
    ctrl.on_timer(&env.os, Timer::Clipboard);
    assert!(!ctrl.is_clip_pending());
}

#[test]
fn selecting_a_profile_that_vanished_falls_back() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    let bob = id_of(&ctrl, "Bob");
    env.store().remove_aside(bob, "by-hand").unwrap();
    assert!(ctrl.select_profile(bob));
    assert_eq!(selected(&ctrl), "Alice");
}

#[test]
fn rename_needs_unlock_and_keeps_names_unique() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    assert!(ctrl.rename_profile("Zed").is_err(), "locked");
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert!(ctrl.rename_profile("bob").is_err());
    assert_eq!(ctrl.rename_profile(" Zed ").unwrap(), "Zed");
    assert_eq!(selected(&ctrl), "Zed", "still the open profile");
}

#[test]
fn delete_needs_the_right_password_and_erases_only_that_profile() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    let gone = ctrl.selected_profile().unwrap().vault.clone();
    assert!(ctrl.approve_delete(PW).is_err(), "locked");
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert!(ctrl.approve_delete(b"wrong-password").is_err());
    assert!(ctrl.approve_delete(b"").is_err());
    let approval = ctrl.approve_delete(PW).unwrap();
    assert!(ctrl.delete_profile(approval, &env.os).is_ok());
    assert!(!gone.exists());
    assert!(ctrl.is_locked());
    assert_eq!(selected(&ctrl), "Bob");
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
}

#[test]
fn deleting_clears_the_clipboard() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice"]);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    add_account(&mut ctrl, "site");
    let account = ctrl.accounts()[0].id;
    ctrl.copy_password(&env.os, &account);
    let approval = ctrl.approve_delete(PW).unwrap();
    assert!(ctrl.delete_profile(approval, &env.os).is_ok());
    assert_eq!(env.os.clears.get(), 1);
    assert_eq!(ctrl.profile_home(), Some(Page::Setup));
}

#[test]
fn an_approval_from_before_a_lock_deletes_nothing() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice"]);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    let approval = ctrl.approve_delete(PW).unwrap();
    ctrl.lock(&env.os);
    assert!(ctrl.delete_profile(approval, &env.os).is_err());
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert!(ctrl.delete_profile(approval, &env.os).is_err());
    assert!(!ctrl.is_locked(), "a void approval leaves the state alone");
    assert_eq!(ctrl.profiles().len(), 1);
}

#[test]
fn a_failed_delete_or_remove_stays_listed_and_opens_again() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice"]);
    std::fs::write(env.dir.join("deleting"), b"in the way").unwrap();
    std::fs::write(env.dir.join("removed"), b"in the way").unwrap();
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    let approval = ctrl.approve_delete(PW).unwrap();
    assert!(ctrl.delete_profile(approval, &env.os).is_err());
    assert!(ctrl.is_locked());
    assert_eq!(selected(&ctrl), "Alice");
    let id = id_of(&ctrl, "Alice");
    assert!(ctrl.remove_profile(id, "Alice", "stamp").is_err());
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
}

#[test]
fn remove_needs_the_name_and_moves_the_profile_aside() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    let (alice, bob) = (id_of(&ctrl, "Alice"), id_of(&ctrl, "Bob"));
    assert!(ctrl.remove_profile(alice, "Bob", "s").is_err());
    assert!(ctrl.remove_profile(alice, "", "s").is_err());
    assert!(
        ctrl.remove_profile(bob, "Bob", "s").is_err(),
        "only the selected one"
    );
    assert!(ctrl.remove_profile(alice, " alice ", "s").is_ok());
    let aside = env.dir.join("removed").join(format!("{alice}-s"));
    assert!(aside.join("vault.db").is_file());
    assert_eq!(selected(&ctrl), "Bob");
    assert!(ctrl.remove_profile(bob, "Bob", "s").is_ok());
    assert_eq!(ctrl.profile_home(), Some(Page::Setup));
}

#[test]
fn removing_is_refused_while_unlocked() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice"]);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    let id = id_of(&ctrl, "Alice");
    assert!(ctrl.remove_profile(id, "Alice", "s").is_err());
}

#[test]
fn leave_goes_to_another_profile_and_quits_only_without_one() {
    let env = Env::new();
    env.with(&["Alice", "Bob"]);
    let store = env.store();
    let list = store.list().unwrap();
    std::fs::write(&list[0].vault, [b'x'; 4096]).unwrap();
    let mut ctrl = env.start();
    assert_eq!(ctrl.profile_home(), Some(Page::Invalid { newer: false }));
    assert!(ctrl.leave_profile());
    assert_eq!(selected(&ctrl), "Bob");
    assert_eq!(ctrl.profile_home(), Some(Page::Unlock));

    // Windows can't move a folder while its vault is open.
    drop(ctrl);
    store.remove_aside(list[1].id, "s").unwrap();
    let mut alone = env.start();
    assert!(!alone.leave_profile(), "nothing else to go to: quit");
}

#[test]
fn leave_skips_invalid_profiles_and_lands_on_first_ready_one() {
    let env = Env::new();
    env.with(&["Alice", "Bob", "Carol"]);
    let store = env.store();
    let list = store.list().unwrap();
    std::fs::write(&list[0].vault, [b'x'; 4096]).unwrap();
    std::fs::write(&list[1].vault, [b'y'; 4096]).unwrap();
    let mut ctrl = env.start();
    assert_eq!(selected(&ctrl), "Alice");
    assert_eq!(ctrl.profile_home(), Some(Page::Invalid { newer: false }));
    assert!(ctrl.leave_profile());
    assert_eq!(selected(&ctrl), "Carol");
    assert_eq!(ctrl.profile_status(), Some(&ProfileStatus::Ready));
    assert_eq!(ctrl.profile_home(), Some(Page::Unlock));
}

#[test]
fn a_newer_vault_is_reported_and_never_replaced() {
    let env = Env::new();
    env.with(&["Alice"]);
    let path = env.store().list().unwrap()[0].vault.clone();
    // The schema version is a big-endian number at byte 60 of the header.
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[60..64].copy_from_slice(&9u32.to_be_bytes());
    std::fs::write(&path, &bytes).unwrap();
    let mut ctrl = env.start();
    assert_eq!(ctrl.profile_home(), Some(Page::Invalid { newer: true }));
    let replacing = Replacing {
        id: id_of(&ctrl, "Alice"),
        stamp: "s",
    };
    assert!(
        ctrl.create_profile("Alice", PW, PW, Some(replacing))
            .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn start_fresh_moves_nothing_until_create() {
    let env = Env::new();
    env.with(&["Alice"]);
    let old = env.store().list().unwrap()[0].clone();
    std::fs::write(&old.vault, [b'x'; 4096]).unwrap();
    let mut ctrl = env.start();
    let replacing = Some(Replacing {
        id: old.id,
        stamp: "20260101-000000",
    });
    assert!(
        ctrl.create_profile("Alice", PW, b"different", replacing)
            .is_err()
    );
    assert!(old.vault.is_file(), "a refused Create moves nothing");

    assert_eq!(ctrl.create_profile("Alice", PW, PW, replacing), Ok(None));
    assert!(!ctrl.is_locked());
    assert_eq!(ctrl.profiles().len(), 1);
    assert_ne!(ctrl.profiles()[0].id, old.id);
    let aside = old.vault.with_file_name("vault.db.invalid-20260101-000000");
    assert_eq!(std::fs::read(aside).unwrap(), [b'x'; 4096]);
}

#[test]
fn a_profile_that_cannot_open_does_not_stop_the_others() {
    let env = Env::new();
    env.with(&["Alice", "Bob"]);
    let alice = env.store().list().unwrap()[0].clone();
    let hold = hold_unopenable(&alice.vault);
    let mut ctrl = env.start();
    if let Some(ProfileStatus::Failed(message)) = ctrl.profile_status() {
        assert!(message.starts_with("Could not open this profile."));
    } else {
        panic!("expected a failure, got {:?}", ctrl.profile_status());
    }
    assert_eq!(ctrl.profile_home(), Some(Page::Unlock));
    assert!(ctrl.select_profile(id_of(&ctrl, "Bob")));
    assert_eq!(ctrl.profile_status(), Some(&ProfileStatus::Ready));
    ctrl.select_profile(alice.id);
    drop(hold);
    ctrl.retry_profile();
    assert_eq!(ctrl.profile_status(), Some(&ProfileStatus::Ready));
}

#[test]
fn profile_pages_go_back_where_they_came_from() {
    let back = |page: Page| page.back(false, false);
    assert_eq!(
        back(Page::AddProfile { replacing: false }),
        BackAction::Goto(Page::Unlock)
    );
    assert_eq!(
        back(Page::AddProfile { replacing: true }),
        BackAction::Goto(Page::Invalid { newer: false })
    );
    assert_eq!(back(Page::RemoveProfile), BackAction::Goto(Page::Unlock));
    let settings = Page::Settings(SettingsSection::Profile);
    assert_eq!(back(Page::DeleteProfile), BackAction::Goto(settings));
    assert_eq!(back(settings), BackAction::Goto(Page::List));
    assert_eq!(
        back(Page::Setup),
        BackAction::None,
        "first run has no Cancel"
    );
}

#[test]
fn long_words_in_names_break_and_keep_every_character() {
    let long = "W".repeat(32);
    let broken = break_long_words(&long);
    assert!(broken.lines().all(|line| line.chars().count() <= 22));
    assert_eq!(broken.replace('\n', ""), long);
    assert_eq!(
        break_long_words("Mum and Dad's profile"),
        "Mum and Dad's profile"
    );
}

/// Profiles in which Alice's theme is dark and Bob's is light. Bob unlocked last.
fn with_themes(env: &Env) -> Controller {
    let mut ctrl = env.with(&["Alice", "Bob"]);
    for (name, theme) in [("Alice", ThemeChoice::Dark), ("Bob", ThemeChoice::Light)] {
        ctrl.select_profile(id_of(&ctrl, name));
        assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
        ctrl.update_ui_pref(UiPrefChange::Theme(theme)).unwrap();
        assert_eq!(
            ctrl.ui_prefs().theme,
            theme,
            "changing the setting applies at once"
        );
        ctrl.lock(&env.os);
    }
    ctrl
}

#[test]
fn picking_a_profile_does_not_change_the_theme() {
    let env = Env::new();
    let mut ctrl = with_themes(&env);
    for name in ["Alice", "Bob", "Alice"] {
        ctrl.select_profile(id_of(&ctrl, name));
        assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::Light, "picked {name}");
    }
}

#[test]
fn only_a_successful_unlock_applies_a_profiles_theme() {
    let env = Env::new();
    let mut ctrl = with_themes(&env);
    let (alice, bob) = (id_of(&ctrl, "Alice"), id_of(&ctrl, "Bob"));
    ctrl.select_profile(alice);
    assert!(matches!(
        unlock(&mut ctrl, b"wrong-password"),
        UnlockOutcome::Failed(_)
    ));
    assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::Light, "wrong password");

    let requested = ctrl.generation();
    let key = ctrl.unlock_request().unwrap().derive(PW);
    ctrl.lock(&env.os);
    assert_eq!(ctrl.finish_unlock(requested, key), UnlockOutcome::Stale);
    assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::Light, "dropped unlock");

    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::Dark);
    ctrl.lock(&env.os);
    assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::Dark, "locking keeps it");
    ctrl.select_profile(bob);
    assert_eq!(
        ctrl.ui_prefs().theme,
        ThemeChoice::Dark,
        "and so does picking another"
    );
}

#[test]
fn the_lock_screen_starts_in_the_last_unlocked_profiles_theme() {
    let env = Env::new();
    let mut ctrl = with_themes(&env);
    ctrl.select_profile(id_of(&ctrl, "Alice"));
    drop(ctrl);
    // Picked but never unlocked: still Bob's.
    let mut ctrl = env.start();
    assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::Light);

    ctrl.select_profile(id_of(&ctrl, "Alice"));
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    drop(ctrl);
    assert_eq!(env.start().ui_prefs().theme, ThemeChoice::Dark);
}

#[test]
fn with_no_last_unlocked_profile_only_a_sole_profile_sets_the_theme() {
    let env = Env::new();
    let ctrl = with_themes(&env);
    let bob = id_of(&ctrl, "Bob");
    drop(ctrl);
    std::fs::remove_file(env.dir.join("last-profile")).unwrap();
    // Alice is only preselected, first by name: that is not unlocking.
    assert_eq!(env.start().ui_prefs().theme, ThemeChoice::System);
    // A vault just adopted from a version without profiles keeps its look.
    env.store().remove_aside(bob, "s").unwrap();
    assert_eq!(env.start().ui_prefs().theme, ThemeChoice::Dark);
}

#[test]
fn a_new_profile_starts_in_its_own_theme() {
    let env = Env::new();
    let mut ctrl = with_themes(&env);
    assert_eq!(ctrl.create_profile("Carol", PW, PW, None), Ok(None));
    assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::System);
}

/// Every preference differing from the default. Naming each field makes a new
/// one fail to compile here until it is covered.
fn all_changed() -> UiPrefs {
    let prefs = UiPrefs {
        theme: ThemeChoice::Dark,
        close_action: CloseAction::Quit,
        compact: true,
    };
    let UiPrefs {
        theme,
        close_action,
        compact,
    } = prefs;
    let default = UiPrefs::default();
    assert!(
        theme != default.theme
            && close_action != default.close_action
            && compact != default.compact
    );
    prefs
}

/// Alice has every preference changed and unlocked last. Bob has the defaults.
fn alice_last(env: &Env) -> Controller {
    let mut ctrl = env.with(&["Alice", "Bob"]);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    ctrl.set_ui_prefs(all_changed()).unwrap();
    ctrl.lock(&env.os);
    ctrl
}

#[test]
fn picking_changes_no_setting_that_acts_before_unlock() {
    let env = Env::new();
    let mut ctrl = alice_last(&env);
    for name in ["Bob", "Alice", "Bob"] {
        ctrl.select_profile(id_of(&ctrl, name));
        assert_eq!(ctrl.ui_prefs(), all_changed(), "picked {name}");
        assert_eq!(ctrl.settings(), None, "sealed ones can't act while locked");
    }
    assert!(matches!(
        unlock(&mut ctrl, b"wrong-password"),
        UnlockOutcome::Failed(_)
    ));
    assert_eq!(ctrl.ui_prefs(), all_changed(), "wrong password");
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert_eq!(ctrl.ui_prefs(), UiPrefs::default(), "Bob unlocked");
}

#[test]
fn removing_the_last_unlocked_profile_drops_its_preferences() {
    let env = Env::new();
    let mut ctrl = alice_last(&env);
    let alice = id_of(&ctrl, "Alice");
    assert!(ctrl.remove_profile(alice, "Alice", "s").is_ok());
    assert_eq!(ctrl.ui_prefs(), UiPrefs::default());
    assert_eq!(
        env.start().ui_prefs(),
        UiPrefs::default(),
        "and after a restart"
    );
}

#[test]
fn deleting_the_open_profile_drops_its_preferences() {
    let env = Env::new();
    let mut ctrl = alice_last(&env);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    let approval = ctrl.approve_delete(PW).unwrap();
    assert!(ctrl.delete_profile(approval, &env.os).is_ok());
    assert_eq!(ctrl.ui_prefs(), UiPrefs::default());
    assert_eq!(
        env.start().ui_prefs(),
        UiPrefs::default(),
        "and after a restart"
    );
}

#[test]
fn removing_another_profile_keeps_the_preferences() {
    let env = Env::new();
    let mut ctrl = alice_last(&env);
    let bob = id_of(&ctrl, "Bob");
    ctrl.select_profile(bob);
    assert!(ctrl.remove_profile(bob, "Bob", "s").is_ok());
    assert_eq!(ctrl.ui_prefs(), all_changed());
}

#[test]
fn a_last_unlocked_profile_that_was_busy_at_startup_still_gives_its_preferences() {
    let env = Env::new();
    let vault = alice_last(&env).profiles()[0].vault.clone();
    let hold = hold_unopenable(&vault);
    let mut ctrl = env.start();
    assert!(matches!(
        ctrl.profile_status(),
        Some(ProfileStatus::Failed(_))
    ));
    assert_eq!(ctrl.ui_prefs(), UiPrefs::default(), "unreadable for now");
    drop(hold);
    ctrl.retry_profile();
    assert_eq!(
        ctrl.ui_prefs(),
        all_changed(),
        "readable again, no unlock needed"
    );
}

/// Random use of the lock screen and settings, checked against the rule:
/// preferences are the last unlocked profile's while it exists, else defaults.
/// A restart at any point must give the same.
#[test]
fn preferences_follow_only_the_last_unlocked_profile_whatever_happens() {
    let variants = [
        UiPrefs::default(),
        all_changed(),
        UiPrefs {
            theme: ThemeChoice::Light,
            ..all_changed()
        },
        UiPrefs {
            theme: ThemeChoice::Dark,
            ..UiPrefs::default()
        },
        UiPrefs {
            compact: true,
            ..UiPrefs::default()
        },
        UiPrefs {
            compact: false,
            ..all_changed()
        },
    ];
    for seed in 1..=16u64 {
        let env = Env::new();
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut next = |below: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            (random % below as u64) as usize
        };
        let mut ctrl = env.start();
        // The rule's own idea of the answer.
        let mut last: Option<(ProfileId, UiPrefs)> = None;
        let mut made = 0;
        for step in 0..110 {
            let count = ctrl.profiles().len();
            let roll = next(100);
            // Separate odds for each state, so that most steps do something.
            if count == 0 || (ctrl.is_locked() && roll < 15 && count < 4) {
                made += 1;
                let name = format!("P{made}");
                ctrl.create_profile(&name, PW, PW, None).unwrap();
                last = Some((id_of(&ctrl, &name), UiPrefs::default()));
            } else if ctrl.is_locked() {
                match roll {
                    0..=44 => {
                        let id = ctrl.profiles()[next(count)].id;
                        ctrl.select_profile(id);
                    }
                    45..=74 => {
                        assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
                        let profile = ctrl.selected_profile().unwrap();
                        let stored = apocra::Vault::open(&profile.vault).unwrap().ui_prefs();
                        last = Some((profile.id, stored));
                    }
                    75..=91 => {
                        let profile = ctrl.selected_profile().unwrap().clone();
                        let stamp = format!("{seed}-{step}");
                        ctrl.remove_profile(profile.id, &profile.name, &stamp)
                            .unwrap();
                        last = last.filter(|(id, _)| *id != profile.id);
                    }
                    92..=95 => {
                        assert!(matches!(
                            unlock(&mut ctrl, b"wrong-password"),
                            UnlockOutcome::Failed(_)
                        ));
                    }
                    _ => {
                        drop(ctrl);
                        ctrl = env.start();
                    }
                }
            } else {
                match roll {
                    0..=44 => {
                        let prefs = variants[next(variants.len())];
                        ctrl.set_ui_prefs(prefs).unwrap();
                        last = last.map(|(id, _)| (id, prefs));
                    }
                    45..=91 => {
                        ctrl.lock(&env.os);
                    }
                    92..=96 => {
                        let approval = ctrl.approve_delete(PW).unwrap();
                        ctrl.delete_profile(approval, &env.os).unwrap();
                        last = None;
                    }
                    _ => {
                        drop(ctrl);
                        ctrl = env.start();
                    }
                }
            }
            let expected = last.map_or(UiPrefs::default(), |(_, prefs)| prefs);
            assert_eq!(ctrl.ui_prefs(), expected, "seed {seed}, step {step}");
            assert_eq!(
                env.start().ui_prefs(),
                expected,
                "restart after seed {seed}, step {step}"
            );
        }
    }
}

#[test]
fn the_os_lock_setting_belongs_to_each_profile() {
    let env = Env::new();
    let mut ctrl = env.with(&["Alice", "Bob"]);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    ctrl.set_os_lock(false).unwrap();
    ctrl.lock(&env.os);

    let bob = id_of(&ctrl, "Bob");
    ctrl.select_profile(bob);
    assert_eq!(ctrl.os_lock(), None, "unreadable while locked");
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert_eq!(ctrl.os_lock(), Some(true), "Bob's own");
    ctrl.lock(&env.os);

    let alice = id_of(&ctrl, "Alice");
    ctrl.select_profile(alice);
    assert_eq!(unlock(&mut ctrl, PW), UnlockOutcome::Unlocked);
    assert_eq!(ctrl.os_lock(), Some(false));
}
