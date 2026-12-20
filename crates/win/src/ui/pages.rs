//! What each page contains, how it is laid out, and what its buttons do.

use super::app::{Page, SettingsSection, Surface, app, confirm_delete};
use super::kit::*;
use super::list;
use apocra::observe::{self, AccountRef, Event};
use apocra::{AccountId, CloseAction, ThemeChoice};
use apocra_app::filter::{
    BTN_ADD, BTN_BACK, BTN_CHANGE_MASTER, BTN_LOCK, BTN_OPEN, BTN_QUIT, BTN_SETTINGS,
    BTN_SHOW_HIDE, BTN_UNKNOWN, RowButton,
};
use apocra_app::presets::{CACHE_PRESETS, CLIP_PRESETS, LOCK_PRESETS, custom_seconds_label};
use apocra_app::text::MSG_MASTER_CHANGED;
use apocra_app::{BackAction, SettingChange, UiPrefChange};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::HFONT;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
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
pub const ID_NAME: i32 = 40;
pub const ID_USER: i32 = 41;
pub const ID_PASS: i32 = 42;
pub const ID_SHOW: i32 = 43;
pub const ID_CACHE: i32 = 50;
pub const ID_AUTOLOCK: i32 = 51;
pub const ID_CLIPCLEAR: i32 = 52;
pub const ID_LIST: i32 = 60;
const ID_LABEL_BASE: i32 = 70;

// Restyle plan owns control IDs 160-175.
pub const ID_NAV_GENERAL: i32 = 160;
pub const ID_NAV_SECURITY: i32 = 161;
pub const ID_NAV_APPEARANCE: i32 = 162;
pub const ID_THEME_SYSTEM: i32 = 163;
pub const ID_THEME_LIGHT: i32 = 164;
pub const ID_THEME_DARK: i32 = 165;
pub const ID_CLOSE_TRAY: i32 = 166;
pub const ID_CLOSE_QUIT: i32 = 167;

/// Secret inputs, wiped when their page goes away.
const SECRET_FIELDS: [i32; 4] = [ID_MASTER, ID_CONFIRM, ID_CURRENT, ID_PASS];

const PASSWORD_MASK: usize = 0x25CF; // ●

const FIELD_HEIGHT: i32 = 36;
const BUTTON_HEIGHT: i32 = 36;
const NAV_WIDTH: i32 = 176;
const NAV_ITEM_HEIGHT: i32 = 48;

impl Surface {
    fn font(&self, style: Style) -> HFONT {
        self.fonts.borrow().for_style(style)
    }

    fn label(&self, id: i32, text: &str, style: Style) -> HWND {
        let h = make(self.hwnd(), "STATIC", text, SS_LEFT | SS_NOPREFIX, 0, id);
        style.apply(h);
        set_font(h, self.font(style));
        h
    }

    fn button(&self, id: i32, text: &str, style: Style) -> HWND {
        let h = make(
            self.hwnd(),
            "BUTTON",
            text,
            BS_OWNERDRAW as u32 | WS_TABSTOP,
            0,
            id,
        );
        style.apply(h);
        set_font(h, self.font(style));
        h
    }

    fn radio_segment(&self, id: i32, text: &str, active: bool, first_in_group: bool) -> HWND {
        let mut flags =
            BS_AUTORADIOBUTTON as u32 | BS_PUSHLIKE as u32 | BS_OWNERDRAW as u32 | WS_TABSTOP;
        if first_in_group {
            flags |= WS_GROUP;
        }
        let h = make(self.hwnd(), "BUTTON", text, flags, 0, id);
        let style = if active {
            Style::SegmentActive
        } else {
            Style::Segment
        };
        style.apply(h);
        set_font(h, self.font(style));
        if active {
            unsafe { SendMessageW(h, BM_SETCHECK, BST_CHECKED as usize, 0) };
        }
        h
    }

