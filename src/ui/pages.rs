//! What each page contains, how it is laid out, and what its buttons do.

use super::app::{Page, Surface, app};
use super::kit::*;
use super::list;
use latchkey::observe::{self, AccountRef, Event};
use latchkey::{CloseAction, Error, Settings, ThemeChoice, UiPrefs, Vault};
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
pub const ID_THEME: i32 = 53;
pub const ID_CLOSE_ACTION: i32 = 54;
pub const ID_LIST: i32 = 60;
const ID_LABEL_BASE: i32 = 70;

/// Secret inputs, wiped when their page goes away.
const SECRET_FIELDS: [i32; 4] = [ID_MASTER, ID_CONFIRM, ID_CURRENT, ID_PASS];

const PASSWORD_MASK: usize = 0x25CF; // ●

const CACHE_PRESETS: &[(u32, &str)] = &[
    (0, "Off (decrypt on every press)"),
    (2, "2 seconds"),
    (5, "5 seconds"),
    (10, "10 seconds"),
    (30, "30 seconds"),
    (60, "1 minute"),
];
const LOCK_PRESETS: &[(u32, &str)] = &[
    (60, "1 minute"),
    (300, "5 minutes"),
    (900, "15 minutes"),
    (1800, "30 minutes"),
    (3600, "1 hour"),
    (14400, "4 hours"),
    (0, "Never"),
];
const THEME_PRESETS: &[(u32, &str)] = &[(0, "Same as Windows"), (1, "Light"), (2, "Dark")];
const CLOSE_PRESETS: &[(u32, &str)] = &[(0, "Send it to the tray"), (1, "Close the app")];
const CLIP_PRESETS: &[(u32, &str)] = &[
    (10, "10 seconds"),
    (30, "30 seconds"),
    (60, "1 minute"),
    (120, "2 minutes"),
    (0, "Never"),
];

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
            (CBS_DROPDOWNLIST | WS_TABSTOP as i32) as u32 | WS_VSCROLL,
            0,
            id,
        );
        set_font(h, self.font(Style::Body));
        app().theme.borrow().style_control(h, "DarkMode_CFD");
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
        let selected = selected.unwrap_or_else(|| add(current, &format!("{current} seconds")));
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
            (if error { Style::Error } else { Style::Muted }).apply(h);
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
                self.label(ID_TITLE, "Welcome to Latchkey", Style::Title);
                self.label(
                    ID_HINT,
                    "Choose a master password. It encrypts everything you store here. \
                     If you forget it, your passwords cannot be recovered.",
                    Style::Muted,
                );
                self.label(ID_LABEL_BASE, "Master password", Style::Body);
                self.field(ID_MASTER, "At least 8 characters", true);
                self.label(ID_LABEL_BASE + 1, "Confirm master password", Style::Body);
                self.field(ID_CONFIRM, "", true);
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_OK, "Create vault", Style::Primary);
            }
            Page::Unlock => {
                self.label(ID_TITLE, "Latchkey is locked", Style::Title);
                self.field(ID_MASTER, "Master password", true);
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_OK, "Unlock", Style::Primary);
                if self.is_popup() {
                    self.button(ID_OPEN, "Open window", Style::Secondary);
                }
            }
            Page::List => {
                self.field(ID_SEARCH, "Search accounts", false);
                if self.is_main() {
                    self.button(ID_ADD, "Add account", Style::Primary);
                    self.button(ID_SETTINGS, "Settings", Style::Secondary);
                }
                self.button(ID_LOCK, "Lock", Style::Secondary);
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
                    self.button(ID_OPEN, "Open window", Style::Secondary);
                }
            }
            Page::Edit(id) => {
                let existing = id.and_then(|id| {
                    let vault = app().vault.borrow();
                    let a = vault.as_ref()?.account(&id)?;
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
                self.label(ID_LABEL_BASE, "Account name", Style::Body);
                let name = self.field(ID_NAME, "For example, GitHub", false);
                self.label(ID_LABEL_BASE + 1, "Username", Style::Body);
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
                    Style::Body,
                );
                let cue = if id.is_some() {
                    "Leave blank to keep the current password"
                } else {
                    ""
                };
                self.field(ID_PASS, cue, true);
                self.button(ID_SHOW, "Show", Style::Secondary);
                self.label(
                    ID_HINT,
                    "A saved password can never be viewed again, only copied. \
                     Use Show to check what you typed before saving.",
                    Style::Muted,
                );
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_OK, "Save", Style::Primary);
                self.button(ID_BACK, "Cancel", Style::Secondary);
            }
            Page::Settings => {
                let settings = app()
                    .vault
                    .borrow()
                    .as_ref()
                    .and_then(|v| v.settings().ok())
                    .unwrap_or_default();
                self.label(ID_TITLE, "Settings", Style::Title);
                self.label(
                    ID_LABEL_BASE,
                    "Lock automatically after inactivity",
                    Style::Body,
                );
                self.combo(ID_AUTOLOCK, LOCK_PRESETS, settings.auto_lock_secs);
                self.label(
                    ID_LABEL_BASE + 1,
                    "Keep a copied password decrypted in memory for",
                    Style::Body,
                );
                self.combo(ID_CACHE, CACHE_PRESETS, settings.plaintext_cache_secs);
                self.label(
                    ID_LABEL_BASE + 2,
                    "Clear the clipboard after copying",
                    Style::Body,
                );
                self.combo(ID_CLIPCLEAR, CLIP_PRESETS, settings.clipboard_clear_secs);
                let prefs = app()
                    .vault
                    .borrow()
                    .as_ref()
                    .map(Vault::ui_prefs)
                    .unwrap_or_default();
                self.label(ID_LABEL_BASE + 3, "When I click the X button", Style::Body);
                let close = match prefs.close_action {
                    CloseAction::Tray => 0,
                    CloseAction::Quit => 1,
                };
                self.combo(ID_CLOSE_ACTION, CLOSE_PRESETS, close);
                self.label(ID_LABEL_BASE + 4, "Theme", Style::Body);
                let theme = match prefs.theme {
                    ThemeChoice::System => 0,
                    ThemeChoice::Light => 1,
                    ThemeChoice::Dark => 2,
                };
                self.combo(ID_THEME, THEME_PRESETS, theme);
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_BACK, "Done", Style::Primary);
                self.button(ID_CHANGE_MASTER, "Change master password", Style::Secondary);
                self.button(ID_QUIT, "Quit Latchkey", Style::Danger);
            }
            Page::ChangeMaster => {
                self.label(ID_TITLE, "Change master password", Style::Title);
                self.label(ID_LABEL_BASE, "Current master password", Style::Body);
                self.field(ID_CURRENT, "", true);
                self.label(ID_LABEL_BASE + 1, "New master password", Style::Body);
                self.field(ID_MASTER, "At least 8 characters", true);
                self.label(
                    ID_LABEL_BASE + 2,
                    "Confirm new master password",
                    Style::Body,
                );
                self.field(ID_CONFIRM, "", true);
                self.label(ID_ERROR, "", Style::Error);
                self.button(ID_OK, "Change password", Style::Primary);
                self.button(ID_BACK, "Cancel", Style::Secondary);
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
            Page::Settings => &[ID_AUTOLOCK],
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
        match self.page.get() {
            Page::List => self.layout_list(w, h),
            Page::Setup => self.stack(
                w,
                h,
                true,
                &[
                    Slot::Text(ID_TITLE),
                    Slot::Gap(8),
                    Slot::Text(ID_HINT),
                    Slot::Gap(18),
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(4),
                    Slot::Field(ID_MASTER),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 1),
                    Slot::Gap(4),
                    Slot::Field(ID_CONFIRM),
                    Slot::Gap(10),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(10),
                    Slot::Buttons(&[ID_OK]),
                ],
            ),
            Page::Unlock => self.stack(
                w,
                h,
                true,
                &[
                    Slot::Text(ID_TITLE),
                    Slot::Gap(16),
                    Slot::Field(ID_MASTER),
                    Slot::Gap(10),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(10),
                    Slot::Buttons(&[ID_OK, ID_OPEN]),
                ],
            ),
            Page::Edit(_) => self.stack(
                w,
                h,
                false,
                &[
                    Slot::Text(ID_TITLE),
                    Slot::Gap(16),
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(4),
                    Slot::Field(ID_NAME),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 1),
                    Slot::Gap(4),
                    Slot::Field(ID_USER),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 2),
                    Slot::Gap(4),
                    Slot::FieldWith(ID_PASS, ID_SHOW),
                    Slot::Gap(8),
                    Slot::Text(ID_HINT),
                    Slot::Gap(10),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(10),
                    Slot::Buttons(&[ID_OK, ID_BACK]),
                ],
            ),
            Page::Settings => self.stack(
                w,
                h,
                false,
                &[
                    Slot::Text(ID_TITLE),
                    Slot::Gap(16),
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(4),
                    Slot::Combo(ID_AUTOLOCK),
                    Slot::Gap(14),
                    Slot::Text(ID_LABEL_BASE + 1),
                    Slot::Gap(4),
                    Slot::Combo(ID_CACHE),
                    Slot::Gap(14),
                    Slot::Text(ID_LABEL_BASE + 2),
                    Slot::Gap(4),
                    Slot::Combo(ID_CLIPCLEAR),
                    Slot::Gap(14),
                    Slot::Text(ID_LABEL_BASE + 3),
                    Slot::Gap(4),
                    Slot::Combo(ID_CLOSE_ACTION),
                    Slot::Gap(14),
                    Slot::Text(ID_LABEL_BASE + 4),
                    Slot::Gap(4),
                    Slot::Combo(ID_THEME),
                    Slot::Gap(12),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(12),
                    Slot::Buttons(&[ID_BACK, ID_CHANGE_MASTER, ID_QUIT]),
                ],
            ),
            Page::ChangeMaster => self.stack(
                w,
                h,
                false,
                &[
                    Slot::Text(ID_TITLE),
                    Slot::Gap(16),
                    Slot::Text(ID_LABEL_BASE),
                    Slot::Gap(4),
                    Slot::Field(ID_CURRENT),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 1),
                    Slot::Gap(4),
                    Slot::Field(ID_MASTER),
                    Slot::Gap(12),
                    Slot::Text(ID_LABEL_BASE + 2),
                    Slot::Gap(4),
                    Slot::Field(ID_CONFIRM),
                    Slot::Gap(10),
                    Slot::Text(ID_ERROR),
                    Slot::Gap(10),
                    Slot::Buttons(&[ID_OK, ID_BACK]),
                ],
            ),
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
        let inset = scale(10, dpi);
        place(
            h,
            x + inset,
            y + (frame_h - inner_h) / 2,
            width - inset * 2,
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

    /// Lays out a form as a single column, centred on narrow-enough windows.
    fn stack(&self, w: i32, h: i32, center_vertically: bool, slots: &[Slot]) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let pad = d(if self.is_popup() { 20 } else { 28 });
        let col_w = (w - pad * 2).min(d(460));
        let x = (w - col_w) / 2;

        let slot_height = |slot: &Slot| -> i32 {
            match slot {
                Slot::Gap(g) => d(*g),
                Slot::Text(id) => {
                    let c = self.child(*id);
                    text_height(c, col_w, self.font(Style::of(c)))
                }
                Slot::Field(_) | Slot::FieldWith(..) => d(FIELD_HEIGHT),
                Slot::Combo(_) => d(COMBO_HEIGHT),
                Slot::Buttons(_) => d(BUTTON_HEIGHT),
            }
        };
        let total: i32 = slots.iter().map(slot_height).sum();
        let mut y = if center_vertically {
            ((h - total) / 2).max(pad)
        } else {
            pad
        };

        for slot in slots {
            let height = slot_height(slot);
            match slot {
                Slot::Gap(_) => {}
                Slot::Text(id) => place(self.child(*id), x, y, col_w, height),
                Slot::Field(id) => self.place_field(self.child(*id), x, y, col_w),
                Slot::FieldWith(id, side) => {
                    let side_w = d(68);
                    self.place_field(self.child(*id), x, y, col_w - side_w - d(6));
                    place(self.child(*side), x + col_w - side_w, y, side_w, height);
                }
                Slot::Combo(id) => {
                    let c = self.child(*id);
                    // A combo box's height includes its drop-down list.
                    place(c, x, y, col_w, d(220));
                    unsafe {
                        SendMessageW(
                            c,
                            CB_SETITEMHEIGHT,
                            usize::MAX,
                            d(COMBO_HEIGHT - 6) as isize,
                        )
                    };
                }
                Slot::Buttons(ids) => {
                    let mut bx = x;
                    for id in *ids {
                        let c = self.child(*id);
                        if !c.is_null() {
                            let bw = self.button_width(c);
                            place(c, bx, y, bw, height);
                            bx += bw + d(8);
                        }
                    }
                }
            }
            y += height;
        }
    }

    fn layout_list(&self, w: i32, h: i32) {
        let dpi = self.dpi.get();
        let d = |v| scale(v, dpi);
        let pad = d(14);

        let mut right = w - pad;
        for id in [ID_LOCK, ID_SETTINGS, ID_ADD] {
            let c = self.child(id);
            if !c.is_null() {
                let bw = self.button_width(c);
                right -= bw;
                place(c, right, pad, bw, d(FIELD_HEIGHT));
                right -= d(6);
            }
        }
        self.place_field(self.child(ID_SEARCH), pad, pad, right - pad);

        let footer_h = d(BUTTON_HEIGHT);
        let footer_y = h - footer_h - d(10);
        let open = self.child(ID_OPEN);
        let mut status_right = w - pad;
        if !open.is_null() {
            let bw = self.button_width(open);
            place(open, w - pad - bw, footer_y, bw, footer_h);
            status_right = w - pad - bw - d(8);
        }
        place(
            self.child(ID_STATUS),
            pad,
            footer_y + (footer_h - d(18)) / 2,
            status_right - pad,
            d(18),
        );

        let top = pad + d(FIELD_HEIGHT) + d(8);
        place(self.child(ID_LIST), 0, top, w, footer_y - top - d(6));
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

const FIELD_HEIGHT: i32 = 36;
const COMBO_HEIGHT: i32 = 34;
const BUTTON_HEIGHT: i32 = 34;

enum Slot {
    Text(i32),
    Gap(i32),
    Field(i32),
    FieldWith(i32, i32),
    Combo(i32),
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
            Page::List | Page::Settings => {}
        },
        ID_BACK => match s.page.get() {
            Page::Edit(_) | Page::Settings => s.goto(Page::List),
            Page::ChangeMaster => s.goto(Page::Settings),
            _ if s.is_popup() => app().hide_popup(),
            Page::List if !get_text(s.child(ID_SEARCH)).is_empty() => {
                set_text(s.child(ID_SEARCH), "")
            }
            _ => {}
        },
        ID_ADD => s.goto(Page::Edit(None)),
        ID_SETTINGS => s.goto(Page::Settings),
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

fn report_press(s: &Surface, button: &'static str, account: Option<&latchkey::AccountId>) {
    observe::emit(|| Event::ButtonPressed {
        window: s.window(),
        button,
        account: account.map(AccountRef::new),
    });
}

fn report_failure(during: &'static str, error: &Error) {
    observe::emit(|| Event::Failed {
        during,
        error: error.kind(),
    });
}

/// Fixed labels for the log, so it never depends on text read from a control.
fn button_name(s: &Surface, id: i32) -> &'static str {
    match id {
        ID_OK => match s.page.get() {
            Page::Setup => "Create vault",
            Page::Unlock => "Unlock",
            Page::Edit(_) => "Save",
            Page::ChangeMaster => "Change password",
            Page::List | Page::Settings => "Enter",
        },
        ID_BACK => "Back",
        ID_ADD => "Add account",
        ID_SETTINGS => "Settings",
        ID_LOCK => "Lock",
        ID_OPEN => "Open window",
        ID_QUIT => "Quit",
        ID_CHANGE_MASTER => "Change master password",
        ID_SHOW => "Show/Hide",
        _ => "unknown button",
    }
}

