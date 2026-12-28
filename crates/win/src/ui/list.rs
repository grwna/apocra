//! The scrolling account list, shared by the main window and the tray popup.
//!
//! Rows are a small pool of real controls, re-bound as the list scrolls. So a
//! vault with thousands of accounts still costs only about a screenful of
//! windows, and every button stays a normal, keyboard-accessible control.

use super::app::{Surface, app, surface_of};
use super::kit::*;
use apocra::query::normalise;
use apocra::{AccountId, Filter, SecretId, SecretLevel};
use apocra_app::filter::{
    BTN_HIDE, BTN_SHOW, COPIED_LABEL, COPY_LABEL, DELETE_LABEL, EDIT_LABEL, SECRET_MASK,
    empty_list_message, empty_secrets_message,
};
use apocra_app::{CopyKind, ListTab};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use zeroize::Zeroizing;

pub const ROW_BASE: i32 = 1000;
const ROW_SLOTS: i32 = 10;
const SLOT_PLATFORM: i32 = 0;
const SLOT_EMAIL: i32 = 1;
pub const SLOT_COPY: i32 = 2;
pub const SLOT_EDIT: i32 = 3;
pub const SLOT_DELETE: i32 = 4;
pub const SLOT_COPY_EMAIL: i32 = 5;
pub const SLOT_COPY_USER: i32 = 6;
const SLOT_SEP: i32 = 7;
const SLOT_USER: i32 = 8;
pub const SLOT_SHOW: i32 = 9;
const ID_EMPTY: i32 = 999;
pub const LIST_CLASS: &str = "ApocraList";

pub const ROW_HEIGHT: i32 = 56;
pub const COMPACT_ROW_HEIGHT: i32 = 40;

const ALL_SLOTS: [i32; 10] = [
    SLOT_PLATFORM,
    SLOT_EMAIL,
    SLOT_COPY,
    SLOT_EDIT,
    SLOT_DELETE,
    SLOT_COPY_EMAIL,
    SLOT_COPY_USER,
    SLOT_SEP,
    SLOT_USER,
    SLOT_SHOW,
];

pub struct ListState {
    pub hwnd: Cell<HWND>,
    /// One line a row. The preference as last given to [`set_compact`].
    pub compact: Cell<bool>,
    /// Active tab above the list; persists until the app quits.
    pub tab: Cell<ListTab>,
    /// Accounts passing the search and facet filters, in display order.
    pub ids: RefCell<Vec<AccountId>>,
    /// Secrets passing the search and tag filters, in display order.
    pub secret_ids: RefCell<Vec<SecretId>>,
    pub top: Cell<usize>,
    pub pool: Cell<usize>,
    /// The account and value whose copy control currently shows feedback.
    pub copied: Cell<Option<(AccountId, CopyKind)>>,
    /// The secret whose copy control currently shows feedback.
    pub copied_secret: Cell<Option<SecretId>>,
    /// Active search text and facet filter.
    pub filter: RefCell<Filter>,
    /// Whether the main window's filter panel is open.
    pub filter_open: Cell<bool>,
    /// Currently hovered pool row index, if any.
    pub hovered_row: Cell<Option<usize>>,
    /// Wheel movement not yet worth a whole row. Trackpads send many tiny deltas.
    wheel_remainder: Cell<i32>,
    /// Prevents `WM_SIZE` from calling `bind` before `goto(Page::List)` finishes
    /// laying out and refiltering.
    pub suppress_bind: Cell<bool>,
    /// What the separators were last painted for: width, height, row height and
    /// rows on screen.
    painted: Cell<(i32, i32, i32, usize)>,
}

impl ListState {
    pub fn new() -> Self {
        Self {
            hwnd: Cell::new(null_mut()),
            compact: Cell::new(false),
            tab: Cell::new(ListTab::Accounts),
            ids: RefCell::default(),
            secret_ids: RefCell::default(),
            top: Cell::new(0),
            pool: Cell::new(0),
            copied: Cell::new(None),
            copied_secret: Cell::new(None),
            filter: RefCell::default(),
            filter_open: Cell::new(false),
            hovered_row: Cell::new(None),
            wheel_remainder: Cell::new(0),
            suppress_bind: Cell::new(false),
            painted: Cell::new((0, 0, 0, 0)),
        }
    }

    pub fn reset_filter(&self) {
        *self.filter.borrow_mut() = Filter::default();
        self.filter_open.set(false);
    }

    pub fn clear_view(&self) {
        self.hwnd.set(null_mut());
        self.pool.set(0);
        self.painted.set((0, 0, 0, 0));
        self.hovered_row.set(None);
        self.wheel_remainder.set(0);
    }

    pub fn is_filter_active(&self) -> bool {
        let f = self.filter.borrow();
        match self.tab.get() {
            ListTab::Accounts => f.is_active(),
            ListTab::Secrets => !f.tags.is_empty(),
        }
    }
}

fn row_id(row: usize, slot: i32) -> i32 {
    ROW_BASE + row as i32 * ROW_SLOTS + slot
}

/// Maps a row control id back to (row index in the pool, slot).
pub fn split_row_id(id: i32) -> (usize, i32) {
    let n = id - ROW_BASE;
    ((n / ROW_SLOTS) as usize, n % ROW_SLOTS)
}

