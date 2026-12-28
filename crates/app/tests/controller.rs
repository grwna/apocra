use apocra::{
    AccountDraft, CloseAction, Filter, Rename, SecretDraft, SecretLevel, Settings, ThemeChoice,
    UiPrefs, Vault,
};
use apocra_app::filter::{RowButton, empty_list_message, empty_secrets_message, filter_accounts};
use apocra_app::presets::{
    CACHE_PRESETS, CLIP_PRESETS, CLOSE_PRESETS, LOCK_PRESETS, THEME_PRESETS, close_action_from_id,
    close_action_to_id, custom_seconds_label, theme_from_id, theme_to_id,
};
use apocra_app::text::{
    ERR_PASSWORDS_MISMATCH, copied_status, delete_confirm_message, delete_secret_confirm_message,
};
use apocra_app::{
    BackAction, CLIPBOARD_RETRY_MS, Cleared, Controller, CopyKind, CopyOutcome, FEEDBACK_MS,
    ListTab, Location, Options, OsLockEvent, OsLockOutcome, Page, Platform, REVEAL_MS,
    SHUTDOWN_CLIPBOARD_ATTEMPTS, SettingChange, SettingsSection, Timer, TimerEffect, UiPrefChange,
    UnlockOutcome,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("apocra-app-test-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn vault_path(&self) -> PathBuf {
        self.0.join("vault.db")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct FakePlatform {
    now: Cell<u64>,
    timers: RefCell<BTreeMap<Timer, Duration>>,
    cancelled: RefCell<Vec<Timer>>,
    copied: RefCell<Vec<Vec<u8>>>,
    copy_result: Cell<Result<(), &'static str>>,
    clear_result: Cell<Cleared>,
    clear_calls: Cell<u32>,
}

impl FakePlatform {
    fn new(now_ms: u64) -> Self {
        Self {
            now: Cell::new(now_ms),
            timers: RefCell::new(BTreeMap::new()),
            cancelled: RefCell::new(Vec::new()),
            copied: RefCell::new(Vec::new()),
            copy_result: Cell::new(Ok(())),
            clear_result: Cell::new(Cleared::Done),
            clear_calls: Cell::new(0),
        }
    }

    fn advance(&self, ms: u64) {
        self.now.set(self.now.get() + ms);
    }

    fn timer(&self, t: Timer) -> Option<Duration> {
        self.timers.borrow().get(&t).copied()
    }

    fn clear_log(&self) {
        self.cancelled.borrow_mut().clear();
    }
}

impl Platform for FakePlatform {
    fn now_ms(&self) -> u64 {
        self.now.get()
    }

    fn set_timer(&self, timer: Timer, after: Duration) {
        self.timers.borrow_mut().insert(timer, after);
    }

    fn cancel_timer(&self, timer: Timer) {
        self.timers.borrow_mut().remove(&timer);
        self.cancelled.borrow_mut().push(timer);
    }

    fn copy_secret(&self, bytes: &[u8]) -> Result<(), &'static str> {
        match self.copy_result.get() {
            Ok(()) => {
                self.copied.borrow_mut().push(bytes.to_vec());
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    fn clear_clipboard_if_ours(&self) -> Cleared {
        self.clear_calls.set(self.clear_calls.get() + 1);
        self.clear_result.get()
    }
}

fn make_controller(dir: &TempDir, p: &FakePlatform) -> Controller {
    let mut ctrl = Controller::new(None, p.now_ms());
    ctrl.create_vault(&dir.vault_path(), b"correct-horse", b"correct-horse")
        .expect("create vault");
    ctrl.on_unlocked(p);
    ctrl
}

fn add(
    ctrl: &mut Controller,
    platform: &str,
    email: &str,
    username: &str,
    password: &[u8],
    tags: &[&str],
) {
    ctrl.save_account(
        None,
        AccountDraft {
            platform,
            email,
            username,
            password: Some(password),
            tags,
        },
        Rename::default(),
    )
    .expect("add account");
}

#[test]
fn auto_lock_arms_postpones_and_locks_on_deadline() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);

    assert_eq!(p.timer(Timer::AutoLock), Some(Duration::from_secs(300)));
    assert!(!ctrl.is_locked());

    // User interacts after 200 s; timer fires at original 300 s and postpones.
    p.advance(200_000);
    ctrl.touch(&p);
    p.advance(100_000);
    let effect = ctrl.on_timer(&p, Timer::AutoLock);
    assert_eq!(effect, TimerEffect::None);
    assert!(!ctrl.is_locked());
    assert_eq!(p.timer(Timer::AutoLock), Some(Duration::from_secs(200)));

    // Remaining 200 s passes with no activity.
    p.advance(200_000);
    let effect = ctrl.on_timer(&p, Timer::AutoLock);
    assert_eq!(effect, TimerEffect::Locked);
    assert!(ctrl.is_locked());
    assert_eq!(p.timer(Timer::AutoLock), None);
}

#[test]
fn auto_lock_fires_after_sleep_clock_jump() {
    let dir = TempDir::new();
    let p = FakePlatform::new(10_000);
    let mut ctrl = make_controller(&dir, &p);

    // Simulate machine sleep jumping well past the 5 minute deadline.
    p.advance(3_600_000);
    assert_eq!(ctrl.on_timer(&p, Timer::AutoLock), TimerEffect::Locked);
    assert!(ctrl.is_locked());
}

#[test]
fn auto_lock_never_cancels_timer() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);

    let never = Settings {
        auto_lock_secs: 0,
        ..Settings::default()
    };
    assert_eq!(ctrl.set_settings(never, &p), Ok(true));
    assert_eq!(p.timer(Timer::AutoLock), None);
    assert_eq!(ctrl.on_timer(&p, Timer::AutoLock), TimerEffect::None);
    assert!(!ctrl.is_locked());
}

