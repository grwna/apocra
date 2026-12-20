//! Account list filtering and fixed UI/log labels.

use apocra::{Account, AccountId, Filter};

pub const COPY_LABEL: &str = "Copy";
pub const COPIED_LABEL: &str = "Copied";
pub const COPY_EMAIL_LABEL: &str = "Copy email";
pub const COPY_USERNAME_LABEL: &str = "Copy username";
pub const EDIT_LABEL: &str = "Edit";
pub const DELETE_LABEL: &str = "Delete";

pub const BTN_BACK: &str = "Back";
pub const BTN_ADD: &str = "Add account";
pub const BTN_TAGS: &str = "Tags";
pub const BTN_FILTER: &str = "Filter";
pub const BTN_SETTINGS: &str = "Settings";
pub const BTN_LOCK: &str = "Lock";
pub const BTN_OPEN: &str = "Open window";
pub const BTN_QUIT: &str = "Quit";
pub const BTN_CHANGE_MASTER: &str = "Change master password";
pub const BTN_IMPORT_CSV: &str = "Import from CSV";
pub const BTN_CHOOSE_FILE: &str = "Choose file";
pub const BTN_IMPORT: &str = "Import";
pub const BTN_DELETE_FILE: &str = "Delete the file";
pub const BTN_KEEP_FILE: &str = "Keep";
pub const BTN_START_FRESH: &str = "Start fresh";
pub const BTN_LEAVE: &str = "Leave";
pub const BTN_OPEN_EXISTING: &str = "Open existing";
pub const BTN_UNKNOWN: &str = "unknown button";
pub const BTN_SHOW_HIDE: &str = "Show/Hide";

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

/// Case-insensitive substring match against platform, email and username.
pub fn filter_accounts(accounts: &[Account], query: &str) -> Vec<AccountId> {
    let filter = Filter {
        text: query.to_owned(),
        ..Filter::default()
    };
    filter_accounts_with(accounts, &filter)
}

/// Filters accounts using a combined search and facet [`Filter`].
pub fn filter_accounts_with(accounts: &[Account], filter: &Filter) -> Vec<AccountId> {
    accounts
        .iter()
        .filter(|a| filter.matches(a))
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
