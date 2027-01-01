//! Platform-independent application controller owning the [`Vault`].

use crate::filter::{filter_accounts, filter_accounts_with, filter_secrets_with};
use crate::hotkey::{self, Hotkey};
use crate::platform::{
    CLIPBOARD_RETRY_MS, Cleared, FEEDBACK_MS, Platform, REVEAL_MS, SHUTDOWN_CLIPBOARD_ATTEMPTS,
    Timer,
};
use crate::text::{ERR_WRONG_CURRENT_MASTER, check_passwords_match, copied_what_status};
use crate::update::{self, ReleaseInfo, UpdateDecision, UpdateState, Version};
use apocra::observe::{self, Event};
use apocra::vault::{UnlockRequest, VaultKey};
use apocra::{
    Account, AccountDraft, AccountId, CloseAction, Error, Field, Filter, ImportPlan, ImportRow,
    ImportSummary, Rename, Result as CoreResult, SecretBuf, SecretDraft, SecretEntry, SecretId,
    Settings, Tag, TagId, ThemeChoice, UiPrefs, Vault,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

mod generator;
mod profiles;

use generator::EditSession;
pub use generator::{EditFields, GeneratorChange, PendingOffer, SaveQuestion};
use profiles::ProfileState;
pub use profiles::{DeleteApproval, ProfileStatus, Replacing};

/// Which account value is copied to the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyKind {
    Password,
    Email,
    Username,
}

impl CopyKind {
    pub fn label(self) -> &'static str {
        match self {
            CopyKind::Password => "Password",
            CopyKind::Email => "Email",
            CopyKind::Username => "Username",
        }
    }
}

/// Result of attempting to copy an account's password, email or username.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyOutcome {
    Copied { status: String },
    Failed { message: String },
    NoVault,
}

/// A single field update for [`Settings`], preserving every other field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingChange {
    AutoLockSecs(u32),
    PlaintextCacheSecs(u32),
    ClipboardClearSecs(u32),
}

/// A single field update for [`UiPrefs`], preserving every other field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiPrefChange {
    Theme(ThemeChoice),
    CloseAction(CloseAction),
    Compact(bool),
}

/// What the operating system said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsLockEvent {
    SessionLock,
    Suspend,
    /// In case the suspend wasn't delivered.
    Resume,
}

impl OsLockEvent {
    /// Fixed name for the observability log.
    pub fn name(self) -> &'static str {
        match self {
            OsLockEvent::SessionLock => "session lock",
            OsLockEvent::Suspend => "suspend",
            OsLockEvent::Resume => "resume",
        }
    }
}

/// What [`Controller::on_os_lock`] did, for the UI to follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsLockOutcome {
    /// It was unlocked and is now locked: tear down what showed its data.
    Locked,
    /// Any pending unlock is cancelled: wipe master passwords typed but not sent.
    AlreadyLocked,
    /// Unlocked, with the setting off.
    Ignored,
}

impl OsLockOutcome {
    fn name(self) -> &'static str {
        match self {
            OsLockOutcome::Locked => "locking",
            OsLockOutcome::AlreadyLocked => "already locked, cancelled any unlock",
            OsLockOutcome::Ignored => "staying unlocked, the setting is off",
        }
    }
}

/// A point in the controller's history. Locking, switching profile and shutting
/// down end it, so anything begun before (a key derivation, a dialog) can tell
/// that its answer is out of date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generation(u64);

/// What became of a key derived off the UI thread.
#[derive(Debug, PartialEq, Eq)]
pub enum UnlockOutcome {
    Unlocked,
    /// Locked, switched or quit since it was requested. The key was dropped.
    Stale,
    Failed(String),
}

/// UI follow-up required after [`Controller::on_timer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerEffect {
    None,
    /// The vault locked because the auto-lock deadline expired.
    Locked,
    /// The clipboard-clear timer ran (cleared or rescheduled on busy).
    ClipboardCleared,
    /// The button feedback timer expired.
    FeedbackExpired {
        keep_status: bool,
    },
    /// The 30-second secret reveal timer expired.
    RevealExpired,
}

fn report_failure(during: &'static str, error: &Error) {
    observe::emit(|| Event::Failed {
        during,
        error: error.kind(),
    });
}

