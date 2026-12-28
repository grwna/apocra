//! Windows' session lock, suspend and resume notifications. What to do about
//! one is `Controller::on_os_lock`.

use apocra::observe::{self, Event};
use apocra_app::OsLockEvent;
use std::cell::Cell;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Power::{
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
};
use windows_sys::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_WINDOW_HANDLE, KillTimer, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, SetTimer,
    WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK,
};

// Registering for session changes fails while Windows' session service is still
// starting, as it can be when Apocra starts at sign-in. Only then is it retried.
const RETRY_MS: u32 = 5000;
const RETRIES: u32 = 24;

const SESSION: &str = "session lock";
const POWER: &str = "sleep";

/// Which event a window message carries, if one of ours.
pub fn event_of(msg: u32, w: usize) -> Option<OsLockEvent> {
    match (msg, u32::try_from(w).ok()?) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => Some(OsLockEvent::SessionLock),
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => Some(OsLockEvent::Suspend),
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC) => Some(OsLockEvent::Resume),
        _ => None,
    }
}

/// What a handler returns for `msg`.
pub fn result_of(msg: u32) -> isize {
    // WM_POWERBROADCAST wants TRUE.
    isize::from(msg == WM_POWERBROADCAST)
}

fn report(kind: &'static str, state: &'static str) {
    observe::emit(|| Event::OsNotifications { kind, state });
}

/// The registrations, held for the life of the main window.
pub struct Notifications {
    session: Cell<bool>,
    power: Cell<isize>,
    retries_left: Cell<u32>,
}

impl Notifications {
    pub fn new() -> Self {
        Self {
            session: Cell::new(false),
            power: Cell::new(0),
            retries_left: Cell::new(0),
        }
    }

    pub fn start(&self, main: HWND, retry_timer: usize) {
        // Without this, Modern Standby may not deliver suspend.
        // SAFETY: main is a live window on this thread.
        let power = unsafe { RegisterSuspendResumeNotification(main, DEVICE_NOTIFY_WINDOW_HANDLE) };
        self.power.set(power);
        report(POWER, if power == 0 { "FAILED" } else { "registered" });

        if !self.register_session(main) {
            report(SESSION, "FAILED, retrying");
            self.retries_left.set(RETRIES);
            // SAFETY: as above.
            unsafe { SetTimer(main, retry_timer, RETRY_MS, None) };
        }
    }

    fn register_session(&self, main: HWND) -> bool {
        // SAFETY: main is a live window on this thread.
        let ok = unsafe { WTSRegisterSessionNotification(main, NOTIFY_FOR_THIS_SESSION) } != 0;
        if ok {
            self.session.set(true);
            report(SESSION, "registered");
        }
        ok
    }

    pub fn retry(&self, main: HWND, retry_timer: usize) {
        let left = self.retries_left.get().saturating_sub(1);
        self.retries_left.set(left);
        let done = self.session.get() || self.register_session(main);
        if !done && left == 0 {
            report(SESSION, "FAILED");
        }
        if done || left == 0 {
            // SAFETY: as in register_session.
            unsafe { KillTimer(main, retry_timer) };
        }
    }

    /// Safe to call again.
    pub fn stop(&self, main: HWND) {
        if self.session.replace(false) {
            // SAFETY: registered for this window above.
            let ok = unsafe { WTSUnRegisterSessionNotification(main) } != 0;
            report(SESSION, if ok { "released" } else { "release FAILED" });
        }
        let power = self.power.replace(0);
        if power != 0 {
            // SAFETY: the handle came from RegisterSuspendResumeNotification.
            let ok = unsafe { UnregisterSuspendResumeNotification(power) } != 0;
            report(POWER, if ok { "released" } else { "release FAILED" });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lock_suspend_and_automatic_resume_are_events() {
        let found: Vec<_> = [WM_WTSSESSION_CHANGE, WM_POWERBROADCAST]
            .into_iter()
            .flat_map(|msg| (0..40).map(move |w| (msg, w)))
            .filter_map(|(msg, w)| event_of(msg, w).map(|event| (msg, w, event)))
            .collect();
        assert_eq!(
            found,
            [
                (WM_WTSSESSION_CHANGE, 7, OsLockEvent::SessionLock),
                (WM_POWERBROADCAST, 4, OsLockEvent::Suspend),
                (WM_POWERBROADCAST, 18, OsLockEvent::Resume),
            ]
        );
        assert_eq!(event_of(0x0400, 7), None);
    }
}
