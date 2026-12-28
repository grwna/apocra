//! What each page contains, how it is laid out, and what its buttons do.

use super::app::{
    ImportPhase, LOCK_SHIELD_MAIN_PX, LOCK_SHIELD_POPUP_PX, ListTab, Page, SettingsSection,
    Surface, app, confirm_modal,
};
use super::filter_popup::{self, FilterKind};
use super::generator_popup;
use super::kit::*;
use super::list;
use super::profiles;
use super::startup;
use super::suggest;
use apocra::observe::{self, AccountRef, Event};
use apocra::query::normalise;
use apocra::vault::{Field, Rename, Scope};
use apocra::{
    AccountDraft, AccountId, CloseAction, Error, MAX_IMPORT_BYTES, SecretBuf, SecretDraft,
    SecretId, SecretLevel, ThemeChoice,
};
use apocra_app::CopyKind;
use apocra_app::filter::{
    BTN_ADD, BTN_ADD_SECRET, BTN_BACK, BTN_CHANGE_MASTER, BTN_CHOOSE_FILE, BTN_DELETE_FILE,
    BTN_FILTER, BTN_HIDE, BTN_IMPORT, BTN_IMPORT_CSV, BTN_KEEP_FILE, BTN_LEAVE, BTN_LOCK, BTN_OPEN,
    BTN_OPEN_EXISTING, BTN_QUIT, BTN_SETTINGS, BTN_SHOW, BTN_SHOW_HIDE, BTN_START_FRESH,
    BTN_TAB_ACCOUNTS, BTN_TAB_SECRETS, BTN_TAGS, BTN_UNKNOWN, COPY_EMAIL_LABEL,
    COPY_USERNAME_LABEL, RowButton,
};
use apocra_app::filter::{
    BTN_ADD_PROFILE, BTN_DELETE_PROFILE, BTN_PROFILE, BTN_REMOVE_PROFILE, BTN_RENAME_PROFILE,
};
use apocra_app::filter::{BTN_COMPACT_ROWS, BTN_OS_LOCK, BTN_STARTUP, BTN_STARTUP_SETTINGS};
use apocra_app::presets::{CACHE_PRESETS, CLIP_PRESETS, LOCK_PRESETS, custom_seconds_label};
use apocra_app::startup::StartupState;
use apocra_app::text::{
    MSG_MASTER_CHANGED, break_long_words, delete_confirm_message, delete_secret_confirm_message,
};
use apocra_app::{
    BackAction, EditFields, PendingOffer, ProfileStatus, SaveQuestion, SettingChange, UiPrefChange,
};
use std::io::Read;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{
    HFONT, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// Enter and Esc arrive from IsDialogMessage as IDOK and IDCANCEL, so a page's
// main action uses IDOK and is triggered by both its button and the Enter key.
pub const ID_OK: i32 = IDOK;
pub const ID_BACK: i32 = IDCANCEL;
pub const ID_TITLE: i32 = 10;
pub const ID_HINT: i32 = 11;
pub const ID_ERROR: i32 = 12;
pub const ID_STATUS: i32 = 13;
pub const ID_MASTER: i32 = 20;
pub const ID_CONFIRM: i32 = 21;
pub const ID_CURRENT: i32 = 22;
pub const ID_SEARCH: i32 = 30;
pub const ID_ADD: i32 = 31;
pub const ID_SETTINGS: i32 = 32;
pub const ID_LOCK: i32 = 33;
pub const ID_OPEN: i32 = 34;
pub const ID_QUIT: i32 = 35;
pub const ID_CHANGE_MASTER: i32 = 36;
pub const ID_FILTER: i32 = 37;
pub const ID_TAGS: i32 = 38;
pub const ID_PLATFORM: i32 = 40;
pub const ID_USER: i32 = 41;
pub const ID_PASS: i32 = 42;
pub const ID_SHOW: i32 = 43;
pub const ID_EMAIL: i32 = 44;
pub const ID_TAG_PICK: i32 = 45;
pub const ID_TAG_NEW: i32 = 46;
pub const ID_TAG_ADD: i32 = 47;
pub const ID_OPEN_EXISTING: i32 = 48;
pub const ID_CACHE: i32 = 50;
pub const ID_AUTOLOCK: i32 = 51;
pub const ID_CLIPCLEAR: i32 = 52;
pub const ID_LIST: i32 = 60;
pub const ID_SUGGEST: i32 = 61;
const ID_LABEL_BASE: i32 = 70;
pub const ID_FILTER_PLATFORM: i32 = 80;
pub const ID_FILTER_EMAIL: i32 = 81;
pub const ID_FILTER_TAGS: i32 = 82;
pub const ID_FILTER_CLEAR: i32 = 83;
pub const ID_START_FRESH: i32 = 90;
pub const ID_LEAVE: i32 = 91;
pub const ID_TAGS_LIST: i32 = 100;
pub const ID_TAG_NAME: i32 = 101;
pub const ID_TAG_SAVE: i32 = 102;
pub const ID_TAG_DELETE: i32 = 103;

// Profiles plan owns control IDs 120-126.
pub const ID_PROFILE_PICKER: i32 = 120;
pub const ID_PROFILE_ADD: i32 = 121;
pub const ID_PROFILE_REMOVE: i32 = 122;
pub const ID_PROFILE_NAME: i32 = 123;
pub const ID_NAV_PROFILE: i32 = 124;
pub const ID_PROFILE_RENAME: i32 = 125;
pub const ID_PROFILE_DELETE: i32 = 126;

// Restyle plan owns control IDs 160-175.
pub const ID_NAV_GENERAL: i32 = 160;
pub const ID_NAV_SECURITY: i32 = 161;
pub const ID_NAV_APPEARANCE: i32 = 162;
pub const ID_THEME_SYSTEM: i32 = 163;
pub const ID_THEME_LIGHT: i32 = 164;
pub const ID_THEME_DARK: i32 = 165;
pub const ID_CLOSE_TRAY: i32 = 166;
pub const ID_CLOSE_QUIT: i32 = 167;

// New settings plan owns control IDs 176-190.
pub const ID_OS_LOCK: i32 = 176;
pub const ID_STARTUP: i32 = 177;
pub const ID_COMPACT: i32 = 178;
pub const ID_STARTUP_LINK: i32 = 179;

// CSV import plan owns control IDs 206-212.
pub const ID_IMPORT_CSV: i32 = 206;
pub const ID_IMPORT_CHOOSE: i32 = 207;
pub const ID_IMPORT_LIST: i32 = 208;
pub const ID_IMPORT_CONFIRM: i32 = 209;
pub const ID_IMPORT_DELETE: i32 = 210;
pub const ID_IMPORT_KEEP: i32 = 211;
pub const ID_IMPORT_DETAIL: i32 = 212;
pub const ID_IMPORT_CODE: i32 = 213;
pub const ID_IMPORT_WARN: i32 = 214;

// Password generator IDs (191-199, 215, 225-226).
pub const ID_GEN: i32 = 191;
pub const ID_GEN_OPTS: i32 = 192;
pub const ID_COPY_NEW: i32 = 199;
pub const ID_COPY_CURRENT: i32 = 215;

// Secrets plan owns control IDs 217-224.
pub const ID_TAB_ACCOUNTS: i32 = 217;
pub const ID_TAB_SECRETS: i32 = 218;
pub const ID_SECRET_NAME: i32 = 219;
pub const ID_SECRET_KEY: i32 = 220;
pub const ID_SECRET_VALUE: i32 = 221;
pub const ID_SECRET_VISIBLE: i32 = 222;
pub const ID_SECRET_HIDDEN: i32 = 223;
pub const ID_SECRET_SECRET: i32 = 224;
pub const ID_PENDING_SAVE: i32 = 225;
pub const ID_PENDING_DISCARD: i32 = 226;

// Custom filter dropdown / required note IDs (230-239 claimed by UI polish plan).
pub const ID_REQUIRED_NOTE: i32 = 230;
pub const ID_TAGS_SEARCH: i32 = 233;

/// Secret inputs, wiped when their page goes away.
const SECRET_FIELDS: [i32; 5] = [ID_MASTER, ID_CONFIRM, ID_CURRENT, ID_PASS, ID_SECRET_VALUE];

const PASSWORD_MASK: usize = 0x2022; // •

const FIELD_HEIGHT: i32 = 34;
const BUTTON_HEIGHT: i32 = 34;
const NAV_WIDTH: i32 = 176;
const NAV_ITEM_HEIGHT: i32 = 48;
const TOGGLE_WIDTH: i32 = 48;
const TOGGLE_HEIGHT: i32 = 28;

const HINT_STARTUP: &str = "Opens hidden in the tray at sign-in.";
const HINT_STARTUP_DISABLED: &str = "Turned off in Windows Settings.";
const FILTER_PANEL_H: i32 = 52;
/// A little more than the core's limit, which then explains itself.
const PROFILE_NAME_LIMIT: usize = 64;
/// Monospace characters that fit across an auth panel.
const PATH_LINE_CHARS: usize = 44;

const HINT_SETUP: &str = "Choose a master password. It encrypts everything you store here. \
     If you forget it, your passwords cannot be recovered.";

impl Surface {
    fn font(&self, style: Style) -> HFONT {
        self.fonts.borrow().for_style(style)
    }

    fn label(&self, id: i32, text: &str, style: Style) -> HWND {
        let h = make(
            self.page_hwnd(),
            "STATIC",
            text,
            SS_LEFT | SS_NOPREFIX | WS_CLIPSIBLINGS,
            0,
            id,
        );
        style.apply(h);
        set_font(h, self.font(style));
        h
    }

    fn required_label(&self, id: i32, text: &str) -> HWND {
        let h = make(
            self.page_hwnd(),
            "STATIC",
            text,
            SS_OWNERDRAW | SS_NOPREFIX | WS_CLIPSIBLINGS,
            0,
            id,
        );
        Style::RequiredLabel.apply(h);
        set_font(h, self.font(Style::Body));
        h
    }

    fn button(&self, id: i32, text: &str, style: Style) -> HWND {
        let h = make(
            self.page_hwnd(),
            "BUTTON",
            text,
            BS_OWNERDRAW as u32 | WS_TABSTOP | WS_CLIPSIBLINGS,
            0,
            id,
        );
        style.apply(h);
        set_font(h, self.font(style));
        h
    }

    fn radio_segment(&self, id: i32, text: &str, active: bool, first_in_group: bool) -> HWND {
        // Manual radio button (not BS_AUTORADIOBUTTON) so focusing the control
        // never silently clicks it and overwrites the stored preference; we
        // update BM_SETCHECK explicitly on click.
        let mut flags = BS_RADIOBUTTON as u32 | BS_PUSHLIKE as u32 | WS_TABSTOP | WS_CLIPSIBLINGS;
        if first_in_group {
            flags |= WS_GROUP;
        }
        let h = make(self.page_hwnd(), "BUTTON", text, flags, 0, id);
        let style = if active {
            Style::SegmentActive
        } else {
            Style::Segment
        };
        style.apply(h);
        set_font(h, self.font(style));
        unsafe {
            SendMessageW(
                h,
                BM_SETCHECK,
                if active { BST_CHECKED } else { BST_UNCHECKED } as usize,
                0,
            );
        }
        h
    }

    /// A switch, drawn through NM_CUSTOMDRAW. It is a real checkbox because
    /// owner-drawn buttons don't keep a check state. `name` isn't drawn: it is
    /// what a screen reader calls it.
    fn toggle(&self, id: i32, name: &str, on: bool) -> HWND {
        let flags = BS_CHECKBOX as u32
            | BS_PUSHLIKE as u32
            | WS_TABSTOP
            // Ends a radio group before it, for the arrow keys.
            | WS_GROUP
            | WS_CLIPSIBLINGS;
        let h = make(self.page_hwnd(), "BUTTON", name, flags, 0, id);
        Style::Toggle.apply(h);
        set_font(h, self.font(Style::Toggle));
        set_checked(h, on);
        h
    }

    fn place_toggle(&self, id: i32, x: i32, row_y: i32, row_h: i32) {
        let d = |v| scale(v, self.dpi.get());
        let h = d(TOGGLE_HEIGHT);
        place(
            self.child(id),
            x,
            row_y + (row_h - h) / 2,
            d(TOGGLE_WIDTH),
            h,
        );
    }

    fn field(&self, id: i32, cue: &str, secret: bool) -> HWND {
        let mut style = ES_AUTOHSCROLL as u32 | WS_TABSTOP | WS_CLIPSIBLINGS;
        if secret {
            style |= ES_PASSWORD as u32;
        }
        let h = make(self.page_hwnd(), "EDIT", "", style, 0, id);
        Style::Field.apply(h);
        set_font(h, self.font(Style::Body));
        if secret {
            unsafe { SendMessageW(h, EM_SETPASSWORDCHAR, PASSWORD_MASK, 0) };
        }
        if !cue.is_empty() {
            unsafe { SendMessageW(h, EM_SETCUEBANNER, 1, wide(cue).as_ptr() as isize) };
        }
        subclass_ctrl_backspace(h);
        h
    }

    fn dropdown_combo(&self, id: i32) -> HWND {
        let h = make(
            self.page_hwnd(),
            "COMBOBOX",
            "",
            (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS | WS_TABSTOP as i32) as u32
                | WS_VSCROLL
                | WS_CLIPSIBLINGS,
            0,
            id,
        );
        set_font(h, self.font(Style::Body));
        app().theme.borrow().style_control(h, "DarkMode_CFD");
        subclass_combo(h);
        h
    }

    fn combo(&self, id: i32, presets: &[(u32, &str)], current: u32) {
        let h = self.dropdown_combo(id);
        let add = |value: u32, text: &str| unsafe {
            let at = SendMessageW(h, CB_ADDSTRING, 0, wide(text).as_ptr() as isize);
            SendMessageW(h, CB_SETITEMDATA, at as usize, value as isize);
            at
        };
        let mut selected = None;
        for (value, text) in presets {
            let at = add(*value, text);
            if *value == current {
                selected = Some(at);
            }
        }
        let selected = selected.unwrap_or_else(|| add(current, &custom_seconds_label(current)));
        unsafe { SendMessageW(h, CB_SETCURSEL, selected as usize, 0) };
    }

    fn combo_value(&self, id: i32) -> u32 {
        let h = dlg(self.page_hwnd(), id);
        unsafe {
            let at = SendMessageW(h, CB_GETCURSEL, 0, 0);
            SendMessageW(h, CB_GETITEMDATA, at as usize, 0) as u32
        }
    }

    pub fn child(&self, id: i32) -> HWND {
        dlg(self.page_hwnd(), id)
    }

    /// Shows an error (or, with `error: false`, a neutral message) on the page.
    pub fn set_message(&self, text: &str, error: bool) {
        let h = self.child(ID_ERROR);
        if !h.is_null() {
            let on_panel = matches!(
                self.page.get(),
                Page::Setup
                    | Page::Unlock
                    | Page::AddProfile { .. }
                    | Page::RemoveProfile
                    | Page::DeleteProfile
                    | Page::Edit(_)
                    | Page::EditSecret(_)
                    | Page::ChangeMaster
                    | Page::Tags
                    | Page::PendingPassword
                    | Page::Import
                    | Page::Invalid { .. }
            );
            let style = match (error, on_panel) {
                (true, true) => Style::PanelError,
                (true, false) => Style::Error,
                (false, true) => Style::PanelMuted,
                (false, false) => Style::Muted,
            };
            style.apply(h);
            set_text(h, text);
            self.layout();
            invalidate(h);
        }
    }

    pub fn set_status(&self, text: &str, error: bool) {
        let h = self.child(ID_STATUS);
        if !h.is_null() {
            (if error { Style::Error } else { Style::Small }).apply(h);
            let changed = set_text_if_changed(h, text);
            if changed && matches!(self.page.get(), Page::Edit(_) | Page::PendingPassword) {
                self.layout();
            }
            invalidate(h);
        }
    }

    fn edit_tag_button_text(&self) -> String {
        let state = self.edit_tags.borrow();
        let ctrl = app().ctrl.borrow();
        let mut names: Vec<String> = ctrl
            .tags()
            .iter()
            .filter(|t| state.selected.contains(&t.id))
            .map(|t| t.name.to_string())
            .collect();
        names.extend(state.pending.iter().cloned());
        if names.is_empty() {
            "Tags (none)".to_owned()
        } else {
            format!("Tags: {}", names.join(", "))
        }
    }

    fn filter_platform_button_text(&self) -> String {
        let selected = self.list.filter.borrow().platform.clone();
        if selected.is_empty() {
            "Platform: All".to_owned()
        } else {
            format!("Platform: {}", selected.join(", "))
        }
    }

    fn filter_email_button_text(&self) -> String {
        let selected = self.list.filter.borrow().email.clone();
        if selected.is_empty() {
            "Email: All".to_owned()
        } else {
            format!("Email: {}", selected.join(", "))
        }
    }

    fn filter_tag_button_text(&self) -> String {
        let selected = self.list.filter.borrow().tags.clone();
        if selected.is_empty() {
            "Tags: All".to_owned()
        } else {
            let ctrl = app().ctrl.borrow();
            let names: Vec<String> = ctrl
                .tags()
                .iter()
                .filter(|t| selected.contains(&t.id))
                .map(|t| t.name.to_string())
                .collect();
            if names.is_empty() {
                "Tags: All".to_owned()
            } else {
                format!("Tags: {}", names.join(", "))
            }
        }
    }

    fn profile_name_field(&self, cue: &str) -> HWND {
        let field = self.field(ID_PROFILE_NAME, cue, false);
        unsafe { SendMessageW(field, EM_LIMITTEXT, PROFILE_NAME_LIMIT, 0) };
        field
    }

    /// Setup in profiles mode, Add profile and Start fresh share these controls.
    fn build_profile_form(&self, page: Page) {
        let replacing = page == Page::AddProfile { replacing: true };
        let first_run = page == Page::Setup;
        let (title, hint) = if first_run {
            ("Welcome to Apocra", HINT_SETUP)
        } else if replacing {
            (
                "Start fresh",
                "Nothing moves until you press Create profile. The invalid file is then set \
                 aside, not deleted.",
            )
        } else {
            (
                "Add profile",
                "Each profile has its own vault and master password. A forgotten master \
                 password cannot be recovered.",
            )
        };
        self.label(ID_TITLE, title, Style::Title);
        self.label(ID_HINT, hint, Style::PanelMuted);
        self.label(ID_LABEL_BASE + 2, "Profile name", Style::PanelLabel);
        let name = self.profile_name_field("Visible before unlocking");
        if replacing {
            let old = app()
                .ctrl
                .borrow()
                .selected_profile()
                .map(|p| (p.id, p.name.clone()));
            if let Some((id, old_name)) = old {
                self.acting_on.set(Some(id));
                set_text(name, &old_name);
            }
        }
        self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
        self.field(ID_MASTER, "At least 8 characters", true);
        self.label(
            ID_LABEL_BASE + 1,
            "Confirm master password",
            Style::PanelLabel,
        );
        self.field(ID_CONFIRM, "", true);
        self.label(ID_ERROR, "", Style::PanelError);
        self.button(ID_OK, "Create profile", Style::Primary);
        if !first_run {
            self.button(ID_BACK, "Cancel", Style::Outline);
        }
    }

    fn build_profile_lock_screen(&self, status: ProfileStatus) {
        self.label(ID_TITLE, "Apocra is locked", Style::Title);
        self.label(ID_LABEL_BASE + 1, "Profile", Style::PanelLabel);
        let picker = self.dropdown_combo(ID_PROFILE_PICKER);
        profiles::fill_picker(self, picker);
        // Only the popup gets here with these: main shows their own pages.
        let cannot_unlock = match &status {
            ProfileStatus::Invalid { newer: true } => {
                Some("Made by a newer version. Update Apocra.")
            }
            ProfileStatus::Invalid { newer: false } => Some("This profile's vault is invalid."),
            ProfileStatus::NoProfiles => Some("Open the window to create a profile."),
            ProfileStatus::Ready | ProfileStatus::Failed(_) => None,
        };
        if let Some(message) = cannot_unlock {
            self.label(ID_ERROR, message, Style::PanelError);
        } else {
            self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
            self.field(ID_MASTER, "Master password", true);
            let message = match &status {
                ProfileStatus::Failed(message) => message.as_str(),
                _ => "",
            };
            self.label(ID_ERROR, message, Style::PanelError);
            self.button(ID_OK, "Unlock", Style::Primary);
        }
        if self.is_popup() {
            self.button(ID_OPEN, BTN_OPEN, Style::Outline);
        } else {
            self.button(ID_PROFILE_ADD, BTN_ADD_PROFILE, Style::Outline);
            self.button(ID_PROFILE_REMOVE, BTN_REMOVE_PROFILE, Style::Danger);
        }
        if app().is_unlocking() {
            for id in [ID_OK, ID_PROFILE_PICKER, ID_PROFILE_ADD, ID_PROFILE_REMOVE] {
                let control = self.child(id);
                if !control.is_null() {
                    unsafe { EnableWindow(control, 0) };
                }
            }
        }
    }

    fn layout_profile_lock_screen(&self, w: i32, top: i32, body_h: i32) {
        let slots: &[Slot] = if self.child(ID_MASTER).is_null() {
            &[
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Combo(ID_PROFILE_PICKER),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OPEN]),
            ]
        } else if self.is_popup() {
            &[
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Combo(ID_PROFILE_PICKER),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK, ID_OPEN]),
            ]
        } else {
            &[
                Slot::Text(ID_LABEL_BASE + 1),
                Slot::Gap(6),
                Slot::Combo(ID_PROFILE_PICKER),
                Slot::Gap(12),
                Slot::Text(ID_LABEL_BASE),
                Slot::Gap(6),
                Slot::Field(ID_MASTER),
                Slot::Error(ID_ERROR),
                Slot::Buttons(&[ID_OK]),
                Slot::Gap(12),
                Slot::Buttons(&[ID_PROFILE_ADD, ID_PROFILE_REMOVE]),
            ]
        };
        self.layout_auth(w, top, body_h, slots);
    }

    /// Places a closed combo. A native COMBOBOX's height includes its list.
    fn place_combo(&self, combo: HWND, x: i32, y: i32, width: i32) {
        let dpi = self.dpi.get();
        place(combo, x, y, width, scale(240, dpi));
        unsafe {
            SendMessageW(
                combo,
                CB_SETITEMHEIGHT,
                usize::MAX,
                scale(FIELD_HEIGHT - 2, dpi) as isize,
            );
            SendMessageW(combo, CB_SETITEMHEIGHT, 0, scale(36, dpi) as isize);
        }
    }

    /// Creates the controls for `page`. The old controls are already gone.
    pub fn build(&self, page: Page) {
        let profile_status = app().ctrl.borrow().profile_status().cloned();
        match page {
            Page::Setup | Page::AddProfile { .. } if profile_status.is_some() => {
                self.build_profile_form(page);
            }
            // Only profiles mode opens Add profile.
            Page::AddProfile { .. } => {}
            Page::RemoveProfile => {
                let target = app()
                    .ctrl
                    .borrow()
                    .selected_profile()
                    .map(|p| (p.id, p.name.clone()));
                let (id, name) = target.map_or((None, String::new()), |(id, n)| (Some(id), n));
                self.acting_on.set(id);
                let name = break_long_words(&name);
                self.label(ID_TITLE, BTN_REMOVE_PROFILE, Style::Title);
                self.label(
                    ID_HINT,
                    &format!(
                        "This does not recover a forgotten password. \"{name}\" is moved to \
                         the removed folder in the data directory, not erased."
                    ),
                    Style::PanelMuted,
                );
                self.label(
                    ID_LABEL_BASE,
                    "Type the profile's name to remove it",
                    Style::PanelLabel,
                );
                self.profile_name_field("");
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_OK, BTN_REMOVE_PROFILE, Style::Danger);
                self.button(ID_BACK, "Cancel", Style::Outline);
            }
            Page::DeleteProfile => {
                let name = app()
                    .ctrl
                    .borrow()
                    .selected_profile()
                    .map(|p| break_long_words(&p.name))
                    .unwrap_or_default();
                self.label(ID_TITLE, BTN_DELETE_PROFILE, Style::Title);
                self.label(
                    ID_HINT,
                    &format!(
                        "\"{name}\" and everything in it will be erased permanently. \
                         This can't be undone."
                    ),
                    Style::PanelMuted,
                );
                self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
                self.field(ID_CURRENT, "", true);
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_OK, BTN_DELETE_PROFILE, Style::Danger);
                self.button(ID_BACK, "Cancel", Style::Outline);
            }
            Page::Setup => {
                self.label(ID_TITLE, "Welcome to Apocra", Style::Title);
                self.label(ID_HINT, HINT_SETUP, Style::PanelMuted);
                self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
                self.field(ID_MASTER, "At least 8 characters", true);
                self.label(
                    ID_LABEL_BASE + 1,
                    "Confirm master password",
                    Style::PanelLabel,
                );
                self.field(ID_CONFIRM, "", true);
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_OK, "Create vault", Style::Primary);
            }
            Page::Unlock if profile_status.is_some() => {
                if let Some(status) = profile_status {
                    self.build_profile_lock_screen(status);
                }
            }
            Page::Unlock => {
                self.label(ID_TITLE, "Apocra is locked", Style::Title);
                self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
                self.field(ID_MASTER, "Master password", true);
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_OK, "Unlock", Style::Primary);
                if self.is_popup() {
                    self.button(ID_OPEN, "Open window", Style::Outline);
                }
            }
            Page::List => {
                let tab = self.list.tab.get();
                self.button(
                    ID_TAB_ACCOUNTS,
                    BTN_TAB_ACCOUNTS,
                    if tab == ListTab::Accounts {
                        Style::TabActive
                    } else {
                        Style::Tab
                    },
                );
                self.button(
                    ID_TAB_SECRETS,
                    BTN_TAB_SECRETS,
                    if tab == ListTab::Secrets {
                        Style::TabActive
                    } else {
                        Style::Tab
                    },
                );
                let search_cue = match tab {
                    ListTab::Accounts => "Search accounts",
                    ListTab::Secrets => "Search secrets",
                };
                self.field(ID_SEARCH, search_cue, false);
                if self.is_main() {
                    let style = if self.list.is_filter_active() {
                        Style::IconActive
                    } else {
                        Style::Icon
                    };
                    self.button(ID_FILTER, ICON_CHEVRON_DOWN, style);
                    self.button(ID_TAGS, "Tags", Style::Outline);
                    let add_label = match tab {
                        ListTab::Accounts => BTN_ADD,
                        ListTab::Secrets => BTN_ADD_SECRET,
                    };
                    self.button(ID_ADD, add_label, Style::Primary);
                    self.button(ID_SETTINGS, "Settings", Style::Outline);

                    self.button(
                        ID_FILTER_PLATFORM,
                        &self.filter_platform_button_text(),
                        Style::Outline,
                    );
                    self.button(
                        ID_FILTER_EMAIL,
                        &self.filter_email_button_text(),
                        Style::Outline,
                    );
                    self.button(
                        ID_FILTER_TAGS,
                        &self.filter_tag_button_text(),
                        Style::Outline,
                    );
                    self.button(ID_FILTER_CLEAR, "Clear", Style::Outline);
                }
                self.button(ID_LOCK, "Lock", Style::Outline);
                list::create(self, self.page_hwnd());
                let status = make(
                    self.page_hwnd(),
                    "STATIC",
                    "",
                    SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS | WS_CLIPSIBLINGS,
                    0,
                    ID_STATUS,
                );
                Style::Small.apply(status);
                set_font(status, self.font(Style::Small));
                if self.is_popup() {
                    self.button(ID_OPEN, "Open window", Style::Outline);
                }
            }
            Page::Edit(id) => {
                let existing = id.and_then(|id| {
                    let ctrl = app().ctrl.borrow();
                    let a = ctrl.account(&id)?;
                    Some((
                        a.damaged,
                        a.platform.clone(),
                        a.email.clone(),
                        a.username.clone(),
                        a.tags.clone(),
                    ))
                });
                if let Some((_, _, _, _, ref tags)) = existing {
                    self.edit_tags.borrow_mut().selected = tags.clone();
                }
                self.label(
                    ID_TITLE,
                    if id.is_some() {
                        "Edit account"
                    } else {
                        "New account"
                    },
                    Style::Title,
                );
                self.required_label(ID_LABEL_BASE, "Platform *");
                let platform = self.field(ID_PLATFORM, "For example, GitHub", false);
                self.label(ID_LABEL_BASE + 1, "Email", Style::PanelLabel);
                let email = self.field(ID_EMAIL, "", false);
                self.label(ID_LABEL_BASE + 2, "Username", Style::PanelLabel);
                let user = self.field(ID_USER, "", false);
                if let Some((damaged, p, e, u, _)) = existing {
                    if !damaged {
                        set_text(platform, &p);
                    }
                    set_text(email, &e);
                    set_text(user, &u);
                }
                if id.is_some() {
                    self.label(ID_LABEL_BASE + 3, "New password", Style::PanelLabel);
                } else {
                    self.required_label(ID_LABEL_BASE + 3, "Password *");
                }
                let cue = if id.is_some() {
                    "Leave blank to keep the current password"
                } else {
                    ""
                };
                self.field(ID_PASS, cue, true);
                self.button(ID_SHOW, BTN_SHOW, Style::Outline);
                self.button(ID_GEN, "Generate", Style::Tonal);
                self.button(ID_GEN_OPTS, "Options", Style::Outline);
                self.button(ID_COPY_NEW, "Copy new", Style::Outline);
                if id.is_some() {
                    self.button(ID_COPY_CURRENT, "Copy current password", Style::Outline);
                }
                self.label(ID_LABEL_BASE + 4, "Tags", Style::PanelLabel);
                self.button(ID_TAG_PICK, &self.edit_tag_button_text(), Style::Outline);
                self.field(ID_TAG_NEW, "New tag", false);
                self.button(ID_TAG_ADD, "Add", Style::Tonal);
                self.label(
                    ID_HINT,
                    "A saved password can never be viewed again, only copied. \
                     Use Show to check what you typed before saving.",
                    Style::PanelMuted,
                );
                self.label(ID_STATUS, "", Style::Small);
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_OK, "Save", Style::Primary);
                self.button(ID_BACK, "Cancel", Style::Outline);
                let open_existing = self.button(ID_OPEN_EXISTING, "Open existing", Style::Tonal);
                show(open_existing, false);
                self.required_label(ID_REQUIRED_NOTE, "* required fields");
                let suggest_lb = suggest::create(self);
                show(suggest_lb, false);
            }
            Page::PendingPassword => {
                let offer = app().ctrl.borrow().pending_offer();
                self.label(ID_TITLE, "Unsaved password", Style::Title);
                let (hint, summary) = match offer {
                    Some(offer) => {
                        let hint = if offer.existing.is_some() {
                            "A new password was copied before Apocra locked. Save replaces only \
                             this account's password."
                        } else {
                            "A new password was copied before Apocra locked. Save opens New \
                             account with these details filled and the password field empty."
                        };
                        (hint, format_pending_summary(&offer))
                    }
                    None => (
                        "There is no unsaved password waiting to be saved.",
                        String::new(),
                    ),
                };
                self.label(ID_HINT, hint, Style::PanelMuted);
                self.label(ID_LABEL_BASE, &summary, Style::PanelStrong);
                self.label(ID_STATUS, "", Style::Small);
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_PENDING_SAVE, "Save", Style::Primary);
                self.button(ID_COPY_NEW, "Copy", Style::Outline);
                self.button(ID_PENDING_DISCARD, "Discard", Style::Danger);
            }
            Page::EditSecret(id) => {
                let existing = id.and_then(|id| {
                    let ctrl = app().ctrl.borrow();
                    let sec = ctrl.secret(&id)?;
                    Some((
                        sec.damaged,
                        sec.name.clone(),
                        sec.key.clone(),
                        sec.level,
                        sec.tags.clone(),
                    ))
                });
                let level = existing
                    .as_ref()
                    .map_or(SecretLevel::Secret, |(_, _, _, lvl, _)| *lvl);
                self.secret_level.set(level);
                if let Some((_, _, _, _, ref tags)) = existing {
                    self.edit_tags.borrow_mut().selected = tags.clone();
                }
                self.label(
                    ID_TITLE,
                    if id.is_some() {
                        "Edit secret"
                    } else {
                        "New secret"
                    },
                    Style::Title,
                );
                self.required_label(ID_LABEL_BASE, "Name *");
                let name = self.field(ID_SECRET_NAME, "For example, GitHub API token", false);
                self.label(ID_LABEL_BASE + 1, "Key", Style::PanelLabel);
                let key = self.field(ID_SECRET_KEY, "For example, GITHUB_TOKEN", false);
                if let Some((damaged, n, k, _, _)) = existing
                    && !damaged
                {
                    set_text(name, &n);
                    set_text(key, &k);
                }
                if id.is_some() {
                    self.label(ID_LABEL_BASE + 2, "New value", Style::PanelLabel);
                } else {
                    self.required_label(ID_LABEL_BASE + 2, "Value *");
                }
                let cue = if id.is_some() {
                    "Leave blank to keep the current value"
                } else {
                    ""
                };
                let val_field = self.field(ID_SECRET_VALUE, cue, true);
                subclass_single_line_secret(val_field);
                self.button(ID_SHOW, BTN_SHOW, Style::Outline);
                self.label(ID_LABEL_BASE + 3, "Level", Style::PanelLabel);
                self.radio_segment(
                    ID_SECRET_VISIBLE,
                    "Visible",
                    level == SecretLevel::Visible,
                    true,
                );
                self.radio_segment(
                    ID_SECRET_HIDDEN,
                    "Hidden",
                    level == SecretLevel::Hidden,
                    false,
                );
                self.radio_segment(
                    ID_SECRET_SECRET,
                    "Secret",
                    level == SecretLevel::Secret,
                    false,
                );
                self.label(ID_LABEL_BASE + 4, "Tags", Style::PanelLabel);
                self.button(ID_TAG_PICK, &self.edit_tag_button_text(), Style::Outline);
                self.field(ID_TAG_NEW, "New tag", false);
                self.button(ID_TAG_ADD, "Add", Style::Tonal);
                self.label(
                    ID_HINT,
                    "Values must be a single line. Changing away from Secret requires \
                     typing a new value.",
                    Style::PanelMuted,
                );
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_OK, "Save", Style::Primary);
                self.button(ID_BACK, "Cancel", Style::Outline);
                self.required_label(ID_REQUIRED_NOTE, "* required fields");
                self.apply_secret_masking(level);
            }
            Page::Tags => {
                self.label(ID_TITLE, "Tags", Style::Title);
                self.field(ID_TAGS_SEARCH, "Search tags", false);
                let lb = unsafe {
                    CreateWindowExW(
                        0,
                        wide("LISTBOX").as_ptr(),
                        wide("").as_ptr(),
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_BORDER
                            | WS_VSCROLL
                            | WS_TABSTOP
                            | WS_CLIPSIBLINGS
                            | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
                        0,
                        0,
                        0,
                        0,
                        self.page_hwnd(),
                        ID_TAGS_LIST as usize as HMENU,
                        hinstance(),
                        std::ptr::null(),
                    )
                };
                Style::PanelStrong.apply(lb);
                set_font(lb, self.font(Style::Body));
                app().theme.borrow().style_control(lb, "DarkMode_Explorer");

                self.label(ID_LABEL_BASE, "Tag name", Style::PanelLabel);
                self.field(ID_TAG_NAME, "1–32 characters", false);
                self.button(ID_TAG_SAVE, "Add", Style::Primary);
                self.button(ID_TAG_DELETE, "Delete", Style::Danger);
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_BACK, "Back", Style::Outline);
                populate_tags_list(self);
            }
            Page::Settings(section) => {
                self.button(ID_BACK, "← Back", Style::Outline);
                self.button(
                    ID_NAV_GENERAL,
                    SettingsSection::General.label(),
                    if section == SettingsSection::General {
                        Style::NavActive
                    } else {
                        Style::NavItem
                    },
                );
                self.button(
                    ID_NAV_SECURITY,
                    SettingsSection::Security.label(),
                    if section == SettingsSection::Security {
                        Style::NavActive
                    } else {
                        Style::NavItem
                    },
                );
                self.button(
                    ID_NAV_APPEARANCE,
                    SettingsSection::Appearance.label(),
                    if section == SettingsSection::Appearance {
                        Style::NavActive
                    } else {
                        Style::NavItem
                    },
                );
                if profile_status.is_some() {
                    self.button(
                        ID_NAV_PROFILE,
                        SettingsSection::Profile.label(),
                        if section == SettingsSection::Profile {
                            Style::NavActive
                        } else {
                            Style::NavItem
                        },
                    );
                }
                self.label(ID_TITLE, section.label(), Style::Section);
                match section {
                    SettingsSection::Profile => {
                        let name = app()
                            .ctrl
                            .borrow()
                            .selected_profile()
                            .map(|p| p.name.clone())
                            .unwrap_or_default();
                        self.label(ID_LABEL_BASE, "Profile name", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 1,
                            "Anyone can see it on the lock screen.",
                            Style::PanelMuted,
                        );
                        let field = self.profile_name_field("");
                        set_text(field, &name);
                        self.button(ID_PROFILE_RENAME, BTN_RENAME_PROFILE, Style::Tonal);
                        self.label(ID_LABEL_BASE + 2, BTN_DELETE_PROFILE, Style::PanelLabel);
                        self.label(ID_LABEL_BASE + 3, "Erased for good.", Style::PanelMuted);
                        self.button(ID_PROFILE_DELETE, BTN_DELETE_PROFILE, Style::Danger);
                    }
                    SettingsSection::General => {
                        let prefs = app().ctrl.borrow().ui_prefs();
                        self.label(
                            ID_LABEL_BASE,
                            "When I click the X button",
                            Style::PanelLabel,
                        );
                        self.label(
                            ID_LABEL_BASE + 1,
                            "Choose whether closing the window hides to tray or exits.",
                            Style::PanelMuted,
                        );
                        self.radio_segment(
                            ID_CLOSE_TRAY,
                            "Minimize to tray",
                            prefs.close_action == CloseAction::Tray,
                            true,
                        );
                        self.radio_segment(
                            ID_CLOSE_QUIT,
                            "Quit",
                            prefs.close_action == CloseAction::Quit,
                            false,
                        );
                        if app().startup.is_some() {
                            let state = startup::state();
                            let disabled = state == StartupState::DisabledInWindows;
                            self.label(ID_LABEL_BASE + 6, BTN_STARTUP, Style::PanelLabel);
                            self.label(
                                ID_LABEL_BASE + 7,
                                startup_hint(disabled),
                                Style::PanelMuted,
                            );
                            self.toggle(ID_STARTUP, BTN_STARTUP, state == StartupState::On);
                            let link =
                                self.button(ID_STARTUP_LINK, BTN_STARTUP_SETTINGS, Style::Outline);
                            show_if_changed(link, disabled);
                        }
                        self.label(ID_LABEL_BASE + 2, "Import from CSV", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 3,
                            "Add accounts from a four-column CSV file.",
                            Style::PanelMuted,
                        );
                        self.button(ID_IMPORT_CSV, BTN_IMPORT_CSV, Style::Tonal);

                        self.label(ID_LABEL_BASE + 4, "Quit Apocra", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 5,
                            "Clears the clipboard and closes the app.",
                            Style::PanelMuted,
                        );
                        self.button(ID_QUIT, "Quit Apocra", Style::Danger);
                    }
                    SettingsSection::Security => {
                        let settings = app().ctrl.borrow().settings().unwrap_or_default();
                        self.label(ID_LABEL_BASE, "Auto-lock", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 1,
                            "Lock automatically after inactivity.",
                            Style::PanelMuted,
                        );
                        self.combo(ID_AUTOLOCK, LOCK_PRESETS, settings.auto_lock_secs);

                        self.label(ID_LABEL_BASE + 8, BTN_OS_LOCK, Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 9,
                            "Locks at once, clears the clipboard.",
                            Style::PanelMuted,
                        );
                        let os_lock = app().ctrl.borrow().os_lock().unwrap_or(true);
                        self.toggle(ID_OS_LOCK, BTN_OS_LOCK, os_lock);

                        self.label(ID_LABEL_BASE + 2, "Password cache", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 3,
                            "Keep a copied password decrypted in memory.",
                            Style::PanelMuted,
                        );
                        self.combo(ID_CACHE, CACHE_PRESETS, settings.plaintext_cache_secs);

                        self.label(ID_LABEL_BASE + 4, "Clipboard clear", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 5,
                            "Clear the clipboard after copying.",
                            Style::PanelMuted,
                        );
                        self.combo(ID_CLIPCLEAR, CLIP_PRESETS, settings.clipboard_clear_secs);

                        self.label(ID_LABEL_BASE + 6, "Master password", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 7,
                            "Change the password used to unlock this vault.",
                            Style::PanelMuted,
                        );
                        self.button(ID_CHANGE_MASTER, "Change master password", Style::Tonal);
                    }
                    SettingsSection::Appearance => {
                        let prefs = app().ctrl.borrow().ui_prefs();
                        self.label(ID_LABEL_BASE, "Theme", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 1,
                            "Follow Windows or pick light or dark.",
                            Style::PanelMuted,
                        );
                        self.radio_segment(
                            ID_THEME_SYSTEM,
                            "System",
                            prefs.theme == ThemeChoice::System,
                            true,
                        );
                        self.radio_segment(
                            ID_THEME_LIGHT,
                            "Light",
                            prefs.theme == ThemeChoice::Light,
                            false,
                        );
                        self.radio_segment(
                            ID_THEME_DARK,
                            "Dark",
                            prefs.theme == ThemeChoice::Dark,
                            false,
                        );
                        self.label(ID_LABEL_BASE + 2, BTN_COMPACT_ROWS, Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 3,
                            "Fits more entries, one line each.",
                            Style::PanelMuted,
                        );
                        self.toggle(ID_COMPACT, BTN_COMPACT_ROWS, prefs.compact);
                    }
                }
                self.label(ID_ERROR, "", Style::Error);
            }
            Page::Import => {
                self.label(ID_TITLE, "Import from CSV", Style::Title);
                self.label(ID_HINT, "Expected header line:", Style::PanelMuted);
                self.label(
                    ID_IMPORT_CODE,
                    "platform,email,username,password",
                    Style::PanelMono,
                );
                self.label(
                    ID_IMPORT_WARN,
                    "Warning: CSV files store passwords in plain text. \
                     Apocra cannot protect the file on disk.",
                    Style::PanelMuted,
                );
                let lb = unsafe {
                    CreateWindowExW(
                        0,
                        wide("LISTBOX").as_ptr(),
                        wide("").as_ptr(),
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_BORDER
                            | WS_VSCROLL
                            | WS_TABSTOP
                            | WS_CLIPSIBLINGS
                            | LBS_NOINTEGRALHEIGHT as u32,
                        0,
                        0,
                        0,
                        0,
                        self.page_hwnd(),
                        ID_IMPORT_LIST as usize as HMENU,
                        hinstance(),
                        std::ptr::null(),
                    )
                };
                Style::PanelStrong.apply(lb);
                set_font(lb, self.font(Style::Body));
                app().theme.borrow().style_control(lb, "DarkMode_Explorer");

                self.label(ID_IMPORT_DETAIL, "", Style::PanelLabel);
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_IMPORT_CHOOSE, BTN_CHOOSE_FILE, Style::Primary);
                self.button(ID_IMPORT_CONFIRM, BTN_IMPORT, Style::Primary);
                self.button(ID_IMPORT_DELETE, BTN_DELETE_FILE, Style::Danger);
                self.button(ID_IMPORT_KEEP, BTN_KEEP_FILE, Style::Primary);
                self.button(ID_BACK, "Cancel", Style::Outline);
                sync_import_ui(self);
            }
            Page::ChangeMaster => {
                self.label(ID_TITLE, "Change master password", Style::Title);
                self.label(ID_LABEL_BASE, "Current master password", Style::PanelLabel);
                self.field(ID_CURRENT, "", true);
                self.label(ID_LABEL_BASE + 1, "New master password", Style::PanelLabel);
                self.field(ID_MASTER, "At least 8 characters", true);
                self.label(
                    ID_LABEL_BASE + 2,
                    "Confirm new master password",
                    Style::PanelLabel,
                );
                self.field(ID_CONFIRM, "", true);
                self.label(ID_ERROR, "", Style::PanelError);
                self.button(ID_OK, "Change password", Style::Primary);
                self.button(ID_BACK, "Cancel", Style::Outline);
            }
            Page::Invalid { newer } => {
                let path = app().vault_path().display().to_string();
                let profile = app()
                    .ctrl
                    .borrow()
                    .selected_profile()
                    .map(|p| p.name.clone());
                // A profile's path is long and has nowhere to break.
                let path = match &profile {
                    Some(_) => wrap_path(&path, PATH_LINE_CHARS),
                    None => path,
                };
                self.label(
                    ID_TITLE,
                    if newer {
                        "Made by a newer version. Update Apocra."
                    } else {
                        "This vault file is invalid"
                    },
                    Style::Title,
                );
                if let Some(name) = &profile {
                    self.label(
                        ID_LABEL_BASE,
                        &format!("Profile: {}", break_long_words(name)),
                        Style::PanelLabel,
                    );
                }
                self.label(ID_HINT, &path, Style::PanelMono);
                self.label(ID_ERROR, "", Style::PanelError);
                if !newer {
                    self.button(ID_START_FRESH, "Start fresh", Style::Primary);
                }
                self.button(ID_LEAVE, "Leave", Style::Outline);
            }
        }
    }

    pub fn wipe_secret_fields(&self) {
        for id in SECRET_FIELDS {
            let h = self.child(id);
            if !h.is_null() {
                wipe_edit(h);
            }
        }
    }

    /// Where the keyboard should land when a page opens.
    pub fn default_focus(&self) -> HWND {
        let candidates: &[i32] = match self.page.get() {
            Page::Setup => &[ID_PROFILE_NAME, ID_MASTER],
            Page::Unlock => &[ID_MASTER, ID_PROFILE_PICKER],
            Page::AddProfile { replacing: false } | Page::RemoveProfile => &[ID_PROFILE_NAME],
            // The name is already filled in.
            Page::AddProfile { replacing: true } => &[ID_MASTER],
            Page::DeleteProfile => &[ID_CURRENT],
            Page::List => &[ID_SEARCH],
            Page::Edit(_) => &[ID_PLATFORM],
            Page::EditSecret(_) => &[ID_SECRET_NAME],
            Page::Tags => &[ID_TAG_NAME, ID_BACK],
            // No button gets default focus so repeated Enter from unlocking
            // cannot trigger Save or Discard.
            Page::PendingPassword => &[],
            Page::Import => match &*self.import_state.borrow() {
                ImportPhase::Idle | ImportPhase::Problems { .. } => &[ID_IMPORT_CHOOSE, ID_BACK],
                ImportPhase::Preview { .. } => &[ID_IMPORT_CONFIRM, ID_BACK],
                ImportPhase::Done { deleted: None, .. } => &[ID_IMPORT_KEEP, ID_BACK],
                ImportPhase::Done {
                    deleted: Some(_), ..
                } => &[ID_BACK],
            },
            Page::Invalid { newer: false } => &[ID_START_FRESH, ID_LEAVE],
            Page::Invalid { newer: true } => &[ID_LEAVE],
            Page::Settings(SettingsSection::General) => &[ID_BACK, ID_QUIT],
            Page::Settings(SettingsSection::Security) => &[ID_AUTOLOCK],
            Page::Settings(SettingsSection::Appearance | SettingsSection::Profile) => &[ID_BACK],
            Page::ChangeMaster => &[ID_CURRENT],
        };
        candidates
            .iter()
            .map(|id| self.child(*id))
            .find(|h| !h.is_null())
            .unwrap_or(null_mut())
    }

    pub fn layout(&self) {
        let active = self.page_hwnd();
        if active.is_null() {
            return;
        }
        let (w, body_h) = client_size(active);
        if w == 0 || body_h == 0 {
            return;
        }
        self.chrome().borrow_mut().clear();

        let top = 0;
        // Asked of the page's controls, not the controller, which may be
        // borrowed when a resize asks for a layout.
        let has_picker = !self.child(ID_PROFILE_PICKER).is_null();
        let has_name = !self.child(ID_PROFILE_NAME).is_null();
        match self.page.get() {
            Page::List => self.layout_list(w, top, body_h),
            page @ (Page::Setup | Page::AddProfile { .. }) if has_name => {
                let first_run = page == Page::Setup;
                let slots: &[Slot] = if first_run {
                    &[
                        Slot::Text(ID_HINT),
                        Slot::Gap(16),
                        Slot::Text(ID_LABEL_BASE + 2),
                        Slot::Gap(6),
                        Slot::Field(ID_PROFILE_NAME),
                        Slot::Gap(12),
                        Slot::Text(ID_LABEL_BASE),
                        Slot::Gap(6),
                        Slot::Field(ID_MASTER),
                        Slot::Gap(12),
                        Slot::Text(ID_LABEL_BASE + 1),
                        Slot::Gap(6),
                        Slot::Field(ID_CONFIRM),
                        Slot::Error(ID_ERROR),
                        Slot::Buttons(&[ID_OK]),
                    ]
                } else {
                    &[
                        Slot::Text(ID_HINT),
                        Slot::Gap(16),
                        Slot::Text(ID_LABEL_BASE + 2),
                        Slot::Gap(6),
                        Slot::Field(ID_PROFILE_NAME),
                        Slot::Gap(12),
                        Slot::Text(ID_LABEL_BASE),
                        Slot::Gap(6),
                        Slot::Field(ID_MASTER),
                        Slot::Gap(12),
                        Slot::Text(ID_LABEL_BASE + 1),
                        Slot::Gap(6),
                        Slot::Field(ID_CONFIRM),
                        Slot::Error(ID_ERROR),
                        Slot::Buttons(&[ID_OK, ID_BACK]),
                    ]
                };
                self.layout_auth(w, top, body_h, slots);
            }
            Page::AddProfile { .. } => {}
            Page::Unlock if has_picker => self.layout_profile_lock_screen(w, top, body_h),
            Page::RemoveProfile => self.layout_panel_form(
                w,
                top,
                body_h,
                &[
                    Slot::Text(ID_HINT),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(6),
                    Slot::Field(ID_PROFILE_NAME),
                    Slot::Error(ID_ERROR),
                    Slot::Buttons(&[ID_OK, ID_BACK]),
                ],
            ),
            Page::DeleteProfile => self.layout_panel_form(
                w,
                top,
                body_h,
                &[
                    Slot::Text(ID_HINT),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(6),
                    Slot::Field(ID_CURRENT),
                    Slot::Error(ID_ERROR),
                    Slot::Buttons(&[ID_OK, ID_BACK]),
                ],
            ),
            Page::Setup => self.layout_auth(
                w,
                top,
                body_h,
                &[
                    Slot::Text(ID_HINT),
                    Slot::Gap(16),
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(6),
                    Slot::Field(ID_MASTER),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 1),
                    Slot::Gap(6),
                    Slot::Field(ID_CONFIRM),
                    Slot::Error(ID_ERROR),
                    Slot::Buttons(&[ID_OK]),
                ],
            ),
            Page::Unlock => self.layout_auth(
                w,
                top,
                body_h,
                &[
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(6),
                    Slot::Field(ID_MASTER),
                    Slot::Error(ID_ERROR),
                    Slot::Buttons(&[ID_OK, ID_OPEN]),
                ],
            ),
            Page::Edit(_) => {
                let has_current = !self.child(ID_COPY_CURRENT).is_null();
                let mut slots: Vec<Slot> = vec![
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(4),
                    Slot::Field(ID_PLATFORM),
                    Slot::Gap(8),
                    Slot::Text(ID_LABEL_BASE + 1),
                    Slot::Gap(4),
                    Slot::Field(ID_EMAIL),
                    Slot::Gap(8),
                    Slot::Text(ID_LABEL_BASE + 2),
                    Slot::Gap(4),
                    Slot::Field(ID_USER),
                    Slot::Gap(8),
                    Slot::Text(ID_LABEL_BASE + 3),
                    Slot::Gap(4),
                    Slot::FieldWith(ID_PASS, ID_SHOW),
                    Slot::Gap(6),
                    Slot::Buttons(&[ID_GEN, ID_GEN_OPTS, ID_COPY_NEW]),
                ];
                if has_current {
                    slots.push(Slot::Gap(6));
                    slots.push(Slot::Buttons(&[ID_COPY_CURRENT]));
                }
                slots.extend([
                    Slot::Gap(8),
                    Slot::Text(ID_LABEL_BASE + 4),
                    Slot::Gap(4),
                    Slot::TagRow,
                    Slot::Gap(6),
                    Slot::Text(ID_HINT),
                    Slot::Gap(6),
                    Slot::Text(ID_STATUS),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(8),
                    Slot::Buttons(&[ID_OK, ID_BACK, ID_OPEN_EXISTING]),
                    Slot::Gap(8),
                    Slot::Text(ID_REQUIRED_NOTE),
                ]);
                self.layout_panel_form(w, top, body_h, &slots);
            }
            Page::PendingPassword => self.layout_panel_form(
                w,
                top,
                body_h,
                &[
                    Slot::Text(ID_HINT),
                    Slot::Gap(10),
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(8),
                    Slot::Text(ID_STATUS),
                    Slot::Gap(6),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(12),
                    Slot::Buttons(&[ID_PENDING_SAVE, ID_COPY_NEW, ID_PENDING_DISCARD]),
                ],
            ),
            Page::EditSecret(_) => {
                self.layout_panel_form(
                    w,
                    top,
                    body_h,
                    &[
                        Slot::Text(ID_LABEL_BASE),
                        Slot::Gap(4),
                        Slot::Field(ID_SECRET_NAME),
                        Slot::Gap(8),
                        Slot::Text(ID_LABEL_BASE + 1),
                        Slot::Gap(4),
                        Slot::Field(ID_SECRET_KEY),
                        Slot::Gap(8),
                        Slot::Text(ID_LABEL_BASE + 2),
                        Slot::Gap(4),
                        Slot::FieldWith(ID_SECRET_VALUE, ID_SHOW),
                        Slot::Gap(8),
                        Slot::Text(ID_LABEL_BASE + 3),
                        Slot::Gap(4),
                        Slot::LevelRow,
                        Slot::Gap(8),
                        Slot::Text(ID_LABEL_BASE + 4),
                        Slot::Gap(4),
                        Slot::TagRow,
                        Slot::Gap(6),
                        Slot::Text(ID_HINT),
                        Slot::Gap(6),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(8),
                        Slot::Buttons(&[ID_OK, ID_BACK]),
                        Slot::Gap(8),
                        Slot::Text(ID_REQUIRED_NOTE),
                    ],
                );
            }
            Page::ChangeMaster => self.layout_panel_form(
                w,
                top,
                body_h,
                &[
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(6),
                    Slot::Field(ID_CURRENT),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 1),
                    Slot::Gap(6),
                    Slot::Field(ID_MASTER),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 2),
                    Slot::Gap(6),
                    Slot::Field(ID_CONFIRM),
                    Slot::Gap(10),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(14),
                    Slot::Buttons(&[ID_OK, ID_BACK]),
                ],
            ),
            Page::Settings(section) => self.layout_settings(w, top, body_h, section),
            Page::Tags => self.layout_tags(w, top, body_h),
            Page::Import => self.layout_import(w, top, body_h),
            Page::Invalid { newer } if !self.child(ID_LABEL_BASE).is_null() => self.layout_auth(
                w,
                top,
                body_h,
                if newer {
                    &[
                        Slot::Text(ID_LABEL_BASE),
                        Slot::Gap(8),
                        Slot::Text(ID_HINT),
                        Slot::Gap(12),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(12),
                        Slot::Buttons(&[ID_LEAVE]),
                    ]
                } else {
                    &[
                        Slot::Text(ID_LABEL_BASE),
                        Slot::Gap(8),
                        Slot::Text(ID_HINT),
                        Slot::Gap(12),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(12),
                        Slot::Buttons(&[ID_START_FRESH, ID_LEAVE]),
                    ]
                },
            ),
            Page::Invalid { newer } => self.layout_auth(
                w,
                top,
                body_h,
                if newer {
                    &[
                        Slot::Text(ID_HINT),
                        Slot::Gap(12),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(12),
                        Slot::Buttons(&[ID_LEAVE]),
                    ]
                } else {
                    &[
                        Slot::Text(ID_HINT),
                        Slot::Gap(12),
                        Slot::Text(ID_ERROR),
                        Slot::Gap(12),
                        Slot::Buttons(&[ID_START_FRESH, ID_LEAVE]),
                    ]
                },
            ),
        }
        invalidate(active);
    }

    fn button_width(&self, h: HWND) -> i32 {
        let dpi = self.dpi.get();
        (text_width(h, self.font(Style::of(h))) + scale(24, dpi)).max(scale(68, dpi))
    }

    fn place_field(&self, h: HWND, x: i32, y: i32, width: i32) {
        let dpi = self.dpi.get();
        let frame_h = scale(FIELD_HEIGHT, dpi);
        let inner_h = scale(20, dpi);
        let inset = scale(12, dpi);
        place(
            h,
            x + inset,
            y + (frame_h - inner_h) / 2,
            (width - inset * 2).max(0),
            inner_h,
        );
        self.chrome().borrow_mut().frames.push((
            h,
            RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + frame_h,
            },
        ));
    }

    fn layout_auth(&self, w: i32, top: i32, body_h: i32, slots: &[Slot]) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(if self.is_popup() { 16 } else { 24 });
        let panel_pad = d(20);
        let panel_w = (w - margin * 2).min(d(420));
        let inner_w = (panel_w - panel_pad * 2).max(0);
        let panel_x = (w - panel_w) / 2;
        let inner_x = panel_x + panel_pad;

        let slot_h = |slot: &Slot| -> i32 {
            match slot {
                Slot::Gap(g) => d(*g),
                Slot::Text(id) => text_height(
                    self.child(*id),
                    inner_w,
                    self.font(Style::of(self.child(*id))),
                ),
                Slot::Error(id) => {
                    let h = text_height(
                        self.child(*id),
                        inner_w,
                        self.font(Style::of(self.child(*id))),
                    );
                    if h > 0 { d(10) + h + d(12) } else { d(12) }
                }
                Slot::Field(_)
                | Slot::FieldWith(..)
                | Slot::Combo(_)
                | Slot::TagRow
                | Slot::LevelRow => d(FIELD_HEIGHT),
                Slot::Buttons(_) => d(BUTTON_HEIGHT),
            }
        };

        let shield_s = if self.is_popup() {
            d(LOCK_SHIELD_POPUP_PX)
        } else {
            d(LOCK_SHIELD_MAIN_PX)
        };
        let title_h = text_height(self.child(ID_TITLE), panel_w, self.font(Style::Title));
        let panel_content_h: i32 = slots.iter().map(slot_h).sum();
        let panel_h = panel_content_h + panel_pad * 2;
        let total_h = shield_s + d(12) + title_h + d(20) + panel_h;
        let start_y = top + ((body_h - total_h) / 2).max(margin);

        self.chrome().borrow_mut().shield_rect = Some(RECT {
            left: (w - shield_s) / 2,
            top: start_y,
            right: (w + shield_s) / 2,
            bottom: start_y + shield_s,
        });

        let title = self.child(ID_TITLE);
        let tw = (text_width(title, self.font(Style::Title)) + d(12)).min(panel_w);
        let title_y = start_y + shield_s + d(12);
        place(
            title,
            auth_title_x(w, tw, dpi, self.page.get()),
            title_y,
            tw,
            title_h,
        );

        let panel_y = title_y + title_h + d(20);
        self.chrome().borrow_mut().panels.push(RECT {
            left: panel_x,
            top: panel_y,
            right: panel_x + panel_w,
            bottom: panel_y + panel_h,
        });

        let mut y = panel_y + panel_pad;
        for slot in slots {
            let sh = slot_h(slot);
            match slot {
                Slot::Gap(_) => {}
                Slot::Text(id) => place(self.child(*id), inner_x, y, inner_w, sh),
                Slot::Error(id) => {
                    let h = text_height(
                        self.child(*id),
                        inner_w,
                        self.font(Style::of(self.child(*id))),
                    );
                    if h > 0 {
                        place(self.child(*id), inner_x, y + d(10), inner_w, h);
                    } else {
                        place(self.child(*id), inner_x, y, inner_w, 0);
                    }
                }
                Slot::Field(id) => self.place_field(self.child(*id), inner_x, y, inner_w),
                Slot::Combo(id) => self.place_combo(self.child(*id), inner_x, y, inner_w),
                Slot::FieldWith(id, side) => {
                    let side_w = d(72);
                    self.place_field(self.child(*id), inner_x, y, inner_w - side_w - d(8));
                    place(self.child(*side), inner_x + inner_w - side_w, y, side_w, sh);
                }
                Slot::TagRow => {
                    let gap = d(8);
                    let add_w = d(56);
                    let new_w = d(124);
                    let pick_w = (inner_w - add_w - new_w - gap * 2).max(d(100));
                    place(self.child(ID_TAG_PICK), inner_x, y, pick_w, sh);
                    let new_x = inner_x + pick_w + gap;
                    self.place_field(self.child(ID_TAG_NEW), new_x, y, new_w);
                    place(self.child(ID_TAG_ADD), new_x + new_w + gap, y, add_w, sh);
                }
                Slot::LevelRow => {
                    let cw = inner_w / 3;
                    place(self.child(ID_SECRET_VISIBLE), inner_x, y, cw, sh);
                    place(
                        self.child(ID_SECRET_HIDDEN),
                        inner_x + cw - 1,
                        y,
                        cw + 1,
                        sh,
                    );
                    place(
                        self.child(ID_SECRET_SECRET),
                        inner_x + cw * 2 - 1,
                        y,
                        inner_w - cw * 2 + 1,
                        sh,
                    );
                }
                Slot::Buttons(ids) => {
                    let mut bx = inner_x;
                    for id in *ids {
                        let c = self.child(*id);
                        if !c.is_null() && shown(c) {
                            let bw = if *ids == [ID_OK] {
                                inner_w
                            } else {
                                self.button_width(c)
                            };
                            place(c, bx, y, bw, sh);
                            bx += bw + d(8);
                        }
                    }
                }
            }
            y += sh;
        }
    }

    fn layout_panel_form(&self, w: i32, top: i32, body_h: i32, slots: &[Slot]) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(20);
        let panel_pad = d(16);
        let panel_w = (w - margin * 2).min(d(480));
        let inner_w = (panel_w - panel_pad * 2).max(0);
        let panel_x = (w - panel_w) / 2;
        let inner_x = panel_x + panel_pad;

        let title = self.child(ID_TITLE);
        let title_h = text_height(title, panel_w, self.font(Style::Title));

        let slot_h = |slot: &Slot| -> i32 {
            match slot {
                Slot::Gap(g) => d(*g),
                Slot::Text(id) => text_height(
                    self.child(*id),
                    inner_w,
                    self.font(Style::of(self.child(*id))),
                ),
                Slot::Error(id) => {
                    let h = text_height(
                        self.child(*id),
                        inner_w,
                        self.font(Style::of(self.child(*id))),
                    );
                    if h > 0 { d(10) + h + d(12) } else { d(12) }
                }
                Slot::Field(_)
                | Slot::FieldWith(..)
                | Slot::Combo(_)
                | Slot::TagRow
                | Slot::LevelRow => d(FIELD_HEIGHT),
                Slot::Buttons(_) => d(BUTTON_HEIGHT),
            }
        };

        let panel_content_h: i32 = slots.iter().map(slot_h).sum();
        let panel_h = panel_content_h + panel_pad * 2;
        let total_h = margin + title_h + d(12) + panel_h + margin;
        let active = self.page_hwnd();

        let scrollable = self.is_scrollable_form();
        let scroll = if scrollable && total_h > body_h {
            let max_scroll = (total_h - body_h).max(0);
            let cur = self.edit_scroll.get().clamp(0, max_scroll);
            self.edit_scroll.set(cur);
            self.edit_max_scroll.set(max_scroll);
            self.edit_page_h.set(body_h);
            let info = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_PAGE | SIF_POS | SIF_RANGE,
                nMin: 0,
                nMax: total_h.saturating_sub(1),
                nPage: body_h.max(1) as u32,
                nPos: cur,
                nTrackPos: 0,
            };
            unsafe {
                if !has_style(active, WS_VSCROLL) {
                    ShowScrollBar(active, SB_VERT, 1);
                }
                SetScrollInfo(active, SB_VERT, &info, 1);
            }
            cur
        } else {
            self.edit_scroll.set(0);
            self.edit_max_scroll.set(0);
            self.edit_page_h.set(body_h);
            if scrollable && has_style(active, WS_VSCROLL) {
                unsafe { ShowScrollBar(active, SB_VERT, 0) };
            }
            0
        };

        let title_y = top + margin - scroll;
        place(title, panel_x, title_y, panel_w, title_h);

        let panel_y = title_y + title_h + d(12);
        self.chrome().borrow_mut().panels.push(RECT {
            left: panel_x,
            top: panel_y,
            right: panel_x + panel_w,
            bottom: panel_y + panel_h,
        });

        let mut y = panel_y + panel_pad;
        for slot in slots {
            let sh = slot_h(slot);
            match slot {
                Slot::Gap(_) => {}
                Slot::Text(id) => place(self.child(*id), inner_x, y, inner_w, sh),
                Slot::Error(id) => {
                    let h = text_height(
                        self.child(*id),
                        inner_w,
                        self.font(Style::of(self.child(*id))),
                    );
                    if h > 0 {
                        place(self.child(*id), inner_x, y + d(10), inner_w, h);
                    } else {
                        place(self.child(*id), inner_x, y, inner_w, 0);
                    }
                }
                Slot::Field(id) => self.place_field(self.child(*id), inner_x, y, inner_w),
                Slot::Combo(id) => self.place_combo(self.child(*id), inner_x, y, inner_w),
                Slot::FieldWith(id, side) => {
                    let side_w = d(72);
                    self.place_field(self.child(*id), inner_x, y, inner_w - side_w - d(8));
                    place(self.child(*side), inner_x + inner_w - side_w, y, side_w, sh);
                }
                Slot::TagRow => {
                    let gap = d(8);
                    let add_w = d(56);
                    let new_w = d(124);
                    let pick_w = (inner_w - add_w - new_w - gap * 2).max(d(100));
                    place(self.child(ID_TAG_PICK), inner_x, y, pick_w, sh);
                    let new_x = inner_x + pick_w + gap;
                    self.place_field(self.child(ID_TAG_NEW), new_x, y, new_w);
                    place(self.child(ID_TAG_ADD), new_x + new_w + gap, y, add_w, sh);
                }
                Slot::LevelRow => {
                    let cw = inner_w / 3;
                    place(self.child(ID_SECRET_VISIBLE), inner_x, y, cw, sh);
                    place(
                        self.child(ID_SECRET_HIDDEN),
                        inner_x + cw - 1,
                        y,
                        cw + 1,
                        sh,
                    );
                    place(
                        self.child(ID_SECRET_SECRET),
                        inner_x + cw * 2 - 1,
                        y,
                        inner_w - cw * 2 + 1,
                        sh,
                    );
                }
                Slot::Buttons(ids) => {
                    let mut bx = inner_x;
                    for id in *ids {
                        let c = self.child(*id);
                        if !c.is_null() && shown(c) {
                            let bw = self.button_width(c);
                            place(c, bx, y, bw, sh);
                            bx += bw + d(8);
                        }
                    }
                }
            }
            y += sh;
        }
    }

    fn layout_tags(&self, w: i32, top: i32, body_h: i32) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(24);
        let panel_pad = d(20);
        let panel_w = (w - margin * 2).min(d(480));
        let inner_w = (panel_w - panel_pad * 2).max(0);
        let panel_x = (w - panel_w) / 2;
        let inner_x = panel_x + panel_pad;

        let title = self.child(ID_TITLE);
        let title_h = text_height(title, panel_w, self.font(Style::Title));
        place(title, panel_x, top + margin, panel_w, title_h);

        let panel_y = top + margin + title_h + d(16);
        let panel_h = (body_h - margin * 2 - title_h - d(16)).max(d(280));
        self.chrome().borrow_mut().panels.push(RECT {
            left: panel_x,
            top: panel_y,
            right: panel_x + panel_w,
            bottom: panel_y + panel_h,
        });

        let back_h = d(BUTTON_HEIGHT);
        let err_h =
            text_height(self.child(ID_ERROR), inner_w, self.font(Style::PanelError)).max(d(18));
        let row_h = d(FIELD_HEIGHT);
        let lbl_h = d(18);
        let search_h = d(FIELD_HEIGHT);
        let bottom_area = lbl_h + d(6) + row_h + d(10) + err_h + d(10) + back_h + panel_pad;
        let list_h = (panel_h - panel_pad - search_h - d(8) - bottom_area - d(12)).max(d(80));

        let search_y = panel_y + panel_pad;
        self.place_field(self.child(ID_TAGS_SEARCH), inner_x, search_y, inner_w);
        let lb_y = search_y + search_h + d(8);
        place(self.child(ID_TAGS_LIST), inner_x, lb_y, inner_w, list_h);

        let mut y = lb_y + list_h + d(12);
        place(self.child(ID_LABEL_BASE), inner_x, y, inner_w, lbl_h);
        y += lbl_h + d(6);

        let del_w = self.button_width(self.child(ID_TAG_DELETE));
        let save_w = self.button_width(self.child(ID_TAG_SAVE));
        let gap = d(8);
        let field_w = (inner_w - del_w - save_w - gap * 2).max(d(100));
        self.place_field(self.child(ID_TAG_NAME), inner_x, y, field_w);
        place(
            self.child(ID_TAG_SAVE),
            inner_x + field_w + gap,
            y,
            save_w,
            row_h,
        );
        place(
            self.child(ID_TAG_DELETE),
            inner_x + field_w + gap + save_w + gap,
            y,
            del_w,
            row_h,
        );
        y += row_h + d(10);

        place(self.child(ID_ERROR), inner_x, y, inner_w, err_h);
        y += err_h + d(10);

        let back = self.child(ID_BACK);
        place(back, inner_x, y, self.button_width(back), back_h);
    }

    fn layout_import(&self, w: i32, top: i32, body_h: i32) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(24);
        let panel_pad = d(20);
        let panel_w = (w - margin * 2).min(d(520));
        let inner_w = (panel_w - panel_pad * 2).max(0);
        let panel_x = (w - panel_w) / 2;
        let inner_x = panel_x + panel_pad;

        let title = self.child(ID_TITLE);
        let title_h = text_height(title, panel_w, self.font(Style::Title));
        place(title, panel_x, top + margin, panel_w, title_h);

        let panel_y = top + margin + title_h + d(16);
        let panel_h = (body_h - margin * 2 - title_h - d(16)).max(d(280));
        self.chrome().borrow_mut().panels.push(RECT {
            left: panel_x,
            top: panel_y,
            right: panel_x + panel_w,
            bottom: panel_y + panel_h,
        });

        let hint = self.child(ID_HINT);
        let hint_h = text_height(hint, inner_w, self.font(Style::PanelMuted));
        let detail = self.child(ID_IMPORT_DETAIL);
        let detail_h = text_height(detail, inner_w, self.font(Style::PanelLabel));
        let err = self.child(ID_ERROR);
        let err_h = text_height(err, inner_w, self.font(Style::of(err)));
        let btn_h = d(BUTTON_HEIGHT);

        let mut y = panel_y + panel_pad;
        place(hint, inner_x, y, inner_w, hint_h);
        y += hint_h + d(4);
        let code = self.child(ID_IMPORT_CODE);
        let code_h = text_height(code, inner_w, self.font(Style::PanelMono));
        place(code, inner_x, y, inner_w, code_h);
        y += code_h + d(4);
        let warn = self.child(ID_IMPORT_WARN);
        let warn_h = text_height(warn, inner_w, self.font(Style::PanelMuted));
        place(warn, inner_x, y, inner_w, warn_h);
        y += warn_h + d(12);

        if detail_h > 0 {
            place(detail, inner_x, y, inner_w, detail_h);
            y += detail_h + d(10);
        } else {
            place(detail, inner_x, y, inner_w, 0);
        }

        let btn_y = panel_y + panel_h - panel_pad - btn_h;
        let err_top = if err_h > 0 {
            btn_y - d(12) - err_h
        } else {
            btn_y
        };
        place(err, inner_x, err_top, inner_w, err_h);

        let lb = self.child(ID_IMPORT_LIST);
        if shown(lb) {
            let lb_h = (err_top - y - d(12)).max(d(80));
            place(lb, inner_x, y, inner_w, lb_h);
        } else {
            place(lb, inner_x, y, inner_w, 0);
        }

        let mut bx = inner_x;
        for id in [
            ID_IMPORT_CHOOSE,
            ID_IMPORT_CONFIRM,
            ID_IMPORT_KEEP,
            ID_IMPORT_DELETE,
            ID_BACK,
        ] {
            let c = self.child(id);
            if !c.is_null() && shown(c) {
                let bw = self.button_width(c);
                place(c, bx, btn_y, bw, btn_h);
                bx += bw + d(8);
            }
        }
    }

    fn layout_settings(&self, w: i32, top: i32, body_h: i32, section: SettingsSection) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let nav_w = d(NAV_WIDTH);
        let pad = d(24);
        let panel_pad = d(20);

        // Right hairline divider between side navigation and content.
        self.chrome().borrow_mut().dividers.push(RECT {
            left: nav_w - 1,
            top,
            right: nav_w,
            bottom: top + body_h,
        });

        let back = self.child(ID_BACK);
        place(back, d(16), top + d(16), nav_w - d(32), d(BUTTON_HEIGHT));

        let mut nav_y = top + d(16) + d(BUTTON_HEIGHT) + d(16);
        for id in [
            ID_NAV_GENERAL,
            ID_NAV_SECURITY,
            ID_NAV_APPEARANCE,
            ID_NAV_PROFILE,
        ] {
            let item = self.child(id);
            if item.is_null() {
                continue;
            }
            place(item, 0, nav_y, nav_w - 1, d(NAV_ITEM_HEIGHT));
            nav_y += d(NAV_ITEM_HEIGHT);
        }

        let content_x = nav_w + pad;
        let content_w = (w - content_x - pad).max(d(240));
        let heading = self.child(ID_TITLE);
        let heading_h = text_height(heading, content_w, self.font(Style::Section));
        let heading_y = top + pad;
        place(heading, content_x, heading_y, content_w, heading_h);

        let panel_y = heading_y + heading_h + d(12);
        let row_h = d(72);

        let has_startup = !self.child(ID_STARTUP).is_null();
        let link = self.child(ID_STARTUP_LINK);
        // The link to Windows Settings has a row, joined to the toggle's.
        let has_link = !link.is_null() && shown(link);
        let after_startup = 1 + usize::from(has_startup) + usize::from(has_link);
        let rows: usize = match section {
            SettingsSection::General => after_startup + 2,
            SettingsSection::Security => 5,
            SettingsSection::Appearance => 2,
            SettingsSection::Profile => 3,
        };
        let panel_h = row_h * rows as i32;
        self.chrome().borrow_mut().panels.push(RECT {
            left: content_x,
            top: panel_y,
            right: content_x + content_w,
            bottom: panel_y + panel_h,
        });

        for i in 1..rows {
            // The name's field belongs to the row of its label.
            if section == SettingsSection::Profile && i == 1 {
                continue;
            }
            if section == SettingsSection::General && has_link && i == 2 {
                continue;
            }
            let dy = panel_y + i as i32 * row_h;
            self.chrome().borrow_mut().dividers.push(RECT {
                left: content_x + panel_pad,
                top: dy,
                right: content_x + content_w - panel_pad,
                bottom: dy + 1,
            });
        }

        let place_row_text = |row: usize, title_id: i32, desc_id: i32, right_w: i32| {
            let ry = panel_y + row as i32 * row_h;
            let text_w = (content_w - panel_pad * 2 - right_w - d(16)).max(d(100));
            place(
                self.child(title_id),
                content_x + panel_pad,
                ry + d(16),
                text_w,
                d(20),
            );
            place(
                self.child(desc_id),
                content_x + panel_pad,
                ry + d(38),
                text_w,
                d(18),
            );
            (ry, content_x + content_w - panel_pad - right_w)
        };

        match section {
            SettingsSection::Profile => {
                place_row_text(0, ID_LABEL_BASE, ID_LABEL_BASE + 1, 0);
                // Too narrow beside its label at the minimum window width.
                let rename = self.child(ID_PROFILE_RENAME);
                let rename_w = self.button_width(rename);
                let inner = content_w - panel_pad * 2;
                let (x, y) = (content_x + panel_pad, panel_y + row_h + d(6));
                self.place_field(self.child(ID_PROFILE_NAME), x, y, inner - rename_w - d(8));
                place(rename, x + inner - rename_w, y, rename_w, d(FIELD_HEIGHT));

                let delete = self.child(ID_PROFILE_DELETE);
                let bw = self.button_width(delete);
                let (ry, rx) = place_row_text(2, ID_LABEL_BASE + 2, ID_LABEL_BASE + 3, bw);
                place(
                    delete,
                    rx,
                    ry + (row_h - d(BUTTON_HEIGHT)) / 2,
                    bw,
                    d(BUTTON_HEIGHT),
                );
            }
            SettingsSection::General => {
                let seg_w = d(216);
                let (ry, rx) = place_row_text(0, ID_LABEL_BASE, ID_LABEL_BASE + 1, seg_w);
                let cy = ry + (row_h - d(BUTTON_HEIGHT)) / 2;
                let cell1 = d(132);
                let cell2 = seg_w - cell1;
                place(self.child(ID_CLOSE_TRAY), rx, cy, cell1, d(BUTTON_HEIGHT));
                place(
                    self.child(ID_CLOSE_QUIT),
                    rx + cell1 - 1,
                    cy,
                    cell2 + 1,
                    d(BUTTON_HEIGHT),
                );

                if has_startup {
                    let (ry, rx) =
                        place_row_text(1, ID_LABEL_BASE + 6, ID_LABEL_BASE + 7, d(TOGGLE_WIDTH));
                    self.place_toggle(ID_STARTUP, rx, ry, row_h);
                }
                if has_link {
                    place(
                        link,
                        content_x + panel_pad,
                        panel_y + 2 * row_h + d(6),
                        self.button_width(link),
                        d(BUTTON_HEIGHT),
                    );
                }

                let import_btn = self.child(ID_IMPORT_CSV);
                let iw = self.button_width(import_btn).max(d(120));
                let (ry, rx) =
                    place_row_text(after_startup, ID_LABEL_BASE + 2, ID_LABEL_BASE + 3, iw);
                place(
                    import_btn,
                    rx,
                    ry + (row_h - d(BUTTON_HEIGHT)) / 2,
                    iw,
                    d(BUTTON_HEIGHT),
                );

                let quit = self.child(ID_QUIT);
                let qw = self.button_width(quit).max(d(120));
                let (ry, rx) =
                    place_row_text(after_startup + 1, ID_LABEL_BASE + 4, ID_LABEL_BASE + 5, qw);
                place(
                    quit,
                    rx,
                    ry + (row_h - d(BUTTON_HEIGHT)) / 2,
                    qw,
                    d(BUTTON_HEIGHT),
                );
            }
            SettingsSection::Security => {
                let combo_w = d(196);
                let combos = [
                    (0, ID_LABEL_BASE, ID_LABEL_BASE + 1, ID_AUTOLOCK),
                    (2, ID_LABEL_BASE + 2, ID_LABEL_BASE + 3, ID_CACHE),
                    (3, ID_LABEL_BASE + 4, ID_LABEL_BASE + 5, ID_CLIPCLEAR),
                ];
                for (row, lid, did, cid) in combos {
                    let (ry, rx) = place_row_text(row, lid, did, combo_w);
                    let c = self.child(cid);
                    // Native COMBOBOX height includes its dropdown list.
                    place(c, rx, ry + (row_h - d(FIELD_HEIGHT)) / 2, combo_w, d(240));
                    unsafe {
                        SendMessageW(
                            c,
                            CB_SETITEMHEIGHT,
                            usize::MAX,
                            d(FIELD_HEIGHT - 2) as isize,
                        );
                        SendMessageW(c, CB_SETITEMHEIGHT, 0, d(36) as isize);
                    }
                }
                let (ry, rx) =
                    place_row_text(1, ID_LABEL_BASE + 8, ID_LABEL_BASE + 9, d(TOGGLE_WIDTH));
                self.place_toggle(ID_OS_LOCK, rx, ry, row_h);
                // The one title too long for a line in the narrowest window.
                let title = self.child(ID_LABEL_BASE + 8);
                let font = self.font(Style::PanelLabel);
                let text_x = content_x + panel_pad;
                let text_w = rx - d(16) - text_x;
                let title_h = text_height(title, text_w, font);
                if title_h > text_height(title, i32::from(i16::MAX), font) {
                    let y = ry + (row_h - title_h - d(20)) / 2;
                    place(title, text_x, y, text_w, title_h);
                    let hint = self.child(ID_LABEL_BASE + 9);
                    place(hint, text_x, y + title_h + d(2), text_w, d(18));
                }

                let chg = self.child(ID_CHANGE_MASTER);
                let bw = self.button_width(chg);
                let (ry, rx) = place_row_text(4, ID_LABEL_BASE + 6, ID_LABEL_BASE + 7, bw);
                place(
                    chg,
                    rx,
                    ry + (row_h - d(BUTTON_HEIGHT)) / 2,
                    bw,
                    d(BUTTON_HEIGHT),
                );
            }
            SettingsSection::Appearance => {
                let seg_w = d(216);
                let (ry, rx) = place_row_text(0, ID_LABEL_BASE, ID_LABEL_BASE + 1, seg_w);
                let cy = ry + (row_h - d(BUTTON_HEIGHT)) / 2;
                let cw = seg_w / 3;
                place(self.child(ID_THEME_SYSTEM), rx, cy, cw, d(BUTTON_HEIGHT));
                place(
                    self.child(ID_THEME_LIGHT),
                    rx + cw - 1,
                    cy,
                    cw + 1,
                    d(BUTTON_HEIGHT),
                );
                place(
                    self.child(ID_THEME_DARK),
                    rx + cw * 2 - 1,
                    cy,
                    seg_w - cw * 2 + 1,
                    d(BUTTON_HEIGHT),
                );
                let (ry, rx) =
                    place_row_text(1, ID_LABEL_BASE + 2, ID_LABEL_BASE + 3, d(TOGGLE_WIDTH));
                self.place_toggle(ID_COMPACT, rx, ry, row_h);
            }
        }

        let err = self.child(ID_ERROR);
        let err_h = text_height(err, content_w, self.font(Style::of(err)));
        place(err, content_x, panel_y + panel_h + d(12), content_w, err_h);
    }

    fn layout_list(&self, w: i32, top: i32, body_h: i32) {
        self.list_size.set((w, body_h));
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(if self.is_popup() { 16 } else { 24 });
        let tab_h = d(34);
        let tab_bar_h = tab_h + d(12);
        let bar_h = tab_bar_h + d(FIELD_HEIGHT) + d(18);
        let filter_open = self.is_main() && self.list.filter_open.get();
        let total_bar_h = bar_h + if filter_open { d(FILTER_PANEL_H) } else { 0 };

        {
            let mut chrome = self.chrome().borrow_mut();
            chrome.bars.push(RECT {
                left: 0,
                top,
                right: w,
                bottom: top + total_bar_h,
            });
            chrome.dividers.push(RECT {
                left: 0,
                top: top + total_bar_h - 1,
                right: w,
                bottom: top + total_bar_h,
            });
        }

        // Accounts | Secrets joined tabs above the search toolbar.
        let tab_y = top + d(10);
        let tab_w = ((w - margin * 2) / 2).min(d(160)).max(d(88));
        place(self.child(ID_TAB_ACCOUNTS), margin, tab_y, tab_w, tab_h);
        place(
            self.child(ID_TAB_SECRETS),
            margin + tab_w - 1,
            tab_y,
            tab_w + 1,
            tab_h,
        );
        raise_active_tab(self);

        let ctrl_y = top + tab_bar_h + d(6);
        let mut right = w - margin;
        for id in [ID_LOCK, ID_SETTINGS, ID_TAGS, ID_ADD] {
            let c = self.child(id);
            if !c.is_null() {
                let bw = self.button_width(c);
                right -= bw;
                place(c, right, ctrl_y, bw, d(FIELD_HEIGHT));
                right -= d(8);
            }
        }
        let filter_btn = self.child(ID_FILTER);
        if !filter_btn.is_null() {
            let fw = d(FIELD_HEIGHT);
            right -= fw;
            place(filter_btn, right, ctrl_y, fw, d(FIELD_HEIGHT));
            let fstyle = if self.list.is_filter_active() {
                Style::IconActive
            } else {
                Style::Icon
            };
            fstyle.apply(filter_btn);
            set_font(filter_btn, self.font(fstyle));
            invalidate(filter_btn);
            right -= d(4);
        }
        self.place_field(
            self.child(ID_SEARCH),
            margin,
            ctrl_y,
            (right - margin).max(d(120)),
        );

        if self.is_main() {
            let fp = self.child(ID_FILTER_PLATFORM);
            let fe = self.child(ID_FILTER_EMAIL);
            let ft = self.child(ID_FILTER_TAGS);
            let fc = self.child(ID_FILTER_CLEAR);
            let is_secrets = self.list.tab.get() == ListTab::Secrets;
            if filter_open {
                let fy = top + bar_h + d(6);
                let fh = d(FIELD_HEIGHT);
                let gap = d(8);
                let clear_w = self.button_width(fc);
                if is_secrets {
                    show_if_changed(fp, false);
                    show_if_changed(fe, false);
                    let tw = (w - margin * 2 - clear_w - gap).max(d(120));
                    place(ft, margin, fy, tw, fh);
                    show_if_changed(ft, true);
                    place(fc, margin + tw + gap, fy, clear_w, fh);
                    show_if_changed(fc, true);
                } else {
                    let avail = (w - margin * 2 - clear_w - gap * 3).max(d(180));
                    let pw = avail / 3;
                    let ew = avail / 3;
                    let tw = avail - pw - ew;
                    let mut fx = margin;
                    for (c, cw) in [(fp, pw), (fe, ew), (ft, tw)] {
                        place(c, fx, fy, cw, fh);
                        show_if_changed(c, true);
                        fx += cw + gap;
                    }
                    place(fc, fx, fy, clear_w, fh);
                    show_if_changed(fc, true);
                }
            } else {
                for c in [fp, fe, ft, fc] {
                    if !c.is_null() {
                        show_if_changed(c, false);
                    }
                }
            }
        }

        let footer_h = d(BUTTON_HEIGHT);
        let footer_y = top + body_h - footer_h - d(12);
        let open = self.child(ID_OPEN);
        let mut status_right = w - margin;
        if !open.is_null() {
            let bw = self.button_width(open);
            place(open, w - margin - bw, footer_y, bw, footer_h);
            status_right = w - margin - bw - d(8);
        }
        place(
            self.child(ID_STATUS),
            margin,
            footer_y + (footer_h - d(18)) / 2,
            (status_right - margin).max(0),
            d(18),
        );

        let list_top = top + total_bar_h + d(12);
        let list_h = (footer_y - list_top - d(12)).max(0);
        place(
            self.child(ID_LIST),
            margin,
            list_top,
            (w - margin * 2).max(0),
            list_h,
        );
    }

    fn apply_secret_masking(&self, level: SecretLevel) {
        let field = self.child(ID_SECRET_VALUE);
        let button = self.child(ID_SHOW);
        if field.is_null() {
            return;
        }
        match level {
            SecretLevel::Visible => {
                unsafe { SendMessageW(field, EM_SETPASSWORDCHAR, 0, 0) };
                if !button.is_null() {
                    set_text(button, BTN_SHOW);
                    Style::Outline.apply(button);
                    set_font(button, self.font(Style::Outline));
                    show_if_changed(button, false);
                    unsafe { EnableWindow(button, 0) };
                }
            }
            SecretLevel::Hidden | SecretLevel::Secret => {
                unsafe { SendMessageW(field, EM_SETPASSWORDCHAR, PASSWORD_MASK, 0) };
                if !button.is_null() {
                    set_text(button, BTN_SHOW);
                    Style::Outline.apply(button);
                    set_font(button, self.font(Style::Outline));
                    unsafe { EnableWindow(button, 1) };
                    show_if_changed(button, true);
                    invalidate(button);
                }
            }
        }
        invalidate(field);
    }

    fn show_toggle(&self) {
        let field_id = match self.page.get() {
            Page::EditSecret(_) => ID_SECRET_VALUE,
            _ => ID_PASS,
        };
        let field = self.child(field_id);
        let button = self.child(ID_SHOW);
        let masked = unsafe { SendMessageW(field, EM_GETPASSWORDCHAR, 0, 0) } != 0;
        unsafe {
            SendMessageW(
                field,
                EM_SETPASSWORDCHAR,
                if masked { 0 } else { PASSWORD_MASK },
                0,
            );
        }
        let style = if masked {
            Style::Primary
        } else {
            Style::Outline
        };
        set_text(button, if masked { BTN_HIDE } else { BTN_SHOW });
        style.apply(button);
        set_font(button, self.font(style));
        invalidate(field);
        invalidate(button);
    }
}