/// Computes the widths allocated to the email and username text statics on the
/// second line of an account row. When both are present and together exceed
/// `available`, each is guaranteed at least half of the remaining space.
pub fn split_second_line_widths(
    total_w: i32,
    email_w: Option<i32>,
    user_w: Option<i32>,
    icon_w: i32,
    sep_w: i32,
    gap: i32,
) -> (i32, i32) {
    match (email_w, user_w) {
        (None, None) => (0, 0),
        (Some(ew), None) => {
            let avail = (total_w - icon_w - gap).max(0);
            (ew.min(avail), 0)
        }
        (None, Some(uw)) => {
            let avail = (total_w - icon_w - gap).max(0);
            (0, uw.min(avail))
        }
        (Some(ew), Some(uw)) => {
            let fixed = icon_w * 2 + sep_w + gap * 4;
            let avail = (total_w - fixed).max(0);
            if ew + uw <= avail {
                (ew, uw)
            } else {
                let half = avail / 2;
                if ew <= half {
                    (ew, (avail - ew).max(0))
                } else if uw <= half {
                    ((avail - uw).max(0), uw)
                } else {
                    (half, avail - half)
                }
            }
        }
    }
}

/// The fixed parts of a compact row's line.
#[derive(Clone, Copy)]
struct LineParts {
    icon_w: i32,
    sep_w: i32,
    gap: i32,
    /// Between the platform or name and what follows it.
    lead: i32,
    /// A platform this short stays whole while the values keep `value_min`.
    platform_keep: i32,
    value_min: i32,
}

/// Computes the widths of the platform, email and username on the one line of a
/// compact row. When they don't fit, the platform is put first, as it says which
/// entry this is: it keeps half the space for text, or more in a window as
/// narrow as the popup. The other two share the rest as on a second line.
fn compact_line_widths(
    total_w: i32,
    platform_w: i32,
    email_w: Option<i32>,
    user_w: Option<i32>,
    parts: LineParts,
) -> (i32, i32, i32) {
    let LineParts {
        icon_w,
        sep_w,
        gap,
        lead,
        platform_keep,
        value_min,
    } = parts;
    let fixed = match (email_w, user_w) {
        (None, None) => return (total_w.max(0), 0, 0),
        (Some(_), Some(_)) => icon_w * 2 + sep_w + gap * 4,
        _ => icon_w + gap,
    };
    let avail = (total_w - lead - fixed).max(0);
    let others = email_w.unwrap_or(0) + user_w.unwrap_or(0);
    let least = email_w.map_or(0, |w| w.min(value_min)) + user_w.map_or(0, |w| w.min(value_min));
    let room = (avail - others)
        .max(avail / 2)
        .max((avail - least).min(platform_keep));
    let platform = platform_w.min(room);
    let rest = (total_w - lead - platform).max(0);
    let (email, user) = split_second_line_widths(rest, email_w, user_w, icon_w, sep_w, gap);
    (platform, email, user)
}

/// How many rows the pool needs for a list this high: one may be partly shown.
fn pool_size(height: i32, row_height: i32) -> usize {
    (height / row_height.max(1) + 1).max(1) as usize
}

/// Switches density. The rows are rebuilt, also in a cached list that is hidden.
pub fn set_compact(s: &Surface, compact: bool) {
    if s.list.compact.replace(compact) == compact || s.list.hwnd.get().is_null() {
        return;
    }
    reset_pool(s);
    s.list.hovered_row.set(None);
    s.list.wheel_remainder.set(0);
    s.list.painted.set((0, 0, 0, 0));
    bind(s);
    invalidate(s.list.hwnd.get());
}

pub fn create(s: &Surface, parent: HWND) -> HWND {
    let list = make(
        parent,
        LIST_CLASS,
        "",
        WS_VSCROLL | WS_TABSTOP,
        // Composited: the list and its rows are painted together off screen, so
        // rows changing text never show half drawn.
        WS_EX_CONTROLPARENT | WS_EX_COMPOSITED,
        super::pages::ID_LIST,
    );
    s.list.hwnd.set(list);
    // The list is built afresh on each unlock, so this follows the profile.
    s.list.compact.set(app().ctrl.borrow().ui_prefs().compact);
    s.list.pool.set(0);
    s.list.top.set(0);
    s.list.hovered_row.set(None);
    s.list.wheel_remainder.set(0);
    s.list.painted.set((0, 0, 0, 0));
    app()
        .theme
        .borrow()
        .style_control(list, "DarkMode_Explorer");
    let empty = make(list, "STATIC", "", SS_CENTER | SS_NOPREFIX, 0, ID_EMPTY);
    Style::PanelMuted.apply(empty);
    let muted_font = s.fonts.borrow().for_style(Style::PanelMuted);
    set_font(empty, muted_font);
    list
}

/// Drops selected facet filter values that no longer exist in the vault.
pub fn prune_filter(s: &Surface) {
    let (platforms, emails, tag_ids) = {
        let ctrl = app().ctrl.borrow();
        (
            ctrl.platforms(),
            ctrl.emails(),
            ctrl.tags().iter().map(|t| t.id).collect::<Vec<_>>(),
        )
    };
    let mut filter = s.list.filter.borrow_mut();
    filter.platform.retain(|p| {
        platforms
            .iter()
            .any(|existing| normalise(existing) == normalise(p))
    });
    filter.email.retain(|e| {
        emails
            .iter()
            .any(|existing| normalise(existing) == normalise(e))
    });
    filter.tags.retain(|id| tag_ids.contains(id));
}

/// Recomputes which entries match the search box and facet filters, and redraws.
pub fn refilter(s: &Surface, query: &str) {
    if s.is_main() {
        prune_filter(s);
    }
    let filter = {
        let mut f = s.list.filter.borrow_mut();
        f.text = query.to_owned();
        if s.is_popup() {
            f.clear_facets();
        }
        f.clone()
    };
    match s.list.tab.get() {
        ListTab::Accounts => {
            let ids = app().ctrl.borrow().filter_accounts_with(&filter);
            *s.list.ids.borrow_mut() = ids;
        }
        ListTab::Secrets => {
            let ids = app().ctrl.borrow().filter_secrets_with(&filter);
            *s.list.secret_ids.borrow_mut() = ids;
        }
    }
    bind(s);
}

