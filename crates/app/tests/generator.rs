//! The generator's rules: a copied password is never lost, and one is never
//! replaced or discarded unasked.

use apocra::crypto::KdfParams;
use apocra::{AccountDraft, AccountId, Error, GeneratorOptions, Rename, Settings, Vault};
use apocra_app::{
    Cleared, Controller, CopyOutcome, EditFields, GeneratorChange, OsLockEvent, Page, Platform,
    SaveQuestion, Timer, UnlockOutcome,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const FAST: KdfParams = KdfParams {
    m_kib: 8 * 1024,
    t: 1,
    p: 1,
};
const PW: &[u8] = b"generator master password";
const OLD: &[u8] = b"old-password";

#[derive(Default)]
struct Os {
    copied: RefCell<Vec<Vec<u8>>>,
    fail_copy: Cell<bool>,
    timers: RefCell<BTreeMap<Timer, Duration>>,
    /// When set, each copy first records what a process killed then would leave
    /// pending in this file.
    file: RefCell<Option<PathBuf>>,
    sealed_at_copy: RefCell<Option<Vec<u8>>>,
}

impl Platform for Os {
    fn now_ms(&self) -> u64 {
        1000
    }
    fn set_timer(&self, timer: Timer, after: Duration) {
        self.timers.borrow_mut().insert(timer, after);
    }
    fn cancel_timer(&self, timer: Timer) {
        self.timers.borrow_mut().remove(&timer);
    }
    fn copy_secret(&self, bytes: &[u8]) -> Result<(), &'static str> {
        if let Some(path) = self.file.borrow().as_ref() {
            let mut other = Vault::open(path).unwrap();
            other.unlock(PW).unwrap();
            *self.sealed_at_copy.borrow_mut() = other
                .pending_password()
                .unwrap()
                .map(|p| p.password.as_slice().to_vec());
        }
        if self.fail_copy.get() {
            return Err("Could not write to the clipboard.");
        }
        self.copied.borrow_mut().push(bytes.to_vec());
        Ok(())
    }
    fn clear_clipboard_if_ours(&self) -> Cleared {
        Cleared::Done
    }
}

struct Env {
    dir: PathBuf,
    os: Os,
}

impl Env {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "apocra-app-generator-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self {
            dir,
            os: Os::default(),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.join("vault.db")
    }

    /// Unlocked, with one account.
    fn start(&self) -> (Controller, AccountId) {
        let mut vault = Vault::create_with_kdf(&self.path(), PW, FAST).unwrap();
        let id = vault
            .add_account(AccountDraft {
                platform: "Site",
                email: "me@example.test",
                username: "me",
                password: Some(OLD),
                tags: &[],
            })
            .unwrap();
        let mut ctrl = Controller::new(Some(vault), 0);
        ctrl.on_unlocked(&self.os);
        (ctrl, id)
    }

    /// The app after being killed and started again.
    fn restart(&self) -> Controller {
        let mut ctrl = Controller::new(Some(Vault::open(&self.path()).unwrap()), 0);
        assert_eq!(unlock(&mut ctrl), UnlockOutcome::Unlocked);
        ctrl
    }

    fn saved(&self, id: &AccountId) -> Vec<u8> {
        let mut vault = Vault::open(&self.path()).unwrap();
        vault.unlock(PW).unwrap();
        vault.with_password(id, 0, <[u8]>::to_vec).unwrap()
    }

    fn pending(&self) -> Option<Vec<u8>> {
        let mut vault = Vault::open(&self.path()).unwrap();
        vault.unlock(PW).unwrap();
        vault
            .pending_password()
            .unwrap()
            .map(|p| p.password.as_slice().to_vec())
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn unlock(ctrl: &mut Controller) -> UnlockOutcome {
    let requested = ctrl.generation();
    let key = ctrl.unlock_request().unwrap().derive(PW);
    ctrl.finish_unlock(requested, key)
}

const SITE: EditFields<'static> = EditFields {
    platform: "Site",
    email: "me@example.test",
    username: "me",
};
const NEW_SITE: EditFields<'static> = EditFields {
    platform: "New site",
    email: "new@example.test",
    username: "newbie",
};

fn leave_edit(ctrl: &mut Controller) -> Result<(), String> {
    let asked = ctrl.generation();
    if ctrl.leave_asks() {
        ctrl.confirm_leave_edit(asked);
    }
    ctrl.leave_edit(asked)
}

fn copy_new(ctrl: &mut Controller, env: &Env, fields: EditFields<'_>, value: &[u8]) -> CopyOutcome {
    if ctrl.copy_new_asks(value) {
        let asked = ctrl.generation();
        ctrl.confirm_replace_earlier(asked);
    }
    ctrl.copy_new(&env.os, fields, value)
}

