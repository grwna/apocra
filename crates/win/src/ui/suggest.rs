//! Suggestion listbox overlay for the Edit page's Platform and Email fields.

use super::app::{Surface, app};
use super::kit::*;
use super::pages::{ID_EMAIL, ID_PLATFORM, ID_SUGGEST};
use apocra::query;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, SetFocus, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const MAX_ROWS: usize = 5;
const ROW_H: i32 = 26;

pub struct SuggestState {
    /// Control ID of the field currently owning the suggestions (`ID_PLATFORM` or `ID_EMAIL`).
    pub active_field: Cell<i32>,
    /// True while updating the field text from an accepted suggestion.
    pub suppress: Cell<bool>,
    /// Field ID and value just accepted, so follow-up focus/change events keep the list closed
    /// until the user edits the field again.
    dismissed: RefCell<Option<(i32, String)>>,
    pub items: RefCell<Vec<String>>,
}

impl SuggestState {
    pub fn new() -> Self {
        Self {
            active_field: Cell::new(0),
            suppress: Cell::new(false),
            dismissed: RefCell::new(None),
            items: RefCell::new(Vec::new()),
        }
    }

    pub fn clear(&self) {
        self.active_field.set(0);
        self.suppress.set(false);
        self.dismissed.borrow_mut().take();
        self.items.borrow_mut().clear();
    }
}

pub fn create(s: &Surface) -> HWND {
    let h = unsafe {
        CreateWindowExW(
            0,
            wide("LISTBOX").as_ptr(),
            wide("").as_ptr(),
            WS_CHILD
                | WS_BORDER
                | WS_VSCROLL
                | WS_CLIPSIBLINGS
                | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
            0,
            0,
            0,
            0,
            s.page_hwnd(),
            ID_SUGGEST as usize as HMENU,
            hinstance(),
            std::ptr::null(),
        )
    };
    Style::PanelStrong.apply(h);
    set_font(h, s.fonts.borrow().body);
    app().theme.borrow().style_control(h, "DarkMode_Explorer");
    h
}

pub fn is_visible(s: &Surface) -> bool {
    let lb = s.child(ID_SUGGEST);
    !lb.is_null() && visible(lb)
}

pub fn hide(s: &Surface) {
    let lb = s.child(ID_SUGGEST);
    if !lb.is_null() {
        show_if_changed(lb, false);
    }
    s.suggest.active_field.set(0);
}

pub fn refresh(s: &Surface, field_id: i32) {
    if s.suggest.suppress.get() {
        return;
    }
    if field_id != ID_PLATFORM && field_id != ID_EMAIL {
        return;
    }
    let lb = s.child(ID_SUGGEST);
    let field = s.child(field_id);
    if lb.is_null() || field.is_null() {
        return;
    }

    let typed = get_text(field);
    let keep_closed = {
        let mut dismissed = s.suggest.dismissed.borrow_mut();
        match dismissed.as_ref() {
            Some((id, val)) if *id == field_id && val == typed.as_str() => true,
            Some((id, _)) if *id == field_id => {
                dismissed.take();
                false
            }
            _ => false,
        }
    };
    if keep_closed {
        hide(s);
        return;
    }
    let values = {
        let ctrl = app().ctrl.borrow();
        if field_id == ID_PLATFORM {
            ctrl.platforms()
        } else {
            ctrl.emails()
        }
    };
    let matches = query::suggest(&values, &typed);
    if matches.is_empty() {
        hide(s);
        return;
    }

    unsafe { SendMessageW(lb, LB_RESETCONTENT, 0, 0) };
    for item in &matches {
        unsafe { SendMessageW(lb, LB_ADDSTRING, 0, wide(item).as_ptr() as isize) };
    }
    let count = matches.len();
    *s.suggest.items.borrow_mut() = matches;
    s.suggest.active_field.set(field_id);
    unsafe { SendMessageW(lb, LB_SETCURSEL, 0, 0) };

    let dpi = s.dpi.get();
    let row_h = scale(ROW_H, dpi);
    let rows = count.min(MAX_ROWS) as i32;
    let h = rows * row_h + scale(2, dpi);

    let frame = s
        .chrome()
        .borrow()
        .frames
        .iter()
        .find(|(hw, _)| *hw == field)
        .map(|(_, rc)| *rc);
    if let Some(rc) = frame {
        unsafe {
            SetWindowPos(
                lb,
                HWND_TOP,
                rc.left,
                rc.bottom,
                (rc.right - rc.left).max(0),
                h,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
        }
    }
    invalidate(lb);
}

pub fn on_kill_focus(s: &Surface, field_id: i32) {
    if s.suggest.active_field.get() != field_id {
        return;
    }
    let lb = s.child(ID_SUGGEST);
    let focus = unsafe { GetFocus() };
    if !lb.is_null() && focus == lb {
        return;
    }
    hide(s);
}

pub fn on_selchange(s: &Surface) {
    if s.suggest.suppress.get() || s.suggest.active_field.get() == 0 {
        return;
    }
    accept(s);
}

pub fn accept(s: &Surface) {
    let lb = s.child(ID_SUGGEST);
    let field_id = s.suggest.active_field.get();
    if lb.is_null() || field_id == 0 {
        hide(s);
        return;
    }
    let sel = unsafe { SendMessageW(lb, LB_GETCURSEL, 0, 0) };
    let text = if sel >= 0 {
        s.suggest.items.borrow().get(sel as usize).cloned()
    } else {
        None
    };
    hide(s);
    if let Some(value) = text {
        let field = s.child(field_id);
        if !field.is_null() {
            *s.suggest.dismissed.borrow_mut() = Some((field_id, value.clone()));
            s.suggest.suppress.set(true);
            set_text(field, &value);
            let len = value.encode_utf16().count();
            unsafe {
                SendMessageW(field, EM_SETSEL, len, len as isize);
                SetFocus(field);
            }
            s.suggest.suppress.set(false);
        }
    }
}

/// Handles Up, Down, Enter and Esc before `IsDialogMessageW` while the
/// suggestion listbox is visible.
pub fn handle_key(s: &Surface, msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN || !is_visible(s) {
        return false;
    }
    let lb = s.child(ID_SUGGEST);
    let count = unsafe { SendMessageW(lb, LB_GETCOUNT, 0, 0) } as isize;
    if count <= 0 {
        return false;
    }
    let key = msg.wParam as u16;
    if key == VK_UP {
        let cur = unsafe { SendMessageW(lb, LB_GETCURSEL, 0, 0) };
        let next = if cur <= 0 { 0 } else { cur - 1 };
        unsafe { SendMessageW(lb, LB_SETCURSEL, next as usize, 0) };
        true
    } else if key == VK_DOWN {
        let cur = unsafe { SendMessageW(lb, LB_GETCURSEL, 0, 0) };
        let next = if cur < 0 { 0 } else { (cur + 1).min(count - 1) };
        unsafe { SendMessageW(lb, LB_SETCURSEL, next as usize, 0) };
        true
    } else if key == VK_RETURN {
        accept(s);
        true
    } else if key == VK_ESCAPE {
        hide(s);
        true
    } else {
        false
    }
}
