//! Password generator options overlay for the Edit page.

use super::app::{Surface, app};
use super::kit::*;
use apocra::generate::{MAX_LENGTH, MIN_LENGTH};
use apocra_app::GeneratorChange;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "ApocraGeneratorPopup";
pub const ID_GEN_LEN: i32 = 193;
pub const ID_GEN_LOWER: i32 = 194;
pub const ID_GEN_UPPER: i32 = 195;
pub const ID_GEN_DIGITS: i32 = 196;
pub const ID_GEN_SYMBOLS: i32 = 197;
pub const ID_GEN_LOOKALIKES: i32 = 198;

const ID_GEN_LEN_LABEL: i32 = 240;
const ID_GEN_ERROR: i32 = 241;

const POPUP_W: i32 = 280;
const ROW_H: i32 = 28;
const FIELD_H: i32 = 32;
const REOPEN_GUARD_MS: u64 = 250;
const MSG_BAD_LENGTH: &str = "Enter a length from 8 to 64.";

const CHECKBOXES: [(i32, &str); 5] = [
    (ID_GEN_LOWER, "Lowercase (a-z)"),
    (ID_GEN_UPPER, "Uppercase (A-Z)"),
    (ID_GEN_DIGITS, "Digits (0-9)"),
    (ID_GEN_SYMBOLS, "Symbols (!@#...)"),
    (ID_GEN_LOOKALIKES, "Avoid look-alikes (0 O 1 l I)"),
];

pub struct GeneratorPopupState {
    hwnd: Cell<HWND>,
    anchor: Cell<HWND>,
    open: Cell<bool>,
    closing: Cell<bool>,
    last_inactive_close: Cell<Option<u64>>,
    suppress_len: Cell<bool>,
}

impl GeneratorPopupState {
    pub fn new() -> Self {
        Self {
            hwnd: Cell::new(null_mut()),
            anchor: Cell::new(null_mut()),
            open: Cell::new(false),
            closing: Cell::new(false),
            last_inactive_close: Cell::new(None),
            suppress_len: Cell::new(false),
        }
    }
}