enum Slot {
    Text(i32),
    Gap(i32),
    Error(i32),
    Field(i32),
    FieldWith(i32, i32),
    Combo(i32),
    TagRow,
    LevelRow,
    Buttons(&'static [i32]),
}

/// Runs a click after the button's own message handling has finished, because
/// most actions destroy the page the button is on.
pub fn on_click(s: &'static Surface, id: i32) {
    if id == ID_OK && click_focused_button(s) {
        return;
    }
    // WM_APP_CLICK is posted asynchronously; ignore stale clicks from a page
    // that has already been torn down.
    if id < list::ROW_BASE && id != ID_OK && id != ID_BACK && s.child(id).is_null() {
        return;
    }
    if id < list::ROW_BASE {
        report_press(s, button_name(s, id), None);
    }
    match id {
        ID_OK => match s.page.get() {
            Page::Setup if !s.child(ID_PROFILE_NAME).is_null() => profiles::create(s, false),
            Page::Setup => create_vault(s),
            Page::AddProfile { replacing } => profiles::create(s, replacing),
            Page::RemoveProfile => profiles::remove(s),
            Page::DeleteProfile => profiles::delete(s),
            Page::Settings(SettingsSection::Profile) => profiles::rename(s),
            Page::Unlock => app().begin_unlock(s),
            Page::Edit(account) => save_account(s, account),
            Page::EditSecret(secret) => save_secret(s, secret),
            Page::ChangeMaster => change_master(s),
            Page::List
            | Page::Tags
            | Page::PendingPassword
            | Page::Settings(_)
            | Page::Invalid { .. } => {}
            Page::Import => {
                // The borrow must end first: each action borrows it mutably.
                let action = match &*s.import_state.borrow() {
                    ImportPhase::Idle | ImportPhase::Problems { .. } => ID_IMPORT_CHOOSE,
                    ImportPhase::Preview { .. } => ID_IMPORT_CONFIRM,
                    ImportPhase::Done { .. } => ID_IMPORT_KEEP,
                };
                match action {
                    ID_IMPORT_CHOOSE => choose_import_file(s),
                    ID_IMPORT_CONFIRM => confirm_import(s),
                    _ => s.goto(Page::Settings(SettingsSection::General)),
                }
            }
        },
        ID_BACK => {
            if matches!(s.page.get(), Page::Edit(_)) && !confirm_leave_edit(s) {
                return;
            }
            let has_search = s.page.get() == Page::List && !get_text(s.child(ID_SEARCH)).is_empty();
            match s.page.get().back(s.is_popup(), has_search) {
                // Where "locked" is depends on the selected profile.
                BackAction::Goto(Page::Unlock) => app().go_home(),
                BackAction::Goto(page) => s.goto(page),
                BackAction::HidePopup => app().hide_popup(),
                BackAction::ClearSearch => set_text(s.child(ID_SEARCH), ""),
                BackAction::None => {}
            }
        }
        ID_TAB_ACCOUNTS => switch_tab(s, ListTab::Accounts),
        ID_TAB_SECRETS => switch_tab(s, ListTab::Secrets),
        ID_ADD => match s.list.tab.get() {
            ListTab::Accounts => {
                app().ctrl.borrow_mut().begin_edit(None);
                s.goto(Page::Edit(None));
            }
            ListTab::Secrets => s.goto(Page::EditSecret(None)),
        },
        ID_SECRET_VISIBLE => set_secret_level(s, SecretLevel::Visible),
        ID_SECRET_HIDDEN => set_secret_level(s, SecretLevel::Hidden),
        ID_SECRET_SECRET => set_secret_level(s, SecretLevel::Secret),
        ID_TAGS => s.goto(Page::Tags),
        ID_FILTER => {
            let open = !s.list.filter_open.get();
            s.list.filter_open.set(open);
            if open {
                refresh_filter_buttons(s);
            } else {
                filter_popup::close();
            }
            s.layout();
        }
        ID_FILTER_PLATFORM => {
            filter_popup::on_button(s, FilterKind::Platform, s.child(ID_FILTER_PLATFORM));
        }
        ID_FILTER_EMAIL => {
            filter_popup::on_button(s, FilterKind::Email, s.child(ID_FILTER_EMAIL));
        }
        ID_FILTER_TAGS => {
            filter_popup::on_button(s, FilterKind::Tags, s.child(ID_FILTER_TAGS));
        }
        ID_FILTER_CLEAR => {
            s.list.filter.borrow_mut().clear_facets();
            filter_popup::close();
            refresh_filter_buttons(s);
            let query = get_text(s.child(ID_SEARCH));
            s.list.top.set(0);
            list::refilter(s, &query);
            s.layout();
        }
        ID_TAG_PICK => {
            let tags = app().ctrl.borrow().tags().to_vec();
            let selected = s.edit_tags.borrow().selected.clone();
            let opened = app().ctrl.borrow().generation();
            if let Some(toggled) = show_tag_menu(s.hwnd(), s.child(ID_TAG_PICK), &tags, &selected)
                && app().ctrl.borrow().still_unlocked_since(opened)
            {
                let mut state = s.edit_tags.borrow_mut();
                if let Some(pos) = state.selected.iter().position(|id| *id == toggled) {
                    state.selected.remove(pos);
                } else {
                    state.selected.push(toggled);
                }
                drop(state);
                set_text(s.child(ID_TAG_PICK), &s.edit_tag_button_text());
            }
        }
        ID_TAG_ADD => add_edit_tag(s),
        ID_OPEN_EXISTING => {
            if let Some(existing) = s.duplicate_target.get() {
                if !confirm_leave_edit(s) {
                    return;
                }
                app().ctrl.borrow_mut().begin_edit(Some(existing));
                s.goto(Page::Edit(Some(existing)));
            }
        }
        ID_GEN => generate_password(s),
        ID_GEN_OPTS => generator_popup::on_button(s, s.child(ID_GEN_OPTS)),
        ID_COPY_NEW => copy_new_or_pending(s),
        ID_COPY_CURRENT => app().copy_current(s),
        ID_PENDING_SAVE => pending_save(s),
        ID_PENDING_DISCARD => pending_discard(s),
        ID_START_FRESH => {
            if app().ctrl.borrow().uses_profiles() {
                s.goto(Page::AddProfile { replacing: true });
            } else {
                start_fresh(s);
            }
        }
        ID_LEAVE => {
            let with_profiles = app().ctrl.borrow().uses_profiles();
            if with_profiles {
                profiles::leave();
            } else {
                app().quit();
            }
        }
        ID_PROFILE_ADD if !app().is_unlocking() => {
            s.goto(Page::AddProfile { replacing: false });
        }
        ID_PROFILE_REMOVE if !app().is_unlocking() => s.goto(Page::RemoveProfile),
        ID_NAV_PROFILE => s.goto(Page::Settings(SettingsSection::Profile)),
        ID_PROFILE_RENAME => profiles::rename(s),
        ID_PROFILE_DELETE => s.goto(Page::DeleteProfile),
        ID_TAG_SAVE => save_tag(s),
        ID_TAG_DELETE => delete_tag(s),
        ID_SETTINGS => s.goto(Page::Settings(SettingsSection::General)),
        ID_NAV_GENERAL => s.goto(Page::Settings(SettingsSection::General)),
        ID_NAV_SECURITY => s.goto(Page::Settings(SettingsSection::Security)),
        ID_NAV_APPEARANCE => s.goto(Page::Settings(SettingsSection::Appearance)),
        ID_CLOSE_TRAY => update_close_action(s, CloseAction::Tray),
        ID_CLOSE_QUIT => update_close_action(s, CloseAction::Quit),
        ID_THEME_SYSTEM => update_theme(s, ThemeChoice::System),
        ID_THEME_LIGHT => update_theme(s, ThemeChoice::Light),
        ID_THEME_DARK => update_theme(s, ThemeChoice::Dark),
        ID_OS_LOCK => toggle_os_lock(s),
        ID_STARTUP => toggle_startup(s),
        ID_STARTUP_LINK => open_startup_settings(s),
        ID_COMPACT => toggle_compact(s),
        ID_LOCK => app().lock(),
        ID_OPEN => {
            app().hide_popup();
            app().show_main();
        }
        ID_QUIT => app().quit(),
        ID_CHANGE_MASTER => s.goto(Page::ChangeMaster),
        ID_IMPORT_CSV => s.goto(Page::Import),
        ID_IMPORT_CHOOSE => choose_import_file(s),
        ID_IMPORT_CONFIRM => confirm_import(s),
        ID_IMPORT_DELETE => delete_import_file(s),
        ID_IMPORT_KEEP => s.goto(Page::Settings(SettingsSection::General)),
        ID_SHOW => s.show_toggle(),
        _ if id >= list::ROW_BASE => on_row_click(s, id),
        _ => {}
    }
}

/// Enter arrives as IDOK whatever has focus, because owner-drawn buttons don't
/// count as push buttons to IsDialogMessage. Pressing Enter on, say, Cancel must
/// press Cancel and not the page's main action. Returns whether it did.
fn click_focused_button(s: &Surface) -> bool {
    let focus = unsafe { GetFocus() };
    let other_button = !focus.is_null()
        && is_class(focus, "button")
        && unsafe { GetDlgCtrlID(focus) } != ID_OK
        && unsafe { GetAncestor(focus, GA_ROOT) } == s.hwnd();
    if other_button {
        unsafe { SendMessageW(focus, BM_CLICK, 0, 0) };
    }
    other_button
}

fn report_press(s: &Surface, button: &'static str, account: Option<&AccountId>) {
    observe::emit(|| Event::ButtonPressed {
        window: s.window(),
        button,
        account: account.map(AccountRef::new),
    });
}

/// Fixed labels for the log, so it never depends on text read from a control.
fn button_name(s: &Surface, id: i32) -> &'static str {
    match id {
        ID_OK => s.page.get().ok_button_label(),
        ID_BACK => BTN_BACK,
        ID_ADD => BTN_ADD,
        ID_TAGS => BTN_TAGS,
        ID_FILTER => BTN_FILTER,
        ID_SETTINGS => BTN_SETTINGS,
        ID_LOCK => BTN_LOCK,
        ID_OPEN => BTN_OPEN,
        ID_QUIT => BTN_QUIT,
        ID_CHANGE_MASTER => BTN_CHANGE_MASTER,
        ID_SHOW => BTN_SHOW_HIDE,
        ID_START_FRESH => BTN_START_FRESH,
        ID_LEAVE => BTN_LEAVE,
        ID_OPEN_EXISTING => BTN_OPEN_EXISTING,
        ID_TAG_PICK | ID_FILTER_TAGS => BTN_TAGS,
        ID_FILTER_PLATFORM => "Filter platform",
        ID_FILTER_EMAIL => "Filter email",
        ID_TAG_ADD | ID_TAG_SAVE => "Save tag",
        ID_TAG_DELETE => "Delete tag",
        ID_FILTER_CLEAR => "Clear filters",
        ID_NAV_GENERAL => "General",
        ID_NAV_SECURITY => "Security",
        ID_NAV_APPEARANCE => "Appearance",
        ID_NAV_PROFILE => BTN_PROFILE,
        ID_PROFILE_ADD => BTN_ADD_PROFILE,
        ID_PROFILE_REMOVE => BTN_REMOVE_PROFILE,
        ID_PROFILE_RENAME => BTN_RENAME_PROFILE,
        ID_PROFILE_DELETE => BTN_DELETE_PROFILE,
        ID_CLOSE_TRAY => "Minimize to tray",
        ID_CLOSE_QUIT => "Quit",
        ID_THEME_SYSTEM => "Theme: System",
        ID_THEME_LIGHT => "Theme: Light",
        ID_THEME_DARK => "Theme: Dark",
        ID_OS_LOCK => BTN_OS_LOCK,
        ID_STARTUP => BTN_STARTUP,
        ID_STARTUP_LINK => BTN_STARTUP_SETTINGS,
        ID_COMPACT => BTN_COMPACT_ROWS,
        ID_IMPORT_CSV => BTN_IMPORT_CSV,
        ID_IMPORT_CHOOSE => BTN_CHOOSE_FILE,
        ID_IMPORT_CONFIRM => BTN_IMPORT,
        ID_IMPORT_DELETE => BTN_DELETE_FILE,
        ID_IMPORT_KEEP => BTN_KEEP_FILE,
        ID_TAB_ACCOUNTS => BTN_TAB_ACCOUNTS,
        ID_TAB_SECRETS => BTN_TAB_SECRETS,
        ID_SECRET_VISIBLE => "Level: Visible",
        ID_SECRET_HIDDEN => "Level: Hidden",
        ID_SECRET_SECRET => "Level: Secret",
        ID_GEN => "Generate",
        ID_GEN_OPTS => "Options",
        ID_COPY_NEW if s.page.get() == Page::PendingPassword => "Copy",
        ID_COPY_NEW => "Copy new",
        ID_COPY_CURRENT => "Copy current password",
        ID_PENDING_SAVE => "Save",
        ID_PENDING_DISCARD => "Discard",
        _ => BTN_UNKNOWN,
    }
}

