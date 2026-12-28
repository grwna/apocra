//! The password generator and the copied password that isn't saved yet.
//!
//! Two promises are kept here rather than in any front end: a copied new
//! password is never lost, except by a confirmed discard, and a generated one
//! never replaces a saved one unasked.

use super::{Controller, CopyKind, CopyOutcome, Generation, report_failure};
use crate::page::Page;
use crate::platform::Platform;
use crate::text::{
    COPIED_CURRENT, COPIED_NEW, ERR_CONFIRM_FIRST, ERR_EARLIER_UNSAVED, ERR_NOT_EDITING,
    ERR_NOTHING_PENDING, ERR_NOTHING_TO_COPY, ERR_OUT_OF_DATE, copied_what_status,
};
use apocra::observe::{self, Event};
use apocra::{
    AccountDraft, AccountId, Error, GeneratorOptions, Pending, PendingDraft, PendingTarget, Rename,
    Result as CoreResult, SecretBuf, Vault, Zeroizing,
};

/// A single change to the options, preserving every other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeneratorChange {
    Length(u8),
    Lowercase(bool),
    Uppercase(bool),
    Digits(bool),
    Symbols(bool),
    AvoidLookalikes(bool),
}

/// What to ask before an Edit page is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveQuestion {
    /// What would be saved is not what was copied.
    DiscardCopied,
    /// A generated password would replace the saved one for good.
    ReplacePassword,
}

/// The Edit page's fields that are sealed with a copied password.
#[derive(Clone, Copy)]
pub struct EditFields<'a> {
    pub platform: &'a str,
    pub email: &'a str,
    pub username: &'a str,
}

/// What Unsaved password may show: everything but the password.
pub struct PendingOffer {
    /// `None` for a new account, and for one deleted since.
    pub existing: Option<AccountId>,
    pub platform: Zeroizing<String>,
    pub email: Zeroizing<String>,
    pub username: Zeroizing<String>,
}

/// The Edit page that is open. Gone with a lock, switch or shutdown.
#[derive(Clone, Copy, Debug)]
pub(super) struct EditSession {
    account: Option<AccountId>,
    /// Generate was pressed. Editing the value by hand doesn't clear it.
    generated: bool,
    replace_confirmed: bool,
    discard_confirmed: bool,
    replace_earlier_confirmed: bool,
    leave_confirmed: bool,
    /// The pending password is this page's, so resolving the page resolves it.
    owns_pending: bool,
    /// Opened from Unsaved password: an empty field means the pending one.
    restored: bool,
    /// The pending password is still that of an earlier session.
    from_earlier: bool,
}

impl EditSession {
    fn new(account: Option<AccountId>) -> Self {
        Self {
            account,
            generated: false,
            replace_confirmed: false,
            discard_confirmed: false,
            replace_earlier_confirmed: false,
            leave_confirmed: false,
            owns_pending: false,
            restored: false,
            from_earlier: false,
        }
    }
}

fn failed(message: impl Into<String>) -> CopyOutcome {
    CopyOutcome::Failed {
        message: message.into(),
    }
}

fn failure(during: &'static str, error: &Error) -> String {
    report_failure(during, error);
    error.to_string()
}

impl Controller {
    pub fn generator_options(&self) -> Option<GeneratorOptions> {
        self.vault.as_ref().and_then(|v| v.generator_options().ok())
    }

    pub fn update_generator(&mut self, change: GeneratorChange) -> Result<(), String> {
        let vault = self
            .vault
            .as_mut()
            .ok_or_else(|| Error::Locked.to_string())?;
        let mut options = vault.generator_options().map_err(|e| e.to_string())?;
        match change {
            GeneratorChange::Length(n) => options.length = n,
            GeneratorChange::Lowercase(on) => options.lowercase = on,
            GeneratorChange::Uppercase(on) => options.uppercase = on,
            GeneratorChange::Digits(on) => options.digits = on,
            GeneratorChange::Symbols(on) => options.symbols = on,
            GeneratorChange::AvoidLookalikes(on) => options.avoid_lookalikes = on,
        }
        vault
            .set_generator_options(options)
            .map_err(|e| e.to_string())
    }

    /// An Edit page opens.
    pub fn begin_edit(&mut self, account: Option<AccountId>) {
        self.edit = (!self.is_locked()).then(|| EditSession::new(account));
    }

