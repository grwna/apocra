//! The narrow boundary between shared app logic and the host OS.
//!
//! Platform methods must never call back into [`crate::Controller`], or a
//! `RefCell` borrow held by the UI can panic.

use std::time::Duration;

/// Delay before a shown `Hidden` secret value is masked again.
pub const REVEAL_MS: u64 = 30_000;
/// Delay before the "Copied" row label resets back to "Copy".
pub const FEEDBACK_MS: u64 = 1500;
/// Delay between retries when another program is holding the clipboard.
pub const CLIPBOARD_RETRY_MS: u64 = 500;
/// Number of immediate clipboard-clear attempts made during shutdown.
pub const SHUTDOWN_CLIPBOARD_ATTEMPTS: u32 = 8;

/// Timers owned by the controller and scheduled by the platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Timer {
    AutoLock,
    Cache,
    Clipboard,
    Feedback,
    RevealSecret,
}

impl Timer {
    /// Fixed name for the observability log.
    pub fn name(self) -> &'static str {
        match self {
            Timer::AutoLock => "auto-lock",
            Timer::Cache => "plaintext cache expiry",
            Timer::Clipboard => "clipboard clear",
            Timer::Feedback => "button feedback reset",
            Timer::RevealSecret => "secret reveal expiry",
        }
    }
}

/// Result of attempting to clear the clipboard when the app still owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cleared {
    /// Either the clipboard was cleared, or another app already owns it.
    Done,
    /// The clipboard is temporarily busy; the caller should retry.
    Busy,
}

/// OS capabilities needed by [`crate::Controller`].
pub trait Platform {
    /// Monotonic clock in milliseconds. Must keep counting during sleep.
    fn now_ms(&self) -> u64;
    /// Arms (or replaces) a one-shot timer to fire after `after`.
    fn set_timer(&self, timer: Timer, after: Duration);
    /// Cancels a pending timer if one is armed.
    fn cancel_timer(&self, timer: Timer);
    /// Writes a plaintext secret to the clipboard with OS exclusion markers.
    fn copy_secret(&self, bytes: &[u8]) -> Result<(), &'static str>;
    /// Writes a named value (password, email, or username) to the clipboard.
    fn copy_value(&self, _what: &'static str, bytes: &[u8]) -> Result<(), &'static str> {
        self.copy_secret(bytes)
    }
    /// Clears the clipboard only if this app still owns its contents.
    fn clear_clipboard_if_ours(&self) -> Cleared;
}
