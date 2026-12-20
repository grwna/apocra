//! Writes passwords to the clipboard without leaving copies behind.

use super::kit::wide;
use apocra::observe::{self, Event};
use apocra_app::Cleared;
use std::ptr::copy_nonoverlapping;
use std::thread::sleep;
use std::time::Duration;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardOwner, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use zeroize::Zeroizing;

/// Another program may hold the clipboard briefly, so wait a little for it.
fn open(owner: HWND) -> bool {
    for _ in 0..25 {
        // SAFETY: owner is a live window on this thread.
        if unsafe { OpenClipboard(owner) } != 0 {
            return true;
        }
        sleep(Duration::from_millis(10));
    }
    false
}

/// Places `bytes` on the open clipboard. Takes ownership of the allocation only
/// when SetClipboardData succeeds.
///
/// SAFETY: the clipboard must be open and owned by this thread.
unsafe fn put(format: u32, bytes: *const u8, len: usize) -> bool {
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, len.max(1));
        if mem.is_null() {
            return false;
        }
        let dst = GlobalLock(mem).cast::<u8>();
        if dst.is_null() {
            GlobalFree(mem);
            return false;
        }
        copy_nonoverlapping(bytes, dst, len);
        GlobalUnlock(mem);
        if SetClipboardData(format, mem).is_null() {
            // Still ours: wipe it before freeing, since it may hold a password.
            let dst = GlobalLock(mem).cast::<u8>();
            if !dst.is_null() {
                std::ptr::write_bytes(dst, 0, len);
                GlobalUnlock(mem);
            }
            GlobalFree(mem);
            return false;
        }
        true
    }
}

/// Copies a password to the clipboard, marked so that Windows clipboard history
/// (Win+V), cloud sync and well-behaved clipboard monitors skip it.
#[allow(dead_code)]
pub fn copy_secret(owner: HWND, utf8: &[u8]) -> Result<(), &'static str> {
    copy_value(owner, "password", utf8)
}

/// Copies a named account value (password, email or username) to the clipboard
/// with history, cloud sync and monitor exclusion markers.
pub fn copy_value(owner: HWND, what: &'static str, utf8: &[u8]) -> Result<(), &'static str> {
    let text = std::str::from_utf8(utf8).map_err(|_| "This value could not be read.")?;
    // Sized up front so the buffer never reallocates and strands a copy.
    let mut utf16 = Zeroizing::new(Vec::with_capacity(text.encode_utf16().count() + 1));
    utf16.extend(text.encode_utf16());
    utf16.push(0);

    if !open(owner) {
        return Err("The clipboard is in use by another program. Try again.");
    }
    // SAFETY: the clipboard is open until CloseClipboard below, and every
    // pointer passed to put() is valid for the given length.
    let written = unsafe {
        EmptyClipboard();
        let ok = put(
            u32::from(CF_UNICODETEXT),
            utf16.as_ptr().cast(),
            utf16.len() * 2,
        );
        if ok {
            let no: u32 = 0;
            let no_ptr = (&raw const no).cast::<u8>();
            let exclude = RegisterClipboardFormatW(
                wide("ExcludeClipboardContentFromMonitorProcessing").as_ptr(),
            );
            let history = RegisterClipboardFormatW(wide("CanIncludeInClipboardHistory").as_ptr());
            let cloud = RegisterClipboardFormatW(wide("CanUploadToCloudClipboard").as_ptr());
            let excluded =
                put(exclude, no_ptr, 4) && put(history, no_ptr, 4) && put(cloud, no_ptr, 4);
            if !excluded {
                // Never leave a password on the clipboard without the markers.
                EmptyClipboard();
            }
            excluded
        } else {
            false
        }
    };
    // SAFETY: opened above.
    unsafe { CloseClipboard() };
    if !written {
        return Err("Could not write to the clipboard.");
    }
    observe::emit(|| Event::ClipboardWritten {
        what,
        bytes: utf16.len() * 2,
    });
    Ok(())
}

/// Empties the clipboard if `owner` still owns it. Whoever last wrote to the
/// clipboard owns it, and this app only ever writes passwords, so ownership says
/// exactly whether the contents are ours: something the user copied afterwards
/// is never erased.
///
/// Returns `Cleared::Busy` if the clipboard was too busy to clear, so the
/// caller can retry.
pub fn clear_if_ours(owner: HWND) -> Cleared {
    // SAFETY: no preconditions.
    if unsafe { GetClipboardOwner() } != owner {
        observe::emit(|| Event::ClipboardLeftAlone);
        return Cleared::Done;
    }
    if !open(owner) {
        observe::emit(|| Event::ClipboardBusy);
        return Cleared::Busy;
    }
    // SAFETY: opened above. Rechecked now that nobody else can write.
    unsafe {
        if GetClipboardOwner() == owner {
            EmptyClipboard();
            observe::emit(|| Event::ClipboardCleared);
        }
        CloseClipboard();
    }
    Cleared::Done
}