    pub fn generate(&mut self) -> Result<SecretBuf, String> {
        let mut edit = self.edit.ok_or(ERR_NOT_EDITING)?;
        let options = self.generator_options().ok_or(ERR_NOT_EDITING)?;
        let value = options
            .generate()
            .map_err(|e| failure("generating a password", &e))?;
        edit.generated = true;
        self.edit = Some(edit);
        Ok(value)
    }

    /// Whether Copy new must first ask to discard an earlier session's password.
    pub fn copy_new_asks(&self, field: &[u8]) -> bool {
        let Some(edit) = self.edit else {
            return false;
        };
        edit.from_earlier
            && !field.is_empty()
            && match self.read_pending() {
                Ok(Some(pending)) => pending.password.as_slice() != field,
                Ok(None) => false,
                // It can't be compared, so ask.
                Err(_) => true,
            }
    }

    /// Records that the user confirmed replacing an earlier session's pending
    /// password during `asked`.
    pub fn confirm_replace_earlier(&mut self, asked: Generation) {
        if self.still_unlocked_since(asked)
            && let Some(edit) = self.edit.as_mut()
        {
            edit.replace_earlier_confirmed = true;
        }
    }

    /// Seals the value as pending and only then writes the clipboard. If either
    /// fails, what was pending before is pending afterwards.
    pub fn copy_new(
        &mut self,
        platform: &dyn Platform,
        fields: EditFields<'_>,
        value: &[u8],
    ) -> CopyOutcome {
        let Some(mut edit) = self.edit else {
            return failed(ERR_NOT_EDITING);
        };
        if value.is_empty() {
            if !edit.restored {
                return failed(ERR_NOTHING_TO_COPY);
            }
            let outcome = self.copy_pending(platform);
            if matches!(outcome, CopyOutcome::Copied { .. }) {
                edit.discard_confirmed = false;
                edit.leave_confirmed = false;
                self.edit = Some(edit);
            }
            return outcome;
        }
        if !edit.owns_pending {
            match self.read_pending() {
                Ok(None) => {}
                Ok(Some(_)) => return failed(ERR_EARLIER_UNSAVED),
                Err(e) => return failed(failure("reading the unsaved password", &e)),
            }
        }
        if self.copy_new_asks(value) && !edit.replace_earlier_confirmed {
            return failed(ERR_CONFIRM_FIRST);
        }
        let Some(vault) = self.vault.as_mut() else {
            return CopyOutcome::NoVault;
        };
        let draft = PendingDraft {
            target: edit
                .account
                .map_or(PendingTarget::New, PendingTarget::Existing),
            platform: fields.platform,
            email: fields.email,
            username: fields.username,
            password: value,
        };
        let replaced = match vault.set_pending_password(draft) {
            Ok(replaced) => replaced,
            Err(e) => return failed(failure("keeping the copied password", &e)),
        };
        if let Err(message) = platform.copy_value("password", value) {
            observe::emit(|| Event::Failed {
                during: "copying to the clipboard",
                error: message,
            });
            if let Err(e) = vault.undo_pending_password(replaced) {
                report_failure("undoing the unsaved password", &e);
                // What stays sealed is this page's to resolve.
                edit.owns_pending = true;
                edit.from_earlier = false;
                edit.restored = false;
                edit.discard_confirmed = false;
                edit.replace_earlier_confirmed = false;
                edit.leave_confirmed = false;
                self.edit = Some(edit);
            }
            return failed(message);
        }
        edit.owns_pending = true;
        edit.from_earlier = false;
        edit.restored = false;
        edit.discard_confirmed = false;
        edit.replace_earlier_confirmed = false;
        edit.leave_confirmed = false;
        self.edit = Some(edit);
        self.after_unsealed_copy(platform, COPIED_NEW)
    }

    /// Copies the saved password of the account being edited, undisplayed.
    pub fn copy_current(&mut self, platform: &dyn Platform) -> CopyOutcome {
        let Some(account) = self.edit.and_then(|edit| edit.account) else {
            return failed(ERR_NOT_EDITING);
        };
        match self.copy_field(platform, &account, CopyKind::Password) {
            CopyOutcome::Copied { .. } => CopyOutcome::Copied {
                status: copied_what_status(COPIED_CURRENT, self.clipboard_clear_secs()),
            },
            other => other,
        }
    }