/// Owns the vault and coordinates locking, timers, clipboard and form actions.
pub struct Controller {
    vault: Option<Vault>,
    last_activity: u64,
    /// A copied password may still be on the clipboard.
    clip_pending: bool,
    generation: Generation,
    edit: Option<EditSession>,
    /// `None` under `--vault`.
    profiles: Option<ProfileState>,
    /// See [`Controller::ui_prefs`].
    prefs: UiPrefs,
    update_state_path: Option<PathBuf>,
    update_state: UpdateState,
    hotkey_path: Option<PathBuf>,
    popup_hotkey: Option<Hotkey>,
    /// Session-scoped dismissal for "Remind me later". Not cleared on lock.
    update_dismissed: bool,
    pending_update: Option<ReleaseInfo>,
}

impl Controller {
    pub fn new(vault: Option<Vault>, now_ms: u64) -> Self {
        let prefs = vault.as_ref().map(Vault::ui_prefs).unwrap_or_default();
        Self {
            vault,
            prefs,
            last_activity: now_ms,
            clip_pending: false,
            generation: Generation(0),
            edit: None,
            profiles: None,
            update_state_path: None,
            update_state: UpdateState::default(),
            hotkey_path: None,
            popup_hotkey: None,
            update_dismissed: false,
            pending_update: None,
        }
    }

    /// Points update-state and popup-hotkey persistence at `<dir>` and loads
    /// any existing state.
    pub fn set_update_state_dir(&mut self, dir: &Path) {
        let path = dir.join("update-state.txt");
        self.update_state = UpdateState::load(&path);
        self.update_state_path = Some(path);
        let hotkey_path = dir.join("hotkey.txt");
        self.popup_hotkey = hotkey::load_hotkey(&hotkey_path);
        self.hotkey_path = Some(hotkey_path);
    }

    pub fn popup_hotkey(&self) -> Option<Hotkey> {
        self.popup_hotkey
    }

    pub fn set_popup_hotkey(&mut self, hotkey: Option<Hotkey>) -> Result<(), String> {
        if let Some(path) = &self.hotkey_path {
            hotkey::save_hotkey(path, hotkey).map_err(|e| {
                observe::emit(|| Event::Failed {
                    during: "saving popup hotkey",
                    error: if e.kind() == std::io::ErrorKind::PermissionDenied {
                        "permission denied"
                    } else {
                        "io error"
                    },
                });
                "Could not save the shortcut.".to_owned()
            })?;
        }
        self.popup_hotkey = hotkey;
        Ok(())
    }

    pub fn update_check_enabled(&self) -> bool {
        self.update_state.enabled
    }

    pub fn set_update_check_enabled(&mut self, on: bool) {
        self.update_state.enabled = on;
        self.save_update_state();
    }

    pub fn should_check_update_on_launch(&self) -> bool {
        self.update_state.enabled
    }

    pub fn on_update_check_result(
        &mut self,
        result: Result<ReleaseInfo, &'static str>,
        manual: bool,
    ) -> UpdateDecision {
        let is_err = result.is_err();
        let current = Version::current();
        let is_older_or_same = result.as_ref().is_ok_and(|r| r.version <= current);
        let decision = update::evaluate(
            current,
            result,
            &self.update_state,
            self.update_dismissed,
            manual,
        );
        let status = match &decision {
            UpdateDecision::Prompt(release) => {
                self.pending_update = Some(release.clone());
                "available"
            }
            UpdateDecision::UpToDate => "up_to_date",
            UpdateDecision::ShowError(_) => "error",
            UpdateDecision::SilentIgnore => {
                if is_err {
                    "error"
                } else if is_older_or_same {
                    "up_to_date"
                } else {
                    "suppressed"
                }
            }
        };
        observe::emit(|| Event::UpdateCheckResult { status });
        decision
    }

    pub fn skip_update_version(&mut self, version: Version) {
        self.update_state.skipped_version = Some(version);
        self.pending_update = None;
        self.save_update_state();
    }

    pub fn remind_update_later(&mut self) {
        self.update_dismissed = true;
        self.pending_update = None;
    }

    pub fn pending_update(&self) -> Option<&ReleaseInfo> {
        self.pending_update.as_ref()
    }

    pub fn clear_pending_update(&mut self) {
        self.pending_update = None;
    }

    fn save_update_state(&self) {
        if let Some(path) = &self.update_state_path
            && let Err(e) = self.update_state.save(path)
        {
            observe::emit(|| Event::Failed {
                during: "saving update preferences",
                error: if e.kind() == std::io::ErrorKind::PermissionDenied {
                    "permission denied"
                } else {
                    "io error"
                },
            });
        }
    }

