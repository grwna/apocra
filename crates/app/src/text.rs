//! Shared validation helpers and user-facing status/error messages.

pub const ERR_ENTER_MASTER: &str = "Enter your master password.";
pub const MSG_UNLOCKING: &str = "Unlocking...";
pub const ERR_PASSWORDS_MISMATCH: &str = "The passwords don't match.";
pub const MSG_MASTER_CHANGED: &str = "Master password changed.";
pub const ERR_WRONG_CURRENT_MASTER: &str = "The current master password is wrong.";

pub const COPIED_NEW: &str = "New password";
pub const COPIED_CURRENT: &str = "Current password";
pub const ERR_NOT_EDITING: &str = "Open the account again to do that.";
pub const ERR_NOTHING_TO_COPY: &str = "Generate or type a new password first.";
pub const ERR_NOTHING_PENDING: &str = "There is no unsaved password.";
pub const ERR_EARLIER_UNSAVED: &str = "An earlier copied password is still unsaved, so nothing was copied. Lock and unlock to save or discard it.";
pub const ERR_CONFIRM_FIRST: &str = "This has to be confirmed first. Nothing was saved.";
pub const ERR_OUT_OF_DATE: &str = "Apocra locked meanwhile, so nothing was changed.";

/// Checks that two newly entered master password buffers match.
pub fn check_passwords_match(new: &[u8], confirm: &[u8]) -> Result<(), &'static str> {
    if new != confirm {
        Err(ERR_PASSWORDS_MISMATCH)
    } else {
        Ok(())
    }
}

/// Status line shown after copying a value to the clipboard.
pub fn copied_status(clipboard_clear_secs: u32) -> String {
    copied_what_status("Password", clipboard_clear_secs)
}

/// Status line shown after copying a named account value.
pub fn copied_what_status(what: &str, clipboard_clear_secs: u32) -> String {
    if clipboard_clear_secs > 0 {
        format!("{what} copied. Clipboard clears in {clipboard_clear_secs} s.")
    } else {
        format!("{what} copied.")
    }
}

/// Confirmation prompt shown before deleting an account.
pub fn delete_confirm_message(account_name: &str) -> String {
    format!("Delete \"{account_name}\"? Its password cannot be recovered.")
}

/// Confirmation prompt shown before deleting a secret entry.
pub fn delete_secret_confirm_message(secret_name: &str) -> String {
    format!("Delete \"{secret_name}\"? Its value cannot be recovered.")
}

pub const ERR_PROFILE_CHANGED: &str = "The profile changed, so nothing was done. Try again.";
pub const ERR_PROFILE_NAME_MISMATCH: &str =
    "That doesn't match the profile's name. Nothing was removed.";
pub const ERR_DELETE_WRONG_MASTER: &str = "Wrong master password. Nothing was deleted.";
pub const MSG_PROFILE_DELETED: &str = "Profile deleted.";
pub const MSG_DELETE_FILES_REMAIN: &str =
    "Profile deleted, but some files remain. They will be erased at the next start.";
pub const MSG_PROFILE_REMOVED: &str = "Profile moved aside, not erased.";
pub const MSG_PROFILE_RENAMED: &str = "Profile renamed.";
pub const WARN_NOT_SET_ASIDE: &str =
    "Profile created, but the invalid one couldn't be set aside, so both are listed.";

/// Shown on the lock screen when a profile's file can't be opened. The cause is
/// in the debug log: SQLite's own text is long and holds a path.
pub const ERR_CANNOT_OPEN_PROFILE: &str = "Could not open this profile. Another program may be \
     using it, or access was denied. Press Unlock to try again.";

/// The longest word that fits across a panel in the widest letters.
const LONGEST_WORD: usize = 22;

/// Static controls wrap only at spaces, so a long name would run off its panel.
/// Breaks long words without dropping any of their characters.
pub fn break_long_words(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 2);
    let mut run = 0;
    for c in name.chars() {
        if c.is_whitespace() {
            run = 0;
        } else {
            if run == LONGEST_WORD {
                out.push('\n');
                run = 0;
            }
            run += 1;
        }
        out.push(c);
    }
    out
}

pub fn could_not_delete(error: &apocra::Error) -> String {
    format!("Could not delete the profile. {error}")
}

pub fn could_not_remove(error: &apocra::Error) -> String {
    format!("Could not remove the profile. {error}")
}

/// Confirmation prompt shown before deleting a profile.
pub fn delete_profile_confirm_message(name: &str) -> String {
    format!(
        "Delete profile \"{name}\" permanently? All its accounts and secrets will be erased. This can't be undone."
    )
}