pub fn register() {
    let class = wide(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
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

fn hide_only() {
    let st = &app().generator_popup;
    st.open.set(false);
    let hwnd = st.hwnd.get();
    if !hwnd.is_null() {
        st.closing.set(true);
        show(hwnd, false);
        st.closing.set(false);
        set_error(hwnd, "");
    }
}

fn mark_and_hide() {
    let st = &app().generator_popup;
    if !st.open.get() {
        return;
    }
    st.last_inactive_close.set(Some(tick()));
    hide_only();
}

pub fn close() {
    let st = &app().generator_popup;
    st.last_inactive_close.set(None);
    hide_only();
}

pub fn on_main_activated() {
    let st = &app().generator_popup;
    if st.open.get() && !st.closing.get() {
        mark_and_hide();
    }
}

pub fn on_button(s: &Surface, anchor: HWND) {
    if anchor.is_null() {
        return;
    }
    let st = &app().generator_popup;
    let hwnd = st.hwnd.get();
    if st.open.get() && !hwnd.is_null() && visible(hwnd) {
        close();
        return;
    }
    if let Some(at) = st.last_inactive_close.get()
        && tick().saturating_sub(at) <= REOPEN_GUARD_MS
    {
        st.last_inactive_close.set(None);
        return;
    }
    open(s, anchor);
}

fn apply_fonts(s: &Surface, hwnd: HWND) {
    let (body_font, small_font) = {
        let fonts = s.fonts.borrow();
        (fonts.body, fonts.small)
    };
    for id in [ID_GEN_LEN_LABEL, ID_GEN_LEN] {
        let ctl = dlg(hwnd, id);
        if !ctl.is_null() {
            set_font(ctl, body_font);
        }
    }
    for (id, _) in CHECKBOXES {
        let ctl = dlg(hwnd, id);
        if !ctl.is_null() {
            set_font(ctl, body_font);
        }
    }
    let err = dlg(hwnd, ID_GEN_ERROR);
    if !err.is_null() {
        set_font(err, small_font);
    }
}

pub(super) fn refresh_fonts(s: &Surface) {
    let hwnd = app().generator_popup.hwnd.get();
    if !hwnd.is_null() {
        apply_fonts(s, hwnd);
    }
}

fn open(s: &Surface, anchor: HWND) {
    let st = &app().generator_popup;
    st.last_inactive_close.set(None);
    st.anchor.set(anchor);
    let hwnd = ensure_window(s);
    if hwnd.is_null() {
        st.open.set(false);
        return;
    }
    apply_fonts(s, hwnd);
    set_error(hwnd, "");
    st.open.set(true);
    sync_from_controller(hwnd);
    apply_bounds(hwnd, anchor);
    layout_children(hwnd);
    let len_edit = dlg(hwnd, ID_GEN_LEN);
    unsafe {
        SetForegroundWindow(hwnd);
        if !len_edit.is_null() {
            SetFocus(len_edit);
            SendMessageW(len_edit, EM_SETSEL, 0, -1);
        }
    }
    invalidate(hwnd);
}

fn ensure_window(s: &Surface) -> HWND {
    let st = &app().generator_popup;
    let existing = st.hwnd.get();
    if !existing.is_null() {
        return existing;
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_CONTROLPARENT,
            wide(CLASS).as_ptr(),
            wide("").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            0,
            0,
            s.hwnd(),
            null_mut(),
            hinstance(),
            null(),
        )
    };
    if hwnd.is_null() {
        return hwnd;
    }
    st.hwnd.set(hwnd);

    let (body_font, small_font) = {
        let fonts = s.fonts.borrow();
        (fonts.body, fonts.small)
    };
    let label = make(
        hwnd,
        "STATIC",
        "Length (8–64)",
        SS_LEFT | SS_NOPREFIX | WS_CLIPSIBLINGS,
        0,
        ID_GEN_LEN_LABEL,
    );
    Style::PanelLabel.apply(label);
    set_font(label, body_font);

    let len_edit = make(
        hwnd,
        "EDIT",
        "",
        (ES_NUMBER | ES_AUTOHSCROLL) as u32 | WS_TABSTOP | WS_CLIPSIBLINGS,
        0,
        ID_GEN_LEN,
    );
    Style::Field.apply(len_edit);
    set_font(len_edit, body_font);
    unsafe { SendMessageW(len_edit, EM_SETLIMITTEXT, 3, 0) };

    for (id, text) in CHECKBOXES {
        let cb = make(
            hwnd,
            "BUTTON",
            text,
            BS_CHECKBOX as u32 | WS_TABSTOP | WS_CLIPSIBLINGS,
            0,
            id,
        );
        Style::PanelLabel.apply(cb);
        set_font(cb, body_font);
    }

    let err = make(
        hwnd,
        "STATIC",
        "",
        SS_LEFT | SS_NOPREFIX | WS_CLIPSIBLINGS,
        0,
        ID_GEN_ERROR,
    );
    Style::PanelError.apply(err);
    set_font(err, small_font);

    hwnd
}

fn set_checked(hwnd: HWND, on: bool) {
    let state = if on { BST_CHECKED } else { BST_UNCHECKED };
    unsafe { SendMessageW(hwnd, BM_SETCHECK, state as usize, 0) };
    invalidate(hwnd);
}

fn sync_from_controller(hwnd: HWND) {
    let Some(opts) = app().ctrl.borrow().generator_options() else {
        return;
    };
    let st = &app().generator_popup;
    let len_edit = dlg(hwnd, ID_GEN_LEN);
    if !len_edit.is_null() {
        st.suppress_len.set(true);
        set_text(len_edit, &opts.length.to_string());
        st.suppress_len.set(false);
    }
    set_checked(dlg(hwnd, ID_GEN_LOWER), opts.lowercase);
    set_checked(dlg(hwnd, ID_GEN_UPPER), opts.uppercase);
    set_checked(dlg(hwnd, ID_GEN_DIGITS), opts.digits);
    set_checked(dlg(hwnd, ID_GEN_SYMBOLS), opts.symbols);
    set_checked(dlg(hwnd, ID_GEN_LOOKALIKES), opts.avoid_lookalikes);
}

fn set_error(hwnd: HWND, text: &str) {
    let err = dlg(hwnd, ID_GEN_ERROR);
    if err.is_null() {
        return;
    }
    set_text_if_changed(err, text);
    let anchor = app().generator_popup.anchor.get();
    if app().generator_popup.open.get() && !anchor.is_null() {
        apply_bounds(hwnd, anchor);
        layout_children(hwnd);
    }
    invalidate(err);
}

fn desired_height(hwnd: HWND, dpi: i32) -> i32 {
    let d = |v| scale(v, dpi);
    let pad = d(12);
    let err = dlg(hwnd, ID_GEN_ERROR);
    let inner_w = d(POPUP_W) - pad * 2;
    let err_h = if !err.is_null() {
        let small_font = app().main.fonts.borrow().small;
        text_height(err, inner_w, small_font)
    } else {
        0
    };
    let err_total = if err_h > 0 { d(8) + err_h } else { 0 };
    pad * 2 + d(FIELD_H) + d(10) + CHECKBOXES.len() as i32 * d(ROW_H) + err_total
}

fn apply_bounds(hwnd: HWND, anchor: HWND) {
    let dpi = app().main.dpi.get();
    let d = |v| scale(v, dpi);
    let mut arc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let work = unsafe {
        GetWindowRect(anchor, &mut arc);
        let monitor = MonitorFromWindow(anchor, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        }
    };
    let max_w = (work.right - work.left).max(1);
    let max_h = (work.bottom - work.top).max(1);
    let w = d(POPUP_W).min(max_w);
    let h = desired_height(hwnd, dpi).min(max_h);
    let x = arc.left.clamp(work.left, (work.right - w).max(work.left));
    let mut y = arc.bottom + d(4);
    if y + h > work.bottom {
        y = (arc.top - h - d(4)).max(work.top);
    }
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
    }
}