fn save(
    ctrl: &mut Controller,
    account: Option<AccountId>,
    fields: EditFields<'_>,
    password: Option<&[u8]>,
) -> Result<bool, Error> {
    ctrl.save_account(
        account,
        AccountDraft {
            platform: fields.platform,
            email: fields.email,
            username: fields.username,
            password,
            tags: &[],
        },
        Rename::default(),
    )
}

fn last_copy(env: &Env) -> Option<Vec<u8>> {
    env.os.copied.borrow().last().cloned()
}

fn is_copied(outcome: &CopyOutcome) -> bool {
    matches!(outcome, CopyOutcome::Copied { .. })
}

// ---- Options (PW-05, PW-08)

#[test]
fn options_change_one_at_a_time_and_the_last_set_stays() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    assert_eq!(ctrl.generator_options(), Some(GeneratorOptions::default()));
    use GeneratorChange as C;
    ctrl.update_generator(C::Length(31)).unwrap();
    ctrl.update_generator(C::Lowercase(false)).unwrap();
    ctrl.update_generator(C::Uppercase(false)).unwrap();
    ctrl.update_generator(C::Digits(false)).unwrap();
    ctrl.update_generator(C::AvoidLookalikes(true)).unwrap();
    let refused = ctrl.update_generator(C::Symbols(false));
    assert!(refused.unwrap_err().contains("at least one"));
    for bad in [7, 65] {
        assert!(ctrl.update_generator(C::Length(bad)).is_err());
    }
    let expected = GeneratorOptions {
        length: 31,
        lowercase: false,
        uppercase: false,
        digits: false,
        symbols: true,
        avoid_lookalikes: true,
    };
    assert_eq!(ctrl.generator_options(), Some(expected));
    assert_eq!(env.restart().generator_options(), Some(expected));
    ctrl.lock(&env.os);
    assert_eq!(ctrl.generator_options(), None);
}

#[test]
fn generate_follows_the_options_and_needs_an_edit() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    assert!(ctrl.generate().is_err(), "no Edit page");
    ctrl.begin_edit(None);
    ctrl.update_generator(GeneratorChange::Length(43)).unwrap();
    assert_eq!(ctrl.generate().unwrap().len(), 43);
    assert_eq!(env.pending(), None, "only Copy new seals");
}

// ---- Copy new (PW-12, PW-13)

#[test]
fn copy_new_seals_before_it_writes_the_clipboard() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    *env.os.file.borrow_mut() = Some(env.path());
    ctrl.begin_edit(Some(id));
    assert!(is_copied(&copy_new(&mut ctrl, &env, SITE, b"fresh-one")));
    assert_eq!(
        env.os.sealed_at_copy.borrow().as_deref(),
        Some(&b"fresh-one"[..])
    );
    assert_eq!(last_copy(&env).as_deref(), Some(&b"fresh-one"[..]));
}

#[test]
fn a_seal_that_fails_copies_nothing_and_says_why() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    let too_long = vec![b'x'; apocra::pending::MAX_PENDING_FIELD + 1];
    match copy_new(&mut ctrl, &env, SITE, &too_long) {
        CopyOutcome::Failed { message } => assert!(message.contains("too long"), "{message}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(last_copy(&env), None);
    assert!(!ctrl.leave_asks(), "nothing was copied");
}

#[cfg(unix)]
#[test]
fn a_write_that_fails_copies_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    let set = |mode| std::fs::set_permissions(&env.dir, std::fs::Permissions::from_mode(mode));
    // SQLite can't make its journal.
    set(0o500).unwrap();
    if std::fs::write(env.dir.join("probe"), b"").is_ok() {
        set(0o700).unwrap();
        return; // running as root, which ignores the mode
    }
    let outcome = copy_new(&mut ctrl, &env, SITE, b"unsealed");
    set(0o700).unwrap();
    assert!(matches!(outcome, CopyOutcome::Failed { .. }));
    assert_eq!(last_copy(&env), None);
}

#[test]
fn a_failed_clipboard_puts_back_what_was_pending() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    env.os.fail_copy.set(true);
    assert!(matches!(
        copy_new(&mut ctrl, &env, SITE, b"never-copied"),
        CopyOutcome::Failed { .. }
    ));
    assert_eq!(env.pending(), None);
    assert!(!ctrl.leave_asks());

    env.os.fail_copy.set(false);
    assert!(is_copied(&copy_new(&mut ctrl, &env, SITE, b"pasted")));
    env.os.fail_copy.set(true);
    assert!(matches!(
        copy_new(&mut ctrl, &env, SITE, b"never-copied"),
        CopyOutcome::Failed { .. }
    ));
    assert_eq!(
        env.pending().as_deref(),
        Some(&b"pasted"[..]),
        "the one on the website"
    );
}