    pub fn generation(&self) -> Generation {
        self.generation
    }

    /// Whether nothing has locked, switched or quit since `then` and the vault
    /// is unlocked. Check it after every dialog.
    pub fn still_unlocked_since(&self, then: Generation) -> bool {
        self.generation == then && !self.is_locked()
    }

    fn end_generation(&mut self) {
        self.generation = Generation(self.generation.0.wrapping_add(1));
        self.edit = None;
        self.pending_update = None;
    }

    pub fn has_vault(&self) -> bool {
        self.vault.is_some()
    }

    pub fn is_locked(&self) -> bool {
        self.vault.as_ref().is_none_or(Vault::is_locked)
    }

    pub fn is_clip_pending(&self) -> bool {
        self.clip_pending
    }

    pub fn last_activity(&self) -> u64 {
        self.last_activity
    }

    /// Counts as deliberate user activity for the auto-lock timer.
    pub fn touch(&mut self, platform: &dyn Platform) {
        self.last_activity = platform.now_ms();
    }

    pub fn settings(&self) -> Option<Settings> {
        self.vault.as_ref().and_then(|v| v.settings().ok())
    }

    /// The preferences in effect, for everything that acts on them: the last
    /// unlocked profile's, which while unlocked is the open one's. Selecting a
    /// profile on the lock screen doesn't change them. Deliberately the only way
    /// to read preferences here, so that none can follow the picker by accident.
    pub fn ui_prefs(&self) -> UiPrefs {
        self.prefs
    }

    /// Puts the open vault's preferences into effect.
    fn adopt_prefs(&mut self) {
        self.prefs = self.vault.as_ref().map(Vault::ui_prefs).unwrap_or_default();
    }

    /// The lock setting, or `None` while locked: it is encrypted.
    pub fn os_lock(&self) -> Option<bool> {
        self.vault.as_ref().and_then(|v| v.os_lock().ok())
    }

    pub fn account(&self, id: &AccountId) -> Option<&Account> {
        self.vault.as_ref()?.account(id)
    }

    pub fn accounts(&self) -> &[Account] {
        self.vault.as_ref().map_or(&[], Vault::accounts)
    }

    pub fn has_any_accounts(&self) -> bool {
        !self.accounts().is_empty()
    }

    pub fn filter_accounts(&self, query: &str) -> Vec<AccountId> {
        filter_accounts(self.accounts(), query)
    }

    pub fn filter_accounts_with(&self, filter: &Filter) -> Vec<AccountId> {
        filter_accounts_with(self.accounts(), filter)
    }

    pub fn secret(&self, id: &SecretId) -> Option<&SecretEntry> {
        self.vault.as_ref()?.secret(id)
    }

    pub fn secrets(&self) -> &[SecretEntry] {
        self.vault.as_ref().map_or(&[], Vault::secrets)
    }

    pub fn has_any_secrets(&self) -> bool {
        !self.secrets().is_empty()
    }

    pub fn filter_secrets_with(&self, filter: &Filter) -> Vec<SecretId> {
        filter_secrets_with(self.secrets(), filter)
    }

    pub fn platforms(&self) -> Vec<String> {
        self.vault.as_ref().map_or_else(Vec::new, Vault::platforms)
    }

    pub fn emails(&self) -> Vec<String> {
        self.vault.as_ref().map_or_else(Vec::new, Vault::emails)
    }

    pub fn tags(&self) -> &[Tag] {
        self.vault.as_ref().map_or(&[], Vault::tags)
    }

    pub fn others_sharing(&self, id: &AccountId, field: Field) -> usize {
        self.vault
            .as_ref()
            .map_or(0, |v| v.others_sharing(id, field))
    }

    pub fn add_tag(&mut self, name: &str) -> Result<TagId, String> {
        let Some(vault) = self.vault.as_mut() else {
            return Err(Error::Locked.to_string());
        };
        vault.add_tag(name).map_err(|e| e.to_string())
    }

    pub fn rename_tag(&mut self, id: &TagId, name: &str) -> Result<(), String> {
        let Some(vault) = self.vault.as_mut() else {
            return Err(Error::Locked.to_string());
        };
        vault.rename_tag(id, name).map_err(|e| e.to_string())
    }