fn current_len(s: &Surface) -> usize {
    match s.list.tab.get() {
        ListTab::Accounts => s.list.ids.borrow().len(),
        ListTab::Secrets => s.list.secret_ids.borrow().len(),
    }
}

fn row_h(s: &Surface) -> i32 {
    let height = if s.list.compact.get() {
        COMPACT_ROW_HEIGHT
    } else {
        ROW_HEIGHT
    };
    scale(height, s.dpi.get())
}

fn make_button(s: &Surface, list: HWND, row: usize, slot: i32, text: &str, style: Style) {
    let b = make(
        list,
        "BUTTON",
        text,
        BS_OWNERDRAW as u32 | WS_TABSTOP,
        0,
        row_id(row, slot),
    );
    style.apply(b);
    let font = s.fonts.borrow().for_style(style);
    set_font(b, font);
}

fn make_static(s: &Surface, list: HWND, row: usize, slot: i32, style: Style, flags: u32) {
    let h = make(list, "STATIC", "", flags, 0, row_id(row, slot));
    style.apply(h);
    let font = s.fonts.borrow().for_style(style);
    set_font(h, font);
}

/// Grows the row pool to cover the current height. It never shrinks: a few
/// hidden controls cost nothing, and it keeps resizing free of churn.
fn ensure_pool(s: &Surface) {
    let list = s.list.hwnd.get();
    let (_, h) = client_size(list);
    let want = pool_size(h, row_h(s));
    let have = s.list.pool.get();
    if have >= want {
        return;
    }
    unsafe { SendMessageW(list, WM_SETREDRAW, 0, 0) };
    for row in have..want {
        make_static(
            s,
            list,
            row,
            SLOT_PLATFORM,
            Style::PanelStrong,
            SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS,
        );
        make_static(
            s,
            list,
            row,
            SLOT_EMAIL,
            Style::PanelSmall,
            SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS,
        );
        make_button(s, list, row, SLOT_COPY, COPY_LABEL, Style::Primary);
        if s.is_main() {
            make_button(s, list, row, SLOT_SHOW, BTN_SHOW, Style::Outline);
            make_button(s, list, row, SLOT_EDIT, EDIT_LABEL, Style::Outline);
            make_button(s, list, row, SLOT_DELETE, DELETE_LABEL, Style::Danger);
        }
        make_button(s, list, row, SLOT_COPY_EMAIL, ICON_COPY, Style::Icon);
        make_button(s, list, row, SLOT_COPY_USER, ICON_COPY, Style::Icon);
        make_static(
            s,
            list,
            row,
            SLOT_SEP,
            Style::PanelSmall,
            SS_CENTER | SS_NOPREFIX,
        );
        set_text(dlg(list, row_id(row, SLOT_SEP)), "\u{00B7}");
        make_static(
            s,
            list,
            row,
            SLOT_USER,
            Style::PanelSmall,
            SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS,
        );
    }
    s.list.pool.set(want);
    unsafe {
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        RedrawWindow(
            list,
            null(),
            null_mut(),
            RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN,
        );
    }
}

/// Destroys all rows, for when the DPI changes and they must be rebuilt.
pub fn reset_pool(s: &Surface) {
    let list = s.list.hwnd.get();
    for row in 0..s.list.pool.get() {
        for slot in ALL_SLOTS {
            let h = dlg(list, row_id(row, slot));
            if !h.is_null() {
                unsafe { DestroyWindow(h) };
            }
        }
    }
    s.list.pool.set(0);
}

/// Pushes the current data and scroll position into the row controls.
pub fn bind(s: &Surface) {
    match s.list.tab.get() {
        ListTab::Accounts => bind_accounts(s),
        ListTab::Secrets => bind_secrets(s),
    }
}