#[test]
fn an_empty_field_copies_nothing() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    ctrl.begin_edit(None);
    assert!(matches!(
        copy_new(&mut ctrl, &env, NEW_SITE, b""),
        CopyOutcome::Failed { .. }
    ));
    assert_eq!((env.pending(), last_copy(&env)), (None, None));
}

#[test]
fn copy_new_clears_like_any_password() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    match copy_new(&mut ctrl, &env, SITE, b"fresh-one") {
        CopyOutcome::Copied { status } => assert!(status.contains("30 s"), "{status}"),
        other => panic!("{other:?}"),
    }
    assert!(ctrl.is_clip_pending());
    assert_eq!(
        env.os.timers.borrow().get(&Timer::Clipboard),
        Some(&Duration::from_secs(30))
    );
    ctrl.lock(&env.os);
    assert!(!ctrl.is_clip_pending(), "lock clears it");
}

#[test]
fn copy_new_respects_clearing_turned_off() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    let settings = Settings {
        clipboard_clear_secs: 0,
        ..Settings::default()
    };
    ctrl.set_settings(settings, &env.os).unwrap();
    ctrl.begin_edit(Some(id));
    assert!(is_copied(&copy_new(&mut ctrl, &env, SITE, b"fresh-one")));
    assert_eq!(env.os.timers.borrow().get(&Timer::Clipboard), None);
}

#[test]
fn copy_current_copies_the_saved_password_and_seals_nothing() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    assert!(!is_copied(&ctrl.copy_current(&env.os)), "no Edit page");
    ctrl.begin_edit(None);
    assert!(
        !is_copied(&ctrl.copy_current(&env.os)),
        "a new account has none"
    );
    ctrl.begin_edit(Some(id));
    match ctrl.copy_current(&env.os) {
        CopyOutcome::Copied { status } => {
            assert!(status.starts_with("Current password"), "{status}")
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(last_copy(&env).as_deref(), Some(OLD));
    assert!(ctrl.is_clip_pending());
    assert_eq!(env.pending(), None);
    assert!(!ctrl.leave_asks());
}

// ---- Save (PW-09, PW-10, PW-15)

#[test]
fn replacing_with_a_generated_password_asks_once() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    let mut value = ctrl.generate().unwrap().as_slice().to_vec();
    value.push(b'!'); // edited by hand afterwards: still asks
    assert_eq!(
        ctrl.save_question(&value),
        Ok(Some(SaveQuestion::ReplacePassword))
    );
    assert!(
        save(&mut ctrl, Some(id), SITE, Some(&value)).is_err(),
        "not unasked"
    );
    assert_eq!(env.saved(&id), OLD);

    ctrl.confirm_save(SaveQuestion::ReplacePassword);
    assert_eq!(ctrl.save_question(&value), Ok(None), "once");
    assert!(matches!(
        save(&mut ctrl, Some(id), SITE, Some(&value)),
        Ok(true)
    ));
    assert_eq!(env.saved(&id), value);
}

#[test]
fn a_failed_save_does_not_ask_twice() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    let value = ctrl.generate().unwrap();
    ctrl.confirm_save(SaveQuestion::ReplacePassword);
    let no_platform = EditFields {
        platform: "",
        ..SITE
    };
    assert!(save(&mut ctrl, Some(id), no_platform, Some(value.as_slice())).is_err());
    assert_eq!(ctrl.save_question(value.as_slice()), Ok(None));
}

#[test]
fn a_confirmation_is_forgotten_with_the_page_and_by_a_lock() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    for by_lock in [false, true] {
        ctrl.begin_edit(Some(id));
        ctrl.generate().unwrap();
        ctrl.confirm_save(SaveQuestion::ReplacePassword);
        if by_lock {
            ctrl.lock(&env.os);
            unlock(&mut ctrl);
        } else {
            leave_edit(&mut ctrl).unwrap();
        }
        ctrl.begin_edit(Some(id));
        ctrl.generate().unwrap();
        assert_eq!(
            ctrl.save_question(b"new"),
            Ok(Some(SaveQuestion::ReplacePassword))
        );
    }
}

#[test]
fn typing_a_password_or_a_new_account_asks_nothing() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    assert_eq!(
        ctrl.save_question(b"typed"),
        Ok(None),
        "as before this feature"
    );

    ctrl.generate().unwrap();
    assert_eq!(
        ctrl.save_question(b""),
        Ok(None),
        "blank keeps the current one"
    );

    ctrl.begin_edit(None);
    let value = ctrl.generate().unwrap();
    assert_eq!(
        ctrl.save_question(value.as_slice()),
        Ok(None),
        "nothing is replaced"
    );
    assert!(matches!(
        save(&mut ctrl, None, NEW_SITE, Some(value.as_slice())),
        Ok(true)
    ));
}