    pub fn delete_tag(&mut self, id: &TagId) -> Result<(), String> {
        let Some(vault) = self.vault.as_mut() else {
            return Err(Error::Locked.to_string());
        };
        vault.delete_tag(id).map_err(|e| e.to_string())
    }

    pub fn plan_import(&self, rows: &[ImportRow]) -> Result<ImportPlan, String> {
        let Some(vault) = self.vault.as_ref() else {
            return Err(Error::Locked.to_string());
        };
        vault.plan_import(rows).map_err(|e| e.to_string())
    }

    pub fn import_csv(&mut self, rows: Vec<ImportRow>) -> Result<ImportSummary, String> {
        let Some(vault) = self.vault.as_mut() else {
            return Err(Error::Locked.to_string());
        };
        vault.import(rows).map_err(|e| e.to_string())
    }

    pub fn unlock_request(&self) -> Option<UnlockRequest> {
        self.vault.as_ref().map(Vault::unlock_request)
    }

    /// Completes an unlock started from [`Self::unlock_request`] during
    /// `requested`. A key that arrives after a lock, switch or shutdown is
    /// dropped: it must not undo them.
    pub fn finish_unlock(
        &mut self,
        requested: Generation,
        key: CoreResult<VaultKey>,
    ) -> UnlockOutcome {
        if requested != self.generation || !self.is_locked() {
            return UnlockOutcome::Stale;
        }
        match key.and_then(|k| self.vault.as_mut().ok_or(Error::NotFound)?.finish_unlock(k)) {
            Ok(()) => {
                self.remember_profile();
                self.adopt_prefs();
                UnlockOutcome::Unlocked
            }
            Err(e) => UnlockOutcome::Failed(e.to_string()),
        }
    }

    /// Records activity and arms auto-lock after unlocking or creating a vault.
    pub fn on_unlocked(&mut self, platform: &dyn Platform) {
        self.touch(platform);
        self.arm_auto_lock(platform);
    }

    fn arm_timer(platform: &dyn Platform, timer: Timer, delay_ms: u64) {
        platform.set_timer(timer, Duration::from_millis(delay_ms.max(1)));
    }

    /// Clipboard clearing and the button feedback, after any copy.
    fn arm_copy_timers(platform: &dyn Platform, clear_secs: u32) {
        if clear_secs > 0 {
            Self::arm_timer(platform, Timer::Clipboard, u64::from(clear_secs) * 1000);
        } else {
            platform.cancel_timer(Timer::Clipboard);
        }
        Self::arm_timer(platform, Timer::Feedback, FEEDBACK_MS);
    }

    fn auto_lock_deadline(&self) -> Option<u64> {
        self.settings()
            .and_then(|s| s.auto_lock_deadline(self.last_activity))
    }

    pub fn arm_auto_lock(&self, platform: &dyn Platform) {
        match self.auto_lock_deadline() {
            Some(at) => Self::arm_timer(
                platform,
                Timer::AutoLock,
                at.saturating_sub(platform.now_ms()),
            ),
            None => platform.cancel_timer(Timer::AutoLock),
        }
    }

    fn on_auto_lock_timer(&mut self, platform: &dyn Platform) -> TimerEffect {
        let now = platform.now_ms();
        match self.auto_lock_deadline() {
            Some(at) if now >= at => {
                self.lock(platform);
                TimerEffect::Locked
            }
            Some(at) => {
                let remaining = Duration::from_millis(at.saturating_sub(now));
                observe::emit(|| Event::AutoLockPostponed { remaining });
                Self::arm_timer(platform, Timer::AutoLock, remaining.as_millis() as u64);
                TimerEffect::None
            }
            None => {
                platform.cancel_timer(Timer::AutoLock);
                TimerEffect::None
            }
        }
    }

    pub fn on_settings_applied(&mut self, platform: &dyn Platform) {
        platform.cancel_timer(Timer::Cache);
        self.touch(platform);
        self.arm_auto_lock(platform);
    }

    /// If another program is holding the clipboard, keeps retrying rather than
    /// leaving a password behind.
    pub fn clear_clipboard(&mut self, platform: &dyn Platform) {
        platform.cancel_timer(Timer::Clipboard);
        if !self.clip_pending {
            return;
        }
        match platform.clear_clipboard_if_ours() {
            Cleared::Done => self.clip_pending = false,
            Cleared::Busy => Self::arm_timer(platform, Timer::Clipboard, CLIPBOARD_RETRY_MS),
        }
    }

