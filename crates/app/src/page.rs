//! Page identity and navigation rules shared by every front end.

use apocra::AccountId;

/// Which section of Settings is currently shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Security,
    Appearance,
}

impl SettingsSection {
    pub fn name(self) -> &'static str {
        match self {
            SettingsSection::General => "general",
            SettingsSection::Security => "security",
            SettingsSection::Appearance => "appearance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SettingsSection::General => "General",
            SettingsSection::Security => "Security",
            SettingsSection::Appearance => "Appearance",
        }
    }
}

/// Which screen a window is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Setup,
    Unlock,
    List,
    /// `None` is a new account.
    Edit(Option<AccountId>),
    Tags,
    Settings(SettingsSection),
    Import,
    ChangeMaster,
    /// Shown at startup when the vault file is invalid or from a newer version.
    Invalid {
        newer: bool,
    },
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
            Page::Tags => "tags",
            Page::Settings(section) => match section {
                SettingsSection::General => "settings (general)",
                SettingsSection::Security => "settings (security)",
                SettingsSection::Appearance => "settings (appearance)",
            },
            Page::Import => "import",
            Page::ChangeMaster => "change master password",
            Page::Invalid { newer: true } => "newer vault",
            Page::Invalid { newer: false } => "invalid vault",
        }
    }

    /// Fixed label for the page's primary (`ID_OK`) button in the log.
    pub fn ok_button_label(self) -> &'static str {
        match self {
            Page::Setup => "Create vault",
            Page::Unlock => "Unlock",
            Page::Edit(_) => "Save",
            Page::Import => "Import",
            Page::ChangeMaster => "Change password",
            Page::List | Page::Tags | Page::Settings(_) | Page::Invalid { .. } => "Enter",
        }
    }

    /// Decides what navigating back does from this page.
    pub fn back(self, is_popup: bool, has_search: bool) -> BackAction {
        match self {
            Page::Edit(_) | Page::Tags | Page::Settings(_) => BackAction::Goto(Page::List),
            Page::Import => BackAction::Goto(Page::Settings(SettingsSection::General)),
            Page::ChangeMaster => BackAction::Goto(Page::Settings(SettingsSection::Security)),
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