fn bind_secrets(s: &Surface) {
    let list = s.list.hwnd.get();
    if list.is_null() {
        return;
    }
    ensure_pool(s);

    let dpi = s.dpi.get();
    let d = |v| scale(v, dpi);
    let (_, h) = client_size(list);
    let rh = row_h(s);
    let fits = (h / rh.max(1)).max(1) as usize;
    let ids = s.list.secret_ids.borrow().clone();
    let top = s.list.top.get().min(ids.len().saturating_sub(fits));
    s.list.top.set(top);

    // Mask a revealed Hidden secret as soon as its row scrolls out of view.
    let revealed_id = s.revealed.borrow().as_ref().map(|(id, _)| *id);
    if let Some(rid) = revealed_id {
        let visible_rows = ((h + rh - 1) / rh.max(1)).max(1) as usize;
        let end = (top + visible_rows).min(ids.len());
        if !ids[top..end].contains(&rid) {
            s.clear_revealed_state();
            app().ctrl.borrow().cancel_reveal(&app().platform());
        }
    }

    let info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_PAGE | SIF_POS | SIF_RANGE,
        nMin: 0,
        nMax: ids.len().saturating_sub(1) as i32,
        nPage: fits as u32,
        nPos: top as i32,
        nTrackPos: 0,
    };
    set_scroll_info_if_changed(list, &info);
    let (w, _) = client_size(list);

    let empty = dlg(list, ID_EMPTY);
    show_if_changed(empty, ids.is_empty());
    if ids.is_empty() {
        let any = app().ctrl.borrow().has_any_secrets();
        set_text_if_changed(empty, empty_secrets_message(any));
        place_if_changed(empty, d(16), d(36), w - d(32), d(24));
    }

    let copied_secret = s.list.copied_secret.get();
    let pad = d(16);
    let btn_h = d(32);
    let sep_w = d(10);
    let gap = d(4);
    let small_font = s.fonts.borrow().for_style(Style::PanelSmall);
    let strong_font = s.fonts.borrow().for_style(Style::PanelStrong);
    let compact = s.list.compact.get();

    for row in 0..s.list.pool.get() {
        let name_lbl = dlg(list, row_id(row, SLOT_PLATFORM));
        let key_lbl = dlg(list, row_id(row, SLOT_EMAIL));
        let val_lbl = dlg(list, row_id(row, SLOT_USER));
        let sep_lbl = dlg(list, row_id(row, SLOT_SEP));
        let copy_email_btn = dlg(list, row_id(row, SLOT_COPY_EMAIL));
        let copy_user_btn = dlg(list, row_id(row, SLOT_COPY_USER));
        let show_btn = dlg(list, row_id(row, SLOT_SHOW));
        let copy_btn = dlg(list, row_id(row, SLOT_COPY));
        let edit_btn = dlg(list, row_id(row, SLOT_EDIT));
        let del_btn = dlg(list, row_id(row, SLOT_DELETE));

        for h in [copy_email_btn, copy_user_btn] {
            if !h.is_null() {
                show_if_changed(h, false);
            }
        }

        let id = ids.get(top + row).copied();
        let entry = id.and_then(|id| {
            let ctrl = app().ctrl.borrow();
            let sec = ctrl.secret(&id)?;
            Some((
                sec.name.clone(),
                sec.key.clone(),
                sec.level,
                // Compact rows have nowhere to show it (D5).
                sec.visible_value.clone().filter(|_| !compact),
                sec.damaged,
            ))
        });
        let Some((name_text, key_text, level, visible_val, damaged)) = entry else {
            for h in [
                name_lbl, key_lbl, val_lbl, sep_lbl, show_btn, copy_btn, edit_btn, del_btn,
            ] {
                if !h.is_null() {
                    show_if_changed(h, false);
                }
            }
            // A hidden control must not keep a value.
            for h in [key_lbl, val_lbl] {
                set_text_if_changed(h, "");
            }
            continue;
        };

        let is_revealed = s.is_main()
            && !compact
            && level == SecretLevel::Hidden
            && !damaged
            && s.revealed
                .borrow()
                .as_ref()
                .is_some_and(|(rid, _)| Some(*rid) == id);
        let value_text: Zeroizing<String> = match level {
            SecretLevel::Visible => visible_val.unwrap_or_else(|| Zeroizing::new(String::new())),
            SecretLevel::Hidden if is_revealed => s
                .revealed
                .borrow()
                .as_ref()
                .and_then(|(_, buf)| std::str::from_utf8(buf.as_slice()).ok())
                .map(|t| Zeroizing::new(t.to_owned()))
                .unwrap_or_else(|| Zeroizing::new(SECRET_MASK.to_owned())),
            SecretLevel::Hidden | SecretLevel::Secret => Zeroizing::new(SECRET_MASK.to_owned()),
        };

        let can_show = s.is_main() && !compact && level == SecretLevel::Hidden && !damaged;
        let y = row as i32 * rh;
        let mut right = w - pad;
        for (b, bw, show_it) in [
            (del_btn, d(68), s.is_main()),
            (edit_btn, d(60), s.is_main()),
            (show_btn, d(60), can_show),
            (copy_btn, d(72), true),
        ] {
            if b.is_null() {
                continue;
            }
            if !show_it {
                show_if_changed(b, false);
                continue;
            }
            right -= bw;
            place_if_changed(b, right, y + (rh - btn_h) / 2, bw, btn_h);
            show_if_changed(b, true);
            right -= d(8);
        }
        let label_w = (right - pad - d(4)).max(0);
        let line_y = y + d(30);
        let line_h = d(18);
        let has_key = !key_text.is_empty();
        if compact {
            // Name, then key. No value at any level, and so no separator.
            let lead = d(10);
            let raw_kw = has_key.then(|| measure_str_width(key_lbl, &key_text, small_font));
            let raw_nw = measure_str_width(name_lbl, &name_text, strong_font);
            let parts = LineParts {
                icon_w: 0,
                sep_w: 0,
                gap: 0,
                lead,
                platform_keep: d(90),
                value_min: d(22),
            };
            let (nw, kw, _) = compact_line_widths(label_w, raw_nw, raw_kw, None, parts);
            place_if_changed(name_lbl, pad, y + (rh - d(20)) / 2, nw, d(20));
            if has_key {
                let key_y = y + (rh - line_h) / 2 + d(1);
                place_if_changed(key_lbl, pad + nw + lead, key_y, kw, line_h);
            }
        } else {
            place_if_changed(name_lbl, pad, y + d(9), label_w, d(20));
        }
        set_text_if_changed(name_lbl, &name_text);
        show_if_changed(name_lbl, true);

        if compact {
            set_text_if_changed(key_lbl, &key_text);
            set_text_if_changed(val_lbl, "");
            show_if_changed(key_lbl, has_key);
            show_if_changed(sep_lbl, false);
            show_if_changed(val_lbl, false);
        } else if has_key {
            let raw_kw = measure_str_width(key_lbl, &key_text, small_font);
            let raw_vw = measure_str_width(val_lbl, &value_text, small_font);
            let (kw, vw) =
                split_second_line_widths(label_w, Some(raw_kw), Some(raw_vw), 0, sep_w, gap);
            let mut x = pad;
            place_if_changed(key_lbl, x, line_y, kw, line_h);
            set_text_if_changed(key_lbl, &key_text);
            show_if_changed(key_lbl, true);
            x += kw + gap;
            place_if_changed(sep_lbl, x, line_y, sep_w, line_h);
            show_if_changed(sep_lbl, true);
            x += sep_w + gap;
            place_if_changed(val_lbl, x, line_y, vw, line_h);
            set_text_if_changed(val_lbl, &value_text);
            show_if_changed(val_lbl, true);
        } else {
            place_if_changed(key_lbl, pad, line_y, label_w, line_h);
            set_text_if_changed(key_lbl, &value_text);
            show_if_changed(key_lbl, true);
            show_if_changed(sep_lbl, false);
            show_if_changed(val_lbl, false);
            set_text_if_changed(val_lbl, "");
        }

        let is_copied = id.is_some() && copied_secret == id;
        let label = if is_copied { COPIED_LABEL } else { COPY_LABEL };
        if set_text_if_changed(copy_btn, label) {
            invalidate(copy_btn);
        }
        if can_show && !show_btn.is_null() {
            let show_label = if is_revealed { BTN_HIDE } else { BTN_SHOW };
            let show_style = if is_revealed {
                Style::Primary
            } else {
                Style::Outline
            };
            let text_changed = set_text_if_changed(show_btn, show_label);
            let style_changed = Style::of(show_btn) != show_style;
            if style_changed {
                show_style.apply(show_btn);
                let show_font = s.fonts.borrow().for_style(show_style);
                set_font(show_btn, show_font);
            }
            if text_changed || style_changed {
                invalidate(show_btn);
            }
        }
    }

    let on_screen = (ids.len() - top).min((h / rh.max(1) + 1) as usize);
    let painted = (w, h, rh, on_screen);
    if s.list.painted.replace(painted) != painted {
        invalidate(list);
    }
}