#[test]
fn saving_the_copied_password_clears_it() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    let value = ctrl.generate().unwrap();
    copy_new(&mut ctrl, &env, SITE, value.as_slice());
    assert_eq!(
        ctrl.save_question(value.as_slice()),
        Ok(Some(SaveQuestion::ReplacePassword))
    );
    ctrl.confirm_save(SaveQuestion::ReplacePassword);
    assert!(matches!(
        save(&mut ctrl, Some(id), SITE, Some(value.as_slice())),
        Ok(true)
    ));
    assert_eq!(env.pending(), None);
    assert_eq!(env.saved(&id), value.as_slice());
    assert_eq!(ctrl.page_after_unlock(), Page::List);
}

#[test]
fn saving_something_other_than_was_copied_asks() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    for field in [&b"generated again"[..], b""] {
        ctrl.begin_edit(Some(id));
        copy_new(&mut ctrl, &env, SITE, b"on the website");
        let given = (!field.is_empty()).then_some(field);
        assert_eq!(
            ctrl.save_question(field),
            Ok(Some(SaveQuestion::DiscardCopied))
        );
        assert!(
            save(&mut ctrl, Some(id), SITE, given).is_err(),
            "not unasked"
        );
        assert_eq!(env.pending().as_deref(), Some(&b"on the website"[..]));

        ctrl.confirm_save(SaveQuestion::DiscardCopied);
        assert_eq!(ctrl.save_question(field), Ok(None));
        // Copying again is a new promise.
        copy_new(&mut ctrl, &env, SITE, b"on the website");
        assert_eq!(
            ctrl.save_question(field),
            Ok(Some(SaveQuestion::DiscardCopied))
        );
        ctrl.confirm_save(SaveQuestion::DiscardCopied);
        assert!(matches!(save(&mut ctrl, Some(id), SITE, given), Ok(true)));
        assert_eq!(env.pending(), None);
    }
}

#[test]
fn a_failed_save_keeps_what_was_copied() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    ctrl.begin_edit(None);
    copy_new(&mut ctrl, &env, SITE, b"on the website");
    assert!(matches!(
        save(&mut ctrl, None, SITE, Some(b"on the website")),
        Err(Error::Duplicate { .. })
    ));
    assert_eq!(env.pending().as_deref(), Some(&b"on the website"[..]));
    assert!(ctrl.leave_asks(), "Open existing must ask");
}

// ---- Cancel (PW-10, PW-16)

#[test]
fn cancel_keeps_the_old_password() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    ctrl.generate().unwrap();
    assert!(!ctrl.leave_asks(), "only a copy is worth asking about");
    leave_edit(&mut ctrl).unwrap();
    assert_eq!(env.saved(&id), OLD);
}

#[test]
fn leaving_after_copy_asks_then_discards() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    assert!(ctrl.leave_asks());
    assert!(env.pending().is_some(), "asking alone discards nothing");
    leave_edit(&mut ctrl).unwrap();
    assert_eq!(env.pending(), None);
    assert_eq!(env.saved(&id), OLD);
}

#[test]
fn a_single_slot_is_never_overwritten_unnoticed() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"first");
    copy_new(&mut ctrl, &env, SITE, b"again on the same page");
    assert_eq!(
        env.pending().as_deref(),
        Some(&b"again on the same page"[..])
    );

    // An edit that didn't make it, however it came to be open.
    ctrl.begin_edit(None);
    assert!(matches!(
        copy_new(&mut ctrl, &env, NEW_SITE, b"other"),
        CopyOutcome::Failed { .. }
    ));
    assert!(!ctrl.leave_asks());
    leave_edit(&mut ctrl).unwrap();
    ctrl.begin_edit(None);
    assert!(matches!(
        save(&mut ctrl, None, NEW_SITE, Some(b"typed")),
        Ok(true)
    ));
    assert_eq!(
        env.pending().as_deref(),
        Some(&b"again on the same page"[..])
    );
}

// ---- After unlock (PW-14, PW-17)

#[test]
fn pending_survives_lock_quit_and_a_killed_process() {
    for how in 0..4 {
        let env = Env::new();
        let (mut ctrl, id) = env.start();
        ctrl.begin_edit(Some(id));
        copy_new(&mut ctrl, &env, SITE, b"survivor");
        let mut ctrl = match how {
            0 => {
                ctrl.lock(&env.os);
                assert_eq!(unlock(&mut ctrl), UnlockOutcome::Unlocked);
                ctrl
            }
            1 => {
                ctrl.on_os_lock(&env.os, OsLockEvent::SessionLock);
                assert_eq!(unlock(&mut ctrl), UnlockOutcome::Unlocked);
                ctrl
            }
            2 => {
                ctrl.shutdown(&env.os);
                drop(ctrl);
                env.restart()
            }
            _ => {
                // No shutdown, no Drop of the vault's state.
                std::mem::forget(ctrl);
                env.restart()
            }
        };
        assert_eq!(ctrl.page_after_unlock(), Page::PendingPassword, "{how}");
        assert!(is_copied(&ctrl.copy_pending(&env.os)));
        assert_eq!(last_copy(&env).as_deref(), Some(&b"survivor"[..]));
        assert!(env.pending().is_some(), "Copy resolves nothing");
    }
}

