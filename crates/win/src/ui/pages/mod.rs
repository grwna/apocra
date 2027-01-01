//! What each page contains, how it is laid out, and what its buttons do.

mod auth;
mod forms;
mod import;
mod list_page;
mod settings;
mod tags;

pub use list_page::{refresh_filter_buttons, sync_filter_icon};
pub use settings::{refresh_hotkey_ui, refresh_startup};
pub use tags::populate_tags_list;

use super::app::{ImportPhase, ListTab, Page, SettingsSection, Surface, app};
use super::filter_popup::{self, FilterKind};
use super::generator_popup;
use super::kit::*;
use super::list;
use super::profiles;
use super::suggest;
use apocra::observe::{self, AccountRef, Event};
use apocra::{AccountId, CloseAction, SecretLevel, ThemeChoice};
use apocra_app::BackAction;
use apocra_app::filter::{
    BTN_ADD, BTN_ADD_PROFILE, BTN_BACK, BTN_CHANGE_MASTER, BTN_CHOOSE_FILE, BTN_COMPACT_ROWS,
    BTN_DELETE_FILE, BTN_DELETE_PROFILE, BTN_FILTER, BTN_IMPORT, BTN_IMPORT_CSV, BTN_KEEP_FILE,
    BTN_LEAVE, BTN_LOCK, BTN_OPEN, BTN_OPEN_EXISTING, BTN_OS_LOCK, BTN_PROFILE, BTN_QUIT,
    BTN_REMOVE_PROFILE, BTN_RENAME_PROFILE, BTN_SETTINGS, BTN_SHOW_HIDE, BTN_START_FRESH,
    BTN_STARTUP, BTN_STARTUP_SETTINGS, BTN_TAB_ACCOUNTS, BTN_TAB_SECRETS, BTN_TAGS, BTN_UNKNOWN,
};
use apocra_app::presets::custom_seconds_label;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::HFONT;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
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
pub(super) const ID_LABEL_BASE: i32 = 70;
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

// Update checker IDs (245-255).
pub const ID_UPDATE_TOGGLE: i32 = 245;
pub const ID_UPDATE_CHECK_NOW: i32 = 246;
pub const ID_UPDATE_STATUS: i32 = 247;
pub const ID_UPDATE_NOW: i32 = 248;
pub const ID_UPDATE_SKIP: i32 = 249;
pub const ID_UPDATE_LATER: i32 = 250;

// Global popup hotkey IDs.
pub const ID_HOTKEY_RECORD: i32 = 251;
pub const ID_HOTKEY_CLEAR: i32 = 252;
pub const ID_HOTKEY_TITLE: i32 = 253;
pub const ID_HOTKEY_DESC: i32 = 254;

/// Secret inputs, wiped when their page goes away.
const SECRET_FIELDS: [i32; 5] = [ID_MASTER, ID_CONFIRM, ID_CURRENT, ID_PASS, ID_SECRET_VALUE];

pub(super) const PASSWORD_MASK: usize = 0x2022; // •

pub(super) const FIELD_HEIGHT: i32 = 34;
pub(super) const BUTTON_HEIGHT: i32 = 34;
pub(super) const TOGGLE_WIDTH: i32 = 48;
pub(super) const TOGGLE_HEIGHT: i32 = 28;

/// A little more than the core's limit, which then explains itself.
pub(super) const PROFILE_NAME_LIMIT: usize = 64;

pub(super) enum Slot {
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

impl Surface {
    pub(super) fn font(&self, style: Style) -> HFONT {
        self.fonts.borrow().for_style(style)
    }