#[test]
fn copy_password_arms_timers_and_feedback_respects_pending_clear() {
    let dir = TempDir::new();
    let p = FakePlatform::new(5_000);
    let mut ctrl = make_controller(&dir, &p);
    add(&mut ctrl, "GitHub", "", "octocat", b"s3cr3t", &[]);
    let id = ctrl.accounts()[0].id;

    let outcome = ctrl.copy_password(&p, &id);
    assert_eq!(
        outcome,
        CopyOutcome::Copied {
            status: "Password copied. Clipboard clears in 30 s.".to_owned(),
        }
    );
    assert_eq!(p.copied.borrow().as_slice(), &[b"s3cr3t".to_vec()]);
    assert!(ctrl.is_clip_pending());
    assert_eq!(p.timer(Timer::Cache), Some(Duration::from_secs(5)));
    assert_eq!(p.timer(Timer::Clipboard), Some(Duration::from_secs(30)));
    assert_eq!(
        p.timer(Timer::Feedback),
        Some(Duration::from_millis(FEEDBACK_MS))
    );

    // Feedback expires while clipboard clear is still pending -> keep status.
    assert_eq!(
        ctrl.on_timer(&p, Timer::Feedback),
        TimerEffect::FeedbackExpired { keep_status: true }
    );

    // Clipboard clear fires -> clears and drops clip_pending.
    assert_eq!(
        ctrl.on_timer(&p, Timer::Clipboard),
        TimerEffect::ClipboardCleared
    );
    assert!(!ctrl.is_clip_pending());
    assert_eq!(p.clear_calls.get(), 1);
}

#[test]
fn copy_password_with_clear_never_drops_status_on_feedback_expiry() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);
    ctrl.set_settings(
        Settings {
            plaintext_cache_secs: 0,
            auto_lock_secs: 300,
            clipboard_clear_secs: 0,
        },
        &p,
    )
    .expect("set settings");
    add(&mut ctrl, "Mail", "me@example.com", "", b"pw", &[]);
    let id = ctrl.accounts()[0].id;

    assert_eq!(
        ctrl.copy_password(&p, &id),
        CopyOutcome::Copied {
            status: "Password copied.".to_owned(),
        }
    );
    assert_eq!(p.timer(Timer::Cache), None);
    assert_eq!(p.timer(Timer::Clipboard), None);
    assert_eq!(
        ctrl.on_timer(&p, Timer::Feedback),
        TimerEffect::FeedbackExpired { keep_status: false }
    );
}

#[test]
fn copy_password_failure_does_not_arm_timers_or_mark_pending() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);
    add(&mut ctrl, "Bank", "", "", b"pw", &[]);
    let id = ctrl.accounts()[0].id;

    p.copy_result.set(Err("Clipboard busy"));
    let outcome = ctrl.copy_password(&p, &id);
    assert_eq!(
        outcome,
        CopyOutcome::Failed {
            message: "Clipboard busy".to_owned(),
        }
    );
    assert!(!ctrl.is_clip_pending());
    assert_eq!(p.timer(Timer::Clipboard), None);
    assert_eq!(p.timer(Timer::Feedback), None);
}

#[test]
fn clipboard_busy_retries_and_shutdown_bounds_attempts() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);
    add(&mut ctrl, "Site", "", "", b"pw", &[]);
    let id = ctrl.accounts()[0].id;
    ctrl.copy_password(&p, &id);

    p.clear_result.set(Cleared::Busy);
    assert_eq!(
        ctrl.on_timer(&p, Timer::Clipboard),
        TimerEffect::ClipboardCleared
    );
    assert!(ctrl.is_clip_pending());
    assert_eq!(
        p.timer(Timer::Clipboard),
        Some(Duration::from_millis(CLIPBOARD_RETRY_MS))
    );

    // Shutdown retries up to SHUTDOWN_CLIPBOARD_ATTEMPTS and still locks.
    p.clear_calls.set(0);
    ctrl.shutdown(&p);
    assert_eq!(p.clear_calls.get(), SHUTDOWN_CLIPBOARD_ATTEMPTS);
    assert!(ctrl.is_locked());
}

#[test]
fn cache_timer_purges_and_rearms_when_not_yet_expired() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);
    add(&mut ctrl, "Site", "", "", b"pw", &[]);
    let id = ctrl.accounts()[0].id;
    ctrl.copy_password(&p, &id);

    // Fire early (3 s into a 5 s cache TTL) -> re-arms for 2 s.
    p.advance(3_000);
    assert_eq!(ctrl.on_timer(&p, Timer::Cache), TimerEffect::None);
    assert_eq!(p.timer(Timer::Cache), Some(Duration::from_secs(2)));

    // Fire after expiry -> cancels timer and does not re-arm.
    p.advance(2_000);
    assert_eq!(ctrl.on_timer(&p, Timer::Cache), TimerEffect::None);
    assert_eq!(p.timer(Timer::Cache), None);
}