    /// Locks immediately: keys and plaintext are wiped, clipboard is cleared if
    /// ours, and active timers are cancelled. Returns `true` if a lock occurred.
    pub fn lock(&mut self, platform: &dyn Platform) -> bool {
        // Even when already locked: this must cancel a key still being derived.
        self.end_generation();
        if self.is_locked() {
            return false;
        }
        if let Some(vault) = self.vault.as_mut() {
            vault.lock();
        }
        self.clear_clipboard(platform);
        for timer in [
            Timer::AutoLock,
            Timer::Cache,
            Timer::Feedback,
            Timer::RevealSecret,
        ] {
            platform.cancel_timer(timer);
        }
        true
    }

    /// The operating system locked or slept. While locked the setting can't be
    /// read, so it then always fails safe: a key still being derived must not
    /// open the vault behind the system's lock screen.
    pub fn on_os_lock(&mut self, platform: &dyn Platform, event: OsLockEvent) -> OsLockOutcome {
        let outcome = match self.os_lock() {
            Some(false) => OsLockOutcome::Ignored,
            Some(true) => OsLockOutcome::Locked,
            None => OsLockOutcome::AlreadyLocked,
        };
        observe::emit(|| Event::OsLock {
            cause: event.name(),
            result: outcome.name(),
        });
        match outcome {
            OsLockOutcome::Ignored => {}
            OsLockOutcome::Locked => {
                self.lock(platform);
            }
            OsLockOutcome::AlreadyLocked => {
                self.end_generation();
                self.clear_clipboard(platform);
            }
        }
        outcome
    }

    /// Decrypts (or hits cache) and copies the account's password, arming the
    /// cache, clipboard-clear and button-feedback timers.
    pub fn copy_password(&mut self, platform: &dyn Platform, account: &AccountId) -> CopyOutcome {
        self.copy_field(platform, account, CopyKind::Password)
    }

    /// Copies the account's email without disturbing the plaintext password cache.
    pub fn copy_email(&mut self, platform: &dyn Platform, account: &AccountId) -> CopyOutcome {
        self.copy_field(platform, account, CopyKind::Email)
    }

    /// Copies the account's username without disturbing the plaintext password cache.
    pub fn copy_username(&mut self, platform: &dyn Platform, account: &AccountId) -> CopyOutcome {
        self.copy_field(platform, account, CopyKind::Username)
    }

    fn sync_cache_timer(&self, platform: &dyn Platform, now: u64) {
        match self.vault.as_ref().and_then(Vault::cache_deadline) {
            Some(at) => Self::arm_timer(platform, Timer::Cache, at.saturating_sub(now)),
            None => platform.cancel_timer(Timer::Cache),
        }
    }

    fn finish_copy(
        &mut self,
        platform: &dyn Platform,
        now: u64,
        uses_cache: bool,
        label: &str,
        outcome: CoreResult<Result<(), &'static str>>,
        read_during: &'static str,
    ) -> CopyOutcome {
        // with_password/with_secret populate or extend the cache even if the clipboard write fails.
        if uses_cache && outcome.is_ok() {
            self.sync_cache_timer(platform, now);
        }
        match outcome {
            Ok(Ok(())) => {
                self.clip_pending = true;
                let clear_secs = self
                    .vault
                    .as_ref()
                    .and_then(|v| v.settings().ok())
                    .map_or(0, |s| s.clipboard_clear_secs);
                Self::arm_copy_timers(platform, clear_secs);
                CopyOutcome::Copied {
                    status: copied_what_status(label, clear_secs),
                }
            }
            Ok(Err(message)) => {
                observe::emit(|| Event::Failed {
                    during: "copying to the clipboard",
                    error: message,
                });
                CopyOutcome::Failed {
                    message: message.to_owned(),
                }
            }
            Err(e) => {
                report_failure(read_during, &e);
                CopyOutcome::Failed {
                    message: e.to_string(),
                }
            }
        }
    }