fn len_frame(hwnd: HWND) -> RECT {
    let (w, _) = client_size(hwnd);
    let dpi = app().main.dpi.get();
    let d = |v| scale(v, dpi);
    let pad = d(12);
    let edit_w = d(72);
    RECT {
        left: (w - pad - edit_w).max(pad),
        top: pad,
        right: (w - pad).max(pad),
        bottom: pad + d(FIELD_H),
    }
}

fn layout_children(hwnd: HWND) {
    let (w, _) = client_size(hwnd);
    let dpi = app().main.dpi.get();
    let d = |v| scale(v, dpi);
    let pad = d(12);
    let inner_w = (w - pad * 2).max(0);
    let frame = len_frame(hwnd);

    let label = dlg(hwnd, ID_GEN_LEN_LABEL);
    if !label.is_null() {
        place(
            label,
            pad,
            pad + (d(FIELD_H) - d(20)) / 2,
            (frame.left - pad - d(8)).max(0),
            d(20),
        );
    }
    let len_edit = dlg(hwnd, ID_GEN_LEN);
    if !len_edit.is_null() {
        let inset = d(10);
        let inner_h = d(20);
        place(
            len_edit,
            frame.left + inset,
            frame.top + (d(FIELD_H) - inner_h) / 2,
            (frame.right - frame.left - inset * 2).max(0),
            inner_h,
        );
    }

    let mut y = pad + d(FIELD_H) + d(10);
    for (id, _) in CHECKBOXES {
        let cb = dlg(hwnd, id);
        if !cb.is_null() {
            place(cb, pad, y, inner_w, d(ROW_H));
        }
        y += d(ROW_H);
    }

    let err = dlg(hwnd, ID_GEN_ERROR);
    if !err.is_null() {
        let small_font = app().main.fonts.borrow().small;
        let h = text_height(err, inner_w, small_font);
        if h > 0 {
            place(err, pad, y + d(8), inner_w, h);
        } else {
            place(err, pad, y, inner_w, 0);
        }
    }
}

pub fn on_theme_changed() {
    let hwnd = app().generator_popup.hwnd.get();
    if hwnd.is_null() {
        return;
    }
    invalidate(hwnd);
    unsafe {
        RedrawWindow(
            hwnd,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
        );
    }
}

pub fn is_open_for(root: HWND) -> bool {
    let st = &app().generator_popup;
    let hwnd = st.hwnd.get();
    st.open.get() && !hwnd.is_null() && root == hwnd
}