#[test]
fn lock_tears_down_timers_clipboard_and_is_idempotent() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);
    add(&mut ctrl, "Site", "", "", b"pw", &[]);
    let id = ctrl.accounts()[0].id;
    ctrl.copy_password(&p, &id);
    p.clear_log();

    assert!(ctrl.lock(&p));
    assert!(ctrl.is_locked());
    assert!(!ctrl.is_clip_pending());
    assert_eq!(p.clear_calls.get(), 1);
    assert_eq!(p.timer(Timer::AutoLock), None);
    assert_eq!(p.timer(Timer::Cache), None);
    assert_eq!(p.timer(Timer::Clipboard), None);
    assert_eq!(p.timer(Timer::Feedback), None);

    // Repeating lock is a no-op.
    assert!(!ctrl.lock(&p));
    assert_eq!(p.clear_calls.get(), 1);
}

#[test]
fn search_filtering_matches_name_and_username_case_insensitively() {
    let dir = TempDir::new();
    let p = FakePlatform::new(0);
    let mut ctrl = make_controller(&dir, &p);
    add(
        &mut ctrl,
        "GitHub",
        "alice@example.com",
        "ali",
        b"pw1",
        &["work"],
    );
    add(&mut ctrl, "GitLab", "", "bob", b"pw2", &["personal"]);
    add(&mut ctrl, "Notes", "", "", b"pw3", &[]);

    let all = ctrl.accounts();
    assert_eq!(filter_accounts(all, "").len(), 3);
    assert_eq!(filter_accounts(all, "  git  ").len(), 2);
    assert_eq!(filter_accounts(all, "ALICE").len(), 1);
    assert_eq!(filter_accounts(all, "notes").len(), 1);
    assert_eq!(filter_accounts(all, "missing").len(), 0);
    assert_eq!(empty_list_message(false), "No accounts yet.");
    assert_eq!(empty_list_message(true), "No matching accounts.");

    let work_id = ctrl
        .tags()
        .iter()
        .find(|t| t.name.as_str() == "work")
        .unwrap()
        .id;
    let filtered = ctrl.filter_accounts_with(&Filter {
        text: "git".to_owned(),
        platform: vec!["github".to_owned()],
        email: vec!["ALICE@EXAMPLE.COM".to_owned()],
        tags: vec![work_id],
    });
    assert_eq!(filtered.len(), 1);

    let multi = ctrl.filter_accounts_with(&Filter {
        platform: vec!["github".to_owned(), "notes".to_owned()],
        email: vec![
            "ALICE@EXAMPLE.COM".to_owned(),
            "other@example.com".to_owned(),
        ],
        ..Filter::default()
    });
    assert!(multi.len() >= filtered.len());
    let platform_only = ctrl.filter_accounts_with(&Filter {
        platform: vec!["github".to_owned(), "notes".to_owned()],
        ..Filter::default()
    });
    let github_only = ctrl.filter_accounts_with(&Filter {
        platform: vec!["github".to_owned()],
        ..Filter::default()
    });
    assert!(platform_only.len() > github_only.len());
}

#[test]
fn form_validation_and_actions_match_expected_messages() {
    let dir = TempDir::new();
    let p = FakePlatform::new(0);
    let mut ctrl = Controller::new(None, p.now_ms());

    assert_eq!(
        ctrl.create_vault(&dir.vault_path(), b"one-two-3", b"different"),
        Err(ERR_PASSWORDS_MISMATCH.to_owned())
    );
    assert!(!ctrl.has_vault());

    ctrl.create_vault(&dir.vault_path(), b"master-pass", b"master-pass")
        .expect("create");
    assert!(ctrl.has_vault());
    assert!(!ctrl.is_locked());

    add(&mut ctrl, "Acme", "user@acme.test", "user", b"pw1", &[]);
    let id = ctrl.accounts()[0].id;

    // Blank password on edit keeps the existing password.
    assert!(
        ctrl.save_account(
            Some(id),
            AccountDraft {
                platform: "Acme Renamed",
                email: "user@acme.test",
                username: "user2",
                password: None,
                tags: &[],
            },
            Rename::default(),
        )
        .unwrap()
    );
    assert_eq!(ctrl.account(&id).unwrap().platform.as_str(), "Acme Renamed");
    assert_eq!(ctrl.account(&id).unwrap().username.as_str(), "user2");
    let copied = ctrl.copy_password(&p, &id);
    assert!(matches!(copied, CopyOutcome::Copied { .. }));
    assert_eq!(
        p.copied.borrow().last().map(Vec::as_slice),
        Some(b"pw1".as_slice())
    );

    assert_eq!(ctrl.delete_account(&id), Ok(true));
    assert!(ctrl.accounts().is_empty());

    // Change master mismatch check before invoking KDF.
    assert_eq!(
        ctrl.change_master(b"master-pass", b"new-pass-1", b"new-pass-2"),
        Err(ERR_PASSWORDS_MISMATCH.to_owned())
    );

    // UI prefs persist and reopen cleanly.
    let prefs = UiPrefs {
        theme: ThemeChoice::Dark,
        close_action: CloseAction::Quit,
        compact: true,
    };
    assert_eq!(ctrl.set_ui_prefs(prefs), Ok(true));
    assert_eq!(ctrl.ui_prefs(), prefs);
    drop(ctrl);
    let reopened = Vault::open(&dir.vault_path()).expect("reopen");
    assert_eq!(reopened.ui_prefs(), prefs);
}