    /// Copies an account value. Only [`CopyKind::Password`] touches the
    /// plaintext password cache; all kinds arm clipboard clearing and feedback.
    pub fn copy_field(
        &mut self,
        platform: &dyn Platform,
        account: &AccountId,
        kind: CopyKind,
    ) -> CopyOutcome {
        let now = platform.now_ms();
        let outcome = {
            let Some(vault) = self.vault.as_mut() else {
                return CopyOutcome::NoVault;
            };
            match kind {
                CopyKind::Password => vault
                    .with_password(account, now, |plain| platform.copy_value("password", plain)),
                CopyKind::Email => match vault.account(account) {
                    Some(acct) => Ok(platform.copy_value("email", acct.email.as_bytes())),
                    None => Err(Error::NotFound),
                },
                CopyKind::Username => match vault.account(account) {
                    Some(acct) => Ok(platform.copy_value("username", acct.username.as_bytes())),
                    None => Err(Error::NotFound),
                },
            }
        };
        self.finish_copy(
            platform,
            now,
            kind == CopyKind::Password,
            kind.label(),
            outcome,
            "reading the account value",
        )
    }

    /// Handles a timer firing from the host event loop.
    pub fn on_timer(&mut self, platform: &dyn Platform, timer: Timer) -> TimerEffect {
        observe::emit(|| Event::TimerFired {
            timer: timer.name(),
        });
        match timer {
            Timer::AutoLock => self.on_auto_lock_timer(platform),
            Timer::Cache => {
                platform.cancel_timer(Timer::Cache);
                let now = platform.now_ms();
                let remaining = self.vault.as_mut().and_then(|v| {
                    if v.purge_cache(now) {
                        v.cache_deadline()
                    } else {
                        None
                    }
                });
                if let Some(at) = remaining {
                    Self::arm_timer(platform, Timer::Cache, at.saturating_sub(now));
                }
                TimerEffect::None
            }
            Timer::Clipboard => {
                self.clear_clipboard(platform);
                TimerEffect::ClipboardCleared
            }
            Timer::Feedback => {
                platform.cancel_timer(Timer::Feedback);
                let keep_status = self.clip_pending
                    && self.settings().is_some_and(|s| s.clipboard_clear_secs > 0);
                TimerEffect::FeedbackExpired { keep_status }
            }
            Timer::RevealSecret => {
                platform.cancel_timer(Timer::RevealSecret);
                TimerEffect::RevealExpired
            }
        }
    }

    /// Best-effort clipboard clear and vault lock during quit or session end.
    pub fn shutdown(&mut self, platform: &dyn Platform) {
        self.end_generation();
        if let Some(vault) = self.vault.as_mut() {
            vault.lock();
        }
        // The retry timer won't outlive the app, so this is the last chance to
        // take a password off the clipboard.
        for _ in 0..SHUTDOWN_CLIPBOARD_ATTEMPTS {
            self.clear_clipboard(platform);
            if !self.clip_pending {
                break;
            }
        }
    }

    pub fn create_vault(
        &mut self,
        path: &Path,
        master: &[u8],
        confirm: &[u8],
    ) -> Result<(), String> {
        check_passwords_match(master, confirm).map_err(str::to_owned)?;
        match Vault::create(path, master) {
            Ok(vault) => {
                self.end_generation();
                self.vault = Some(vault);
                self.adopt_prefs();
                Ok(())
            }
            Err(e) => {
                report_failure("creating the vault", &e);
                Err(e.to_string())
            }
        }
    }

    pub fn save_account(
        &mut self,
        account: Option<AccountId>,
        draft: AccountDraft<'_>,
        rename: Rename,
    ) -> Result<bool, Error> {
        if self.vault.is_none() {
            return Ok(false);
        }
        match self.save_checked(account, draft, rename) {
            Ok(()) => Ok(true),
            Err(e) => {
                report_failure("saving the account", &e);
                Err(e)
            }
        }
    }

    pub fn delete_account(&mut self, account: &AccountId) -> Result<bool, String> {
        let Some(vault) = self.vault.as_mut() else {
            return Ok(false);
        };
        match vault.delete_account(account) {
            Ok(()) => Ok(true),
            Err(e) => {
                report_failure("deleting the account", &e);
                Err(e.to_string())
            }
        }
    }

    pub fn save_secret(
        &mut self,
        secret: Option<SecretId>,
        draft: SecretDraft<'_>,
    ) -> Result<bool, Error> {
        let Some(vault) = self.vault.as_mut() else {
            return Ok(false);
        };
        let result = match secret {
            None => vault.add_secret(draft).map(|_| ()),
            Some(id) => vault.update_secret(&id, draft),
        };
        match result {
            Ok(()) => Ok(true),
            Err(e) => {
                report_failure("saving the secret", &e);
                Err(e)
            }
        }
    }

