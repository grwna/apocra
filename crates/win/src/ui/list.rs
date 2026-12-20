//! The scrolling account list, shared by the main window and the tray popup.
//!
//! Rows are a small pool of real controls, re-bound as the list scrolls. So a
//! vault with thousands of accounts still costs only about a screenful of
//! windows, and every button stays a normal, keyboard-accessible control.

use super::app::{Surface, app, surface_of};
use super::kit::*;
use apocra::AccountId;
use apocra_app::filter::{COPIED_LABEL, COPY_LABEL, DELETE_LABEL, EDIT_LABEL, empty_list_message};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const ROW_BASE: i32 = 1000;
const ROW_SLOTS: i32 = 10;
const SLOT_NAME: i32 = 0;
const SLOT_USER: i32 = 1;
pub const SLOT_COPY: i32 = 2;
pub const SLOT_EDIT: i32 = 3;
pub const SLOT_DELETE: i32 = 4;
const ID_EMPTY: i32 = 999;
pub const LIST_CLASS: &str = "ApocraList";

pub const ROW_HEIGHT: i32 = 56;

pub struct ListState {
    pub hwnd: Cell<HWND>,
    /// Accounts passing the search filter, in display order.
    pub ids: RefCell<Vec<AccountId>>,
    pub top: Cell<usize>,
    pub pool: Cell<usize>,
    /// The account whose button currently reads "Copied".
    pub copied: Cell<Option<AccountId>>,
    /// Currently hovered pool row index, if any.
    pub hovered_row: Cell<Option<usize>>,
    /// Wheel movement not yet worth a whole row. Trackpads send many tiny deltas.
    wheel_remainder: Cell<i32>,
    /// What the separators were last painted for: width, height, row height and
    /// rows on screen.
    painted: Cell<(i32, i32, i32, usize)>,
}

impl ListState {
    pub fn new() -> Self {
        Self {
            hwnd: Cell::new(null_mut()),
            ids: RefCell::default(),
            top: Cell::new(0),
            pool: Cell::new(0),
            copied: Cell::new(None),
            hovered_row: Cell::new(None),
            wheel_remainder: Cell::new(0),
            painted: Cell::new((0, 0, 0, 0)),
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
    set_font(empty, s.fonts.borrow().for_style(Style::PanelMuted));
    list
}

/// Recomputes which accounts match the search box and redraws.
pub fn refilter(s: &Surface, query: &str) {
    let ids = app().ctrl.borrow().filter_accounts(query);
    *s.list.ids.borrow_mut() = ids;
    bind(s);
}

fn row_h(s: &Surface) -> i32 {
    scale(ROW_HEIGHT, s.dpi.get())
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
    set_font(b, s.fonts.borrow().for_style(style));
}

/// Grows the row pool to cover the current height. It never shrinks: a few
/// hidden controls cost nothing, and it keeps resizing free of churn.
fn ensure_pool(s: &Surface) {
    let list = s.list.hwnd.get();
    let (_, h) = client_size(list);
    let want = (h / row_h(s).max(1) + 1).max(1) as usize;
    for row in s.list.pool.get()..want {
        let name = make(
            list,
            "STATIC",
            "",
            SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS,
            0,
            row_id(row, SLOT_NAME),
        );
        Style::PanelStrong.apply(name);
        set_font(name, s.fonts.borrow().for_style(Style::PanelStrong));
        let user = make(
            list,
            "STATIC",
            "",
            SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS,
            0,
            row_id(row, SLOT_USER),
        );
        Style::PanelSmall.apply(user);
        set_font(user, s.fonts.borrow().for_style(Style::PanelSmall));
        make_button(s, list, row, SLOT_COPY, COPY_LABEL, Style::Primary);
        if s.is_main() {
            make_button(s, list, row, SLOT_EDIT, EDIT_LABEL, Style::Outline);
            make_button(s, list, row, SLOT_DELETE, DELETE_LABEL, Style::Danger);
        }
    }
    s.list.pool.set(want.max(s.list.pool.get()));
}

/// Destroys all rows, for when the DPI changes and they must be rebuilt.
pub fn reset_pool(s: &Surface) {
    let list = s.list.hwnd.get();
    for row in 0..s.list.pool.get() {
        for slot in [SLOT_NAME, SLOT_USER, SLOT_COPY, SLOT_EDIT, SLOT_DELETE] {
            unsafe { DestroyWindow(dlg(list, row_id(row, slot))) };
        }
    }
    s.list.pool.set(0);
}

/// Pushes the current data and scroll position into the row controls.
pub fn bind(s: &Surface) {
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
    for row in 0..s.list.pool.get() {
        let name = dlg(list, row_id(row, SLOT_NAME));
        let user = dlg(list, row_id(row, SLOT_USER));
        let buttons = [
            (dlg(list, row_id(row, SLOT_COPY)), d(72)),
            (dlg(list, row_id(row, SLOT_EDIT)), d(60)),
            (dlg(list, row_id(row, SLOT_DELETE)), d(68)),
        ];
        let id = ids.get(top + row).copied();
        let account = id.and_then(|id| {
            let ctrl = app().ctrl.borrow();
            let a = ctrl.account(&id)?;
            Some((a.name.clone(), a.username.clone()))
        });
        let Some((name_text, user_text)) = account else {
            show_if_changed(name, false);
            show_if_changed(user, false);
            for (b, _) in buttons {
                show_if_changed(b, false);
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
        if user_text.is_empty() {
            place_if_changed(name, pad, y + (rh - d(20)) / 2, label_w, d(20));
            show_if_changed(user, false);
        } else {
            place_if_changed(name, pad, y + d(9), label_w, d(20));
            place_if_changed(user, pad, y + d(30), label_w, d(18));
            set_text_if_changed(user, &user_text);
            show_if_changed(user, true);
        }
        set_text_if_changed(name, &name_text);
        show_if_changed(name, true);

        let is_copied = id.is_some() && id == copied;
        let label = if is_copied { COPIED_LABEL } else { COPY_LABEL };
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

/// Does nothing unless a row actually moves, so idle input causes no repaint.
fn scroll_to(s: &Surface, top: i32) {
    let top = top.max(0) as usize;
    let (_, h) = client_size(s.list.hwnd.get());
    let fits = (h / row_h(s).max(1)).max(1) as usize;
    let last = s.list.ids.borrow().len().saturating_sub(fits);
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
            for slot in [SLOT_NAME, SLOT_USER] {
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
    let count = s.list.ids.borrow().len().saturating_sub(s.list.top.get());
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
    let top_level = unsafe { GetParent(hwnd) };
    let surface = surface_of(top_level);
    match (msg, surface) {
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
            bind(s);
            0
        }
        (WM_MOUSEMOVE, Some(s)) => {
            let y = hiword(l as usize) as u16 as i16 as i32;
            let rh = row_h(s).max(1);
            let row = (y / rh) as usize;
            let count = s.list.ids.borrow().len().saturating_sub(s.list.top.get());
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
    use super::wheel_rows;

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
}