#[test]
fn page_navigation_and_labels() {
    assert_eq!(Page::initial(false), Page::Setup);
    assert_eq!(Page::initial(true), Page::Unlock);
    assert_eq!(
        Page::Edit(None).back(false, false),
        BackAction::Goto(Page::List)
    );
    assert_eq!(Page::Tags.back(false, false), BackAction::Goto(Page::List));
    assert_eq!(
        Page::Invalid { newer: false }.back(false, false),
        BackAction::None
    );
    assert_eq!(Page::Invalid { newer: false }.name(), "invalid vault");
    assert_eq!(Page::Invalid { newer: true }.name(), "newer vault");
    assert_eq!(Page::Tags.name(), "tags");
    assert_eq!(
        Page::Settings(SettingsSection::General).back(false, false),
        BackAction::Goto(Page::List)
    );
    assert_eq!(
        Page::Settings(SettingsSection::Security).back(false, false),
        BackAction::Goto(Page::List)
    );
    assert_eq!(
        Page::Settings(SettingsSection::Appearance).back(false, false),
        BackAction::Goto(Page::List)
    );
    assert_eq!(
        Page::ChangeMaster.back(false, false),
        BackAction::Goto(Page::Settings(SettingsSection::Security))
    );
    assert_eq!(Page::Unlock.back(true, false), BackAction::HidePopup);
    assert_eq!(Page::List.back(true, true), BackAction::HidePopup);
    assert_eq!(Page::List.back(false, true), BackAction::ClearSearch);
    assert_eq!(Page::List.back(false, false), BackAction::None);

    assert_eq!(Page::Setup.ok_button_label(), "Create vault");
    assert_eq!(Page::Unlock.ok_button_label(), "Unlock");
    assert_eq!(Page::Edit(None).ok_button_label(), "Save");
    assert_eq!(Page::ChangeMaster.ok_button_label(), "Change password");
    assert_eq!(Page::List.ok_button_label(), "Enter");
    assert_eq!(RowButton::Copy.label(), "Copy");
    assert_eq!(RowButton::Edit.label(), "Edit");
    assert_eq!(RowButton::Delete.label(), "Delete");
}

#[test]
fn presets_and_text_helpers() {
    assert!(!CACHE_PRESETS.is_empty());
    assert!(!LOCK_PRESETS.is_empty());
    assert!(!CLIP_PRESETS.is_empty());
    assert_eq!(THEME_PRESETS.len(), 3);
    assert_eq!(CLOSE_PRESETS.len(), 2);

    for t in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
        assert_eq!(theme_from_id(theme_to_id(t)), t);
    }
    for c in [CloseAction::Tray, CloseAction::Quit] {
        assert_eq!(close_action_from_id(close_action_to_id(c)), c);
    }
    assert_eq!(theme_from_id(99), ThemeChoice::System);
    assert_eq!(close_action_from_id(99), CloseAction::Tray);
    assert_eq!(custom_seconds_label(45), "45 seconds");
    assert_eq!(copied_status(0), "Password copied.");
    assert_eq!(
        copied_status(10),
        "Password copied. Clipboard clears in 10 s."
    );
    assert_eq!(
        delete_confirm_message("GitHub"),
        "Delete \"GitHub\"? Its password cannot be recovered."
    );
}

#[test]
fn single_setting_and_ui_pref_updates_preserve_other_fields() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);

    let initial = Settings {
        auto_lock_secs: 900,
        plaintext_cache_secs: 30,
        clipboard_clear_secs: 60,
    };
    assert_eq!(ctrl.set_settings(initial, &p), Ok(true));

    assert_eq!(
        ctrl.update_setting(SettingChange::AutoLockSecs(1800), &p),
        Ok(true)
    );
    assert_eq!(
        ctrl.settings(),
        Some(Settings {
            auto_lock_secs: 1800,
            plaintext_cache_secs: 30,
            clipboard_clear_secs: 60,
        })
    );

    assert_eq!(
        ctrl.update_setting(SettingChange::PlaintextCacheSecs(10), &p),
        Ok(true)
    );
    assert_eq!(
        ctrl.settings(),
        Some(Settings {
            auto_lock_secs: 1800,
            plaintext_cache_secs: 10,
            clipboard_clear_secs: 60,
        })
    );

    assert_eq!(
        ctrl.update_setting(SettingChange::ClipboardClearSecs(120), &p),
        Ok(true)
    );
    assert_eq!(
        ctrl.settings(),
        Some(Settings {
            auto_lock_secs: 1800,
            plaintext_cache_secs: 10,
            clipboard_clear_secs: 120,
        })
    );

    assert_eq!(
        ctrl.update_ui_pref(UiPrefChange::CloseAction(CloseAction::Quit)),
        Ok(true)
    );
    assert_eq!(
        ctrl.ui_prefs(),
        UiPrefs {
            theme: ThemeChoice::System,
            close_action: CloseAction::Quit,
            compact: false,
        }
    );

    assert_eq!(
        ctrl.update_ui_pref(UiPrefChange::Theme(ThemeChoice::Dark)),
        Ok(true)
    );
    assert_eq!(
        ctrl.ui_prefs(),
        UiPrefs {
            theme: ThemeChoice::Dark,
            close_action: CloseAction::Quit,
            compact: false,
        }
    );
}