#[test]
fn no_pending_goes_to_the_list() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    assert_eq!(ctrl.page_after_unlock(), Page::List);
    assert!(ctrl.pending_offer().is_none());
    assert!(!is_copied(&ctrl.copy_pending(&env.os)));
}

#[test]
fn the_pending_page_has_no_way_back() {
    for popup in [false, true] {
        let back = Page::PendingPassword.back(popup, false);
        assert!(!matches!(back, apocra_app::BackAction::Goto(_)), "{back:?}");
    }
    assert_eq!(
        Page::PendingPassword.ok_button_label(),
        "Enter",
        "Enter is no button's"
    );
}

#[test]
fn pending_for_an_existing_account_replaces_only_the_password() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    let edited = EditFields {
        platform: "Edited but not saved",
        ..SITE
    };
    copy_new(&mut ctrl, &env, edited, b"copied");
    ctrl.lock(&env.os);
    unlock(&mut ctrl);

    let offer = ctrl.pending_offer().unwrap();
    assert_eq!(offer.existing, Some(id));
    assert_eq!(offer.platform.as_str(), "Site", "named as it is now");

    let asked = ctrl.generation();
    assert_eq!(ctrl.save_pending(asked, id), Ok(()));
    assert_eq!(env.saved(&id), b"copied");
    assert_eq!(ctrl.account(&id).unwrap().platform.as_str(), "Site");
    assert_eq!(env.pending(), None);
    assert_eq!(ctrl.page_after_unlock(), Page::List);
}

#[test]
fn answers_from_before_a_lock_neither_save_nor_discard() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    let asked = ctrl.generation();
    ctrl.lock(&env.os);
    unlock(&mut ctrl);
    assert!(ctrl.save_pending(asked, id).is_err());
    assert!(ctrl.discard_pending(asked).is_err());
    assert_eq!(env.saved(&id), OLD);
    assert_eq!(env.pending().as_deref(), Some(&b"copied"[..]));

    let asked = ctrl.generation();
    assert_eq!(ctrl.discard_pending(asked), Ok(()));
    assert_eq!(env.pending(), None);
    assert_eq!(env.saved(&id), OLD);
}

#[test]
fn pending_for_a_new_account_fills_the_page_but_not_the_password() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(None);
    copy_new(&mut ctrl, &env, NEW_SITE, b"copied");
    ctrl.lock(&env.os);
    unlock(&mut ctrl);

    let offer = ctrl.pending_offer().unwrap();
    assert_eq!(offer.existing, None);
    assert!(
        ctrl.save_pending(ctrl.generation(), id).is_err(),
        "no account yet"
    );

    let filled = ctrl.begin_edit_pending().unwrap();
    assert_eq!(filled.platform.as_str(), "New site");
    assert_eq!(filled.email.as_str(), "new@example.test");
    assert_eq!(filled.username.as_str(), "newbie");
    assert!(ctrl.leave_asks(), "Cancel asks");
    assert_eq!(
        ctrl.save_question(b""),
        Ok(None),
        "empty means the copied one"
    );
    assert!(matches!(
        save(&mut ctrl, None, NEW_SITE, Some(b"")),
        Ok(true)
    ));
    let id = ctrl
        .accounts()
        .iter()
        .find(|a| a.platform.as_str() == "New site")
        .unwrap()
        .id;
    assert_eq!(env.saved(&id), b"copied");
    assert_eq!(env.pending(), None);
}

#[test]
fn pending_for_a_since_deleted_account_becomes_a_new_one() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    ctrl.delete_account(&id).unwrap();
    ctrl.lock(&env.os);
    unlock(&mut ctrl);

    let offer = ctrl.pending_offer().unwrap();
    assert_eq!(offer.existing, None);
    assert_eq!(offer.platform.as_str(), "Site", "as sealed");
    ctrl.begin_edit_pending().unwrap();
    assert!(matches!(save(&mut ctrl, None, SITE, None), Ok(true)));
    let new = ctrl.accounts()[0].id;
    assert_ne!(new, id);
    assert_eq!(env.saved(&new), b"copied");
    assert_eq!(env.pending(), None);
}

