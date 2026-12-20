//! Account list filtering and fixed UI/log labels.

use latchkey::{Account, AccountId};

pub const COPY_LABEL: &str = "Get PW";
pub const COPIED_LABEL: &str = "Copied";
pub const EDIT_LABEL: &str = "Edit";
pub const DELETE_LABEL: &str = "Delete";

pub const BTN_BACK: &str = "Back";
pub const BTN_ADD: &str = "Add account";
pub const BTN_SETTINGS: &str = "Settings";
pub const BTN_LOCK: &str = "Lock";
pub const BTN_OPEN: &str = "Open window";
pub const BTN_QUIT: &str = "Quit";
pub const BTN_CHANGE_MASTER: &str = "Change master password";
pub const BTN_SHOW_HIDE: &str = "Show/Hide";
pub const BTN_UNKNOWN: &str = "unknown button";

/// Actions exposed on each account row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowButton {
    Copy,
    Edit,
    Delete,
}

impl RowButton {
    /// Fixed label for the observability log.
    pub fn label(self) -> &'static str {
        match self {
            RowButton::Copy => COPY_LABEL,
            RowButton::Edit => EDIT_LABEL,
            RowButton::Delete => DELETE_LABEL,
        }
    }
}

/// Case-insensitive substring match against account name and username.
pub fn filter_accounts(accounts: &[Account], query: &str) -> Vec<AccountId> {
    let query = query.trim().to_lowercase();
    accounts
        .iter()
        .filter(|a| {
            query.is_empty()
                || a.name.to_lowercase().contains(&query)
                || a.username.to_lowercase().contains(&query)
        })
        .map(|a| a.id)
        .collect()
}

/// Message shown when the filtered account list is empty.
pub fn empty_list_message(has_any_accounts: bool) -> &'static str {
    if has_any_accounts {
        "No matching accounts."
    } else {
        "No accounts yet."
    }
}