#[test]
fn options_parsing_handles_flags_and_defaults() {
    let default = || PathBuf::from("/default");
    let parse = |args: &[&str]| Options::parse(args.iter().map(OsString::from), default);

    let empty = parse(&[]).unwrap();
    assert_eq!(empty.location, Location::DataDir(PathBuf::from("/default")));
    assert!(!empty.start_in_tray);
    assert!(!empty.debug);
    assert_eq!(empty.log_file, None);

    let parsed = parse(&["--tray", "--vault", "my.db", "--log-file", "out.log"]).unwrap();
    assert!(parsed.start_in_tray);
    assert!(parsed.debug);
    let Location::Vault(vault) = parsed.location else {
        panic!("--vault means single-vault mode");
    };
    assert!(vault.ends_with("my.db") && vault.is_absolute());
    assert!(parsed.log_file.as_ref().unwrap().ends_with("out.log"));
    assert!(parsed.log_file.as_ref().unwrap().is_absolute());

    let Location::DataDir(dir) = parse(&["--data-dir", "some dir"]).unwrap().location else {
        panic!("--data-dir means profiles mode");
    };
    assert!(dir.ends_with("some dir") && dir.is_absolute());
    // A trailing separator would otherwise name a second instance.
    let spelled = |d: &str| match parse(&["--data-dir", d]).unwrap().location {
        Location::DataDir(dir) => dir.into_os_string(),
        Location::Vault(_) => panic!("not single-vault mode"),
    };
    assert_eq!(spelled("data/"), spelled("data"));
}

#[test]
fn unknown_options_never_open_the_default() {
    for args in [
        &["--data-dri", "d"][..],
        &["--valut", "v.db"],
        &["--TRAY"],
        &["-debug"],
        &["/tray"],
        &["--help"],
        &[""],
        &["--tray", "stray"],
        // An unquoted path with a space: the second half must not be dropped.
        &["--data-dir", "my", "data"],
        &["--vault", "v.db", "--nope"],
    ] {
        let parsed = Options::parse(args.iter().map(OsString::from), || {
            panic!("the default must not be used")
        });
        assert!(parsed.is_err(), "{args:?}");
    }
}

#[test]
fn an_unknown_option_is_named_but_not_at_any_length() {
    let refuse = |arg: &str| {
        Options::parse([OsString::from(arg)], PathBuf::new)
            .unwrap_err()
            .to_string()
    };
    let message = refuse("--data-dri");
    assert!(message.contains("--data-dri"));
    for valid in ["--vault", "--data-dir", "--tray", "--debug", "--log-file"] {
        assert!(message.contains(valid), "{valid} should be suggested");
    }
    assert!(refuse(&"x".repeat(5000)).chars().count() < 300);
}

#[test]
fn vault_wins_over_data_dir_in_either_order() {
    for args in [
        ["--vault", "v.db", "--data-dir", "d"],
        ["--data-dir", "d", "--vault", "v.db"],
    ] {
        let parsed = Options::parse(args.map(OsString::from), PathBuf::new).unwrap();
        assert!(matches!(parsed.location, Location::Vault(_)));
    }
}

#[test]
fn a_path_option_without_a_value_never_opens_the_default() {
    for args in [
        &["--vault"][..],
        &["--data-dir"],
        &["--vault", ""],
        &["--data-dir", ""],
        &["--data-dir", "--debug"],
        &["--vault", "--tray"],
        &["--vault", "v.db", "--data-dir"],
        &["--log-file"],
        &["--log-file", "--data-dir", "d"],
        &["--data-dir=d"],
        &["--vault=v.db"],
        &["--log-file=out.log"],
    ] {
        let parsed = Options::parse(args.iter().map(OsString::from), || {
            panic!("the default must not be used")
        });
        assert!(parsed.is_err(), "{args:?}");
    }
}