    fn field(&self, id: i32, cue: &str, secret: bool) -> HWND {
        let mut style = ES_AUTOHSCROLL as u32 | WS_TABSTOP;
        if secret {
            style |= ES_PASSWORD as u32;
        }
        let h = make(self.hwnd(), "EDIT", "", style, 0, id);
        Style::Field.apply(h);
        set_font(h, self.font(Style::Body));
        if secret {
            unsafe { SendMessageW(h, EM_SETPASSWORDCHAR, PASSWORD_MASK, 0) };
        }
        if !cue.is_empty() {
            unsafe { SendMessageW(h, EM_SETCUEBANNER, 1, wide(cue).as_ptr() as isize) };
        }
        h
    }

    fn combo(&self, id: i32, presets: &[(u32, &str)], current: u32) {
        let h = make(
            self.hwnd(),
            "COMBOBOX",
            "",
            (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS | WS_TABSTOP as i32) as u32
                | WS_VSCROLL,
            0,
            id,
        );
        set_font(h, self.font(Style::Body));
        app().theme.borrow().style_control(h, "DarkMode_CFD");
        subclass_combo(h);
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
        let h = dlg(self.hwnd(), id);
        unsafe {
            let at = SendMessageW(h, CB_GETCURSEL, 0, 0);
            SendMessageW(h, CB_GETITEMDATA, at as usize, 0) as u32
        }
    }

    pub fn child(&self, id: i32) -> HWND {
        dlg(self.hwnd(), id)
    }