pub fn handle_key(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN {
        return false;
    }
    let st = &app().generator_popup;
    let hwnd = st.hwnd.get();
    if hwnd.is_null() || !st.open.get() {
        return false;
    }
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    if root != hwnd {
        return false;
    }
    if msg.wParam as u16 == VK_ESCAPE {
        close();
        let main_hwnd = app().main.hwnd();
        if !main_hwnd.is_null() {
            unsafe { SetForegroundWindow(main_hwnd) };
        }
        return true;
    }
    false
}

fn on_length_changed(hwnd: HWND) {
    let len_edit = dlg(hwnd, ID_GEN_LEN);
    if len_edit.is_null() {
        return;
    }
    let raw = get_text(len_edit);
    let trimmed = raw.trim();
    let parsed = trimmed
        .parse::<u8>()
        .ok()
        .filter(|n| (MIN_LENGTH..=MAX_LENGTH).contains(n));
    let Some(length) = parsed else {
        set_error(hwnd, MSG_BAD_LENGTH);
        return;
    };
    let result = app()
        .ctrl
        .borrow_mut()
        .update_generator(GeneratorChange::Length(length));
    match result {
        Ok(()) => set_error(hwnd, ""),
        Err(msg) => set_error(hwnd, &msg),
    }
}

fn on_checkbox_clicked(hwnd: HWND, id: i32) {
    let Some(opts) = app().ctrl.borrow().generator_options() else {
        return;
    };
    let (current, change) = match id {
        ID_GEN_LOWER => (opts.lowercase, GeneratorChange::Lowercase(!opts.lowercase)),
        ID_GEN_UPPER => (opts.uppercase, GeneratorChange::Uppercase(!opts.uppercase)),
        ID_GEN_DIGITS => (opts.digits, GeneratorChange::Digits(!opts.digits)),
        ID_GEN_SYMBOLS => (opts.symbols, GeneratorChange::Symbols(!opts.symbols)),
        ID_GEN_LOOKALIKES => (
            opts.avoid_lookalikes,
            GeneratorChange::AvoidLookalikes(!opts.avoid_lookalikes),
        ),
        _ => return,
    };
    let cb = dlg(hwnd, id);
    let result = app().ctrl.borrow_mut().update_generator(change);
    match result {
        Ok(()) => {
            set_checked(cb, !current);
            set_error(hwnd, "");
        }
        Err(msg) => {
            // Keep the box showing the stored state when the controller refuses.
            set_checked(cb, current);
            set_error(hwnd, &msg);
        }
    }
}