    pub(super) fn label(&self, id: i32, text: &str, style: Style) -> HWND {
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

    pub(super) fn required_label(&self, id: i32, text: &str) -> HWND {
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

    pub(super) fn button(&self, id: i32, text: &str, style: Style) -> HWND {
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

    pub(super) fn radio_segment(
        &self,
        id: i32,
        text: &str,
        active: bool,
        first_in_group: bool,
    ) -> HWND {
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
    pub(super) fn toggle(&self, id: i32, name: &str, on: bool) -> HWND {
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

    pub(super) fn place_toggle(&self, id: i32, x: i32, row_y: i32, row_h: i32) {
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

    pub(super) fn field(&self, id: i32, cue: &str, secret: bool) -> HWND {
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

    pub(super) fn profile_name_field(&self, cue: &str) -> HWND {
        let field = self.field(ID_PROFILE_NAME, cue, false);
        unsafe { SendMessageW(field, EM_LIMITTEXT, PROFILE_NAME_LIMIT, 0) };
        field
    }

    pub(super) fn dropdown_combo(&self, id: i32) -> HWND {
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
        subclass_combo(h);
        h
    }

    pub(super) fn combo(&self, id: i32, presets: &[(u32, &str)], current: u32) {
        let h = self.dropdown_combo(id);
        unsafe { SendMessageW(h, WM_SETREDRAW, 0, 0) };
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
        unsafe {
            SendMessageW(h, CB_SETCURSEL, selected as usize, 0);
            SendMessageW(h, WM_SETREDRAW, 1, 0);
        }
    }

    pub(super) fn combo_value(&self, id: i32) -> u32 {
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
            let on_panel = matches!(self.page.get(), Page::Edit(_) | Page::PendingPassword);
            let style = if error {
                if on_panel {
                    Style::PanelError
                } else {
                    Style::Error
                }
            } else {
                Style::Small
            };
            style.apply(h);
            let changed = set_text_if_changed(h, text);
            if changed && on_panel {
                self.layout();
            }
            invalidate(h);
        }
    }

    /// Places a closed combo. A native COMBOBOX's height includes its list.
    pub(super) fn place_combo(&self, combo: HWND, x: i32, y: i32, width: i32) {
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

    pub(super) fn button_width(&self, h: HWND) -> i32 {
        let dpi = self.dpi.get();
        (text_width(h, self.font(Style::of(h))) + scale(24, dpi)).max(scale(68, dpi))
    }

    pub(super) fn place_field(&self, h: HWND, x: i32, y: i32, width: i32) {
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

    pub(super) fn layout_panel_form(&self, w: i32, top: i32, body_h: i32, slots: &[Slot]) {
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

    /// Creates the controls for `page`. The old controls are already gone.
    pub fn build(&self, page: Page) {
        let profile_status = app().ctrl.borrow().profile_status().cloned();
        match page {
            Page::Setup | Page::AddProfile { .. } if profile_status.is_some() => {
                self.build_profile_form(page);
            }
            // Only profiles mode opens Add profile.
            Page::AddProfile { .. } => {}
            Page::RemoveProfile => self.build_remove_profile(),
            Page::DeleteProfile => self.build_delete_profile(),
            Page::Setup => self.build_setup(),
            Page::Unlock if profile_status.is_some() => {
                if let Some(status) = profile_status {
                    self.build_profile_lock_screen(status);
                }
            }
            Page::Unlock => self.build_unlock(),
            Page::List => self.build_list(),
            Page::Edit(id) => self.build_edit(id),
            Page::PendingPassword => self.build_pending_password(),
            Page::EditSecret(id) => self.build_edit_secret(id),
            Page::Tags => self.build_tags(),
            Page::Settings(section) => self.build_settings(section, profile_status.is_some()),
            Page::Import => self.build_import(),
            Page::ChangeMaster => self.build_change_master(),
            Page::Invalid { newer } => self.build_invalid(newer),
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
                self.layout_profile_form(w, top, body_h, page == Page::Setup);
            }
            Page::AddProfile { .. } => {}
            Page::Unlock if has_picker => self.layout_profile_lock_screen(w, top, body_h),
            Page::RemoveProfile => self.layout_remove_profile(w, top, body_h),
            Page::DeleteProfile => self.layout_delete_profile(w, top, body_h),
            Page::Setup => self.layout_setup(w, top, body_h),
            Page::Unlock => self.layout_unlock(w, top, body_h),
            Page::Edit(_) => self.layout_edit(w, top, body_h),
            Page::PendingPassword => self.layout_pending_password(w, top, body_h),
            Page::EditSecret(_) => self.layout_edit_secret(w, top, body_h),
            Page::ChangeMaster => self.layout_change_master(w, top, body_h),
            Page::Settings(section) => self.layout_settings(w, top, body_h, section),
            Page::Tags => self.layout_tags(w, top, body_h),
            Page::Import => self.layout_import(w, top, body_h),
            Page::Invalid { newer } => self.layout_invalid(w, top, body_h, newer),
        }
        invalidate(active);
    }
}

/// Runs a click after the button's own message handling has finished, because
/// most actions destroy the page the button is on.
pub fn on_click(s: &'static Surface, id: i32) {
    if id == ID_OK && click_focused_button(s) {
        return;
    }
    // WM_APP_CLICK is posted asynchronously; ignore stale clicks from a page
    // that has already been torn down. Banner buttons live outside page_hwnd.
    let is_banner_btn = matches!(id, ID_UPDATE_NOW | ID_UPDATE_SKIP | ID_UPDATE_LATER);
    if is_banner_btn && !(s.is_main() && app().has_banner()) {
        return;
    }
    if id < list::ROW_BASE
        && id != ID_OK
        && id != ID_BACK
        && !is_banner_btn
        && s.child(id).is_null()
    {
        return;
    }
    if id < list::ROW_BASE {
        report_press(s, button_name(s, id), None);
    }
    if s.is_main()
        && app().is_hotkey_recording()
        && !matches!(id, ID_HOTKEY_RECORD | ID_HOTKEY_CLEAR)
    {
        app().cancel_hotkey_recording();
    }
    match id {
        ID_OK => match s.page.get() {
            Page::Setup if !s.child(ID_PROFILE_NAME).is_null() => profiles::create(s, false),
            Page::Setup => auth::create_vault(s),
            Page::AddProfile { replacing } => profiles::create(s, replacing),
            Page::RemoveProfile => profiles::remove(s),
            Page::DeleteProfile => profiles::delete(s),
            Page::Settings(SettingsSection::Profile) => profiles::rename(s),
            Page::Unlock => app().begin_unlock(s),
            Page::Edit(account) => forms::save_account(s, account),
            Page::EditSecret(secret) => forms::save_secret(s, secret),
            Page::ChangeMaster => forms::change_master(s),
            Page::List
            | Page::Tags
            | Page::PendingPassword
            | Page::Settings(_)
            | Page::Invalid { .. } => {}
            Page::Import => import::on_ok(s),
        },
        ID_BACK => {
            if matches!(s.page.get(), Page::Edit(_)) && !forms::confirm_leave_edit(s) {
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
        ID_TAB_ACCOUNTS => list_page::switch_tab(s, ListTab::Accounts),
        ID_TAB_SECRETS => list_page::switch_tab(s, ListTab::Secrets),
        ID_ADD => match s.list.tab.get() {
            ListTab::Accounts => {
                app().ctrl.borrow_mut().begin_edit(None);
                s.goto(Page::Edit(None));
            }
            ListTab::Secrets => s.goto(Page::EditSecret(None)),
        },
        ID_SECRET_VISIBLE => forms::set_secret_level(s, SecretLevel::Visible),
        ID_SECRET_HIDDEN => forms::set_secret_level(s, SecretLevel::Hidden),
        ID_SECRET_SECRET => forms::set_secret_level(s, SecretLevel::Secret),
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
        ID_TAG_PICK => forms::pick_edit_tag(s),
        ID_TAG_ADD => forms::add_edit_tag(s),
        ID_OPEN_EXISTING => {
            if let Some(existing) = s.duplicate_target.get() {
                if !forms::confirm_leave_edit(s) {
                    return;
                }
                app().ctrl.borrow_mut().begin_edit(Some(existing));
                s.goto(Page::Edit(Some(existing)));
            }
        }
        ID_GEN => forms::generate_password(s),
        ID_GEN_OPTS => generator_popup::on_button(s, s.child(ID_GEN_OPTS)),
        ID_COPY_NEW => forms::copy_new_or_pending(s),
        ID_COPY_CURRENT => app().copy_current(s),
        ID_PENDING_SAVE => forms::pending_save(s),
        ID_PENDING_DISCARD => forms::pending_discard(s),
        ID_START_FRESH => {
            if app().ctrl.borrow().uses_profiles() {
                s.goto(Page::AddProfile { replacing: true });
            } else {
                auth::start_fresh(s);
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
        ID_NAV_PROFILE => goto_settings(s, SettingsSection::Profile),
        ID_PROFILE_RENAME => profiles::rename(s),
        ID_PROFILE_DELETE => s.goto(Page::DeleteProfile),
        ID_TAG_SAVE => tags::save_tag(s),
        ID_TAG_DELETE => tags::delete_tag(s),
        ID_SETTINGS => s.goto(Page::Settings(SettingsSection::General)),
        ID_NAV_GENERAL => goto_settings(s, SettingsSection::General),
        ID_NAV_SECURITY => goto_settings(s, SettingsSection::Security),
        ID_NAV_APPEARANCE => goto_settings(s, SettingsSection::Appearance),
        ID_CLOSE_TRAY => settings::update_close_action(s, CloseAction::Tray),
        ID_CLOSE_QUIT => settings::update_close_action(s, CloseAction::Quit),
        ID_THEME_SYSTEM => settings::update_theme(s, ThemeChoice::System),
        ID_THEME_LIGHT => settings::update_theme(s, ThemeChoice::Light),
        ID_THEME_DARK => settings::update_theme(s, ThemeChoice::Dark),
        ID_OS_LOCK => settings::toggle_os_lock(s),
        ID_STARTUP => settings::toggle_startup(s),
        ID_STARTUP_LINK => settings::open_startup_settings(s),
        ID_COMPACT => settings::toggle_compact(s),
        ID_UPDATE_TOGGLE => settings::toggle_update_check(s),
        ID_UPDATE_CHECK_NOW => settings::check_updates_now(s),
        ID_HOTKEY_RECORD => settings::toggle_hotkey_record(s),
        ID_HOTKEY_CLEAR => settings::clear_hotkey(s),
        ID_UPDATE_NOW => app().begin_update_apply(),
        ID_UPDATE_SKIP => app().skip_pending_update(),
        ID_UPDATE_LATER => app().remind_update_later(),
        ID_LOCK => app().lock(),
        ID_OPEN => {
            app().hide_popup();
            app().show_main();
        }
        ID_QUIT => app().quit(),
        ID_CHANGE_MASTER => s.goto(Page::ChangeMaster),
        ID_IMPORT_CSV => s.goto(Page::Import),
        ID_IMPORT_CHOOSE => import::choose_import_file(s),
        ID_IMPORT_CONFIRM => import::confirm_import(s),
        ID_IMPORT_DELETE => import::delete_import_file(s),
        ID_IMPORT_KEEP => s.goto(Page::Settings(SettingsSection::General)),
        ID_SHOW => s.show_toggle(),
        _ if id >= list::ROW_BASE => list_page::on_row_click(s, id),
        _ => {}
    }
}

fn goto_settings(s: &Surface, section: SettingsSection) {
    let target = Page::Settings(section);
    if s.page.get() != target {
        s.goto(target);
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

pub(super) fn report_press(s: &Surface, button: &'static str, account: Option<&AccountId>) {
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
        ID_UPDATE_TOGGLE => "Check for updates",
        ID_UPDATE_CHECK_NOW => "Check now",
        ID_HOTKEY_RECORD => "Popup shortcut",
        ID_HOTKEY_CLEAR => "Clear shortcut",
        ID_UPDATE_NOW => "Update",
        ID_UPDATE_SKIP => "Skip this version",
        ID_UPDATE_LATER => "Remind me later",
        _ => BTN_UNKNOWN,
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

pub(super) fn with_wait_cursor<R>(f: impl FnOnce() -> R) -> R {
    unsafe {
        let old = SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
        let result = f();
        SetCursor(old);
        result
    }
}

/// Routes `LBN_SELCHANGE` strictly by listbox control ID.
pub fn on_listbox_selchange(s: &Surface, id: i32) {
    match id {
        ID_SUGGEST => suggest::on_selchange(s),
        ID_TAGS_LIST => tags::on_tag_selected(s),
        _ => {}
    }
}

/// Routes `CBN_SELCHANGE` strictly by combo control ID.
/// Settings are updated only for the three settings combo IDs.
pub fn on_combo_changed(s: &Surface, id: i32) {
    settings::on_combo_changed(s, id);
}

pub(super) fn set_checked(toggle: HWND, on: bool) {
    let state = if on { BST_CHECKED } else { BST_UNCHECKED };
    unsafe { SendMessageW(toggle, BM_SETCHECK, state as usize, 0) };
    invalidate(toggle);
}

pub fn focus(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe { SetFocus(hwnd) };
    }
}