fn raise_active_tab(s: &Surface) {
    let id = match s.list.tab.get() {
        ListTab::Accounts => ID_TAB_ACCOUNTS,
        ListTab::Secrets => ID_TAB_SECRETS,
    };
    let btn = s.child(id);
    if !btn.is_null() {
        unsafe {
            SetWindowPos(
                btn,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

fn switch_tab(s: &Surface, tab: ListTab) {
    if s.list.tab.get() == tab {
        return;
    }
    filter_popup::close();
    s.mask_revealed();
    s.list.tab.set(tab);
    s.list.top.set(0);
    s.list.copied.set(None);
    s.list.copied_secret.set(None);

    let acc_btn = s.child(ID_TAB_ACCOUNTS);
    let sec_btn = s.child(ID_TAB_SECRETS);
    for (btn, active) in [
        (acc_btn, tab == ListTab::Accounts),
        (sec_btn, tab == ListTab::Secrets),
    ] {
        if !btn.is_null() {
            let style = if active { Style::TabActive } else { Style::Tab };
            style.apply(btn);
            set_font(btn, s.font(style));
            invalidate(btn);
        }
    }
    raise_active_tab(s);

    let search = s.child(ID_SEARCH);
    if !search.is_null() {
        let cue = match tab {
            ListTab::Accounts => "Search accounts",
            ListTab::Secrets => "Search secrets",
        };
        unsafe { SendMessageW(search, EM_SETCUEBANNER, 1, wide(cue).as_ptr() as isize) };
        invalidate(search);
    }
    let add = s.child(ID_ADD);
    if !add.is_null() {
        let label = match tab {
            ListTab::Accounts => BTN_ADD,
            ListTab::Secrets => BTN_ADD_SECRET,
        };
        set_text(add, label);
        invalidate(add);
    }

    let query = get_text(search);
    list::refilter(s, &query);
    s.layout();
}

fn set_secret_level(s: &Surface, level: SecretLevel) {
    s.secret_level.set(level);
    for (id, selected) in [
        (ID_SECRET_VISIBLE, level == SecretLevel::Visible),
        (ID_SECRET_HIDDEN, level == SecretLevel::Hidden),
        (ID_SECRET_SECRET, level == SecretLevel::Secret),
    ] {
        let c = s.child(id);
        if !c.is_null() {
            let style = if selected {
                Style::SegmentActive
            } else {
                Style::Segment
            };
            style.apply(c);
            set_font(c, s.font(style));
            unsafe {
                SendMessageW(
                    c,
                    BM_SETCHECK,
                    if selected { BST_CHECKED } else { BST_UNCHECKED } as usize,
                    0,
                );
            }
            invalidate(c);
        }
    }
    s.apply_secret_masking(level);
}

fn on_row_click(s: &'static Surface, id: i32) {
    if s.page.get() != Page::List {
        return;
    }
    let (row, slot) = list::split_row_id(id);
    if s.list.tab.get() == ListTab::Secrets {
        let Some(secret) = list::secret_at(s, row) else {
            return;
        };
        match slot {
            list::SLOT_COPY => {
                report_press(s, RowButton::Copy.label(), Some(&secret));
                app().copy_secret_value(s, secret);
            }
            // Compact rows have no Show (R2).
            list::SLOT_SHOW if !s.list.compact.get() => {
                let already = s
                    .revealed
                    .borrow()
                    .as_ref()
                    .is_some_and(|(rid, _)| *rid == secret);
                if already {
                    report_press(s, BTN_HIDE, Some(&secret));
                    s.mask_revealed();
                } else {
                    report_press(s, BTN_SHOW, Some(&secret));
                    let p = app().platform();
                    // The borrow must end before the list is bound.
                    let revealed = app().ctrl.borrow().reveal_secret(&p, &secret);
                    match revealed {
                        Ok(buf) => {
                            *s.revealed.borrow_mut() = Some((secret, buf));
                            list::bind(s);
                        }
                        Err(msg) => s.set_status(&msg, true),
                    }
                }
            }
            list::SLOT_EDIT => {
                report_press(s, RowButton::Edit.label(), Some(&secret));
                s.goto(Page::EditSecret(Some(secret)));
            }
            list::SLOT_DELETE => {
                report_press(s, RowButton::Delete.label(), Some(&secret));
                delete_secret(s, secret);
            }
            _ => {}
        }
        return;
    }

    let Some(account) = list::account_at(s, row) else {
        return;
    };
    match slot {
        list::SLOT_COPY => {
            report_press(s, RowButton::Copy.label(), Some(&account));
            app().copy_field(s, account, CopyKind::Password);
        }
        list::SLOT_COPY_EMAIL => {
            report_press(s, COPY_EMAIL_LABEL, Some(&account));
            app().copy_field(s, account, CopyKind::Email);
        }
        list::SLOT_COPY_USER => {
            report_press(s, COPY_USERNAME_LABEL, Some(&account));
            app().copy_field(s, account, CopyKind::Username);
        }
        list::SLOT_EDIT => {
            report_press(s, RowButton::Edit.label(), Some(&account));
            app().ctrl.borrow_mut().begin_edit(Some(account));
            s.goto(Page::Edit(Some(account)));
        }
        list::SLOT_DELETE => {
            report_press(s, RowButton::Delete.label(), Some(&account));
            delete_account(s, account);
        }
        _ => {}
    }
}

fn delete_secret(s: &Surface, secret: SecretId) {
    let name = {
        let ctrl = app().ctrl.borrow();
        ctrl.secret(&secret).map(|e| e.name.clone())
    };
    let Some(name) = name else { return };
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Delete secret",
        &delete_secret_confirm_message(name.as_str()),
        "Delete",
    ) || !app().ctrl.borrow().still_unlocked_since(opened)
    {
        return;
    }
    let result = app().ctrl.borrow_mut().delete_secret(&secret);
    match result {
        Ok(true) => {
            s.mask_revealed();
            app().refresh_lists();
        }
        Ok(false) => {}
        Err(message) => s.set_status(&message, true),
    }
}

fn delete_account(s: &Surface, account: AccountId) {
    let name = {
        let ctrl = app().ctrl.borrow();
        ctrl.account(&account).map(|a| a.platform.clone())
    };
    let Some(name) = name else { return };
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Delete account",
        &delete_confirm_message(name.as_str()),
        "Delete",
    ) || !app().ctrl.borrow().still_unlocked_since(opened)
    {
        // The vault may have locked, or even another profile been unlocked.
        return;
    }
    let result = app().ctrl.borrow_mut().delete_account(&account);
    match result {
        Ok(true) => app().refresh_lists(),
        Ok(false) => {}
        Err(message) => s.set_status(&message, true),
    }
}

pub(super) fn local_stamp() -> String {
    let mut st = unsafe { std::mem::zeroed::<SYSTEMTIME>() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

fn start_fresh(s: &Surface) {
    let stamp = local_stamp();
    match apocra::vault::set_aside(&app().vault_path(), &stamp) {
        Ok(_) => s.goto(Page::Setup),
        Err(e) => s.set_message(&e.to_string(), true),
    }
}

fn add_edit_tag(s: &Surface) {
    let raw = get_text(s.child(ID_TAG_NEW));
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let key = normalise(trimmed);
    let existing_id = {
        let ctrl = app().ctrl.borrow();
        ctrl.tags()
            .iter()
            .find(|t| normalise(&t.name) == key)
            .map(|t| t.id)
    };
    {
        let mut state = s.edit_tags.borrow_mut();
        if let Some(id) = existing_id {
            if !state.selected.contains(&id) {
                state.selected.push(id);
            }
        } else if !state.pending.iter().any(|n| normalise(n) == key) {
            state.pending.push(trimmed.to_owned());
        }
    }
    set_text(s.child(ID_TAG_NEW), "");
    set_text(s.child(ID_TAG_PICK), &s.edit_tag_button_text());
}

pub(super) fn with_wait_cursor<R>(f: impl FnOnce() -> R) -> R {
    unsafe {
        let old = SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
        let result = f();
        SetCursor(old);
        result
    }
}

fn create_vault(s: &'static Surface) {
    let master = get_secret(s.child(ID_MASTER));
    let confirm = get_secret(s.child(ID_CONFIRM));
    let path = app().vault_path();
    let result = with_wait_cursor(|| {
        app()
            .ctrl
            .borrow_mut()
            .create_vault(&path, master.as_slice(), confirm.as_slice())
    });
    match result {
        Ok(()) => app().on_unlocked(),
        Err(message) => s.set_message(&message, true),
    }
}

fn change_master(s: &'static Surface) {
    let current = get_secret(s.child(ID_CURRENT));
    let new = get_secret(s.child(ID_MASTER));
    let confirm = get_secret(s.child(ID_CONFIRM));
    let result = with_wait_cursor(|| {
        app().ctrl.borrow_mut().change_master(
            current.as_slice(),
            new.as_slice(),
            confirm.as_slice(),
        )
    });
    match result {
        Ok(true) => {
            s.goto(Page::Settings(SettingsSection::Security));
            s.set_message(MSG_MASTER_CHANGED, false);
        }
        Ok(false) => {}
        Err(message) => s.set_message(&message, true),
    }
}

fn ask_rename_scope(owner: HWND, field: &str, count: usize) -> Option<Scope> {
    let text = format!(
        "Change the {field} on all {count} accounts, or only this one?\n\n\
         Yes = all, No = only this one, Cancel = don't save"
    );
    let choice = unsafe {
        MessageBoxW(
            owner,
            wide(&text).as_ptr(),
            wide("Apocra").as_ptr(),
            MB_YESNOCANCEL | MB_ICONQUESTION,
        )
    };
    match choice {
        IDYES => Some(Scope::All),
        IDNO => Some(Scope::This),
        _ => None,
    }
}

fn save_account(s: &'static Surface, account: Option<AccountId>) {
    let platform = get_text(s.child(ID_PLATFORM));
    let email = get_text(s.child(ID_EMAIL));
    let username = get_text(s.child(ID_USER));
    let tag_names: Vec<String> = {
        let state = s.edit_tags.borrow();
        let ctrl = app().ctrl.borrow();
        let mut names: Vec<String> = ctrl
            .tags()
            .iter()
            .filter(|t| state.selected.contains(&t.id))
            .map(|t| t.name.to_string())
            .collect();
        names.extend(state.pending.iter().cloned());
        names
    };

    // Determine whether platform or email rename prompts are needed without
    // holding any borrow across the modal MessageBoxW.
    let prompts = if let Some(id) = account {
        let ctrl = app().ctrl.borrow();
        if let Some(existing) = ctrl.account(&id) {
            let old_p = existing.platform.trim().to_owned();
            let new_p = platform.trim();
            let ask_p = !existing.damaged
                && !old_p.is_empty()
                && !new_p.is_empty()
                && old_p != new_p
                && ctrl.others_sharing(&id, Field::Platform) > 0;
            let p_count = if ask_p {
                ctrl.others_sharing(&id, Field::Platform) + 1
            } else {
                0
            };

            let old_e = existing.email.trim().to_owned();
            let new_e = email.trim();
            let ask_e = !existing.damaged
                && !old_e.is_empty()
                && !new_e.is_empty()
                && old_e != new_e
                && ctrl.others_sharing(&id, Field::Email) > 0;
            let e_count = if ask_e {
                ctrl.others_sharing(&id, Field::Email) + 1
            } else {
                0
            };
            (p_count, e_count)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };

    let opened = app().ctrl.borrow().generation();
    let mut rename = Rename::default();
    if prompts.0 > 0 {
        let Some(scope) = ask_rename_scope(s.hwnd(), "platform", prompts.0) else {
            return;
        };
        rename.platform = scope;
        if !app().ctrl.borrow().still_unlocked_since(opened) {
            return;
        }
    }
    if prompts.1 > 0 {
        let Some(scope) = ask_rename_scope(s.hwnd(), "email", prompts.1) else {
            return;
        };
        rename.email = scope;
    }

    // Re-check that the app is still unlocked and on the same edit page
    // (auto-lock can fire while a modal message box is open).
    if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != Page::Edit(account) {
        return;
    }

    loop {
        let field = get_secret(s.child(ID_PASS));
        let next = app().ctrl.borrow().save_question(field.as_slice());
        drop(field);
        let question = match next {
            Ok(Some(question)) => question,
            Ok(None) => break,
            Err(message) => {
                s.set_message(&message, true);
                return;
            }
        };
        let (title, text, label) = match question {
            SaveQuestion::DiscardCopied => (
                "Discard copied password?",
                "What you are saving differs from the password you copied. \
                 Discard the copied password and save anyway?",
                "Discard and save",
            ),
            SaveQuestion::ReplacePassword => (
                "Replace password?",
                "This replaces the saved password permanently. Save anyway?",
                "Replace",
            ),
        };
        if !confirm_modal(s.hwnd(), title, text, label) {
            return;
        }
        if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != Page::Edit(account)
        {
            return;
        }
        app().ctrl.borrow_mut().confirm_save(question);
    }

    let password = get_secret(s.child(ID_PASS));
    let new_password = if account.is_some() && password.as_slice().is_empty() {
        None
    } else {
        Some(password.as_slice())
    };
    let tag_refs: Vec<&str> = tag_names.iter().map(String::as_str).collect();
    let draft = AccountDraft {
        platform: &platform,
        email: &email,
        username: &username,
        password: new_password,
        tags: &tag_refs,
    };
    let result = app().ctrl.borrow_mut().save_account(account, draft, rename);
    match result {
        Ok(true) => {
            s.duplicate_target.set(None);
            s.goto(Page::List);
            app().refresh_other_list(s);
        }
        Ok(false) => {}
        Err(Error::Duplicate { existing, reason }) => {
            s.duplicate_target.set(Some(existing));
            let open_btn = s.child(ID_OPEN_EXISTING);
            if !open_btn.is_null() {
                show(open_btn, true);
            }
            s.set_message(&Error::Duplicate { existing, reason }.to_string(), true);
        }
        Err(err) => {
            s.duplicate_target.set(None);
            let open_btn = s.child(ID_OPEN_EXISTING);
            if !open_btn.is_null() {
                show(open_btn, false);
            }
            s.set_message(&err.to_string(), true);
        }
    }
}

fn save_secret(s: &'static Surface, secret: Option<SecretId>) {
    let name = get_text(s.child(ID_SECRET_NAME));
    let key = get_text(s.child(ID_SECRET_KEY));
    let value = get_secret(s.child(ID_SECRET_VALUE));
    let level = s.secret_level.get();
    let tag_names: Vec<String> = {
        let state = s.edit_tags.borrow();
        let ctrl = app().ctrl.borrow();
        let mut names: Vec<String> = ctrl
            .tags()
            .iter()
            .filter(|t| state.selected.contains(&t.id))
            .map(|t| t.name.to_string())
            .collect();
        names.extend(state.pending.iter().cloned());
        names
    };
    let new_value = if secret.is_some() && value.as_slice().is_empty() {
        None
    } else {
        Some(value.as_slice())
    };
    let tag_refs: Vec<&str> = tag_names.iter().map(String::as_str).collect();
    let draft = SecretDraft {
        name: &name,
        key: &key,
        value: new_value,
        level,
        tags: &tag_refs,
    };
    let result = app().ctrl.borrow_mut().save_secret(secret, draft);
    match result {
        Ok(true) => {
            s.goto(Page::List);
            app().refresh_other_list(s);
        }
        Ok(false) => {}
        Err(err) => s.set_message(&err.to_string(), true),
    }
}

pub fn refresh_filter_buttons(s: &Surface) {
    list::prune_filter(s);
    let fp = s.child(ID_FILTER_PLATFORM);
    if !fp.is_null() {
        let text = s.filter_platform_button_text();
        if set_text_if_changed(fp, &text) {
            invalidate(fp);
        }
    }
    let fe = s.child(ID_FILTER_EMAIL);
    if !fe.is_null() {
        let text = s.filter_email_button_text();
        if set_text_if_changed(fe, &text) {
            invalidate(fe);
        }
    }
    let ft = s.child(ID_FILTER_TAGS);
    if !ft.is_null() {
        let text = s.filter_tag_button_text();
        if set_text_if_changed(ft, &text) {
            invalidate(ft);
        }
    }
}

pub fn sync_filter_icon(s: &Surface) {
    let filter_btn = s.child(ID_FILTER);
    if !filter_btn.is_null() {
        let fstyle = if s.list.is_filter_active() {
            Style::IconActive
        } else {
            Style::Icon
        };
        if Style::of(filter_btn) != fstyle {
            fstyle.apply(filter_btn);
            set_font(filter_btn, s.font(fstyle));
            invalidate(filter_btn);
        }
    }
}

pub fn populate_tags_list(s: &Surface) {
    let lb = s.child(ID_TAGS_LIST);
    if lb.is_null() {
        return;
    }
    unsafe { SendMessageW(lb, LB_RESETCONTENT, 0, 0) };
    let selected = s.selected_tag.get();
    let search = s.child(ID_TAGS_SEARCH);
    let needle = if search.is_null() {
        String::new()
    } else {
        normalise(&get_text(search))
    };
    let entries: Vec<(String, apocra::TagId)> = {
        let ctrl = app().ctrl.borrow();
        let accounts = ctrl.accounts();
        let secrets = ctrl.secrets();
        ctrl.tags()
            .iter()
            .filter(|tag| needle.is_empty() || normalise(&tag.name).contains(&needle))
            .map(|tag| {
                let count = accounts.iter().filter(|a| a.tags.contains(&tag.id)).count()
                    + secrets
                        .iter()
                        .filter(|sec| sec.tags.contains(&tag.id))
                        .count();
                (format!("{} ({count})", tag.name.as_str()), tag.id)
            })
            .collect()
    };
    let mut ids = Vec::with_capacity(entries.len());
    let mut sel_idx: Option<usize> = None;
    for (line, id) in entries {
        unsafe { SendMessageW(lb, LB_ADDSTRING, 0, wide(&line).as_ptr() as isize) };
        if selected == Some(id) {
            sel_idx = Some(ids.len());
        }
        ids.push(id);
    }
    *s.tag_ids.borrow_mut() = ids;
    if let Some(idx) = sel_idx {
        unsafe { SendMessageW(lb, LB_SETCURSEL, idx, 0) };
        set_text(s.child(ID_TAG_SAVE), "Rename");
    } else {
        s.selected_tag.set(None);
        set_text(s.child(ID_TAG_SAVE), "Add");
    }
    invalidate(s.child(ID_TAG_SAVE));
}

fn on_tag_selected(s: &Surface) {
    let lb = s.child(ID_TAGS_LIST);
    if lb.is_null() {
        return;
    }
    let idx = unsafe { SendMessageW(lb, LB_GETCURSEL, 0, 0) };
    let tag_id = if idx >= 0 {
        s.tag_ids.borrow().get(idx as usize).copied()
    } else {
        None
    };
    s.selected_tag.set(tag_id);
    if let Some(id) = tag_id {
        let name = app()
            .ctrl
            .borrow()
            .tags()
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.name.to_string());
        if let Some(name) = name {
            set_text(s.child(ID_TAG_NAME), &name);
        }
        set_text(s.child(ID_TAG_SAVE), "Rename");
    } else {
        set_text(s.child(ID_TAG_NAME), "");
        set_text(s.child(ID_TAG_SAVE), "Add");
    }
    invalidate(s.child(ID_TAG_SAVE));
}

fn save_tag(s: &Surface) {
    let name = get_text(s.child(ID_TAG_NAME));
    let trimmed = name.trim();
    let result = if let Some(id) = s.selected_tag.get() {
        app()
            .ctrl
            .borrow_mut()
            .rename_tag(&id, trimmed)
            .map(|()| Some(id))
    } else {
        app().ctrl.borrow_mut().add_tag(trimmed).map(Some)
    };
    match result {
        Ok(_) => {
            s.selected_tag.set(None);
            set_text(s.child(ID_TAG_NAME), "");
            s.set_message("", false);
            populate_tags_list(s);
        }
        Err(message) => s.set_message(&message, true),
    }
}

fn delete_tag(s: &Surface) {
    let Some(id) = s.selected_tag.get() else {
        return;
    };
    let name = app()
        .ctrl
        .borrow()
        .tags()
        .iter()
        .find(|t| t.id == id)
        .map(|t| t.name.to_string());
    let Some(name) = name else { return };
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Delete tag",
        &format!(
            "Delete tag \"{name}\"? It will be removed from all accounts and secrets. \
             No entry is deleted."
        ),
        "Delete",
    ) || !app().ctrl.borrow().still_unlocked_since(opened)
    {
        return;
    }
    let result = app().ctrl.borrow_mut().delete_tag(&id);
    match result {
        Ok(()) => {
            s.selected_tag.set(None);
            set_text(s.child(ID_TAG_NAME), "");
            s.set_message("", false);
            populate_tags_list(s);
        }
        Err(message) => s.set_message(&message, true),
    }
}

/// Routes `LBN_SELCHANGE` strictly by listbox control ID.
pub fn on_listbox_selchange(s: &Surface, id: i32) {
    match id {
        ID_SUGGEST => suggest::on_selchange(s),
        ID_TAGS_LIST => on_tag_selected(s),
        _ => {}
    }
}

/// Routes `CBN_SELCHANGE` strictly by combo control ID.
/// Settings are updated only for the three settings combo IDs.
pub fn on_combo_changed(s: &Surface, id: i32) {
    match id {
        ID_AUTOLOCK | ID_CACHE | ID_CLIPCLEAR => {
            let value = s.combo_value(id);
            let change = match id {
                ID_AUTOLOCK => SettingChange::AutoLockSecs(value),
                ID_CACHE => SettingChange::PlaintextCacheSecs(value),
                ID_CLIPCLEAR => SettingChange::ClipboardClearSecs(value),
                _ => return,
            };
            let p = app().platform();
            let result = app().ctrl.borrow_mut().update_setting(change, &p);
            match result {
                Ok(true) => s.set_message("", false),
                Ok(false) => {}
                Err(message) => s.set_message(&message, true),
            }
        }
        _ => {}
    }
}

fn update_close_action(s: &Surface, action: CloseAction) {
    let result = app()
        .ctrl
        .borrow_mut()
        .update_ui_pref(UiPrefChange::CloseAction(action));
    match result {
        Ok(true) => {
            s.set_message("", false);
            for (id, selected) in [
                (ID_CLOSE_TRAY, action == CloseAction::Tray),
                (ID_CLOSE_QUIT, action == CloseAction::Quit),
            ] {
                let c = s.child(id);
                if !c.is_null() {
                    let style = if selected {
                        Style::SegmentActive
                    } else {
                        Style::Segment
                    };
                    style.apply(c);
                    set_font(c, s.font(style));
                    unsafe {
                        SendMessageW(
                            c,
                            BM_SETCHECK,
                            if selected { BST_CHECKED } else { BST_UNCHECKED } as usize,
                            0,
                        );
                    }
                    invalidate(c);
                }
            }
        }
        Ok(false) => {}
        Err(message) => s.set_message(&message, true),
    }
}

fn update_theme(s: &Surface, choice: ThemeChoice) {
    let result = app()
        .ctrl
        .borrow_mut()
        .update_ui_pref(UiPrefChange::Theme(choice));
    match result {
        Ok(true) => {
            s.set_message("", false);
            for (id, selected) in [
                (ID_THEME_SYSTEM, choice == ThemeChoice::System),
                (ID_THEME_LIGHT, choice == ThemeChoice::Light),
                (ID_THEME_DARK, choice == ThemeChoice::Dark),
            ] {
                let c = s.child(id);
                if !c.is_null() {
                    let style = if selected {
                        Style::SegmentActive
                    } else {
                        Style::Segment
                    };
                    style.apply(c);
                    set_font(c, s.font(style));
                    unsafe {
                        SendMessageW(
                            c,
                            BM_SETCHECK,
                            if selected { BST_CHECKED } else { BST_UNCHECKED } as usize,
                            0,
                        );
                    }
                    invalidate(c);
                }
            }
            app().apply_theme();
        }
        Ok(false) => {}
        Err(message) => s.set_message(&message, true),
    }
}

fn set_checked(toggle: HWND, on: bool) {
    let state = if on { BST_CHECKED } else { BST_UNCHECKED };
    unsafe { SendMessageW(toggle, BM_SETCHECK, state as usize, 0) };
    invalidate(toggle);
}

fn toggle_os_lock(s: &Surface) {
    let Some(on) = app().ctrl.borrow().os_lock() else {
        return;
    };
    let result = app().ctrl.borrow_mut().set_os_lock(!on);
    match result {
        Ok(true) => {
            s.set_message("", false);
            set_checked(s.child(ID_OS_LOCK), !on);
        }
        Ok(false) => {}
        Err(message) => s.set_message(&message, true),
    }
}

fn toggle_compact(s: &Surface) {
    let on = !app().ctrl.borrow().ui_prefs().compact;
    let result = app()
        .ctrl
        .borrow_mut()
        .update_ui_pref(UiPrefChange::Compact(on));
    match result {
        Ok(true) => {
            s.set_message("", false);
            set_checked(s.child(ID_COMPACT), on);
            app().sync_compact();
        }
        Ok(false) => {}
        Err(message) => s.set_message(&message, true),
    }
}

fn startup_hint(disabled: bool) -> &'static str {
    if disabled {
        HINT_STARTUP_DISABLED
    } else {
        HINT_STARTUP
    }
}

fn toggle_startup(s: &Surface) {
    let Some(entry) = &app().startup else {
        return;
    };
    let result = match startup::state() {
        StartupState::On => entry.turn_off(),
        StartupState::Off => entry.turn_on(),
        // Only Windows can undo that, so show where.
        StartupState::DisabledInWindows => return open_startup_settings(s),
    };
    s.set_message(result.err().unwrap_or_default(), result.is_err());
    refresh_startup(s);
}

fn open_startup_settings(s: &Surface) {
    let opened = app().ctrl.borrow().generation();
    let result = startup::open_windows_settings(s.hwnd());
    if let Err(message) = result
        && app().ctrl.borrow().still_unlocked_since(opened)
    {
        s.set_message(message, true);
    }
}

/// Shows what the registry says now: it can change outside Apocra.
pub fn refresh_startup(s: &Surface) {
    if s.page.get() != Page::Settings(SettingsSection::General) {
        return;
    }
    let toggle = s.child(ID_STARTUP);
    if toggle.is_null() {
        return;
    }
    let state = startup::state();
    set_checked(toggle, state == StartupState::On);
    let disabled = state == StartupState::DisabledInWindows;
    let link = s.child(ID_STARTUP_LINK);
    if shown(link) == disabled {
        return;
    }
    if !disabled && unsafe { GetFocus() } == link {
        focus(toggle);
    }
    set_text(s.child(ID_LABEL_BASE + 7), startup_hint(disabled));
    show(link, disabled);
    s.layout();
    unsafe {
        RedrawWindow(
            s.page_hwnd(),
            std::ptr::null(),
            null_mut(),
            RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN,
        );
    }
}

pub fn focus(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe { SetFocus(hwnd) };
    }
}

fn sync_import_ui(s: &Surface) {
    let lb = s.child(ID_IMPORT_LIST);
    let detail = s.child(ID_IMPORT_DETAIL);
    let err = s.child(ID_ERROR);
    let choose = s.child(ID_IMPORT_CHOOSE);
    let confirm = s.child(ID_IMPORT_CONFIRM);
    let del = s.child(ID_IMPORT_DELETE);
    let keep = s.child(ID_IMPORT_KEEP);
    let back = s.child(ID_BACK);
    if lb.is_null() {
        return;
    }

    unsafe { SendMessageW(lb, LB_RESETCONTENT, 0, 0) };
    let add_line = |line: &str| unsafe {
        SendMessageW(lb, LB_ADDSTRING, 0, wide(line).as_ptr() as isize);
    };

    struct ImportUi {
        show_lb: bool,
        show_choose: bool,
        show_confirm: bool,
        show_del: bool,
        show_keep: bool,
        detail: String,
        err_style: Style,
        err_text: String,
        back_text: &'static str,
        lines: Vec<String>,
    }

    let ui = {
        match &*s.import_state.borrow() {
            ImportPhase::Idle => ImportUi {
                show_lb: false,
                show_choose: true,
                show_confirm: false,
                show_del: false,
                show_keep: false,
                detail: String::new(),
                err_style: Style::PanelError,
                err_text: String::new(),
                back_text: "Cancel",
                lines: Vec::new(),
            },
            ImportPhase::Problems { total, lines } => ImportUi {
                show_lb: true,
                show_choose: true,
                show_confirm: false,
                show_del: false,
                show_keep: false,
                detail: format!("Found {total} problem(s). Nothing was imported."),
                err_style: Style::PanelError,
                err_text: if *total > lines.len() {
                    format!("Showing first {} of {total} problems.", lines.len())
                } else {
                    "Fix the file and choose it again.".to_owned()
                },
                back_text: "Cancel",
                lines: lines.clone(),
            },
            ImportPhase::Preview { plan, .. } => {
                let add_word = if plan.to_add == 1 {
                    "account"
                } else {
                    "accounts"
                };
                let skip_msg = if plan.skipped.is_empty() {
                    "skip 0 that already exist".to_owned()
                } else {
                    format!("skip {} that already exist", plan.skipped.len())
                };
                let lines = plan
                    .skipped
                    .iter()
                    .map(|skipped| {
                        let ident = if !skipped.email.is_empty() {
                            skipped.email.as_str()
                        } else if !skipped.username.is_empty() {
                            skipped.username.as_str()
                        } else {
                            "(no email or username)"
                        };
                        format!("{} — {ident}", skipped.platform.as_str())
                    })
                    .collect();
                ImportUi {
                    show_lb: !plan.skipped.is_empty(),
                    show_choose: false,
                    show_confirm: plan.to_add > 0,
                    show_del: false,
                    show_keep: false,
                    detail: format!("Add {} {add_word}, {skip_msg}.", plan.to_add),
                    err_style: Style::PanelMuted,
                    err_text: if plan.to_add == 0 {
                        "Every row in this file already exists in the vault.".to_owned()
                    } else {
                        String::new()
                    },
                    back_text: "Cancel",
                    lines,
                }
            }
            ImportPhase::Done {
                added,
                skipped,
                deleted,
                ..
            } => {
                let offer_delete = deleted.is_none();
                let add_word = if *added == 1 { "account" } else { "accounts" };
                let (err_style, err_text, back_text) = match deleted {
                    None => (
                        Style::PanelMuted,
                        "Delete the CSV file? Deleting does not securely erase it, \
                         and synced folders may keep copies."
                            .to_owned(),
                        "Close",
                    ),
                    Some(true) => (
                        Style::PanelMuted,
                        "The CSV file was deleted.".to_owned(),
                        "Done",
                    ),
                    Some(false) => (
                        Style::PanelError,
                        "Could not delete the CSV file.".to_owned(),
                        "Done",
                    ),
                };
                ImportUi {
                    show_lb: false,
                    show_choose: false,
                    show_confirm: false,
                    show_del: offer_delete,
                    show_keep: offer_delete,
                    detail: format!("Imported {added} {add_word}, skipped {skipped}."),
                    err_style,
                    err_text,
                    back_text,
                    lines: Vec::new(),
                }
            }
        }
    };

    show(lb, ui.show_lb);
    show(choose, ui.show_choose);
    show(confirm, ui.show_confirm);
    show(del, ui.show_del);
    show(keep, ui.show_keep);
    set_text(detail, &ui.detail);
    ui.err_style.apply(err);
    set_text(err, &ui.err_text);
    for line in &ui.lines {
        add_line(line);
    }
    set_text(back, ui.back_text);
    s.layout();
    invalidate(s.page_hwnd());
}

fn pick_csv_file(owner: HWND) -> Option<PathBuf> {
    let filter: Vec<u16> = "CSV files (*.csv)\0*.csv\0All files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut file_buf = vec![0u16; 1024];
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let len = file_buf
        .iter()
        .position(|&u| u == 0)
        .unwrap_or(file_buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..len])))
}