#[test]
fn pending_for_deleted_account_does_not_match_another_account() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.save_account(
        None,
        AccountDraft {
            platform: "Other",
            email: "other@example.test",
            username: "other",
            password: Some(b"other-password"),
            tags: &[],
        },
        Rename::default(),
    )
    .unwrap();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    ctrl.delete_account(&id).unwrap();
    ctrl.lock(&env.os);
    unlock(&mut ctrl);

    let offer = ctrl.pending_offer().unwrap();
    assert_eq!(offer.existing, None);
    assert_eq!(offer.platform.as_str(), "Site");
}

#[test]
fn pending_offer_uses_current_account_fields() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    let edited = EditFields {
        platform: "Edited platform",
        email: "edited@example.test",
        username: "edited",
    };
    copy_new(&mut ctrl, &env, edited, b"copied");
    ctrl.lock(&env.os);
    unlock(&mut ctrl);

    let offer = ctrl.pending_offer().unwrap();
    assert_eq!(offer.existing, Some(id));
    assert_eq!(offer.platform.as_str(), "Site");
    assert_eq!(offer.email.as_str(), "me@example.test");
    assert_eq!(offer.username.as_str(), "me");
}

#[test]
fn end_generation_clears_edit_session() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    assert!(ctrl.leave_asks());
    ctrl.lock(&env.os);
    unlock(&mut ctrl);
    assert!(!ctrl.leave_asks());
    assert!(ctrl.generate().is_err());
}

#[test]
fn copy_new_blank_on_restored_page_resets_discard_confirmed() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    ctrl.begin_edit(None);
    copy_new(&mut ctrl, &env, NEW_SITE, b"earlier");
    ctrl.lock(&env.os);
    unlock(&mut ctrl);
    ctrl.begin_edit_pending().unwrap();

    assert_eq!(
        ctrl.save_question(b"typed"),
        Ok(Some(SaveQuestion::DiscardCopied))
    );
    ctrl.confirm_save(SaveQuestion::DiscardCopied);
    assert_eq!(ctrl.save_question(b"typed"), Ok(None));

    assert!(is_copied(&copy_new(&mut ctrl, &env, NEW_SITE, b"")));
    assert_eq!(last_copy(&env).as_deref(), Some(&b"earlier"[..]));
    assert!(ctrl.is_clip_pending());

    assert_eq!(
        ctrl.save_question(b"typed"),
        Ok(Some(SaveQuestion::DiscardCopied)),
        "copying the pending password again must reset discard_confirmed"
    );
}

#[test]
fn a_restored_password_is_not_dropped_unasked() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    ctrl.begin_edit(None);
    copy_new(&mut ctrl, &env, NEW_SITE, b"earlier");
    ctrl.lock(&env.os);
    unlock(&mut ctrl);
    ctrl.begin_edit_pending().unwrap();

    assert_eq!(
        ctrl.save_question(b"typed"),
        Ok(Some(SaveQuestion::DiscardCopied))
    );
    assert!(save(&mut ctrl, None, NEW_SITE, Some(b"typed")).is_err());
    assert_eq!(ctrl.save_question(b"earlier"), Ok(None), "the same value");

    assert!(
        !ctrl.copy_new_asks(b""),
        "an empty field copies the pending one"
    );
    assert!(is_copied(&copy_new(&mut ctrl, &env, NEW_SITE, b"")));
    assert_eq!(last_copy(&env).as_deref(), Some(&b"earlier"[..]));

    assert!(
        ctrl.copy_new_asks(b"another"),
        "it would replace an earlier session's"
    );
    assert!(!ctrl.copy_new_asks(b"earlier"));
    assert!(is_copied(&copy_new(&mut ctrl, &env, NEW_SITE, b"another")));
    assert!(!ctrl.copy_new_asks(b"third"), "now it is this page's own");
}

#[test]
fn copy_new_on_an_ordinary_page_never_asks() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    assert!(!ctrl.copy_new_asks(b"one"));
    copy_new(&mut ctrl, &env, SITE, b"one");
    assert!(!ctrl.copy_new_asks(b"two"), "a later Copy new replaces it");
}

#[test]
fn nothing_here_works_while_locked() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    ctrl.lock(&env.os);
    let copies = env.os.copied.borrow().len();
    ctrl.begin_edit(Some(id));
    assert!(ctrl.generate().is_err());
    assert!(!is_copied(&copy_new(&mut ctrl, &env, SITE, b"x")));
    assert!(!is_copied(&ctrl.copy_current(&env.os)));
    assert!(!is_copied(&ctrl.copy_pending(&env.os)));
    assert!(ctrl.pending_offer().is_none());
    assert!(ctrl.update_generator(GeneratorChange::Length(30)).is_err());
    assert!(ctrl.save_pending(ctrl.generation(), id).is_err());
    assert!(ctrl.discard_pending(ctrl.generation()).is_err());
    assert_eq!(env.os.copied.borrow().len(), copies);
    assert_eq!(env.pending().as_deref(), Some(&b"copied"[..]));
}

