//! Shared validation helpers and user-facing status/error messages.

pub const ERR_ENTER_MASTER: &str = "Enter your master password.";
pub const MSG_UNLOCKING: &str = "Unlocking...";
pub const ERR_PASSWORDS_MISMATCH: &str = "The passwords don't match.";
pub const MSG_MASTER_CHANGED: &str = "Master password changed.";
pub const ERR_WRONG_CURRENT_MASTER: &str = "The current master password is wrong.";

/// Checks that two newly entered master password buffers match.
pub fn check_passwords_match(new: &[u8], confirm: &[u8]) -> Result<(), &'static str> {
    if new != confirm {
        Err(ERR_PASSWORDS_MISMATCH)
    } else {
        Ok(())
    }
}

/// Status line shown after copying a password to the clipboard.
pub fn copied_status(clipboard_clear_secs: u32) -> String {
    if clipboard_clear_secs > 0 {
        format!("Password copied. Clipboard clears in {clipboard_clear_secs} s.")
    } else {
        "Password copied.".to_owned()
    }
}

/// Confirmation prompt shown before deleting an account.
pub fn delete_confirm_message(account_name: &str) -> String {
    format!("Delete \"{account_name}\"?\n\nIts password cannot be recovered.")
}