fn read_file_bounded(path: &std::path::Path) -> std::io::Result<SecretBuf> {
    let mut file = std::fs::File::open(path)?;
    let cap = MAX_IMPORT_BYTES + 1;
    let mut buf = SecretBuf::zeroed(cap);
    let mut total = 0usize;
    loop {
        if total >= cap {
            break;
        }
        let n = file.read(&mut buf.as_mut_slice()[total..cap])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    let trimmed = SecretBuf::from_slice(&buf.as_slice()[..total]);
    drop(buf);
    Ok(trimmed)
}

fn choose_import_file(s: &Surface) {
    let opened = app().ctrl.borrow().generation();
    let Some(path) = pick_csv_file(s.hwnd()) else {
        return;
    };
    // Auto-lock can fire while GetOpenFileNameW is open.
    if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != Page::Import {
        return;
    }

    let raw = match read_file_bounded(&path) {
        Ok(buf) => buf,
        Err(_) => {
            *s.import_state.borrow_mut() = ImportPhase::Problems {
                total: 1,
                lines: vec!["Could not read the selected file.".to_owned()],
            };
            sync_import_ui(s);
            return;
        }
    };

    let parsed = apocra::import::parse(raw.as_slice());
    drop(raw);

    match parsed {
        Err(problems) => {
            let total = problems.len();
            let lines: Vec<String> = problems.iter().take(10).map(ToString::to_string).collect();
            observe::emit(|| Event::ImportRejected { problems: total });
            *s.import_state.borrow_mut() = ImportPhase::Problems { total, lines };
            sync_import_ui(s);
            focus(s.child(ID_IMPORT_CHOOSE));
        }
        Ok(rows) => {
            let planned = app().ctrl.borrow().plan_import(&rows);
            let plan = match planned {
                Ok(plan) => plan,
                Err(msg) => {
                    *s.import_state.borrow_mut() = ImportPhase::Idle;
                    sync_import_ui(s);
                    s.set_message(&msg, true);
                    return;
                }
            };
            *s.import_state.borrow_mut() = ImportPhase::Preview { path, rows, plan };
            sync_import_ui(s);
            focus(s.default_focus());
        }
    }
}

fn confirm_import(s: &Surface) {
    let taken = std::mem::take(&mut *s.import_state.borrow_mut());
    let ImportPhase::Preview { path, rows, .. } = taken else {
        *s.import_state.borrow_mut() = taken;
        return;
    };
    let result = app().ctrl.borrow_mut().import_csv(rows);
    match result {
        Ok(summary) => {
            *s.import_state.borrow_mut() = ImportPhase::Done {
                path,
                added: summary.added,
                skipped: summary.skipped,
                deleted: None,
            };
            sync_import_ui(s);
            focus(s.child(ID_IMPORT_KEEP));
        }
        Err(msg) => {
            sync_import_ui(s);
            s.set_message(&msg, true);
        }
    }
}

fn delete_import_file(s: &Surface) {
    let path = match &*s.import_state.borrow() {
        ImportPhase::Done {
            path,
            deleted: None,
            ..
        } => path.clone(),
        _ => return,
    };
    let ok = std::fs::remove_file(&path).is_ok();
    if let ImportPhase::Done { deleted, .. } = &mut *s.import_state.borrow_mut() {
        *deleted = Some(ok);
    }
    sync_import_ui(s);
    focus(s.child(ID_BACK));
}

/// Breaks a path into lines, as a static control only wraps at spaces.
fn wrap_path(path: &str, width: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    chars
        .chunks(width.max(1))
        .map(|line| line.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

const PENDING_FIELD_MAX_CHARS: usize = 80;

fn truncate_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= PENDING_FIELD_MAX_CHARS {
        return break_long_words(trimmed);
    }
    let mut short: String = trimmed.chars().take(PENDING_FIELD_MAX_CHARS).collect();
    short.push('\u{2026}');
    break_long_words(&short)
}

fn format_pending_summary(offer: &PendingOffer) -> String {
    let mut lines = Vec::new();
    let platform = truncate_display(&offer.platform);
    if !platform.is_empty() {
        lines.push(format!("Platform: {platform}"));
    }
    let email = truncate_display(&offer.email);
    if !email.is_empty() {
        lines.push(format!("Email: {email}"));
    }
    let username = truncate_display(&offer.username);
    if !username.is_empty() {
        lines.push(format!("Username: {username}"));
    }
    if lines.is_empty() {
        "Unnamed account".to_owned()
    } else {
        lines.join("\n")
    }
}

fn generate_password(s: &Surface) {
    let result = app().ctrl.borrow_mut().generate();
    match result {
        Ok(value) => {
            set_secret(s.child(ID_PASS), value.as_slice());
            s.set_message("", false);
        }
        Err(message) => s.set_message(&message, true),
    }
}

fn copy_new_or_pending(s: &Surface) {
    if s.page.get() == Page::PendingPassword {
        app().copy_pending(s);
        return;
    }
    let page = s.page.get();
    let asks = {
        let field = get_secret(s.child(ID_PASS));
        app().ctrl.borrow().copy_new_asks(field.as_slice())
    };
    if asks {
        let opened = app().ctrl.borrow().generation();
        if !confirm_modal(
            s.hwnd(),
            "Discard copied password?",
            "Replace the earlier unsaved password with this one?",
            "Replace",
        ) {
            return;
        }
        if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != page {
            return;
        }
        app().ctrl.borrow_mut().confirm_replace_earlier(opened);
    }
    let platform = get_text(s.child(ID_PLATFORM));
    let email = get_text(s.child(ID_EMAIL));
    let username = get_text(s.child(ID_USER));
    let field = get_secret(s.child(ID_PASS));
    let fields = EditFields {
        platform: &platform,
        email: &email,
        username: &username,
    };
    app().copy_new(s, fields, field.as_slice());
}

fn confirm_leave_edit(s: &Surface) -> bool {
    let asks = app().ctrl.borrow().leave_asks();
    if !asks {
        let opened = app().ctrl.borrow().generation();
        let _ = app().ctrl.borrow_mut().leave_edit(opened);
        return true;
    }
    let page = s.page.get();
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Discard copied password?",
        "Discard the copied password? This destroys the only copy.",
        "Discard",
    ) {
        return false;
    }
    if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != page {
        return false;
    }
    let mut ctrl = app().ctrl.borrow_mut();
    ctrl.confirm_leave_edit(opened);
    let result = ctrl.leave_edit(opened);
    drop(ctrl);
    if let Err(message) = result {
        s.set_message(&message, true);
        return false;
    }
    true
}

fn pending_save(s: &Surface) {
    let Some(offer) = app().ctrl.borrow().pending_offer() else {
        s.goto(Page::List);
        return;
    };
    if let Some(expected) = offer.existing {
        let opened = app().ctrl.borrow().generation();
        let name = truncate_display(&offer.platform);
        let msg = if name.is_empty() {
            "Replace the saved password for this account permanently?".to_owned()
        } else {
            format!("Replace the saved password for \"{name}\" permanently?")
        };
        if !confirm_modal(s.hwnd(), "Save unsaved password?", &msg, "Save") {
            return;
        }
        if !app().ctrl.borrow().still_unlocked_since(opened)
            || s.page.get() != Page::PendingPassword
        {
            return;
        }
        let result = app().ctrl.borrow_mut().save_pending(opened, expected);
        match result {
            Ok(()) => {
                s.goto(Page::List);
                app().refresh_other_list(s);
            }
            Err(message) => s.set_message(&message, true),
        }
    } else {
        let result = app().ctrl.borrow_mut().begin_edit_pending();
        match result {
            Ok(offer) => {
                s.goto(Page::Edit(None));
                set_text(s.child(ID_PLATFORM), &offer.platform);
                set_text(s.child(ID_EMAIL), &offer.email);
                set_text(s.child(ID_USER), &offer.username);
            }
            Err(message) => s.set_message(&message, true),
        }
    }
}

fn pending_discard(s: &Surface) {
    let opened = app().ctrl.borrow().generation();
    if !confirm_modal(
        s.hwnd(),
        "Discard unsaved password?",
        "Discard the copied password? This destroys the only copy.",
        "Discard",
    ) {
        return;
    }
    if !app().ctrl.borrow().still_unlocked_since(opened) || s.page.get() != Page::PendingPassword {
        return;
    }
    let result = app().ctrl.borrow_mut().discard_pending(opened);
    match result {
        Ok(()) => s.goto(Page::List),
        Err(message) => s.set_message(&message, true),
    }
}

#[cfg(test)]
mod wrap_path_tests {
    use super::wrap_path;

    #[test]
    fn long_paths_break_into_lines_without_losing_anything() {
        assert_eq!(wrap_path("C:\\short", 44), "C:\\short");
        assert_eq!(wrap_path("abcdefg", 3), "abc\ndef\ng");
        let long = format!("C:\\{}\\vault.db", "\u{65E5}".repeat(70));
        let wrapped = wrap_path(&long, 44);
        assert!(wrapped.lines().all(|line| line.chars().count() <= 44));
        assert_eq!(wrapped.replace('\n', ""), long);
    }
}

fn auth_title_x(window_width: i32, title_width: i32, dpi: i32, page: Page) -> i32 {
    let unlock_offset = if matches!(page, Page::Unlock) {
        scale(10, dpi)
    } else {
        0
    };
    (window_width - title_width) / 2 + unlock_offset
}

#[cfg(test)]
mod auth_title_tests {
    use super::{Page, auth_title_x};

    #[test]
    fn only_unlock_heading_shifts_right_by_ten_dpi_scaled_pixels() {
        assert_eq!(auth_title_x(400, 100, 96, Page::Unlock), 160);
        assert_eq!(auth_title_x(400, 100, 96, Page::Setup), 150);
        assert_eq!(auth_title_x(400, 100, 144, Page::Unlock), 165);
    }
}