/// Random use, checked against the promise itself: a copied password is never
/// gone unless it was saved or a discard was confirmed, and a saved password
/// never changes to a generated one unasked.
#[test]
fn whatever_happens_a_copied_password_is_saved_or_discarded_knowingly() {
    for seed in 1..=24u64 {
        let env = Env::new();
        let (mut ctrl, id) = env.start();
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut next = |below: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random % below
        };
        // The model.
        let mut promised: Option<Vec<u8>> = None;
        let mut saved = OLD.to_vec();
        let mut page: Option<Option<AccountId>> = None;
        let mut restored = false;
        let mut generated = false;
        let mut agreed_replace = false;
        let mut agreed_discard = false;
        let mut field = Vec::<u8>::new();
        let mut n = 0;
        for step in 0..160 {
            n += 1;
            let new_name = format!("New {n}");
            let fresh = EditFields {
                platform: &new_name,
                email: "",
                username: "",
            };
            match (page, next(100)) {
                (_, 0..=7) => {
                    if next(2) == 0 {
                        ctrl.lock(&env.os);
                        assert_eq!(unlock(&mut ctrl), UnlockOutcome::Unlocked);
                    } else {
                        drop(ctrl);
                        ctrl = env.restart();
                    }
                    page = None;
                    let expected = if promised.is_some() {
                        Page::PendingPassword
                    } else {
                        Page::List
                    };
                    assert_eq!(
                        ctrl.page_after_unlock(),
                        expected,
                        "seed {seed} step {step}"
                    );
                }
                (None, roll) if promised.is_some() => {
                    let asked = ctrl.generation();
                    let offer = ctrl.pending_offer().unwrap();
                    if roll < 30 {
                        ctrl.discard_pending(asked).unwrap();
                        promised = None;
                    } else if let Some(expected) = offer.existing {
                        ctrl.save_pending(asked, expected).unwrap();
                        saved = promised.take().unwrap();
                    } else {
                        ctrl.begin_edit_pending().unwrap();
                        (page, restored, generated) = (Some(None), true, false);
                        (agreed_replace, agreed_discard) = (false, false);
                        field.clear();
                    }
                }
                (None, roll) => {
                    let target = (roll < 70).then_some(id);
                    ctrl.begin_edit(target);
                    (page, restored, generated) = (Some(target), false, false);
                    (agreed_replace, agreed_discard) = (false, false);
                    field.clear();
                }
                (Some(_), 8..=27) => {
                    field = ctrl.generate().unwrap().as_slice().to_vec();
                    generated = true;
                }
                (Some(_), 28..=37) => {
                    field = if next(4) == 0 {
                        Vec::new()
                    } else {
                        format!("typed {n}").into_bytes()
                    };
                }
                (Some(target), 38..=62) => {
                    let asks = ctrl.copy_new_asks(&field);
                    let differs =
                        !field.is_empty() && promised.as_ref().is_some_and(|p| *p != field);
                    assert_eq!(asks, restored && differs, "seed {seed} step {step}");
                    if asks && next(3) == 0 {
                        continue; // kept it
                    }
                    env.os.fail_copy.set(next(5) == 0);
                    let fields = if target.is_some() { SITE } else { fresh };
                    let done = is_copied(&copy_new(&mut ctrl, &env, fields, &field));
                    env.os.fail_copy.set(false);
                    if done {
                        agreed_discard = false;
                    }
                    if done && !field.is_empty() {
                        promised = Some(field.clone());
                        restored = false;
                    }
                }
                (Some(target), 63..=87) => {
                    let value = (!field.is_empty()).then_some(field.as_slice());
                    let fields = if target.is_some() { SITE } else { fresh };
                    let mut stop = false;
                    while let Some(question) = ctrl.save_question(&field).unwrap() {
                        assert!(
                            save(&mut ctrl, target, fields, value).is_err(),
                            "seed {seed} step {step}"
                        );
                        if next(3) == 0 {
                            stop = true;
                            break;
                        }
                        match question {
                            SaveQuestion::ReplacePassword => agreed_replace = true,
                            SaveQuestion::DiscardCopied => agreed_discard = true,
                        }
                        ctrl.confirm_save(question);
                    }
                    if stop {
                        continue;
                    }
                    // A save that failed changes nothing, checked below.
                    if let Ok(true) = save(&mut ctrl, target, fields, value) {
                        if let Some(account) = target {
                            if let Some(value) = value {
                                assert!(!generated || agreed_replace, "seed {seed} step {step}");
                                saved = value.to_vec();
                            }
                            if let Some(promise) = promised.as_ref().filter(|_| !agreed_discard) {
                                assert_eq!(
                                    &env.saved(&account),
                                    promise,
                                    "seed {seed} step {step}"
                                );
                            }
                        } else if let Some(promise) = promised.as_ref().filter(|_| !agreed_discard)
                        {
                            let made = ctrl
                                .accounts()
                                .iter()
                                .find(|a| a.platform.as_str() == new_name)
                                .unwrap()
                                .id;
                            assert_eq!(&env.saved(&made), promise, "seed {seed} step {step}");
                        }
                        promised = None;
                        page = None;
                        restored = false;
                    }
                }
                (Some(_), _) => {
                    if ctrl.leave_asks() {
                        assert!(promised.is_some());
                        if next(2) == 0 {
                            continue;
                        }
                        promised = None;
                    } else {
                        assert!(promised.is_none(), "seed {seed} step {step}: left unasked");
                    }
                    leave_edit(&mut ctrl).unwrap();
                    page = None;
                    restored = false;
                }
            }
            assert_eq!(env.pending(), promised, "seed {seed} step {step}");
            assert_eq!(env.saved(&id), saved, "seed {seed} step {step}");
        }
    }
}