fn bind_accounts(s: &Surface) {
    let list = s.list.hwnd.get();
    if list.is_null() {
        return;
    }
    ensure_pool(s);

    let dpi = s.dpi.get();
    let d = |v| scale(v, dpi);
    let (_, h) = client_size(list);
    let rh = row_h(s);
    let fits = (h / rh.max(1)).max(1) as usize;
    let ids = s.list.ids.borrow().clone();
    let top = s.list.top.get().min(ids.len().saturating_sub(fits));
    s.list.top.set(top);

    let info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_PAGE | SIF_POS | SIF_RANGE,
        nMin: 0,
        nMax: ids.len().saturating_sub(1) as i32,
        nPage: fits as u32,
        nPos: top as i32,
        nTrackPos: 0,
    };
    set_scroll_info_if_changed(list, &info);
    // Measured after SetScrollInfo, which may have just added the scroll bar.
    let (w, _) = client_size(list);

    let empty = dlg(list, ID_EMPTY);
    show_if_changed(empty, ids.is_empty());
    if ids.is_empty() {
        let any = app().ctrl.borrow().has_any_accounts();
        set_text_if_changed(empty, empty_list_message(any));
        place_if_changed(empty, d(16), d(36), w - d(32), d(24));
    }

    let copied = s.list.copied.get();
    let pad = d(16);
    let btn_h = d(32);
    let icon_s = d(20);
    let sep_w = d(10);
    let gap = d(4);
    let small_font = s.fonts.borrow().for_style(Style::PanelSmall);
    let strong_font = s.fonts.borrow().for_style(Style::PanelStrong);
    let compact = s.list.compact.get();

    for row in 0..s.list.pool.get() {
        let platform_lbl = dlg(list, row_id(row, SLOT_PLATFORM));
        let email_lbl = dlg(list, row_id(row, SLOT_EMAIL));
        let user_lbl = dlg(list, row_id(row, SLOT_USER));
        let sep_lbl = dlg(list, row_id(row, SLOT_SEP));
        let copy_email_btn = dlg(list, row_id(row, SLOT_COPY_EMAIL));
        let copy_user_btn = dlg(list, row_id(row, SLOT_COPY_USER));
        let show_btn = dlg(list, row_id(row, SLOT_SHOW));
        if !show_btn.is_null() {
            show_if_changed(show_btn, false);
        }
        let buttons = [
            (dlg(list, row_id(row, SLOT_COPY)), d(72)),
            (dlg(list, row_id(row, SLOT_EDIT)), d(60)),
            (dlg(list, row_id(row, SLOT_DELETE)), d(68)),
        ];
        let id = ids.get(top + row).copied();
        let account = id.and_then(|id| {
            let ctrl = app().ctrl.borrow();
            let a = ctrl.account(&id)?;
            Some((a.platform.clone(), a.email.clone(), a.username.clone()))
        });
        let Some((platform_text, email_text, user_text)) = account else {
            for h in [
                platform_lbl,
                email_lbl,
                user_lbl,
                sep_lbl,
                copy_email_btn,
                copy_user_btn,
            ] {
                if !h.is_null() {
                    show_if_changed(h, false);
                }
            }
            for (b, _) in buttons {
                if !b.is_null() {
                    show_if_changed(b, false);
                }
            }
            // These slots hold values on the Secrets tab.
            for h in [email_lbl, user_lbl] {
                set_text_if_changed(h, "");
            }
            continue;
        };

        let y = row as i32 * rh;
        let mut right = w - pad;
        for (b, bw) in buttons.iter().rev() {
            if b.is_null() {
                continue;
            }
            right -= bw;
            place_if_changed(*b, right, y + (rh - btn_h) / 2, *bw, btn_h);
            show_if_changed(*b, true);
            right -= d(8);
        }
        let label_w = (right - pad - d(4)).max(0);
        let has_email = !email_text.is_empty();
        let has_user = !user_text.is_empty();

        if !has_email && !has_user {
            place_if_changed(platform_lbl, pad, y + (rh - d(20)) / 2, label_w, d(20));
            for h in [email_lbl, user_lbl, sep_lbl, copy_email_btn, copy_user_btn] {
                show_if_changed(h, false);
            }
            for h in [email_lbl, user_lbl] {
                set_text_if_changed(h, "");
            }
        } else {
            let line_h = d(18);
            let raw_email_w =
                has_email.then(|| measure_str_width(email_lbl, &email_text, small_font));
            let raw_user_w = has_user.then(|| measure_str_width(user_lbl, &user_text, small_font));
            let (mut x, line_y, ew, uw) = if compact {
                let lead = d(10);
                let raw_pw = measure_str_width(platform_lbl, &platform_text, strong_font);
                let parts = LineParts {
                    icon_w: icon_s,
                    sep_w,
                    gap,
                    lead,
                    platform_keep: d(90),
                    value_min: d(22),
                };
                let (pw, ew, uw) =
                    compact_line_widths(label_w, raw_pw, raw_email_w, raw_user_w, parts);
                place_if_changed(platform_lbl, pad, y + (rh - d(20)) / 2, pw, d(20));
                (pad + pw + lead, y + (rh - line_h) / 2 + d(1), ew, uw)
            } else {
                let (ew, uw) =
                    split_second_line_widths(label_w, raw_email_w, raw_user_w, icon_s, sep_w, gap);
                place_if_changed(platform_lbl, pad, y + d(9), label_w, d(20));
                (pad, y + d(30), ew, uw)
            };
            let icon_y = line_y + (line_h - icon_s) / 2;
            if has_email {
                place_if_changed(email_lbl, x, line_y, ew, line_h);
                set_text_if_changed(email_lbl, &email_text);
                show_if_changed(email_lbl, true);
                x += ew + gap;
                place_if_changed(copy_email_btn, x, icon_y, icon_s, icon_s);
                let email_copied = id.is_some() && copied == id.map(|i| (i, CopyKind::Email));
                let glyph = if email_copied { ICON_CHECK } else { ICON_COPY };
                if set_text_if_changed(copy_email_btn, glyph) {
                    invalidate(copy_email_btn);
                }
                show_if_changed(copy_email_btn, true);
                x += icon_s;
            } else {
                set_text_if_changed(email_lbl, "");
                show_if_changed(email_lbl, false);
                show_if_changed(copy_email_btn, false);
            }

            if has_email && has_user {
                x += gap;
                place_if_changed(sep_lbl, x, line_y, sep_w, line_h);
                show_if_changed(sep_lbl, true);
                x += sep_w + gap;
            } else {
                show_if_changed(sep_lbl, false);
            }

            if has_user {
                place_if_changed(user_lbl, x, line_y, uw, line_h);
                set_text_if_changed(user_lbl, &user_text);
                show_if_changed(user_lbl, true);
                x += uw + gap;
                place_if_changed(copy_user_btn, x, icon_y, icon_s, icon_s);
                let user_copied = id.is_some() && copied == id.map(|i| (i, CopyKind::Username));
                let glyph = if user_copied { ICON_CHECK } else { ICON_COPY };
                if set_text_if_changed(copy_user_btn, glyph) {
                    invalidate(copy_user_btn);
                }
                show_if_changed(copy_user_btn, true);
            } else {
                set_text_if_changed(user_lbl, "");
                show_if_changed(user_lbl, false);
                show_if_changed(copy_user_btn, false);
            }
        }
        set_text_if_changed(platform_lbl, &platform_text);
        show_if_changed(platform_lbl, true);

        let pw_copied = id.is_some() && copied == id.map(|i| (i, CopyKind::Password));
        let label = if pw_copied { COPIED_LABEL } else { COPY_LABEL };
        if set_text_if_changed(buttons[0].0, label) {
            invalidate(buttons[0].0);
        }
    }

    // Rows stay in fixed places while their contents change, so the separators
    // need repainting only when the size or the number of rows does.
    let on_screen = (ids.len() - top).min((h / rh.max(1) + 1) as usize);
    let painted = (w, h, rh, on_screen);
    if s.list.painted.replace(painted) != painted {
        invalidate(list);
    }
}

