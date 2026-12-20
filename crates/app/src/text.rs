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