#[test]
fn replacing_restored_pending_clears_restored_flag() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    ctrl.begin_edit(None);
    copy_new(&mut ctrl, &env, NEW_SITE, b"P1");
    ctrl.lock(&env.os);
    unlock(&mut ctrl);

    ctrl.begin_edit_pending().unwrap();
    let asked = ctrl.generation();
    ctrl.confirm_replace_earlier(asked);
    assert!(is_copied(&ctrl.copy_new(&env.os, NEW_SITE, b"P2")));
    assert_eq!(
        ctrl.save_question(b""),
        Ok(Some(SaveQuestion::DiscardCopied))
    );
    assert!(matches!(
        ctrl.copy_new(&env.os, NEW_SITE, b""),
        CopyOutcome::Failed { .. }
    ));
}

#[test]
fn save_account_rejects_mismatched_edit_session() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    let err = save(&mut ctrl, None, NEW_SITE, Some(b"typed")).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err:?}");
}

#[test]
fn copy_new_over_earlier_requires_confirmation() {
    let env = Env::new();
    let (mut ctrl, _) = env.start();
    ctrl.begin_edit(None);
    copy_new(&mut ctrl, &env, NEW_SITE, b"earlier");
    ctrl.lock(&env.os);
    unlock(&mut ctrl);

    ctrl.begin_edit_pending().unwrap();
    assert!(matches!(
        ctrl.copy_new(&env.os, NEW_SITE, b"replacement"),
        CopyOutcome::Failed { .. }
    ));
    assert_eq!(env.pending().as_deref(), Some(&b"earlier"[..]));

    let asked = ctrl.generation();
    ctrl.confirm_replace_earlier(asked);
    assert!(is_copied(&ctrl.copy_new(&env.os, NEW_SITE, b"replacement")));
    assert_eq!(env.pending().as_deref(), Some(&b"replacement"[..]));
}

#[test]
fn leave_edit_requires_confirmation_and_current_generation() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    assert!(ctrl.leave_asks());

    let asked = ctrl.generation();
    assert!(ctrl.leave_edit(asked).is_err());
    assert!(env.pending().is_some());

    ctrl.confirm_leave_edit(asked);
    ctrl.lock(&env.os);
    unlock(&mut ctrl);
    assert!(ctrl.leave_edit(asked).is_err());
    assert!(env.pending().is_some());
}

#[test]
fn save_and_discard_pending_rejected_while_editing() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    let asked = ctrl.generation();
    assert!(ctrl.save_pending(asked, id).is_err());
    assert!(ctrl.discard_pending(asked).is_err());
    assert_eq!(env.pending().as_deref(), Some(&b"copied"[..]));
}

#[test]
fn pending_offer_treats_damaged_existing_account_as_none() {
    let env = Env::new();
    let (mut ctrl, id) = env.start();
    ctrl.begin_edit(Some(id));
    copy_new(&mut ctrl, &env, SITE, b"copied");
    drop(ctrl);

    let mut bytes = std::fs::read(env.path()).unwrap();
    let pos = bytes
        .windows(id.len())
        .position(|w| w == id)
        .expect("account id present in vault file");
    bytes[pos + id.len()] ^= 0xFF;
    std::fs::write(env.path(), bytes).unwrap();

    let ctrl = env.restart();
    assert!(ctrl.account(&id).unwrap().damaged);
    let offer = ctrl.pending_offer().unwrap();
    assert_eq!(offer.existing, None);
}