fn set_scroll_info_if_changed(list: HWND, info: &SCROLLINFO) {
    let mut now = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_PAGE | SIF_POS | SIF_RANGE,
        nMin: 0,
        nMax: 0,
        nPage: 0,
        nPos: 0,
        nTrackPos: 0,
    };
    let known = unsafe { GetScrollInfo(list, SB_VERT, &mut now) } != 0;
    let same = known
        && now.nMin == info.nMin
        && now.nMax == info.nMax
        && now.nPage == info.nPage
        && now.nPos == info.nPos;
    if !same {
        unsafe { SetScrollInfo(list, SB_VERT, info, 1) };
    }
}

/// The account shown on a pool row.
pub fn account_at(s: &Surface, row: usize) -> Option<AccountId> {
    s.list.ids.borrow().get(s.list.top.get() + row).copied()
}

/// The secret entry shown on a pool row.
pub fn secret_at(s: &Surface, row: usize) -> Option<SecretId> {
    s.list
        .secret_ids
        .borrow()
        .get(s.list.top.get() + row)
        .copied()
}

/// Does nothing unless a row actually moves, so idle input causes no repaint.
fn scroll_to(s: &Surface, top: i32) {
    let top = top.max(0) as usize;
    let (_, h) = client_size(s.list.hwnd.get());
    let fits = (h / row_h(s).max(1)).max(1) as usize;
    let last = current_len(s).saturating_sub(fits);
    let top = top.min(last);
    if top != s.list.top.get() {
        s.list.top.set(top);
        bind(s);
    }
}