#[test]
fn copy_email_and_username_do_not_disturb_password_cache() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);
    add(&mut ctrl, "GitHub", "alice@x.com", "ali", b"s3cr3t", &[]);
    let id = ctrl.accounts()[0].id;

    // Warm password cache: Timer::Cache armed for 5 s from t = 1_000.
    assert!(matches!(
        ctrl.copy_password(&p, &id),
        CopyOutcome::Copied { .. }
    ));
    assert_eq!(p.timer(Timer::Cache), Some(Duration::from_secs(5)));

    // Advance clock and copy email; Cache timer must stay untouched.
    p.advance(2_000);
    let email_outcome = ctrl.copy_field(&p, &id, CopyKind::Email);
    assert_eq!(
        email_outcome,
        CopyOutcome::Copied {
            status: "Email copied. Clipboard clears in 30 s.".to_owned(),
        }
    );
    assert_eq!(
        p.copied.borrow().last().map(Vec::as_slice),
        Some(b"alice@x.com".as_slice())
    );
    assert_eq!(p.timer(Timer::Cache), Some(Duration::from_secs(5)));
    assert_eq!(p.timer(Timer::Clipboard), Some(Duration::from_secs(30)));
    assert_eq!(
        p.timer(Timer::Feedback),
        Some(Duration::from_millis(FEEDBACK_MS))
    );
    assert!(ctrl.is_clip_pending());

    // Copy username; Cache timer still untouched.
    let user_outcome = ctrl.copy_username(&p, &id);
    assert_eq!(
        user_outcome,
        CopyOutcome::Copied {
            status: "Username copied. Clipboard clears in 30 s.".to_owned(),
        }
    );
    assert_eq!(
        p.copied.borrow().last().map(Vec::as_slice),
        Some(b"ali".as_slice())
    );
    assert_eq!(p.timer(Timer::Cache), Some(Duration::from_secs(5)));
}

#[test]
fn secrets_controller_save_copy_reveal_filter_and_delete() {
    let dir = TempDir::new();
    let p = FakePlatform::new(2_000);
    let mut ctrl = make_controller(&dir, &p);

    assert_eq!(ListTab::default(), ListTab::Accounts);
    assert_eq!(
        Page::EditSecret(None).back(false, false),
        BackAction::Goto(Page::List)
    );
    assert_eq!(Page::EditSecret(None).name(), "new secret");
    assert_eq!(Page::EditSecret(Some([0; 16])).name(), "edit secret");
    assert_eq!(Page::EditSecret(None).ok_button_label(), "Save");
    assert_eq!(empty_secrets_message(false), "No secrets yet.");
    assert_eq!(empty_secrets_message(true), "No matching secrets.");
    assert_eq!(
        delete_secret_confirm_message("API Key"),
        "Delete \"API Key\"? Its value cannot be recovered."
    );

    assert!(
        ctrl.save_secret(
            None,
            SecretDraft {
                name: "Deploy Key",
                key: "DEPLOY_KEY",
                value: Some(b"hidden-secret-val"),
                level: SecretLevel::Hidden,
                tags: &["ops"],
            },
        )
        .unwrap()
    );
    assert!(
        ctrl.save_secret(
            None,
            SecretDraft {
                name: "Root Token",
                key: "ROOT_TOKEN",
                value: Some(b"strict-secret-val"),
                level: SecretLevel::Secret,
                tags: &["prod"],
            },
        )
        .unwrap()
    );
    assert!(ctrl.has_any_secrets());
    assert_eq!(ctrl.secrets().len(), 2);

    let hidden_id = ctrl
        .secrets()
        .iter()
        .find(|s| s.level == SecretLevel::Hidden)
        .unwrap()
        .id;
    let secret_id = ctrl
        .secrets()
        .iter()
        .find(|s| s.level == SecretLevel::Secret)
        .unwrap()
        .id;

    // Filter by tag works on secrets and ignores account-only facets.
    let ops_tag = ctrl
        .tags()
        .iter()
        .find(|t| t.name.as_str() == "ops")
        .unwrap()
        .id;
    let matched = ctrl.filter_secrets_with(&Filter {
        text: "deploy".to_owned(),
        platform: vec!["nonexistent".to_owned()],
        email: vec!["none@x.test".to_owned()],
        tags: vec![ops_tag],
    });
    assert_eq!(matched, vec![hidden_id]);

    // Reveal works for Hidden and arms Timer::RevealSecret; refused for Secret.
    let revealed = ctrl.reveal_secret(&p, &hidden_id).unwrap();
    assert_eq!(revealed.as_slice(), b"hidden-secret-val");
    assert_eq!(
        p.timer(Timer::RevealSecret),
        Some(Duration::from_millis(REVEAL_MS))
    );
    assert_eq!(
        ctrl.on_timer(&p, Timer::RevealSecret),
        TimerEffect::RevealExpired
    );
    assert_eq!(p.timer(Timer::RevealSecret), None);

    assert!(ctrl.reveal_secret(&p, &secret_id).is_err());

    // Copying a secret arms cache, clipboard-clear and feedback timers.
    let outcome = ctrl.copy_secret_value(&p, &secret_id);
    assert_eq!(
        outcome,
        CopyOutcome::Copied {
            status: "Value copied. Clipboard clears in 30 s.".to_owned(),
        }
    );
    assert_eq!(
        p.copied.borrow().last().map(Vec::as_slice),
        Some(b"strict-secret-val".as_slice())
    );
    assert!(ctrl.is_clip_pending());
    assert_eq!(p.timer(Timer::Cache), Some(Duration::from_secs(5)));
    assert_eq!(p.timer(Timer::Clipboard), Some(Duration::from_secs(30)));
    assert_eq!(
        p.timer(Timer::Feedback),
        Some(Duration::from_millis(FEEDBACK_MS))
    );

    // Deleting removes the entry.
    assert_eq!(ctrl.delete_secret(&hidden_id), Ok(true));
    assert!(ctrl.secret(&hidden_id).is_none());
    assert_eq!(ctrl.secrets().len(), 1);
}

