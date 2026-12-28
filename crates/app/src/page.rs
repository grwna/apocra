//! Page identity and navigation rules shared by every front end.

use apocra::{AccountId, SecretId};

/// Which tab of the list screen is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListTab {
    #[default]
    Accounts,
    Secrets,
}

/// Which section of Settings is currently shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Security,
    Appearance,
    /// Profiles mode only.
    Profile,
}

impl SettingsSection {
    pub fn name(self) -> &'static str {
        match self {
            SettingsSection::General => "general",
            SettingsSection::Security => "security",
            SettingsSection::Appearance => "appearance",
            SettingsSection::Profile => "profile",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SettingsSection::General => "General",
            SettingsSection::Security => "Security",
            SettingsSection::Appearance => "Appearance",
            SettingsSection::Profile => "Profile",
        }
    }
}

/// Which screen a window is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Setup,
    /// `replacing` is Start fresh on an invalid profile.
    AddProfile {
        replacing: bool,
    },
    RemoveProfile,
    DeleteProfile,
    Unlock,
    List,
    /// `None` is a new account.
    Edit(Option<AccountId>),
    /// `None` is a new secret entry.
    EditSecret(Option<SecretId>),
    Tags,
    /// After unlock, while a copied new password is unsaved. Left only by Save
    /// or Discard.
    PendingPassword,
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
            Page::AddProfile { replacing: false } => "add profile",
            Page::AddProfile { replacing: true } => "replace invalid profile",
            Page::RemoveProfile => "remove profile",
            Page::DeleteProfile => "delete profile",
            Page::Unlock => "unlock",
            Page::List => "account list",
            Page::Edit(None) => "new account",
            Page::Edit(Some(_)) => "edit account",
            Page::EditSecret(None) => "new secret",
            Page::EditSecret(Some(_)) => "edit secret",
            Page::Tags => "tags",
            Page::PendingPassword => "unsaved password",
            Page::Settings(section) => match section {
                SettingsSection::General => "settings (general)",
                SettingsSection::Security => "settings (security)",
                SettingsSection::Appearance => "settings (appearance)",
                SettingsSection::Profile => "settings (profile)",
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
            Page::AddProfile { .. } => "Create profile",
            Page::RemoveProfile => "Remove profile",
            Page::DeleteProfile => "Delete profile",
            Page::Unlock => "Unlock",
            Page::Edit(_) | Page::EditSecret(_) => "Save",
            Page::Import => "Import",
            Page::ChangeMaster => "Change password",
            Page::List
            | Page::Tags
            | Page::PendingPassword
            | Page::Settings(_)
            | Page::Invalid { .. } => "Enter",
        }
    }

    /// Decides what navigating back does from this page.
    pub fn back(self, is_popup: bool, has_search: bool) -> BackAction {
        match self {
            Page::Edit(_) | Page::EditSecret(_) | Page::Tags | Page::Settings(_) => {
                BackAction::Goto(Page::List)
            }
            Page::Import => BackAction::Goto(Page::Settings(SettingsSection::General)),
            Page::ChangeMaster => BackAction::Goto(Page::Settings(SettingsSection::Security)),
            Page::AddProfile { replacing: true } => {
                BackAction::Goto(Page::Invalid { newer: false })
            }
            Page::AddProfile { replacing: false } | Page::RemoveProfile => {
                BackAction::Goto(Page::Unlock)
            }
            Page::DeleteProfile => BackAction::Goto(Page::Settings(SettingsSection::Profile)),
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