/// Adds a wheel delta to what's left over from earlier ones, and splits the sum
/// into whole rows and a new remainder. Rows are positive when scrolling up.
fn wheel_rows(remainder: i32, delta: i32, lines: i32) -> (i32, i32) {
    // Turning back shouldn't first have to undo movement that showed nothing.
    let remainder = if remainder.signum() * delta.signum() < 0 {
        0
    } else {
        remainder
    };
    let total = remainder + delta * lines;
    (total / WHEEL_DELTA as i32, total % WHEEL_DELTA as i32)
}

fn set_hovered_row(s: &Surface, hwnd: HWND, next: Option<usize>) {
    let prev = s.list.hovered_row.replace(next);
    if prev != next {
        let rh = row_h(s);
        let (w, _) = client_size(hwnd);
        for row in [prev, next].into_iter().flatten() {
            let y = row as i32 * rh;
            let rc = RECT {
                left: 1,
                top: y,
                right: (w - 1).max(1),
                bottom: y + rh,
            };
            unsafe { InvalidateRect(hwnd, &rc, 1) };
            for slot in [SLOT_PLATFORM, SLOT_EMAIL, SLOT_SEP, SLOT_USER] {
                let c = dlg(hwnd, row_id(row, slot));
                if !c.is_null() {
                    invalidate(c);
                }
            }
        }
    }
}