#[test]
fn a_lock_during_key_derivation_is_not_undone() {
    let dir = TempDir::new();
    let p = FakePlatform::new(0);
    let mut ctrl = make_controller(&dir, &p);
    assert!(ctrl.lock(&p));

    let requested = ctrl.generation();
    let key = ctrl
        .unlock_request()
        .expect("request")
        .derive(b"correct-horse");
    // Already locked, so nothing to tear down, but the pending unlock must die.
    assert!(!ctrl.lock(&p));
    assert_eq!(ctrl.finish_unlock(requested, key), UnlockOutcome::Stale);
    assert!(ctrl.is_locked());

    let requested = ctrl.generation();
    let key = ctrl
        .unlock_request()
        .expect("request")
        .derive(b"correct-horse");
    assert_eq!(ctrl.finish_unlock(requested, key), UnlockOutcome::Unlocked);
    assert!(!ctrl.is_locked());
}

#[test]
fn shutdown_during_key_derivation_leaves_the_vault_locked() {
    let dir = TempDir::new();
    let p = FakePlatform::new(0);
    let mut ctrl = make_controller(&dir, &p);
    ctrl.lock(&p);
    let requested = ctrl.generation();
    let key = ctrl
        .unlock_request()
        .expect("request")
        .derive(b"correct-horse");
    ctrl.shutdown(&p);
    assert_eq!(ctrl.finish_unlock(requested, key), UnlockOutcome::Stale);
    assert!(ctrl.is_locked());
}

#[test]
fn a_dialog_answer_is_void_after_lock_and_unlock() {
    let dir = TempDir::new();
    let p = FakePlatform::new(0);
    let mut ctrl = make_controller(&dir, &p);
    let opened = ctrl.generation();
    assert!(ctrl.still_unlocked_since(opened));
    ctrl.lock(&p);
    assert!(!ctrl.still_unlocked_since(opened));
    let requested = ctrl.generation();
    let key = ctrl
        .unlock_request()
        .expect("request")
        .derive(b"correct-horse");
    assert_eq!(ctrl.finish_unlock(requested, key), UnlockOutcome::Unlocked);
    assert!(!ctrl.still_unlocked_since(opened));
}

const OS_LOCK_EVENTS: [OsLockEvent; 3] = [
    OsLockEvent::SessionLock,
    OsLockEvent::Suspend,
    OsLockEvent::Resume,
];

/// An unlocked controller with a password on the clipboard.
fn copied(dir: &TempDir, p: &FakePlatform) -> Controller {
    let mut ctrl = make_controller(dir, p);
    add(
        &mut ctrl,
        "GitHub",
        "a@example.test",
        "",
        b"os-lock-pass",
        &[],
    );
    let id = ctrl.accounts()[0].id;
    assert!(matches!(
        ctrl.copy_password(p, &id),
        CopyOutcome::Copied { .. }
    ));
    assert!(ctrl.is_clip_pending());
    ctrl
}

#[test]
fn os_lock_on_locks_and_clears_the_clipboard_at_once() {
    for event in OS_LOCK_EVENTS {
        let dir = TempDir::new();
        let p = FakePlatform::new(0);
        let mut ctrl = copied(&dir, &p);
        let before = ctrl.generation();
        assert_eq!(ctrl.on_os_lock(&p, event), OsLockOutcome::Locked);
        assert!(ctrl.is_locked(), "{event:?}");
        assert!(!ctrl.is_clip_pending(), "{event:?}");
        assert_ne!(ctrl.generation(), before, "open dialogs are outdated");
        for timer in [Timer::AutoLock, Timer::Cache, Timer::Clipboard] {
            assert_eq!(p.timer(timer), None, "{event:?} {timer:?}");
        }
    }
}

#[test]
fn os_lock_off_does_nothing_while_unlocked() {
    for event in OS_LOCK_EVENTS {
        let dir = TempDir::new();
        let p = FakePlatform::new(0);
        let mut ctrl = copied(&dir, &p);
        assert_eq!(ctrl.set_os_lock(false), Ok(true));
        let before = ctrl.generation();
        assert_eq!(ctrl.on_os_lock(&p, event), OsLockOutcome::Ignored);
        assert!(!ctrl.is_locked(), "{event:?}");
        assert!(
            ctrl.still_unlocked_since(before),
            "open dialogs still count"
        );
        assert!(ctrl.is_clip_pending());
        assert_eq!(p.clear_calls.get(), 0);
        assert!(p.timer(Timer::AutoLock).is_some());
    }
}

