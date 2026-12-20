//! Page identity and navigation rules shared by every front end.

use latchkey::AccountId;

/// Which screen a window is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Setup,
    Unlock,
    List,
    /// `None` is a new account.
    Edit(Option<AccountId>),
    Settings,
    ChangeMaster,
}

/// What the Back action (Esc or Cancel/Done) should do on a given page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackAction {
    Goto(Page),
    HidePopup,
    ClearSearch,
    None,
}

impl Page {
    /// Fixed name for the observability log.
    pub fn name(self) -> &'static str {
        match self {
            Page::Setup => "setup",
            Page::Unlock => "unlock",
            Page::List => "account list",
            Page::Edit(None) => "new account",
            Page::Edit(Some(_)) => "edit account",
            Page::Settings => "settings",
            Page::ChangeMaster => "change master password",
        }
    }

    /// Fixed label for the page's primary (`ID_OK`) button in the log.
    pub fn ok_button_label(self) -> &'static str {
        match self {
            Page::Setup => "Create vault",
            Page::Unlock => "Unlock",
            Page::Edit(_) => "Save",
            Page::ChangeMaster => "Change password",
            Page::List | Page::Settings => "Enter",
        }
    }

    /// Decides what navigating back does from this page.
    pub fn back(self, is_popup: bool, has_search: bool) -> BackAction {
        match self {
            Page::Edit(_) | Page::Settings => BackAction::Goto(Page::List),
            Page::ChangeMaster => BackAction::Goto(Page::Settings),
            _ if is_popup => BackAction::HidePopup,
            Page::List if has_search => BackAction::ClearSearch,
            _ => BackAction::None,
        }
    }

    /// The page the main window opens on at startup.
    pub fn initial(has_vault: bool) -> Self {
        if has_vault { Page::Unlock } else { Page::Setup }
    }
}