fn paint_rows(s: &Surface, hwnd: HWND) {
    let mut ps = unsafe { std::mem::zeroed::<PAINTSTRUCT>() };
    let dc = unsafe { BeginPaint(hwnd, &mut ps) };
    let (w, h) = client_size(hwnd);
    let rh = row_h(s);
    let count = current_len(s).saturating_sub(s.list.top.get());
    let hovered = s.list.hovered_row.get();
    let theme = app().theme.borrow();
    let inset = scale(20, s.dpi.get());

    unsafe {
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        FillRect(dc, &full, theme.panel_brush());

        if let Some(row) = hovered
            && row < count
        {
            let y = row as i32 * rh;
            let rc = RECT {
                left: 1,
                top: y.max(1),
                right: (w - 1).max(1),
                bottom: (y + rh).min(h - 1),
            };
            FillRect(dc, &rc, theme.control_hover_brush());
        }

        for row in 1..count {
            let y = row as i32 * rh - 1;
            if y >= h - 1 {
                break;
            }
            let line = RECT {
                left: inset,
                top: y,
                right: (w - inset).max(inset),
                bottom: y + 1,
            };
            FillRect(dc, &line, theme.divider_brush());
        }

        frame_rect_pen(dc, &full, theme.border_pen());
        EndPaint(hwnd, &ps);
    }
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let top_level = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let surface = surface_of(top_level);
    // These rebind rows, which reads the controller. See `App::must_defer`.
    if matches!(msg, WM_SIZE | WM_VSCROLL | WM_MOUSEWHEEL)
        && surface.is_some()
        && app().must_defer()
    {
        unsafe { PostMessageW(hwnd, msg, w, l) };
        return 0;
    }
    match (msg, surface) {
        (WM_NCHITTEST, _) if super::app::on_resize_border(top_level, l) => HTTRANSPARENT as LRESULT,
        (WM_CTLCOLORSTATIC, Some(s)) => {
            let control = l as HWND;
            let dc = w as HDC;
            let theme = app().theme.borrow();
            let style = Style::of(control);
            let id = unsafe { GetDlgCtrlID(control) };
            let is_hovered = id >= ROW_BASE && {
                let (row, _) = split_row_id(id);
                s.list.hovered_row.get() == Some(row)
            };
            unsafe {
                SetTextColor(
                    dc,
                    if style.is_muted_text() {
                        theme.muted
                    } else {
                        theme.text
                    },
                );
                if is_hovered {
                    SetBkColor(dc, theme.control_hover);
                    theme.control_hover_brush() as LRESULT
                } else {
                    SetBkColor(dc, theme.panel);
                    theme.panel_brush() as LRESULT
                }
            }
        }
        (WM_COMMAND | WM_DRAWITEM | WM_CTLCOLORBTN, _) => unsafe {
            SendMessageW(top_level, msg, w, l)
        },
        (WM_ERASEBKGND, _) => {
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe {
                GetClientRect(hwnd, &mut rc);
                FillRect(w as HDC, &rc, app().theme.borrow().panel_brush());
            }
            1
        }
        (WM_PAINT, Some(s)) => {
            paint_rows(s, hwnd);
            0
        }
        (WM_SIZE, Some(s)) => {
            if !s.list.suppress_bind.get() && s.page.get() == apocra_app::Page::List {
                bind(s);
            }
            0
        }
        (WM_MOUSEMOVE, Some(s)) => {
            let y = hiword(l as usize) as u16 as i16 as i32;
            let rh = row_h(s).max(1);
            let row = (y / rh) as usize;
            let count = current_len(s).saturating_sub(s.list.top.get());
            set_hovered_row(s, hwnd, (y >= 0 && row < count).then_some(row));
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe { TrackMouseEvent(&mut track) };
            0
        }
        (WM_MOUSELEAVE, Some(s)) => {
            set_hovered_row(s, hwnd, None);
            0
        }
        (WM_MOUSEWHEEL, Some(s)) => {
            let delta = hiword(w) as u16 as i16 as i32;
            let mut lines = 3u32;
            unsafe {
                SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0);
            }
            let (rows, rest) = wheel_rows(
                s.list.wheel_remainder.get(),
                delta,
                lines.clamp(1, 3) as i32,
            );
            s.list.wheel_remainder.set(rest);
            if rows != 0 {
                scroll_to(s, s.list.top.get() as i32 - rows);
            }
            0
        }
        (WM_VSCROLL, Some(s)) => {
            let top = s.list.top.get() as i32;
            let (_, h) = client_size(hwnd);
            let page = (h / row_h(s).max(1)).max(1);
            let next = match loword(w) as i32 {
                x if x == SB_LINEUP => top - 1,
                x if x == SB_LINEDOWN => top + 1,
                x if x == SB_PAGEUP => top - page,
                x if x == SB_PAGEDOWN => top + page,
                x if x == SB_TOP => 0,
                x if x == SB_BOTTOM => i32::MAX / 2,
                x if x == SB_THUMBTRACK || x == SB_THUMBPOSITION => {
                    let mut info = SCROLLINFO {
                        cbSize: size_of::<SCROLLINFO>() as u32,
                        fMask: SIF_TRACKPOS,
                        nMin: 0,
                        nMax: 0,
                        nPage: 0,
                        nPos: 0,
                        nTrackPos: 0,
                    };
                    unsafe { GetScrollInfo(hwnd, SB_VERT, &mut info) };
                    info.nTrackPos
                }
                _ => top,
            };
            scroll_to(s, next);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

pub fn register() {
    let class = wide(LIST_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance(),
        hIcon: null_mut(),
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: class.as_ptr(),
        hIconSm: null_mut(),
    };
    unsafe { RegisterClassExW(&wc) };
}

#[cfg(test)]
mod tests {
    use super::{LineParts, compact_line_widths, pool_size, split_second_line_widths, wheel_rows};

    const PARTS: LineParts = LineParts {
        icon_w: 20,
        sep_w: 10,
        gap: 4,
        lead: 10,
        platform_keep: 90,
        value_min: 22,
    };

    #[test]
    fn small_wheel_deltas_add_up_to_a_row() {
        let mut rest = 0;
        let mut rows = 0;
        for _ in 0..13 {
            let (r, left) = wheel_rows(rest, 3, 3);
            rows += r;
            rest = left;
            if rows == 0 {
                assert!(rest > 0, "movement must not be lost");
            }
        }
        assert_eq!((rows, rest), (0, 117));
        assert_eq!(wheel_rows(rest, 3, 3).0, 1);
    }

    #[test]
    fn a_mouse_notch_is_exact_in_both_directions() {
        assert_eq!(wheel_rows(0, 120, 3), (3, 0));
        assert_eq!(wheel_rows(0, -120, 3), (-3, 0));
    }

    #[test]
    fn turning_back_drops_the_leftover() {
        assert_eq!(wheel_rows(90, -3, 3), (0, -9));
    }

    #[test]
    fn second_line_gives_each_value_at_least_half_when_both_long() {
        let (ew, uw) = split_second_line_widths(260, Some(200), Some(200), 20, 10, 4);
        assert_eq!(ew + uw, 260 - (40 + 10 + 16));
        assert_eq!(ew, uw);
    }

    #[test]
    fn second_line_shares_unused_space_with_the_longer_value() {
        let (ew, uw) = split_second_line_widths(260, Some(40), Some(200), 20, 10, 4);
        assert_eq!(ew, 40);
        assert_eq!(uw, 260 - (40 + 10 + 16) - 40);
    }

    #[test]
    fn a_compact_line_never_overflows_and_keeps_both_icons_inside() {
        let LineParts {
            icon_w: icon,
            sep_w: sep,
            gap,
            lead,
            ..
        } = PARTS;
        for total in (120..700).step_by(7) {
            for p in [10, 60, 150, 900] {
                for e in [None, Some(8), Some(90), Some(700)] {
                    for u in [None, Some(8), Some(90), Some(700)] {
                        let (pw, ew, uw) = compact_line_widths(total, p, e, u, PARTS);
                        let used = match (e, u) {
                            (None, None) => pw,
                            (Some(_), Some(_)) => {
                                pw + lead + ew + gap + icon + gap + sep + gap + uw + gap + icon
                            }
                            _ => pw + lead + ew + uw + gap + icon,
                        };
                        let case = (total, p, e, u);
                        assert!(used <= total, "{case:?}");
                        assert!(pw >= 0 && ew >= 0 && uw >= 0, "{case:?}");
                        if e.is_some() || u.is_some() {
                            assert!(pw <= p, "{case:?}");
                            assert!(ew <= e.unwrap_or(0) && uw <= u.unwrap_or(0), "{case:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_compact_line_shows_everything_that_fits_and_shares_what_does_not() {
        assert_eq!(
            compact_line_widths(500, 80, Some(120), Some(70), PARTS),
            (80, 120, 70)
        );
        let (p, e, u) = compact_line_widths(320, 400, Some(400), Some(400), PARTS);
        assert!(p >= 90 && e >= 60 && u >= 60, "{p} {e} {u}");
        assert_eq!(compact_line_widths(200, 50, None, None, PARTS), (200, 0, 0));
    }

    #[test]
    fn a_short_platform_stays_whole_in_the_popup() {
        let (p, e, u) = compact_line_widths(173, 52, Some(120), Some(70), PARTS);
        assert_eq!(p, 52);
        assert!(e >= 20 && u >= 20, "{e} {u}");
    }

    #[test]
    fn the_pool_covers_both_densities() {
        use super::{COMPACT_ROW_HEIGHT, ROW_HEIGHT};
        for row in [ROW_HEIGHT, COMPACT_ROW_HEIGHT] {
            for height in 0..1200 {
                let pool = pool_size(height, row) as i32;
                assert!(pool * row > height && (pool - 1) * row <= height);
            }
        }
    }

    #[test]
    fn second_line_single_value_takes_available_width() {
        assert_eq!(
            split_second_line_widths(200, Some(300), None, 20, 10, 4),
            (176, 0)
        );
        assert_eq!(
            split_second_line_widths(200, None, Some(120), 20, 10, 4),
            (0, 120)
        );
        assert_eq!(split_second_line_widths(200, None, None, 20, 10, 4), (0, 0));
    }
}