    /// Copy on Unsaved password. It resolves nothing.
    pub fn copy_pending(&mut self, platform: &dyn Platform) -> CopyOutcome {
        let pending = match self.read_pending() {
            Ok(Some(pending)) => pending,
            Ok(None) => return failed(ERR_NOTHING_PENDING),
            Err(e) => return failed(failure("reading the unsaved password", &e)),
        };
        if let Err(message) = platform.copy_value("password", pending.password.as_slice()) {
            observe::emit(|| Event::Failed {
                during: "copying to the clipboard",
                error: message,
            });
            return failed(message);
        }
        self.after_unsealed_copy(platform, COPIED_NEW)
    }

    fn clipboard_clear_secs(&self) -> u32 {
        self.settings().map_or(0, |s| s.clipboard_clear_secs)
    }

    /// The timers of a copy that didn't come from the plaintext cache.
    fn after_unsealed_copy(&mut self, platform: &dyn Platform, what: &str) -> CopyOutcome {
        self.clip_pending = true;
        let clear_secs = self.clipboard_clear_secs();
        Self::arm_copy_timers(platform, clear_secs);
        CopyOutcome::Copied {
            status: copied_what_status(what, clear_secs),
        }
    }

    fn read_pending(&self) -> CoreResult<Option<Pending>> {
        self.vault.as_ref().ok_or(Error::Locked)?.pending_password()
    }

    /// The next question to ask before saving `field`, if any. Ask it, then
    /// [`Self::confirm_save`], then call this again.
    pub fn save_question(&self, field: &[u8]) -> Result<Option<SaveQuestion>, String> {
        self.edit.map_or(Ok(None), |edit| {
            self.question(edit, field)
                .map_err(|e| failure("reading the unsaved password", &e))
        })
    }

    fn question(&self, edit: EditSession, field: &[u8]) -> CoreResult<Option<SaveQuestion>> {
        let saves_pending = edit.restored && field.is_empty();
        if edit.owns_pending && !edit.discard_confirmed && !saves_pending {
            // This compares with what was copied, not one account with another.
            let differs = self
                .read_pending()?
                .is_some_and(|pending| pending.password.as_slice() != field);
            if differs {
                return Ok(Some(SaveQuestion::DiscardCopied));
            }
        }
        let replaces = edit.account.is_some() && !field.is_empty();
        if replaces && edit.generated && !edit.replace_confirmed {
            return Ok(Some(SaveQuestion::ReplacePassword));
        }
        Ok(None)
    }

    pub fn confirm_save(&mut self, question: SaveQuestion) {
        if let Some(edit) = self.edit.as_mut() {
            match question {
                SaveQuestion::DiscardCopied => edit.discard_confirmed = true,
                SaveQuestion::ReplacePassword => edit.replace_confirmed = true,
            }
        }
    }

    /// Saves through the open Edit page's rules. Refuses what wasn't confirmed.
    pub(super) fn save_checked(
        &mut self,
        account: Option<AccountId>,
        draft: AccountDraft<'_>,
        rename: Rename,
    ) -> CoreResult<()> {
        if self.edit.is_some_and(|edit| edit.account != account) {
            return Err(Error::Invalid(ERR_NOT_EDITING));
        }
        let edit = self.edit;
        let field = draft.password.unwrap_or_default();
        let mut copied = None;
        if let Some(edit) = edit {
            if self.question(edit, field)?.is_some() {
                return Err(Error::Invalid(ERR_CONFIRM_FIRST));
            }
            if edit.restored && field.is_empty() {
                copied = self.read_pending()?;
            }
        }
        let clears = edit.is_some_and(|edit| edit.owns_pending);
        let vault = self.vault.as_mut().ok_or(Error::Locked)?;
        let draft = AccountDraft {
            password: copied
                .as_ref()
                .map_or(draft.password, |pending| Some(pending.password.as_slice())),
            ..draft
        };
        Self::write_account(vault, account, draft, rename, clears)?;
        if edit.is_some() {
            self.edit = None;
        }
        Ok(())
    }

    fn write_account(
        vault: &mut Vault,
        account: Option<AccountId>,
        draft: AccountDraft<'_>,
        rename: Rename,
        clears_pending: bool,
    ) -> CoreResult<()> {
        match (account, clears_pending) {
            (None, false) => vault.add_account(draft).map(drop),
            (None, true) => vault.add_account_clearing_pending(draft).map(drop),
            (Some(id), false) => vault.update_account(&id, draft, rename),
            (Some(id), true) => vault.update_account_clearing_pending(&id, draft, rename),
        }
    }

