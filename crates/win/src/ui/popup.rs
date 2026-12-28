//! Shared Win32 popup window infrastructure used by overlay popups.

use super::kit::{hinstance, tick, wide};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, GetSystemMetrics, IDC_ARROW, LoadCursorW,
    RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, WINDOW_EX_STYLE, WNDCLASSEXW, WNDPROC,
    WS_CLIPCHILDREN, WS_POPUP,
};

pub(super) const REOPEN_GUARD_MS: u64 = 250;

pub(super) fn register_class(class_name: &[u16], wndproc: WNDPROC) {
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: wndproc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance(),
        hIcon: null_mut(),
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: null_mut(),
    };
    unsafe { RegisterClassExW(&wc) };
}

pub(super) fn create_popup_window(
    class_name: &[u16],
    owner: HWND,
    ex_style: WINDOW_EX_STYLE,
) -> HWND {
    unsafe {
        CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            wide("").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            0,
            0,
            owner,
            null_mut(),
            hinstance(),
            null(),
        )
    }
}

pub(super) fn monitor_work_area(anchor: HWND) -> RECT {
    unsafe {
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
    }
}

pub(super) fn reopen_guarded(last_inactive_close: u64, guard_ms: u64) -> bool {
    tick().saturating_sub(last_inactive_close) <= guard_ms
}
