//! Unified custom multi-select searchable filter dropdown for the main window.

use super::app::{Surface, app};
use super::kit::*;
use super::list;
use super::pages;
use apocra::TagId;
use apocra::query::normalise;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "ApocraFilterPopup";
pub const ID_FILTER_POPUP_SEARCH: i32 = 231;
pub const ID_FILTER_POPUP_LIST: i32 = 232;

const ROW_H: i32 = 36;
const MAX_VISIBLE_ROWS: i32 = 8;
const REOPEN_GUARD_MS: u64 = 250;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    Platform,
    Email,
    Tags,
}

#[derive(Clone)]
enum FilterChoice {
    All,
    Platform(String),
    Email(String),
    Tag(TagId),
}

struct FilterRow {
    label: String,
    choice: FilterChoice,
    selected: bool,
}

pub struct FilterPopupState {
    hwnd: Cell<HWND>,
    open_kind: Cell<Option<FilterKind>>,
    anchor: Cell<HWND>,
    hovered: Cell<Option<usize>>,
    rows: RefCell<Vec<FilterRow>>,
    last_inactive_close: Cell<Option<(FilterKind, u64)>>,
    closing: Cell<bool>,
    suppress_search: Cell<bool>,
}

impl FilterPopupState {
    pub fn new() -> Self {
        Self {
            hwnd: Cell::new(null_mut()),
            open_kind: Cell::new(None),
            anchor: Cell::new(null_mut()),
            hovered: Cell::new(None),
            rows: RefCell::new(Vec::new()),
            last_inactive_close: Cell::new(None),
            closing: Cell::new(false),
            suppress_search: Cell::new(false),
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
    let st = &app().filter_popup;
    st.open_kind.set(None);
    st.hovered.set(None);
    let hwnd = st.hwnd.get();
    if !hwnd.is_null() {
        st.closing.set(true);
        show(hwnd, false);
        st.closing.set(false);
        forget_contents(hwnd);
    }
}

/// The window outlives a lock, so it mustn't keep the last profile's values.
fn forget_contents(hwnd: HWND) {
    let st = &app().filter_popup;
    st.rows.borrow_mut().clear();
    let list = dlg(hwnd, ID_FILTER_POPUP_LIST);
    if !list.is_null() {
        unsafe { SendMessageW(list, LB_RESETCONTENT, 0, 0) };
    }
    let search = dlg(hwnd, ID_FILTER_POPUP_SEARCH);
    if !search.is_null() {
        st.suppress_search.set(true);
        set_text(search, "");
        st.suppress_search.set(false);
    }
}

fn mark_and_hide() {
    let st = &app().filter_popup;
    let Some(kind) = st.open_kind.get() else {
        return;
    };
    st.last_inactive_close.set(Some((kind, tick())));
    hide_only();
}

pub fn close() {
    let st = &app().filter_popup;
    st.last_inactive_close.set(None);
    hide_only();
}

pub fn on_main_activated() {
    let st = &app().filter_popup;
    if st.open_kind.get().is_some() && !st.closing.get() {
        mark_and_hide();
    }
}

pub fn on_button(s: &Surface, kind: FilterKind, anchor: HWND) {
    if anchor.is_null() {
        return;
    }
    let st = &app().filter_popup;
    let hwnd = st.hwnd.get();
    if st.open_kind.get() == Some(kind) && !hwnd.is_null() && visible(hwnd) {
        close();
        return;
    }
    if let Some((closed_kind, at)) = st.last_inactive_close.get()
        && closed_kind == kind
        && tick().saturating_sub(at) <= REOPEN_GUARD_MS
    {
        st.last_inactive_close.set(None);
        return;
    }
    open(s, kind, anchor);
}

fn apply_fonts(s: &Surface, hwnd: HWND) {
    let body_font = s.fonts.borrow().body;
    let search = dlg(hwnd, ID_FILTER_POPUP_SEARCH);
    if !search.is_null() {
        set_font(search, body_font);
    }
    let list = dlg(hwnd, ID_FILTER_POPUP_LIST);
    if !list.is_null() {
        set_font(list, body_font);
    }
}

pub(super) fn refresh_fonts(s: &Surface) {
    let hwnd = app().filter_popup.hwnd.get();
    if !hwnd.is_null() {
        apply_fonts(s, hwnd);
    }
}

fn open(s: &Surface, kind: FilterKind, anchor: HWND) {
    let st = &app().filter_popup;
    st.last_inactive_close.set(None);
    st.anchor.set(anchor);
    st.open_kind.set(Some(kind));
    let hwnd = ensure_window(s);
    if hwnd.is_null() {
        st.open_kind.set(None);
        return;
    }
    apply_fonts(s, hwnd);
    let search = dlg(hwnd, ID_FILTER_POPUP_SEARCH);
    if !search.is_null() {
        st.suppress_search.set(true);
        set_text(search, "");
        st.suppress_search.set(false);
    }
    st.hovered.set(None);
    rebuild_rows(s, kind);
    apply_bounds(true);
    layout_children(hwnd);
    unsafe {
        SetForegroundWindow(hwnd);
        if !search.is_null() {
            SetFocus(search);
        }
    }
    invalidate(hwnd);
    if !search.is_null() {
        invalidate(search);
    }
}

fn ensure_window(s: &Surface) -> HWND {
    let st = &app().filter_popup;
    let existing = st.hwnd.get();
    if !existing.is_null() {
        return existing;
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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

    let body_font = s.fonts.borrow().body;
    let dpi = s.dpi.get();
    let search = make(
        hwnd,
        "EDIT",
        "",
        ES_AUTOHSCROLL as u32 | WS_TABSTOP | WS_CLIPSIBLINGS,
        0,
        ID_FILTER_POPUP_SEARCH,
    );
    Style::Field.apply(search);
    set_font(search, body_font);
    unsafe {
        SendMessageW(
            search,
            EM_SETCUEBANNER,
            1,
            wide("Search...").as_ptr() as isize,
        )
    };
    subclass_ctrl_backspace(search);

    let list = make(
        hwnd,
        "LISTBOX",
        "",
        (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32
            | WS_VSCROLL
            | WS_TABSTOP
            | WS_CLIPSIBLINGS,
        0,
        ID_FILTER_POPUP_LIST,
    );
    app()
        .theme
        .borrow()
        .style_control(list, "DarkMode_Explorer");
    set_font(list, body_font);
    unsafe {
        SendMessageW(list, LB_SETITEMHEIGHT, 0, scale(ROW_H, dpi) as isize);
        SetWindowSubclass(list, Some(list_subclass_proc), 5, 0);
    }
    hwnd
}

fn desired_height(dpi: i32, row_count: usize) -> i32 {
    let d = |v| scale(v, dpi);
    let visible = (row_count.max(1) as i32).min(MAX_VISIBLE_ROWS);
    d(8) * 2 + d(34) + d(8) + visible * d(ROW_H)
}

fn apply_bounds(activate: bool) {
    let st = &app().filter_popup;
    let hwnd = st.hwnd.get();
    let anchor = st.anchor.get();
    if hwnd.is_null() || anchor.is_null() {
        return;
    }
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
    let row_count = st.rows.borrow().len();
    let mut w = (arc.right - arc.left).max(d(260));
    let max_w = (work.right - work.left).max(1);
    if w > max_w {
        w = max_w;
    }
    let max_h = (work.bottom - work.top).max(1);
    let h = desired_height(dpi, row_count).min(max_h);
    let x = arc.left.clamp(work.left, (work.right - w).max(work.left));
    let y = arc.bottom.clamp(work.top, (work.bottom - h).max(work.top));
    unsafe {
        if activate {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                w,
                h,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
        } else {
            SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

fn layout_children(hwnd: HWND) {
    let (w, h) = client_size(hwnd);
    let dpi = app().main.dpi.get();
    let d = |v| scale(v, dpi);
    let pad = d(8);
    let field_h = d(34);
    let gap = d(8);

    let frame = RECT {
        left: pad,
        top: pad,
        right: (w - pad).max(pad),
        bottom: pad + field_h,
    };
    let search = dlg(hwnd, ID_FILTER_POPUP_SEARCH);
    if !search.is_null() {
        let inset = d(12);
        let inner_h = d(20);
        place(
            search,
            frame.left + inset,
            frame.top + (field_h - inner_h) / 2,
            (frame.right - frame.left - inset * 2).max(0),
            inner_h,
        );
    }
    let list = dlg(hwnd, ID_FILTER_POPUP_LIST);
    if !list.is_null() {
        let list_y = pad + field_h + gap;
        place(
            list,
            pad,
            list_y,
            (w - pad * 2).max(0),
            (h - list_y - pad).max(0),
        );
    }
}

fn rebuild_rows(s: &Surface, kind: FilterKind) {
    let hwnd = app().filter_popup.hwnd.get();
    let search = if hwnd.is_null() {
        null_mut()
    } else {
        dlg(hwnd, ID_FILTER_POPUP_SEARCH)
    };
    let typed = if search.is_null() {
        String::new()
    } else {
        get_text(search).to_string()
    };
    let needle = normalise(&typed);
    let filter = s.list.filter.borrow().clone();
    let any_selected = match kind {
        FilterKind::Platform => !filter.platform.is_empty(),
        FilterKind::Email => !filter.email.is_empty(),
        FilterKind::Tags => !filter.tags.is_empty(),
    };
    let mut rows = vec![FilterRow {
        label: "All".to_owned(),
        choice: FilterChoice::All,
        selected: !any_selected,
    }];
    match kind {
        FilterKind::Platform => {
            let values = app().ctrl.borrow().platforms();
            for value in values {
                if !needle.is_empty() && !normalise(&value).contains(&needle) {
                    continue;
                }
                let selected = filter
                    .platform
                    .iter()
                    .any(|p| normalise(p) == normalise(&value));
                rows.push(FilterRow {
                    label: value.clone(),
                    choice: FilterChoice::Platform(value),
                    selected,
                });
            }
        }
        FilterKind::Email => {
            let values = app().ctrl.borrow().emails();
            for value in values {
                if !needle.is_empty() && !normalise(&value).contains(&needle) {
                    continue;
                }
                let selected = filter
                    .email
                    .iter()
                    .any(|e| normalise(e) == normalise(&value));
                rows.push(FilterRow {
                    label: value.clone(),
                    choice: FilterChoice::Email(value),
                    selected,
                });
            }
        }
        FilterKind::Tags => {
            let tags: Vec<(TagId, String)> = app()
                .ctrl
                .borrow()
                .tags()
                .iter()
                .map(|t| (t.id, t.name.to_string()))
                .collect();
            for (id, name) in tags {
                if !needle.is_empty() && !normalise(&name).contains(&needle) {
                    continue;
                }
                rows.push(FilterRow {
                    label: name,
                    choice: FilterChoice::Tag(id),
                    selected: filter.tags.contains(&id),
                });
            }
        }
    }

    let labels: Vec<String> = rows.iter().map(|row| row.label.clone()).collect();
    *app().filter_popup.rows.borrow_mut() = rows;
    if hwnd.is_null() {
        return;
    }
    let list = dlg(hwnd, ID_FILTER_POPUP_LIST);
    if list.is_null() {
        return;
    }
    unsafe {
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for label in labels {
            SendMessageW(list, LB_ADDSTRING, 0, wide(&label).as_ptr() as isize);
        }
        SendMessageW(list, LB_SETCURSEL, usize::MAX, 0);
        SendMessageW(list, LB_SETTOPINDEX, 0, 0);
        let dpi = app().main.dpi.get();
        SendMessageW(list, LB_SETITEMHEIGHT, 0, scale(ROW_H, dpi) as isize);
    }
    invalidate(list);
}

fn update_row_selection(s: &Surface, kind: FilterKind) {
    let filter = s.list.filter.borrow().clone();
    let any_selected = match kind {
        FilterKind::Platform => !filter.platform.is_empty(),
        FilterKind::Email => !filter.email.is_empty(),
        FilterKind::Tags => !filter.tags.is_empty(),
    };
    {
        let mut rows = app().filter_popup.rows.borrow_mut();
        for row in rows.iter_mut() {
            row.selected = match &row.choice {
                FilterChoice::All => !any_selected,
                FilterChoice::Platform(v) => {
                    filter.platform.iter().any(|p| normalise(p) == normalise(v))
                }
                FilterChoice::Email(v) => filter.email.iter().any(|e| normalise(e) == normalise(v)),
                FilterChoice::Tag(id) => filter.tags.contains(id),
            };
        }
    }
    let hwnd = app().filter_popup.hwnd.get();
    if !hwnd.is_null() {
        let list = dlg(hwnd, ID_FILTER_POPUP_LIST);
        if !list.is_null() {
            invalidate(list);
        }
    }
}

fn toggle_row(s: &Surface, index: usize) {
    let choice = {
        let rows = app().filter_popup.rows.borrow();
        rows.get(index).map(|row| row.choice.clone())
    };
    let Some(choice) = choice else {
        return;
    };
    let Some(kind) = app().filter_popup.open_kind.get() else {
        return;
    };
    {
        let mut filter = s.list.filter.borrow_mut();
        match choice {
            FilterChoice::All => match kind {
                FilterKind::Platform => filter.platform.clear(),
                FilterKind::Email => filter.email.clear(),
                FilterKind::Tags => filter.tags.clear(),
            },
            FilterChoice::Platform(value) => {
                if let Some(pos) = filter
                    .platform
                    .iter()
                    .position(|p| normalise(p) == normalise(&value))
                {
                    filter.platform.remove(pos);
                } else {
                    filter.platform.push(value);
                }
            }
            FilterChoice::Email(value) => {
                if let Some(pos) = filter
                    .email
                    .iter()
                    .position(|e| normalise(e) == normalise(&value))
                {
                    filter.email.remove(pos);
                } else {
                    filter.email.push(value);
                }
            }
            FilterChoice::Tag(id) => {
                if let Some(pos) = filter.tags.iter().position(|t| *t == id) {
                    filter.tags.remove(pos);
                } else {
                    filter.tags.push(id);
                }
            }
        }
    }
    pages::refresh_filter_buttons(s);
    update_row_selection(s, kind);
    let query = get_text(s.child(pages::ID_SEARCH));
    s.list.top.set(0);
    list::refilter(s, &query);
}

pub fn refresh_if_open(s: &Surface) {
    let st = &app().filter_popup;
    let Some(kind) = st.open_kind.get() else {
        return;
    };
    let hwnd = st.hwnd.get();
    if hwnd.is_null() {
        return;
    }
    rebuild_rows(s, kind);
    if visible(hwnd) {
        apply_bounds(false);
    }
}

pub fn on_theme_changed() {
    let st = &app().filter_popup;
    let hwnd = st.hwnd.get();
    if hwnd.is_null() {
        return;
    }
    let list = dlg(hwnd, ID_FILTER_POPUP_LIST);
    if !list.is_null() {
        app()
            .theme
            .borrow()
            .style_control(list, "DarkMode_Explorer");
        invalidate(list);
    }
    let search = dlg(hwnd, ID_FILTER_POPUP_SEARCH);
    if !search.is_null() {
        invalidate(search);
    }
    invalidate(hwnd);
}

pub fn handle_key(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN {
        return false;
    }
    let st = &app().filter_popup;
    let hwnd = st.hwnd.get();
    if hwnd.is_null() || st.open_kind.get().is_none() {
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

unsafe extern "system" fn list_subclass_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let st = &app().filter_popup;
    if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) && app().must_defer() {
        unsafe { PostMessageW(hwnd, msg, w, l) };
        return 0;
    }
    match msg {
        WM_ERASEBKGND => {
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
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let res = unsafe { SendMessageW(hwnd, LB_ITEMFROMPOINT, 0, l) } as usize;
            if hiword(res) == 0 {
                let index = loword(res) as usize;
                toggle_row(&app().main, index);
            }
            0
        }
        WM_MOUSEMOVE => {
            let res = unsafe { SendMessageW(hwnd, LB_ITEMFROMPOINT, 0, l) } as usize;
            let index = loword(res) as usize;
            let inside = hiword(res) == 0 && index < st.rows.borrow().len();
            let next = inside.then_some(index);
            if st.hovered.replace(next) != next {
                invalidate(hwnd);
            }
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe { TrackMouseEvent(&mut track) };
            0
        }
        WM_MOUSELEAVE => {
            if st.hovered.replace(None).is_some() {
                invalidate(hwnd);
            }
            0
        }
        _ => unsafe { DefSubclassProc(hwnd, msg, w, l) },
    }
}

fn draw_list_row(s: &Surface, item: &DRAWITEMSTRUCT) {
    let index = item.itemID as usize;
    let (label, selected) = {
        let rows = app().filter_popup.rows.borrow();
        match rows.get(index) {
            Some(row) => (row.label.clone(), row.selected),
            None => return,
        }
    };
    let dpi = s.dpi.get();
    let d = |v| scale(v, dpi);
    let hovered = app().filter_popup.hovered.get() == Some(index);
    let theme = app().theme.borrow();
    let fonts = s.fonts.borrow();
    let dc = item.hDC;
    let rc = item.rcItem;
    let fill = if hovered || selected {
        theme.selected_brush()
    } else {
        theme.panel_brush()
    };
    let check_w = d(28);
    unsafe {
        FillRect(dc, &rc, fill);
        if hovered || selected {
            let bar = RECT {
                left: rc.left,
                top: rc.top,
                right: rc.left + d(2).max(2),
                bottom: rc.bottom,
            };
            FillRect(dc, &bar, theme.accent_brush());
        }
        SetBkMode(dc, TRANSPARENT as i32);
        if selected {
            let old = SelectObject(dc, fonts.icon);
            SetTextColor(dc, theme.accent);
            let mut crc = RECT {
                left: rc.left,
                top: rc.top,
                right: rc.left + check_w,
                bottom: rc.bottom,
            };
            let glyph = wide(ICON_CHECK);
            DrawTextW(
                dc,
                glyph.as_ptr(),
                1,
                &mut crc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(dc, old);
        }
        let old = SelectObject(dc, fonts.body);
        SetTextColor(dc, theme.text);
        let mut text_rc = RECT {
            left: rc.left + check_w,
            top: rc.top,
            right: (rc.right - d(12)).max(rc.left + check_w),
            bottom: rc.bottom,
        };
        let units = wide(&label);
        DrawTextW(
            dc,
            units.as_ptr(),
            (units.len() - 1) as i32,
            &mut text_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, old);
    }
}

fn paint(hwnd: HWND) {
    let s = &app().main;
    let dpi = s.dpi.get();
    let d = |v| scale(v, dpi);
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
    let pad = d(8);
    let frame = RECT {
        left: pad,
        top: pad,
        right: (w - pad).max(pad),
        bottom: pad + d(34),
    };
    let search = dlg(hwnd, ID_FILTER_POPUP_SEARCH);
    let focused = !search.is_null() && unsafe { GetFocus() } == search;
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
        let s = &app.main;
        let st = &app.filter_popup;
        // A text change rebuilds the rows from the controller.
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
            WM_SIZE => {
                layout_children(hwnd);
                0
            }
            WM_CLOSE => {
                close();
                0
            }
            WM_COMMAND => {
                let id = loword(w) as i32;
                let code = hiword(w);
                if id == ID_FILTER_POPUP_SEARCH {
                    if code == EN_CHANGE {
                        if !st.suppress_search.get()
                            && let Some(kind) = st.open_kind.get()
                        {
                            rebuild_rows(s, kind);
                            apply_bounds(false);
                        }
                    } else if code == EN_SETFOCUS || code == EN_KILLFOCUS {
                        invalidate(hwnd);
                    }
                }
                0
            }
            WM_DRAWITEM => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                if item.CtlType == ODT_LISTBOX && item.CtlID == ID_FILTER_POPUP_LIST as u32 {
                    draw_list_row(s, item);
                }
                1
            }
            WM_MEASUREITEM => {
                let info = &mut *(l as *mut MEASUREITEMSTRUCT);
                if info.CtlType == ODT_LISTBOX {
                    info.itemHeight = scale(ROW_H, s.dpi.get()) as u32;
                }
                1
            }
            WM_CTLCOLOREDIT => {
                let dc = w as HDC;
                let theme = app.theme.borrow();
                SetTextColor(dc, theme.text);
                SetBkColor(dc, theme.input);
                theme.input_brush() as LRESULT
            }
            WM_CTLCOLORLISTBOX => {
                let dc = w as HDC;
                let theme = app.theme.borrow();
                SetTextColor(dc, theme.text);
                SetBkColor(dc, theme.panel);
                theme.panel_brush() as LRESULT
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}
