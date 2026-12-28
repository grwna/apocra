//! The notification-area icon.

use super::kit::{copy_wide, hinstance, wide_id};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ICON_ID: u32 = 1;
pub const ICON_APP: u16 = 1;
pub const ICON_LOCKED: u16 = 2;
pub const ICON_TRAY: u16 = 3;
pub const ICON_SHIELD: u16 = 4;
pub const ICON_SHIELD_HOLLOW: u16 = 5;

fn base(hwnd: HWND) -> NOTIFYICONDATAW {
    // SAFETY: NOTIFYICONDATAW is plain data, valid when zeroed.
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = ICON_ID;
    data
}

fn set_appearance(data: &mut NOTIFYICONDATAW, locked: bool) {
    let id = if locked { ICON_LOCKED } else { ICON_TRAY };
    // SAFETY: the out pointer is valid and the id names an embedded icon.
    unsafe { LoadIconMetric(hinstance(), wide_id(id), LIM_SMALL, &mut data.hIcon) };
    let tip = if locked {
        "Apocra (locked)"
    } else {
        "Apocra (unlocked)"
    };
    copy_wide(tip, &mut data.szTip);
    data.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
}

/// Adds the icon. Also used to restore it after Explorer restarts.
pub fn add(hwnd: HWND, callback_msg: u32, locked: bool) {
    let mut data = base(hwnd);
    set_appearance(&mut data, locked);
    data.uFlags |= NIF_MESSAGE;
    data.uCallbackMessage = callback_msg;
    // SAFETY: data is fully initialised for the flags it sets.
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &data);
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &data);
        if !data.hIcon.is_null() {
            DestroyIcon(data.hIcon);
        }
    }
}

pub fn set_locked(hwnd: HWND, locked: bool) {
    let mut data = base(hwnd);
    set_appearance(&mut data, locked);
    // SAFETY: as in add().
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &data);
        if !data.hIcon.is_null() {
            DestroyIcon(data.hIcon);
        }
    }
}

pub fn remove(hwnd: HWND) {
    let data = base(hwnd);
    // SAFETY: as in add().
    unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
}

/// The icon's screen rectangle. Unavailable if it is hidden in the overflow area.
pub fn rect(hwnd: HWND) -> Option<RECT> {
    // SAFETY: both structs are plain data and outlive the call.
    unsafe {
        let mut id: NOTIFYICONIDENTIFIER = std::mem::zeroed();
        id.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as u32;
        id.hWnd = hwnd;
        id.uID = ICON_ID;
        let mut out: RECT = std::mem::zeroed();
        (Shell_NotifyIconGetRect(&id, &mut out) == 0).then_some(out)
    }
}

/// Shows a menu at `at` and returns the chosen command, or 0 if dismissed.
pub fn show_menu(hwnd: HWND, at: POINT, items: &[(u32, &str)]) -> u32 {
    // SAFETY: the menu is created and destroyed here. The foreground dance is
    // what the TrackPopupMenu documentation requires for notification icons.
    unsafe {
        let menu = CreatePopupMenu();
        for (id, label) in items {
            if *id == 0 {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            } else {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    *id as usize,
                    super::kit::wide(label).as_ptr(),
                );
            }
        }
        SetForegroundWindow(hwnd);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen as u32
    }
}