fn on_row_click(s: &'static Surface, id: i32) {
    let (row, slot) = list::split_row_id(id);
    let Some(account) = list::account_at(s, row) else {
        return;
    };
    let button = match slot {
        list::SLOT_COPY => "Get PW",
        list::SLOT_EDIT => "Edit",
        list::SLOT_DELETE => "Delete",
        _ => "unknown button",
    };
    report_press(s, button, Some(&account));
    match slot {
        list::SLOT_COPY => app().copy_password(s, account),
        list::SLOT_EDIT => s.goto(Page::Edit(Some(account))),
        list::SLOT_DELETE => delete_account(s, account),
        _ => {}
    }
}

fn delete_account(s: &Surface, account: latchkey::AccountId) {
    let name = {
        let vault = app().vault.borrow();
        vault
            .as_ref()
            .and_then(|v| v.account(&account))
            .map(|a| a.name.clone())
    };
    let Some(name) = name else { return };
    let text = format!(
        "Delete \"{}\"?\n\nDeleting this account will overwrite the vault file on disk. \
         If you unlocked this session with the wrong master password (a decoy vault), \
         continuing will permanently overwrite your real vault.\n\nContinue?",
        name.as_str()
    );
    let choice = unsafe {
        MessageBoxW(
            s.hwnd(),
            wide(&text).as_ptr(),
            wide("Delete account").as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    if choice != IDYES {
        return;
    }
    // The vault may have auto-locked while the dialog was open.
    let result = app()
        .vault
        .borrow_mut()
        .as_mut()
        .map(|v| v.delete_account(&account));
    match result {
        Some(Ok(())) => app().refresh_lists(),
        Some(Err(e)) => {
            report_failure("deleting the account", &e);
            s.set_status(&e.to_string(), true);
        }
        None => {}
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

/// The new-password check shared by vault creation and password changes.
fn matching_new_password(s: &Surface) -> Option<latchkey::SecretBuf> {
    let new = get_secret(s.child(ID_MASTER));
    let confirm = get_secret(s.child(ID_CONFIRM));
    if new.as_slice() != confirm.as_slice() {
        s.set_message("The passwords don't match.", true);
        return None;
    }
    Some(new)
}

fn create_vault(s: &'static Surface) {
    let Some(master) = matching_new_password(s) else {
        return;
    };
    let path = app().path.clone();
    match with_wait_cursor(|| Vault::create(&path, master.as_slice())) {
        Ok(vault) => {
            *app().vault.borrow_mut() = Some(vault);
            app().on_unlocked();
        }
        Err(e) => {
            report_failure("creating the vault", &e);
            s.set_message(&e.to_string(), true);
        }
    }
}

fn confirm_vault_overwrite(s: &Surface, title: &str, text: &str) -> bool {
    let choice = unsafe {
        MessageBoxW(
            s.hwnd(),
            wide(text).as_ptr(),
            wide(title).as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    choice == IDYES
}

fn change_master(s: &'static Surface) {
    let current = get_secret(s.child(ID_CURRENT));
    let Some(new) = matching_new_password(s) else {
        return;
    };
    let chars = std::str::from_utf8(new.as_slice())
        .map(|v| v.chars().count())
        .unwrap_or(new.len());
    if chars < 8 {
        s.set_message("The master password must be at least 8 characters.", true);
        return;
    }
    let warning = "Changing the master password will overwrite the vault file on disk.\n\n\
         If you unlocked this session with the wrong master password (a decoy vault), \
         continuing will permanently overwrite your real vault.\n\nContinue?";
    if !confirm_vault_overwrite(s, "Change master password", warning) {
        return;
    }
    let result = with_wait_cursor(|| {
        app()
            .vault
            .borrow_mut()
            .as_mut()
            .map(|v| v.change_master(current.as_slice(), new.as_slice()))
    });
    match result {
        Some(Ok(())) => {
            s.goto(Page::Settings);
            s.set_message("Master password changed.", false);
        }
        Some(Err(e)) => {
            report_failure("changing the master password", &e);
            s.set_message(&e.to_string(), true);
        }
        None => {}
    }
}

fn save_account(s: &'static Surface, account: Option<latchkey::AccountId>) {
    let name = get_text(s.child(ID_NAME));
    let username = get_text(s.child(ID_USER));
    let password = get_secret(s.child(ID_PASS));
    if name.trim().is_empty() {
        s.set_message("Enter an account name.", true);
        return;
    }
    if username.trim().is_empty() {
        s.set_message("Enter a username.", true);
        return;
    }
    if account.is_none() && password.is_empty() {
        s.set_message("Enter a password.", true);
        return;
    }

    let (title, warning) = if account.is_some() {
        (
            "Save account changes",
            format!(
                "Saving changes to \"{}\" will overwrite the vault file on disk.\n\n\
                 If you unlocked this session with the wrong master password (a decoy vault), \
                 continuing will permanently overwrite your real vault.\n\nContinue?",
                name.trim()
            ),
        )
    } else {
        (
            "Add account",
            format!(
                "Adding \"{}\" will overwrite the vault file on disk.\n\n\
                 If you unlocked this session with the wrong master password (a decoy vault), \
                 continuing will permanently overwrite your real vault.\n\nContinue?",
                name.trim()
            ),
        )
    };
    if !confirm_vault_overwrite(s, title, &warning) {
        return;
    }

    let result = {
        let mut vault = app().vault.borrow_mut();
        let Some(vault) = vault.as_mut() else { return };
        match account {
            None => vault
                .add_account(&name, &username, password.as_slice())
                .map(|_| ()),
            Some(id) => {
                let new_password = (!password.is_empty()).then_some(password.as_slice());
                vault.update_account(&id, &name, &username, new_password)
            }
        }
    };
    match result {
        Ok(()) => {
            s.goto(Page::List);
            app().refresh_lists();
        }
        Err(e) => {
            report_failure("saving the account", &e);
            s.set_message(&e.to_string(), true);
        }
    }
}

/// A settings drop-down changed: save immediately.
pub fn on_combo_changed(s: &Surface, id: i32) {
    if id == ID_THEME || id == ID_CLOSE_ACTION {
        on_ui_prefs_changed(s);
    } else {
        on_settings_changed(s);
    }
}

fn on_ui_prefs_changed(s: &Surface) {
    let prefs = UiPrefs {
        theme: match s.combo_value(ID_THEME) {
            1 => ThemeChoice::Light,
            2 => ThemeChoice::Dark,
            _ => ThemeChoice::System,
        },
        close_action: match s.combo_value(ID_CLOSE_ACTION) {
            1 => CloseAction::Quit,
            _ => CloseAction::Tray,
        },
    };
    let result = app()
        .vault
        .borrow_mut()
        .as_mut()
        .map(|v| v.set_ui_prefs(prefs));
    match result {
        Some(Ok(())) => {
            s.set_message("", false);
            app().apply_theme();
        }
        Some(Err(e)) => s.set_message(&e.to_string(), true),
        None => {}
    }
}

fn on_settings_changed(s: &Surface) {
    let settings = Settings {
        plaintext_cache_secs: s.combo_value(ID_CACHE),
        auto_lock_secs: s.combo_value(ID_AUTOLOCK),
        clipboard_clear_secs: s.combo_value(ID_CLIPCLEAR),
    };
    let result = app()
        .vault
        .borrow_mut()
        .as_mut()
        .map(|v| v.set_settings(settings));
    match result {
        Some(Ok(())) => {
            s.set_message("", false);
            app().on_settings_applied();
        }
        Some(Err(e)) => s.set_message(&e.to_string(), true),
        None => {}
    }
}

pub fn focus(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe { SetFocus(hwnd) };
    }
}