#[test]
fn os_lock_while_locked_cancels_a_pending_unlock_whatever_the_setting() {
    for on in [true, false] {
        for event in OS_LOCK_EVENTS {
            let dir = TempDir::new();
            let p = FakePlatform::new(0);
            let mut ctrl = make_controller(&dir, &p);
            ctrl.set_os_lock(on).unwrap();
            ctrl.lock(&p);

            let requested = ctrl.generation();
            let key = ctrl.unlock_request().unwrap().derive(b"correct-horse");
            assert_eq!(ctrl.on_os_lock(&p, event), OsLockOutcome::AlreadyLocked);
            assert_eq!(ctrl.finish_unlock(requested, key), UnlockOutcome::Stale);
            assert!(ctrl.is_locked(), "{on} {event:?}");

            let requested = ctrl.generation();
            let key = ctrl.unlock_request().unwrap().derive(b"correct-horse");
            assert_eq!(ctrl.finish_unlock(requested, key), UnlockOutcome::Unlocked);
        }
    }
}

#[test]
fn os_lock_while_locked_clears_what_a_busy_clipboard_kept() {
    let dir = TempDir::new();
    let p = FakePlatform::new(0);
    let mut ctrl = copied(&dir, &p);
    p.clear_result.set(Cleared::Busy);
    assert!(ctrl.lock(&p));
    assert!(ctrl.is_clip_pending());
    p.clear_result.set(Cleared::Done);
    assert_eq!(
        ctrl.on_os_lock(&p, OsLockEvent::SessionLock),
        OsLockOutcome::AlreadyLocked
    );
    assert!(!ctrl.is_clip_pending());
}

#[test]
fn os_lock_without_a_vault_still_ends_the_session() {
    let p = FakePlatform::new(0);
    let mut ctrl = Controller::new(None, 0);
    let before = ctrl.generation();
    assert_eq!(
        ctrl.on_os_lock(&p, OsLockEvent::Resume),
        OsLockOutcome::AlreadyLocked
    );
    assert_ne!(ctrl.generation(), before);
    assert_eq!(ctrl.set_os_lock(false), Ok(false));
}

#[test]
fn cache_timer_is_armed_when_password_or_secret_copy_fails() {
    let dir = TempDir::new();
    let p = FakePlatform::new(1_000);
    let mut ctrl = make_controller(&dir, &p);
    add(&mut ctrl, "Bank", "", "", b"pw", &[]);
    let acct_id = ctrl.accounts()[0].id;
    ctrl.save_secret(
        None,
        SecretDraft {
            name: "API Key",
            key: "API_KEY",
            value: Some(b"sec"),
            level: SecretLevel::Secret,
            tags: &[],
        },
    )
    .unwrap();
    let sec_id = ctrl.secrets()[0].id;

    p.copy_result.set(Err("Clipboard busy"));
    assert_eq!(
        ctrl.copy_password(&p, &acct_id),
        CopyOutcome::Failed {
            message: "Clipboard busy".to_owned(),
        }
    );
    assert!(!ctrl.is_clip_pending());
    assert_eq!(p.timer(Timer::Cache), Some(Duration::from_secs(5)));
    assert_eq!(p.timer(Timer::Clipboard), None);
    assert_eq!(p.timer(Timer::Feedback), None);

    p.cancel_timer(Timer::Cache);
    p.advance(1_000);
    assert_eq!(
        ctrl.copy_secret_value(&p, &sec_id),
        CopyOutcome::Failed {
            message: "Clipboard busy".to_owned(),
        }
    );
    assert!(!ctrl.is_clip_pending());
    assert_eq!(p.timer(Timer::Cache), Some(Duration::from_secs(5)));
    assert_eq!(p.timer(Timer::Clipboard), None);
    assert_eq!(p.timer(Timer::Feedback), None);
}

#[test]
fn duplicate_finish_unlock_while_unlocked_is_stale() {
    let dir = TempDir::new();
    let p = FakePlatform::new(0);
    let mut ctrl = make_controller(&dir, &p);
    ctrl.lock(&p);

    let requested = ctrl.generation();
    let key1 = ctrl
        .unlock_request()
        .expect("request")
        .derive(b"correct-horse");
    let key2 = ctrl
        .unlock_request()
        .expect("request")
        .derive(b"correct-horse");
    assert_eq!(ctrl.finish_unlock(requested, key1), UnlockOutcome::Unlocked);
    assert_eq!(ctrl.finish_unlock(requested, key2), UnlockOutcome::Stale);
}

#[test]
fn compact_rows_change_alone() {
    let dir = TempDir::new();
    let p = FakePlatform::new(0);
    let mut ctrl = make_controller(&dir, &p);
    ctrl.update_ui_pref(UiPrefChange::Theme(ThemeChoice::Dark))
        .unwrap();
    ctrl.update_ui_pref(UiPrefChange::Compact(true)).unwrap();
    assert!(ctrl.ui_prefs().compact);
    assert_eq!(ctrl.ui_prefs().theme, ThemeChoice::Dark);
    ctrl.update_ui_pref(UiPrefChange::CloseAction(CloseAction::Quit))
        .unwrap();
    assert!(ctrl.ui_prefs().compact);
}

#[test]
fn options_record_whether_a_data_folder_was_given() {
    let parse = |args: &[&str]| {
        Options::parse(args.iter().map(OsString::from), || PathBuf::from("default"))
            .unwrap()
            .data_dir_given
    };
    assert!(!parse(&[]));
    assert!(!parse(&["--tray"]));
    assert!(parse(&["--tray", "--data-dir", "somewhere"]));
}