fn draw_checkbox(cd: &NMCUSTOMDRAW, theme: &Theme, fonts: &Fonts, hovered: bool, dpi: i32) {
    let hwnd = cd.hdr.hwndFrom;
    let checked = unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize;
    let focused = cd.uItemState & CDIS_FOCUS != 0 && {
        let ui = unsafe { SendMessageW(hwnd, WM_QUERYUISTATE, 0, 0) };
        ui as u32 & UISF_HIDEFOCUS == 0
    };
    let rc = cd.rc;
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let d = |v| scale(v, dpi);
    let box_s = d(16).max(12);
    let bx = rc.left + d(2);
    let by = rc.top + (h - box_s) / 2;
    let box_rc = RECT {
        left: bx,
        top: by,
        right: bx + box_s,
        bottom: by + box_s,
    };
    unsafe {
        FillRect(cd.hdc, &rc, theme.panel_brush());
        if focused {
            frame_rect_pen(cd.hdc, &rc, theme.accent_pen());
        }
        let fill = if checked {
            theme.accent_brush()
        } else if hovered {
            theme.control_hover_brush()
        } else {
            theme.input_brush()
        };
        let pen = if checked || focused {
            theme.accent_pen()
        } else {
            theme.border_strong_pen()
        };
        flat_rect(cd.hdc, &box_rc, fill, pen);
        if checked {
            let old = SelectObject(cd.hdc, fonts.icon);
            SetBkMode(cd.hdc, TRANSPARENT as i32);
            SetTextColor(cd.hdc, theme.accent_ink);
            let glyph = wide(ICON_CHECK);
            let mut crc = box_rc;
            DrawTextW(
                cd.hdc,
                glyph.as_ptr(),
                1,
                &mut crc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(cd.hdc, old);
        }
        let text = get_text(hwnd);
        let units = wide(&text);
        let old = SelectObject(cd.hdc, fonts.body);
        SetBkMode(cd.hdc, TRANSPARENT as i32);
        SetTextColor(cd.hdc, theme.text);
        let mut trc = RECT {
            left: bx + box_s + d(8),
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        };
        DrawTextW(
            cd.hdc,
            units.as_ptr(),
            (units.len() - 1) as i32,
            &mut trc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(cd.hdc, old);
    }
}

fn paint(hwnd: HWND) {
    let mut ps = unsafe { std::mem::zeroed::<PAINTSTRUCT>() };
    let dc = unsafe { BeginPaint(hwnd, &mut ps) };
    let theme = app().theme.borrow();
    let (w, h) = client_size(hwnd);
    let full = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let frame = len_frame(hwnd);
    let len_edit = dlg(hwnd, ID_GEN_LEN);
    let focused = !len_edit.is_null() && unsafe { GetFocus() } == len_edit;
    unsafe {
        FillRect(dc, &full, theme.panel_brush());
        frame_rect_pen(dc, &full, theme.border_strong_pen());
        let pen = if focused {
            theme.accent_pen()
        } else {
            theme.border_pen()
        };
        flat_rect(dc, &frame, theme.input_brush(), pen);
        EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let app = app();
        let st = &app.generator_popup;
        if msg == WM_COMMAND && app.must_defer() {
            PostMessageW(hwnd, msg, w, l);
            return 0;
        }
        match msg {
            WM_ACTIVATE => {
                if loword(w) == WA_INACTIVE && !st.closing.get() {
                    mark_and_hide();
                }
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_ERASEBKGND => {
                let mut rc = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                GetClientRect(hwnd, &mut rc);
                FillRect(w as HDC, &rc, app.theme.borrow().panel_brush());
                1
            }
            WM_PAINT => {
                paint(hwnd);
                0
            }
            WM_CLOSE => {
                close();
                0
            }
            WM_COMMAND => {
                if !st.open.get() {
                    return 0;
                }
                let id = loword(w) as i32;
                let code = hiword(w);
                match (id, code) {
                    (ID_GEN_LEN, EN_CHANGE) if !st.suppress_len.get() => {
                        app.touch();
                        on_length_changed(hwnd);
                    }
                    (ID_GEN_LEN, EN_SETFOCUS | EN_KILLFOCUS) => invalidate(hwnd),
                    (
                        ID_GEN_LOWER | ID_GEN_UPPER | ID_GEN_DIGITS | ID_GEN_SYMBOLS
                        | ID_GEN_LOOKALIKES,
                        BN_CLICKED,
                    ) => {
                        app.touch();
                        on_checkbox_clicked(hwnd, id);
                    }
                    (
                        ID_GEN_LOWER | ID_GEN_UPPER | ID_GEN_DIGITS | ID_GEN_SYMBOLS
                        | ID_GEN_LOOKALIKES,
                        BN_DOUBLECLICKED,
                    ) if l != 0 && is_class(l as HWND, "BUTTON") => {
                        app.touch();
                        on_checkbox_clicked(hwnd, id);
                    }
                    _ => {}
                }
                0
            }
            WM_NOTIFY => {
                let hdr = &*(l as *const NMHDR);
                if hdr.code == NM_CUSTOMDRAW {
                    let cd = &*(l as *const NMCUSTOMDRAW);
                    if cd.dwDrawStage == CDDS_PREPAINT {
                        let theme = app.theme.borrow();
                        let fonts = app.main.fonts.borrow();
                        draw_checkbox(
                            cd,
                            &theme,
                            &fonts,
                            app.hover.get() == cd.hdr.hwndFrom,
                            app.main.dpi.get(),
                        );
                        return CDRF_SKIPDEFAULT as LRESULT;
                    }
                }
                0
            }
            WM_CTLCOLOREDIT => {
                let dc = w as HDC;
                let theme = app.theme.borrow();
                SetTextColor(dc, theme.text);
                SetBkColor(dc, theme.input);
                theme.input_brush() as LRESULT
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let dc = w as HDC;
                let theme = app.theme.borrow();
                let style = Style::of(l as HWND);
                SetTextColor(
                    dc,
                    if matches!(style, Style::Error | Style::PanelError) {
                        theme.danger
                    } else {
                        theme.text
                    },
                );
                SetBkColor(dc, theme.panel);
                theme.panel_brush() as LRESULT
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}