    pub fn delete_secret(&mut self, secret: &SecretId) -> Result<bool, String> {
        let Some(vault) = self.vault.as_mut() else {
            return Ok(false);
        };
        match vault.delete_secret(secret) {
            Ok(()) => Ok(true),
            Err(e) => {
                report_failure("deleting the secret", &e);
                Err(e.to_string())
            }
        }
    }

    /// Decrypts (or hits the shared plaintext cache) and copies a secret entry's
    /// value, arming the cache, clipboard-clear and button-feedback timers.
    pub fn copy_secret_value(&mut self, platform: &dyn Platform, secret: &SecretId) -> CopyOutcome {
        let now = platform.now_ms();
        let outcome = {
            let Some(vault) = self.vault.as_mut() else {
                return CopyOutcome::NoVault;
            };
            vault.with_secret(secret, now, |plain| platform.copy_value("value", plain))
        };
        self.finish_copy(
            platform,
            now,
            true,
            "Value",
            outcome,
            "reading the secret value",
        )
    }

    /// Decrypts a `Visible` or `Hidden` secret entry for temporary display and
    /// arms [`Timer::RevealSecret`] for [`REVEAL_MS`].
    pub fn reveal_secret(
        &self,
        platform: &dyn Platform,
        secret: &SecretId,
    ) -> Result<SecretBuf, String> {
        let Some(vault) = self.vault.as_ref() else {
            return Err(Error::Locked.to_string());
        };
        let buf = vault.reveal_secret(secret).map_err(|e| {
            report_failure("revealing the secret value", &e);
            e.to_string()
        })?;
        Self::arm_timer(platform, Timer::RevealSecret, REVEAL_MS);
        Ok(buf)
    }

    pub fn cancel_reveal(&self, platform: &dyn Platform) {
        platform.cancel_timer(Timer::RevealSecret);
    }

    pub fn change_master(
        &mut self,
        current: &[u8],
        new: &[u8],
        confirm: &[u8],
    ) -> Result<bool, String> {
        check_passwords_match(new, confirm).map_err(str::to_owned)?;
        let Some(vault) = self.vault.as_mut() else {
            return Ok(false);
        };
        match vault.change_master(current, new) {
            Ok(()) => Ok(true),
            Err(Error::WrongPassword) => Err(ERR_WRONG_CURRENT_MASTER.to_owned()),
            Err(e) => {
                report_failure("changing the master password", &e);
                Err(e.to_string())
            }
        }
    }

    pub fn set_settings(
        &mut self,
        settings: Settings,
        platform: &dyn Platform,
    ) -> Result<bool, String> {
        let Some(vault) = self.vault.as_mut() else {
            return Ok(false);
        };
        match vault.set_settings(settings) {
            Ok(()) => {
                self.on_settings_applied(platform);
                Ok(true)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn update_setting(
        &mut self,
        change: SettingChange,
        platform: &dyn Platform,
    ) -> Result<bool, String> {
        let Some(mut settings) = self.settings() else {
            return Ok(false);
        };
        match change {
            SettingChange::AutoLockSecs(v) => settings.auto_lock_secs = v,
            SettingChange::PlaintextCacheSecs(v) => settings.plaintext_cache_secs = v,
            SettingChange::ClipboardClearSecs(v) => settings.clipboard_clear_secs = v,
        }
        self.set_settings(settings, platform)
    }

    pub fn set_os_lock(&mut self, on: bool) -> Result<bool, String> {
        let Some(vault) = self.vault.as_mut() else {
            return Ok(false);
        };
        match vault.set_os_lock(on) {
            Ok(()) => Ok(true),
            Err(e) => {
                report_failure("saving the lock setting", &e);
                Err(e.to_string())
            }
        }
    }

    pub fn set_ui_prefs(&mut self, prefs: UiPrefs) -> Result<bool, String> {
        let Some(vault) = self.vault.as_mut() else {
            return Ok(false);
        };
        match vault.set_ui_prefs(prefs) {
            Ok(()) => {
                self.prefs = prefs;
                Ok(true)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn update_ui_pref(&mut self, change: UiPrefChange) -> Result<bool, String> {
        if self.vault.is_none() {
            return Ok(false);
        }
        let mut prefs = self.ui_prefs();
        match change {
            UiPrefChange::Theme(t) => prefs.theme = t,
            UiPrefChange::CloseAction(a) => prefs.close_action = a,
            UiPrefChange::Compact(on) => prefs.compact = on,
        }
        self.set_ui_prefs(prefs)
    }
}
