//! What the profile controls do. The rules are in `apocra_app`'s controller;
//! what the pages contain is in `pages`.

use super::app::{Page, Surface, app, confirm_modal};
use super::kit::*;
use super::pages::{
    self, ID_CONFIRM, ID_CURRENT, ID_MASTER, ID_PROFILE_NAME, ID_PROFILE_PICKER, local_stamp,
    with_wait_cursor,
};
use apocra_app::Replacing;
use apocra_app::text::{
    ERR_PROFILE_CHANGED, MSG_PROFILE_RENAMED, break_long_words, delete_profile_confirm_message,
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Fills the picker and remembers which profile each row is.
pub fn fill_picker(s: &Surface, picker: HWND) {
    let (rows, selected) = {
        let ctrl = app().ctrl.borrow();
        let rows: Vec<_> = ctrl
            .profiles()
            .iter()
            .map(|p| (p.id, p.name.clone()))
            .collect();
        (rows, ctrl.selected_profile().map(|p| p.id))
    };
    for (id, name) in &rows {
        unsafe {
            let at = SendMessageW(picker, CB_ADDSTRING, 0, wide(name).as_ptr() as isize);
            if Some(*id) == selected {
                SendMessageW(picker, CB_SETCURSEL, at as usize, 0);
            }
        }
    }
    *s.profile_ids.borrow_mut() = rows.into_iter().map(|(id, _)| id).collect();
}

/// Applies what the picker shows. Runs from a posted message, because switching
/// rebuilds the page and so destroys the combo that sent the notification.
///
/// `keep_focus` is for arrow keys in the closed picker, which switch on every
/// press. When the list closes, focus goes on to the password: letters typed
/// into the picker would select another profile.
pub fn on_picked(s: &Surface, keep_focus: bool) {
    let picker = s.child(ID_PROFILE_PICKER);
    if picker.is_null() {
        return;
    }
    let selected = {
        let ctrl = app().ctrl.borrow();
        if !ctrl.is_locked() {
            return;
        }
        ctrl.selected_profile().map(|p| p.id)
    };
    let ids = s.profile_ids.borrow().clone();
    if app().is_unlocking() {
        // Disabled, but a change already on its way can still arrive.
        if let Some(at) = ids.iter().position(|id| Some(*id) == selected) {
            unsafe { SendMessageW(picker, CB_SETCURSEL, at, 0) };
        }
        return;
    }
    let at = unsafe { SendMessageW(picker, CB_GETCURSEL, 0, 0) };
    let Some(picked) = usize::try_from(at).ok().and_then(|at| ids.get(at).copied()) else {
        return;
    };
    let had_focus = unsafe { GetFocus() } == picker;
    if Some(picked) == selected {
        if had_focus && !keep_focus {
            pages::focus(s.default_focus());
        }
        return;
    }
    // Opening waits up to SQLite's busy timeout if another program has the file.
    let switched = with_wait_cursor(|| app().ctrl.borrow_mut().select_profile(picked));
    if !switched {
        return;
    }
    app().on_profile_changed();
    if had_focus && keep_focus {
        pages::focus(s.child(ID_PROFILE_PICKER));
    }
}

/// A cancelled choice: puts the picker back on the selected profile, so that
/// the close-up which follows changes nothing.
pub fn restore_picked(s: &Surface) {
    let selected = app().ctrl.borrow().selected_profile().map(|p| p.id);
    let at = s
        .profile_ids
        .borrow()
        .iter()
        .position(|id| Some(*id) == selected);
    let picker = s.child(ID_PROFILE_PICKER);
    if let Some(at) = at
        && !picker.is_null()
    {
        unsafe { SendMessageW(picker, CB_SETCURSEL, at, 0) };
    }
}

/// Create on first run, Add profile, or Start fresh.
pub fn create(s: &'static Surface, replacing: bool) {
    let name = get_text(s.child(ID_PROFILE_NAME));
    let master = get_secret(s.child(ID_MASTER));
    let confirm = get_secret(s.child(ID_CONFIRM));
    let stamp = local_stamp();
    let replace = if replacing {
        let Some(id) = s.acting_on.get() else {
            return s.set_message(ERR_PROFILE_CHANGED, true);
        };
        Some(Replacing { id, stamp: &stamp })
    } else {
        None
    };
    let result = with_wait_cursor(|| {
        app().ctrl.borrow_mut().create_profile(
            &name,
            master.as_slice(),
            confirm.as_slice(),
            replace,
        )
    });
    match result {
        Ok(warning) => {
            app().reset_profile_views();
            app().on_unlocked();
            if let Some(warning) = warning {
                s.set_status(warning, true);
            }
        }
        Err(message) => s.set_message(&message, true),
    }
}

pub fn rename(s: &Surface) {
    let typed = get_text(s.child(ID_PROFILE_NAME));
    let result = app().ctrl.borrow_mut().rename_profile(&typed);
    match result {
        Ok(name) => {
            set_text(s.child(ID_PROFILE_NAME), &name);
            s.set_message(MSG_PROFILE_RENAMED, false);
        }
        Err(message) => s.set_message(&message, true),
    }
}

pub fn remove(s: &Surface) {
    let Some(id) = s.acting_on.get() else {
        return;
    };
    let typed = get_text(s.child(ID_PROFILE_NAME));
    let stamp = local_stamp();
    let before = app().ctrl.borrow().generation();
    let result = app().ctrl.borrow_mut().remove_profile(id, &typed, &stamp);
    // A refusal changes nothing, so stay on the page with the message.
    if app().ctrl.borrow().generation() == before {
        if let Err(message) = result {
            s.set_message(&message, true);
        }
        return;
    }
    app().on_profile_changed();
    match result {
        Ok(message) => app().main.set_message(message, false),
        Err(message) => app().main.set_message(&message, true),
    }
}

pub fn delete(s: &Surface) {
    let typed = get_secret(s.child(ID_CURRENT));
    let approved = with_wait_cursor(|| app().ctrl.borrow().approve_delete(typed.as_slice()));
    drop(typed);
    let approval = match approved {
        Ok(approval) => approval,
        Err(message) => {
            wipe_edit(s.child(ID_CURRENT));
            s.set_message(&message, true);
            return;
        }
    };
    wipe_edit(s.child(ID_CURRENT));
    let name = app()
        .ctrl
        .borrow()
        .selected_profile()
        .map(|p| p.name.clone());
    let Some(name) = name else { return };
    if !confirm_modal(
        s.hwnd(),
        "Delete profile",
        &delete_profile_confirm_message(&break_long_words(&name)),
        "Delete",
    ) {
        return;
    }
    // The modal runs its own loop: auto-lock or the tray may have changed things.
    if s.page.get() != Page::DeleteProfile {
        return;
    }
    let before = app().ctrl.borrow().generation();
    let platform = app().platform();
    let result = with_wait_cursor(|| app().ctrl.borrow_mut().delete_profile(approval, &platform));
    if app().ctrl.borrow().generation() == before {
        if let Err(message) = result {
            s.set_message(&message, true);
        }
        return;
    }
    app().on_profile_changed();
    match result {
        Ok(message) => app().main.set_message(message, false),
        Err(message) => app().main.set_message(&message, true),
    }
}

/// Leave on the invalid screen.
pub fn leave() {
    let moved = with_wait_cursor(|| app().ctrl.borrow_mut().leave_profile());
    if moved {
        app().on_profile_changed();
    } else {
        app().quit();
    }
}