    /// Whether Cancel, Esc and Open existing must ask "Discard the copied password?".
    pub fn leave_asks(&self) -> bool {
        self.edit.is_some_and(|edit| edit.owns_pending)
    }

    /// Records that the user confirmed discarding the copied password when
    /// leaving the Edit page during `asked`.
    pub fn confirm_leave_edit(&mut self, asked: Generation) {
        if self.still_unlocked_since(asked)
            && let Some(edit) = self.edit.as_mut()
        {
            edit.leave_confirmed = true;
        }
    }

    /// Closes the Edit page, discarding what it copied. When [`Self::leave_asks`]
    /// is true, [`Self::confirm_leave_edit`] must have been called during `asked`.
    pub fn leave_edit(&mut self, asked: Generation) -> Result<(), String> {
        if !self.still_unlocked_since(asked) {
            return Err(ERR_OUT_OF_DATE.to_owned());
        }
        if self.leave_asks() {
            if !self.edit.is_some_and(|edit| edit.leave_confirmed) {
                return Err(ERR_CONFIRM_FIRST.to_owned());
            }
            self.vault
                .as_mut()
                .ok_or(ERR_NOT_EDITING)?
                .discard_pending_password()
                .map_err(|e| failure("discarding the copied password", &e))?;
        }
        self.edit = None;
        Ok(())
    }

    /// Where the main window goes once unlocked.
    pub fn page_after_unlock(&self) -> Page {
        if self.pending_offer().is_some() {
            Page::PendingPassword
        } else {
            Page::List
        }
    }

    /// What Unsaved password shows. An existing account is named as it is now.
    pub fn pending_offer(&self) -> Option<PendingOffer> {
        if self.is_locked() {
            return None;
        }
        let mut pending = match self.read_pending() {
            Ok(pending) => pending?,
            Err(e) => {
                report_failure("reading the unsaved password", &e);
                return None;
            }
        };
        let mut existing = None;
        if let PendingTarget::Existing(id) = pending.target
            && let Some(account) = self.account(&id)
            && !account.damaged
        {
            existing = Some(id);
            pending.platform = account.platform.clone();
            pending.email = account.email.clone();
            pending.username = account.username.clone();
        }
        Some(PendingOffer {
            existing,
            platform: pending.platform,
            email: pending.email,
            username: pending.username,
        })
    }

    /// Save on Unsaved password for a new or since-deleted account: the New
    /// account page, to be filled with what is returned. The password isn't.
    pub fn begin_edit_pending(&mut self) -> Result<PendingOffer, String> {
        let offer = self
            .pending_offer()
            .filter(|offer| offer.existing.is_none())
            .ok_or(ERR_NOTHING_PENDING)?;
        self.edit = Some(EditSession {
            owns_pending: true,
            restored: true,
            from_earlier: true,
            ..EditSession::new(None)
        });
        Ok(offer)
    }

    /// Save on Unsaved password for an existing account. `asked` is the
    /// generation in which the confirmation was asked, and `expected` is the
    /// account shown by the offer.
    pub fn save_pending(&mut self, asked: Generation, expected: AccountId) -> Result<(), String> {
        if !self.still_unlocked_since(asked) {
            return Err(ERR_OUT_OF_DATE.to_owned());
        }
        if self.edit.is_some() {
            return Err(ERR_NOT_EDITING.to_owned());
        }
        let pending = self
            .read_pending()
            .map_err(|e| failure("reading the unsaved password", &e))?
            .ok_or(ERR_NOTHING_PENDING)?;
        if pending.target != PendingTarget::Existing(expected) {
            return Err(ERR_OUT_OF_DATE.to_owned());
        }
        self.vault
            .as_mut()
            .ok_or(ERR_OUT_OF_DATE)?
            .save_pending_password()
            .map_err(|e| failure("saving the unsaved password", &e))
    }

    /// Discard on Unsaved password, confirmed during `asked`.
    pub fn discard_pending(&mut self, asked: Generation) -> Result<(), String> {
        if !self.still_unlocked_since(asked) {
            return Err(ERR_OUT_OF_DATE.to_owned());
        }
        if self.edit.is_some() {
            return Err(ERR_NOT_EDITING.to_owned());
        }
        self.vault
            .as_mut()
            .ok_or(ERR_OUT_OF_DATE)?
            .discard_pending_password()
            .map_err(|e| failure("discarding the unsaved password", &e))
    }
}
