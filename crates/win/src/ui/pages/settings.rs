//! Settings page construction, layout, setting updates, toggles, theme, and startup actions.

use super::{
    BUTTON_HEIGHT, FIELD_HEIGHT, ID_AUTOLOCK, ID_BACK, ID_CACHE, ID_CHANGE_MASTER, ID_CLIPCLEAR,
    ID_CLOSE_QUIT, ID_CLOSE_TRAY, ID_COMPACT, ID_ERROR, ID_HOTKEY_CLEAR, ID_HOTKEY_DESC,
    ID_HOTKEY_RECORD, ID_HOTKEY_TITLE, ID_IMPORT_CSV, ID_LABEL_BASE, ID_NAV_APPEARANCE,
    ID_NAV_GENERAL, ID_NAV_PROFILE, ID_NAV_SECURITY, ID_OS_LOCK, ID_PROFILE_DELETE,
    ID_PROFILE_NAME, ID_PROFILE_RENAME, ID_QUIT, ID_STARTUP, ID_STARTUP_LINK, ID_THEME_DARK,
    ID_THEME_LIGHT, ID_THEME_SYSTEM, ID_TITLE, ID_UPDATE_CHECK_NOW, ID_UPDATE_TOGGLE, TOGGLE_WIDTH,
    focus, set_checked,
};
use crate::ui::app::{Page, SettingsSection, Surface, app};
use crate::ui::kit::*;
use crate::ui::startup;
use apocra::{CloseAction, ThemeChoice};
use apocra_app::filter::{
    BTN_COMPACT_ROWS, BTN_DELETE_PROFILE, BTN_IMPORT_CSV, BTN_OS_LOCK, BTN_RENAME_PROFILE,
    BTN_STARTUP, BTN_STARTUP_SETTINGS,
};
use apocra_app::presets::{CACHE_PRESETS, CLIP_PRESETS, LOCK_PRESETS};
use apocra_app::startup::StartupState;
use apocra_app::{SettingChange, UiPrefChange};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow};
use windows_sys::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const NAV_WIDTH: i32 = 176;
const NAV_ITEM_HEIGHT: i32 = 48;

const HINT_STARTUP: &str = "Opens hidden in the tray at sign-in.";
const HINT_STARTUP_DISABLED: &str = "Turned off in Windows Settings.";