    /// Shows an error (or, with `error: false`, a neutral message) on the page.
    pub fn set_message(&self, text: &str, error: bool) {
        let h = self.child(ID_ERROR);
        if !h.is_null() {
            let style = if error {
                Style::Error
            } else if matches!(
                self.page.get(),
                Page::Setup | Page::Unlock | Page::Edit(_) | Page::ChangeMaster
            ) {
                Style::PanelMuted
            } else {
                Style::Muted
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
            set_text(h, text);
            invalidate(h);
        }
    }

    /// Creates the controls for `page`. The old controls are already gone.
    pub fn build(&self, page: Page) {
        match page {
            Page::Setup => {
                self.label(ID_TITLE, "Welcome to Apocra", Style::Title);
                self.label(
                    ID_HINT,
                    "Choose a master password. It encrypts everything you store here. \
                     If you forget it, your passwords cannot be recovered.",
                    Style::PanelMuted,
                );
                self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
                self.field(ID_MASTER, "At least 8 characters", true);
                self.label(
                    ID_LABEL_BASE + 1,
                    "Confirm master password",
                    Style::PanelLabel,
                );
                self.field(ID_CONFIRM, "", true);
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_OK, "Create vault", Style::Primary);
            }
            Page::Unlock => {
                self.label(ID_TITLE, "Apocra is locked", Style::Title);
                self.label(ID_LABEL_BASE, "Master password", Style::PanelLabel);
                self.field(ID_MASTER, "Master password", true);
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_OK, "Unlock", Style::Primary);
                if self.is_popup() {
                    self.button(ID_OPEN, "Open window", Style::Outline);
                }
            }
            Page::List => {
                self.field(ID_SEARCH, "Search accounts", false);
                if self.is_main() {
                    self.button(ID_ADD, "Add account", Style::Primary);
                    self.button(ID_SETTINGS, "Settings", Style::Outline);
                }
                self.button(ID_LOCK, "Lock", Style::Outline);
                list::create(self, self.hwnd());
                let status = make(
                    self.hwnd(),
                    "STATIC",
                    "",
                    SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS,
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
                    Some((a.name.clone(), a.username.clone()))
                });
                self.label(
                    ID_TITLE,
                    if id.is_some() {
                        "Edit account"
                    } else {
                        "New account"
                    },
                    Style::Title,
                );
                self.label(ID_LABEL_BASE, "Account name", Style::PanelLabel);
                let name = self.field(ID_NAME, "For example, GitHub", false);
                self.label(ID_LABEL_BASE + 1, "Username (optional)", Style::PanelLabel);
                let user = self.field(ID_USER, "", false);
                if let Some((n, u)) = existing {
                    set_text(name, &n);
                    set_text(user, &u);
                }
                self.label(
                    ID_LABEL_BASE + 2,
                    if id.is_some() {
                        "New password"
                    } else {
                        "Password"
                    },
                    Style::PanelLabel,
                );
                let cue = if id.is_some() {
                    "Leave blank to keep the current password"
                } else {
                    ""
                };
                self.field(ID_PASS, cue, true);
                self.button(ID_SHOW, "Show", Style::Tonal);
                self.label(
                    ID_HINT,
                    "A saved password can never be viewed again, only copied. \
                     Use Show to check what you typed before saving.",
                    Style::PanelMuted,
                );
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_OK, "Save", Style::Primary);
                self.button(ID_BACK, "Cancel", Style::Outline);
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
                self.label(ID_TITLE, section.label(), Style::Section);
                match section {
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
                        self.label(ID_LABEL_BASE + 2, "Quit Apocra", Style::PanelLabel);
                        self.label(
                            ID_LABEL_BASE + 3,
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
                    }
                }
                self.label(ID_ERROR, "", Style::Error);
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
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_OK, "Change password", Style::Primary);
                self.button(ID_BACK, "Cancel", Style::Outline);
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
            Page::Setup | Page::Unlock => &[ID_MASTER],
            Page::List => &[ID_SEARCH],
            Page::Edit(_) => &[ID_NAME],
            Page::Settings(SettingsSection::General) => &[ID_CLOSE_TRAY, ID_QUIT],
            Page::Settings(SettingsSection::Security) => &[ID_AUTOLOCK],
            Page::Settings(SettingsSection::Appearance) => &[ID_THEME_SYSTEM],
            Page::ChangeMaster => &[ID_CURRENT],
        };
        candidates
            .iter()
            .map(|id| self.child(*id))
            .find(|h| !h.is_null())
            .unwrap_or(null_mut())
    }

    pub fn layout(&self) {
        let (w, h) = client_size(self.hwnd());
        if w == 0 || h == 0 {
            return;
        }
        self.frames.borrow_mut().clear();
        self.panels.borrow_mut().clear();
        self.dividers.borrow_mut().clear();
        self.bars.borrow_mut().clear();
        self.shield_rect.set(None);

        let top = self.top_offset();
        let body_h = (h - top).max(0);
        match self.page.get() {
            Page::List => self.layout_list(w, top, body_h),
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
                    Slot::Gap(10),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(12),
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
                    Slot::Gap(10),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(12),
                    Slot::Buttons(&[ID_OK, ID_OPEN]),
                ],
            ),
            Page::Edit(_) => self.layout_panel_form(
                w,
                top,
                &[
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(6),
                    Slot::Field(ID_NAME),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 1),
                    Slot::Gap(6),
                    Slot::Field(ID_USER),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 2),
                    Slot::Gap(6),
                    Slot::FieldWith(ID_PASS, ID_SHOW),
                    Slot::Gap(10),
                    Slot::Text(ID_HINT),
                    Slot::Gap(10),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(14),
                    Slot::Buttons(&[ID_OK, ID_BACK]),
                ],
            ),
            Page::ChangeMaster => self.layout_panel_form(
                w,
                top,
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
        }
        invalidate(self.hwnd());
    }

    fn button_width(&self, h: HWND) -> i32 {
        let dpi = self.dpi.get();
        (text_width(h, self.font(Style::of(h))) + scale(28, dpi)).max(scale(76, dpi))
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
        self.frames.borrow_mut().push((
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
        let panel_w = (w - margin * 2).min(d(400));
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
                Slot::Field(_) | Slot::FieldWith(..) => d(FIELD_HEIGHT),
                Slot::Buttons(_) => d(BUTTON_HEIGHT),
            }
        };

        let shield_s = if self.is_popup() { d(40) } else { d(48) };
        let title_h = text_height(self.child(ID_TITLE), panel_w, self.font(Style::Title));
        let panel_content_h: i32 = slots.iter().map(slot_h).sum();
        let panel_h = panel_content_h + panel_pad * 2;
        let total_h = shield_s + d(12) + title_h + d(20) + panel_h;
        let start_y = top + ((body_h - total_h) / 2).max(margin);

        self.shield_rect.set(Some(RECT {
            left: (w - shield_s) / 2,
            top: start_y,
            right: (w + shield_s) / 2,
            bottom: start_y + shield_s,
        }));

        let title = self.child(ID_TITLE);
        let tw = text_width(title, self.font(Style::Title));
        let title_y = start_y + shield_s + d(12);
        place(
            title,
            (w - tw.min(panel_w)) / 2,
            title_y,
            tw.min(panel_w),
            title_h,
        );

        let panel_y = title_y + title_h + d(20);
        self.panels.borrow_mut().push(RECT {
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
                Slot::Field(id) => self.place_field(self.child(*id), inner_x, y, inner_w),
                Slot::FieldWith(id, side) => {
                    let side_w = d(72);
                    self.place_field(self.child(*id), inner_x, y, inner_w - side_w - d(8));
                    place(self.child(*side), inner_x + inner_w - side_w, y, side_w, sh);
                }
                Slot::Buttons(ids) => {
                    let mut bx = inner_x;
                    for id in *ids {
                        let c = self.child(*id);
                        if !c.is_null() {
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

    fn layout_panel_form(&self, w: i32, top: i32, slots: &[Slot]) {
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

        let slot_h = |slot: &Slot| -> i32 {
            match slot {
                Slot::Gap(g) => d(*g),
                Slot::Text(id) => text_height(
                    self.child(*id),
                    inner_w,
                    self.font(Style::of(self.child(*id))),
                ),
                Slot::Field(_) | Slot::FieldWith(..) => d(FIELD_HEIGHT),
                Slot::Buttons(_) => d(BUTTON_HEIGHT),
            }
        };

        let panel_y = top + margin + title_h + d(16);
        let panel_content_h: i32 = slots.iter().map(slot_h).sum();
        let panel_h = panel_content_h + panel_pad * 2;
        self.panels.borrow_mut().push(RECT {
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
                Slot::Field(id) => self.place_field(self.child(*id), inner_x, y, inner_w),
                Slot::FieldWith(id, side) => {
                    let side_w = d(72);
                    self.place_field(self.child(*id), inner_x, y, inner_w - side_w - d(8));
                    place(self.child(*side), inner_x + inner_w - side_w, y, side_w, sh);
                }
                Slot::Buttons(ids) => {
                    let mut bx = inner_x;
                    for id in *ids {
                        let c = self.child(*id);
                        if !c.is_null() {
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

    fn layout_settings(&self, w: i32, top: i32, body_h: i32, section: SettingsSection) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let nav_w = d(NAV_WIDTH);
        let pad = d(24);
        let panel_pad = d(20);

        // Right hairline divider between side navigation and content.
        self.dividers.borrow_mut().push(RECT {
            left: nav_w - 1,
            top,
            right: nav_w,
            bottom: top + body_h,
        });

        let back = self.child(ID_BACK);
        place(back, d(16), top + d(16), nav_w - d(32), d(BUTTON_HEIGHT));

        let mut nav_y = top + d(16) + d(BUTTON_HEIGHT) + d(16);
        for id in [ID_NAV_GENERAL, ID_NAV_SECURITY, ID_NAV_APPEARANCE] {
            place(self.child(id), 0, nav_y, nav_w - 1, d(NAV_ITEM_HEIGHT));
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

        let rows: usize = match section {
            SettingsSection::General => 2,
            SettingsSection::Security => 4,
            SettingsSection::Appearance => 1,
        };
        let panel_h = row_h * rows as i32;
        self.panels.borrow_mut().push(RECT {
            left: content_x,
            top: panel_y,
            right: content_x + content_w,
            bottom: panel_y + panel_h,
        });

        for i in 1..rows {
            let dy = panel_y + i as i32 * row_h;
            self.dividers.borrow_mut().push(RECT {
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

                let quit = self.child(ID_QUIT);
                let qw = self.button_width(quit).max(d(120));
                let (ry, rx) = place_row_text(1, ID_LABEL_BASE + 2, ID_LABEL_BASE + 3, qw);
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
                    (1, ID_LABEL_BASE + 2, ID_LABEL_BASE + 3, ID_CACHE),
                    (2, ID_LABEL_BASE + 4, ID_LABEL_BASE + 5, ID_CLIPCLEAR),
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
                    }
                }
                let chg = self.child(ID_CHANGE_MASTER);
                let bw = self.button_width(chg);
                let (ry, rx) = place_row_text(3, ID_LABEL_BASE + 6, ID_LABEL_BASE + 7, bw);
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
            }
        }

        let err = self.child(ID_ERROR);
        let err_h = text_height(err, content_w, self.font(Style::of(err)));
        place(err, content_x, panel_y + panel_h + d(12), content_w, err_h);
    }

    fn layout_list(&self, w: i32, top: i32, body_h: i32) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let margin = d(if self.is_popup() { 16 } else { 24 });
        let bar_h = d(FIELD_HEIGHT) + d(24);

        self.bars.borrow_mut().push(RECT {
            left: 0,
            top,
            right: w,
            bottom: top + bar_h,
        });
        self.dividers.borrow_mut().push(RECT {
            left: 0,
            top: top + bar_h - 1,
            right: w,
            bottom: top + bar_h,
        });

        let ctrl_y = top + d(12);
        let mut right = w - margin;
        for id in [ID_LOCK, ID_SETTINGS, ID_ADD] {
            let c = self.child(id);
            if !c.is_null() {
                let bw = self.button_width(c);
                right -= bw;
                place(c, right, ctrl_y, bw, d(FIELD_HEIGHT));
                right -= d(8);
            }
        }
        self.place_field(
            self.child(ID_SEARCH),
            margin,
            ctrl_y,
            (right - margin).max(d(120)),
        );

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

        let list_top = top + bar_h + d(12);
        let list_h = (footer_y - list_top - d(12)).max(0);
        place(
            self.child(ID_LIST),
            margin,
            list_top,
            (w - margin * 2).max(0),
            list_h,
        );
    }

    fn show_toggle(&self) {
        let field = self.child(ID_PASS);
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
        set_text(button, if masked { "Hide" } else { "Show" });
        invalidate(field);
        invalidate(button);
    }
}

enum Slot {
    Text(i32),
    Gap(i32),
    Field(i32),
    FieldWith(i32, i32),
    Buttons(&'static [i32]),
}

/// Runs a click after the button's own message handling has finished, because
/// most actions destroy the page the button is on.
pub fn on_click(s: &'static Surface, id: i32) {
    if id == ID_OK && click_focused_button(s) {
        return;
    }
    if id < list::ROW_BASE {
        report_press(s, button_name(s, id), None);
    }
    match id {
        ID_OK => match s.page.get() {
            Page::Setup => create_vault(s),
            Page::Unlock => app().begin_unlock(s),
            Page::Edit(account) => save_account(s, account),
            Page::ChangeMaster => change_master(s),
            Page::List | Page::Settings(_) => {}
        },
        ID_BACK => {
            let has_search = s.page.get() == Page::List && !get_text(s.child(ID_SEARCH)).is_empty();
            match s.page.get().back(s.is_popup(), has_search) {
                BackAction::Goto(page) => s.goto(page),
                BackAction::HidePopup => app().hide_popup(),
                BackAction::ClearSearch => set_text(s.child(ID_SEARCH), ""),
                BackAction::None => {}
            }
        }
        ID_ADD => s.goto(Page::Edit(None)),
        ID_SETTINGS => s.goto(Page::Settings(SettingsSection::General)),
        ID_NAV_GENERAL => s.goto(Page::Settings(SettingsSection::General)),
        ID_NAV_SECURITY => s.goto(Page::Settings(SettingsSection::Security)),
        ID_NAV_APPEARANCE => s.goto(Page::Settings(SettingsSection::Appearance)),
        ID_CLOSE_TRAY => update_close_action(s, CloseAction::Tray),
        ID_CLOSE_QUIT => update_close_action(s, CloseAction::Quit),
        ID_THEME_SYSTEM => update_theme(s, ThemeChoice::System),
        ID_THEME_LIGHT => update_theme(s, ThemeChoice::Light),
        ID_THEME_DARK => update_theme(s, ThemeChoice::Dark),
        ID_LOCK => app().lock(),
        ID_OPEN => {
            app().hide_popup();
            app().show_main();
        }
        ID_QUIT => app().quit(),
        ID_CHANGE_MASTER => s.goto(Page::ChangeMaster),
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
        ID_SETTINGS => BTN_SETTINGS,
        ID_LOCK => BTN_LOCK,
        ID_OPEN => BTN_OPEN,
        ID_QUIT => BTN_QUIT,
        ID_CHANGE_MASTER => BTN_CHANGE_MASTER,
        ID_SHOW => BTN_SHOW_HIDE,
        ID_NAV_GENERAL => "General",
        ID_NAV_SECURITY => "Security",
        ID_NAV_APPEARANCE => "Appearance",
        ID_CLOSE_TRAY => "Minimize to tray",
        ID_CLOSE_QUIT => "Quit",
        ID_THEME_SYSTEM => "Theme: System",
        ID_THEME_LIGHT => "Theme: Light",
        ID_THEME_DARK => "Theme: Dark",
        _ => BTN_UNKNOWN,
    }
}

fn on_row_click(s: &'static Surface, id: i32) {
    let (row, slot) = list::split_row_id(id);
    let Some(account) = list::account_at(s, row) else {
        return;
    };
    let row_button = match slot {
        list::SLOT_COPY => Some(RowButton::Copy),
        list::SLOT_EDIT => Some(RowButton::Edit),
        list::SLOT_DELETE => Some(RowButton::Delete),
        _ => None,
    };
    let button = row_button.map_or(BTN_UNKNOWN, RowButton::label);
    report_press(s, button, Some(&account));
    match row_button {
        Some(RowButton::Copy) => app().copy_password(s, account),
        Some(RowButton::Edit) => s.goto(Page::Edit(Some(account))),
        Some(RowButton::Delete) => delete_account(s, account),
        None => {}
    }
}

fn delete_account(s: &Surface, account: AccountId) {
    let name = {
        let ctrl = app().ctrl.borrow();
        ctrl.account(&account).map(|a| a.name.clone())
    };
    let Some(name) = name else { return };
    if !confirm_delete(s.hwnd(), name.as_str()) {
        return;
    }
    // The vault may have auto-locked while the modal was open.
    let result = app().ctrl.borrow_mut().delete_account(&account);
    match result {
        Ok(true) => app().refresh_lists(),
        Ok(false) => {}
        Err(message) => s.set_status(&message, true),
    }
}

fn with_wait_cursor<R>(f: impl FnOnce() -> R) -> R {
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
    let path = app().path.clone();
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

fn save_account(s: &'static Surface, account: Option<AccountId>) {
    let name = get_text(s.child(ID_NAME));
    let username = get_text(s.child(ID_USER));
    let password = get_secret(s.child(ID_PASS));
    let result =
        app()
            .ctrl
            .borrow_mut()
            .save_account(account, &name, &username, password.as_slice());
    match result {
        Ok(true) => {
            s.goto(Page::List);
            app().refresh_lists();
        }
        Ok(false) => {}
        Err(message) => s.set_message(&message, true),
    }
}

/// A settings drop-down changed: update only that field in stored `Settings`.
pub fn on_combo_changed(s: &Surface, id: i32) {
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
                    invalidate(c);
                }
            }
            app().apply_theme();
        }
        Ok(false) => {}
        Err(message) => s.set_message(&message, true),
    }
}

pub fn focus(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe { SetFocus(hwnd) };
    }
}