impl Surface {
    pub(super) fn build_settings(&self, section: SettingsSection, has_profiles: bool) {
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
        if has_profiles {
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
                self.label(ID_LABEL_BASE, "Close button", Style::PanelLabel);
                self.label(ID_LABEL_BASE + 1, "Hide or quit.", Style::PanelMuted);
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
                    self.label(ID_LABEL_BASE + 7, startup_hint(disabled), Style::PanelMuted);
                    self.toggle(ID_STARTUP, BTN_STARTUP, state == StartupState::On);
                    let link = self.button(ID_STARTUP_LINK, BTN_STARTUP_SETTINGS, Style::Outline);
                    show_if_changed(link, disabled);
                }
                self.label(ID_LABEL_BASE + 2, "Import from CSV", Style::PanelLabel);
                self.label(
                    ID_LABEL_BASE + 3,
                    "Add accounts from a CSV file.",
                    Style::PanelMuted,
                );
                self.button(ID_IMPORT_CSV, BTN_IMPORT_CSV, Style::Tonal);

                let update_on = app().ctrl.borrow().update_check_enabled();
                self.label(ID_LABEL_BASE + 8, "Check for updates", Style::PanelLabel);
                self.label(
                    ID_LABEL_BASE + 9,
                    "Check GitHub on launch.",
                    Style::PanelMuted,
                );
                self.toggle(ID_UPDATE_TOGGLE, "Check for updates", update_on);
                self.button(ID_UPDATE_CHECK_NOW, "Check now", Style::Outline);

                let hk = app().ctrl.borrow().popup_hotkey();
                let hk_label = hk.map_or_else(|| "Set shortcut".to_owned(), |h| h.to_string());
                self.label(ID_HOTKEY_TITLE, "Popup shortcut", Style::PanelLabel);
                self.label(ID_HOTKEY_DESC, "Toggle the tray popup.", Style::PanelMuted);
                self.button(ID_HOTKEY_RECORD, &hk_label, Style::Outline);
                let clear_btn = self.button(ID_HOTKEY_CLEAR, "Clear", Style::Outline);
                show_if_changed(clear_btn, hk.is_some());

                self.label(ID_LABEL_BASE + 4, "Quit Apocra", Style::PanelLabel);
                self.label(
                    ID_LABEL_BASE + 5,
                    "Clear clipboard and exit.",
                    Style::PanelMuted,
                );
                self.button(ID_QUIT, "Quit Apocra", Style::Danger);
            }
            SettingsSection::Security => {
                let settings = app().ctrl.borrow().settings().unwrap_or_default();
                self.label(ID_LABEL_BASE, "Auto-lock", Style::PanelLabel);
                self.label(ID_LABEL_BASE + 1, "Lock when idle.", Style::PanelMuted);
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
                self.label(ID_LABEL_BASE + 3, "Cache copied secret.", Style::PanelMuted);
                self.combo(ID_CACHE, CACHE_PRESETS, settings.plaintext_cache_secs);

                self.label(ID_LABEL_BASE + 4, "Clipboard clear", Style::PanelLabel);
                self.label(
                    ID_LABEL_BASE + 5,
                    "Clear clipboard after copy.",
                    Style::PanelMuted,
                );
                self.combo(ID_CLIPCLEAR, CLIP_PRESETS, settings.clipboard_clear_secs);

                self.label(ID_LABEL_BASE + 6, "Master password", Style::PanelLabel);
                self.label(
                    ID_LABEL_BASE + 7,
                    "Change master password.",
                    Style::PanelMuted,
                );
                self.button(ID_CHANGE_MASTER, "Change master password", Style::Tonal);
            }
            SettingsSection::Appearance => {
                let prefs = app().ctrl.borrow().ui_prefs();
                self.label(ID_LABEL_BASE, "Theme", Style::PanelLabel);
                self.label(ID_LABEL_BASE + 1, "Light or dark.", Style::PanelMuted);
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

    pub(super) fn layout_settings(&self, w: i32, top: i32, body_h: i32, section: SettingsSection) {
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

        let has_startup = !self.child(ID_STARTUP).is_null();
        let link = self.child(ID_STARTUP_LINK);
        // The link to Windows Settings has a row, joined to the toggle's.
        let has_link = !link.is_null() && shown(link);
        let after_startup = 1 + usize::from(has_startup) + usize::from(has_link);
        let rows: usize = match section {
            SettingsSection::General => after_startup + 4,
            SettingsSection::Security => 5,
            SettingsSection::Appearance => 2,
            SettingsSection::Profile => 3,
        };
        let row_h = if section == SettingsSection::General {
            let avail = top + body_h - panel_y - d(36);
            (avail / rows as i32).clamp(d(52), d(72))
        } else {
            d(72)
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
            let text_w = (content_w - panel_pad * 2 - right_w - d(16)).max(0);
            let text_y = ry + (row_h - d(40)) / 2;
            place(
                self.child(title_id),
                content_x + panel_pad,
                text_y,
                text_w,
                d(20),
            );
            place(
                self.child(desc_id),
                content_x + panel_pad,
                text_y + d(22),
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

                let check_btn = self.child(ID_UPDATE_CHECK_NOW);
                let cw = self.button_width(check_btn);
                let tw = d(TOGGLE_WIDTH);
                let gap = d(12);
                let (ry, rx) = place_row_text(
                    after_startup + 1,
                    ID_LABEL_BASE + 8,
                    ID_LABEL_BASE + 9,
                    tw + gap + cw,
                );
                self.place_toggle(ID_UPDATE_TOGGLE, rx, ry, row_h);
                place(
                    check_btn,
                    rx + tw + gap,
                    ry + (row_h - d(BUTTON_HEIGHT)) / 2,
                    cw,
                    d(BUTTON_HEIGHT),
                );

                let rec_btn = self.child(ID_HOTKEY_RECORD);
                let clear_btn = self.child(ID_HOTKEY_CLEAR);
                let show_clear = !clear_btn.is_null() && shown(clear_btn);
                let clw = if show_clear {
                    self.button_width(clear_btn)
                } else {
                    0
                };
                let hk_gap = if show_clear { d(8) } else { 0 };
                let max_rw = (content_w - panel_pad * 2 - d(136) - hk_gap - clw).max(d(80));
                let rw = self.button_width(rec_btn).min(max_rw);
                let (ry, rx) = place_row_text(
                    after_startup + 2,
                    ID_HOTKEY_TITLE,
                    ID_HOTKEY_DESC,
                    rw + hk_gap + clw,
                );
                place(
                    rec_btn,
                    rx,
                    ry + (row_h - d(BUTTON_HEIGHT)) / 2,
                    rw,
                    d(BUTTON_HEIGHT),
                );
                if show_clear {
                    place(
                        clear_btn,
                        rx + rw + hk_gap,
                        ry + (row_h - d(BUTTON_HEIGHT)) / 2,
                        clw,
                        d(BUTTON_HEIGHT),
                    );
                }

                let quit = self.child(ID_QUIT);
                let qw = self.button_width(quit).max(d(120));
                let (ry, rx) =
                    place_row_text(after_startup + 3, ID_LABEL_BASE + 4, ID_LABEL_BASE + 5, qw);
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
}

pub(super) fn on_combo_changed(s: &Surface, id: i32) {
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

pub(super) fn update_close_action(s: &Surface, action: CloseAction) {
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

pub(super) fn update_theme(s: &Surface, choice: ThemeChoice) {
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

pub(super) fn toggle_os_lock(s: &Surface) {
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

pub(super) fn toggle_compact(s: &Surface) {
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

pub(super) fn toggle_update_check(s: &Surface) {
    let on = !app().ctrl.borrow().update_check_enabled();
    app().ctrl.borrow_mut().set_update_check_enabled(on);
    set_checked(s.child(ID_UPDATE_TOGGLE), on);
}

pub(super) fn check_updates_now(s: &Surface) {
    s.set_message("Checking…", false);
    app().begin_update_check(true);
}

pub(super) fn toggle_hotkey_record(s: &Surface) {
    if app().is_hotkey_recording() {
        app().cancel_hotkey_recording();
    } else {
        app().begin_hotkey_recording(s);
    }
}

pub(super) fn clear_hotkey(s: &Surface) {
    app().clear_popup_hotkey(s);
}

/// Updates the popup shortcut Record/Clear buttons to reflect current state.
pub fn refresh_hotkey_ui(s: &Surface) {
    if s.page.get() != Page::Settings(SettingsSection::General) {
        return;
    }
    let rec = s.child(ID_HOTKEY_RECORD);
    let clear = s.child(ID_HOTKEY_CLEAR);
    if rec.is_null() || clear.is_null() {
        return;
    }
    let recording = app().is_hotkey_recording();
    let hk = app().ctrl.borrow().popup_hotkey();
    let label = if recording {
        "Press keys…".to_owned()
    } else {
        hk.map_or_else(|| "Set shortcut".to_owned(), |h| h.to_string())
    };
    set_text_if_changed(rec, &label);
    let show_clear = !recording && hk.is_some();
    if !show_clear && unsafe { GetFocus() } == clear {
        focus(rec);
    }
    show_if_changed(clear, show_clear);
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

fn startup_hint(disabled: bool) -> &'static str {
    if disabled {
        HINT_STARTUP_DISABLED
    } else {
        HINT_STARTUP
    }
}

pub(super) fn toggle_startup(s: &Surface) {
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

pub(super) fn open_startup_settings(s: &Surface) {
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
