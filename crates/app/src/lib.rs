//! Shared application logic, with no UI toolkit and no OS calls.

pub mod controller;
pub mod filter;
pub mod options;
pub mod page;
pub mod platform;
pub mod presets;
pub mod text;

pub use apocra;
pub use controller::{Controller, CopyKind, CopyOutcome, SettingChange, TimerEffect, UiPrefChange};
pub use options::{Options, resolve_default_vault};
pub use page::{BackAction, Page, SettingsSection};
pub use platform::{
    CLIPBOARD_RETRY_MS, Cleared, FEEDBACK_MS, Platform, SHUTDOWN_CLIPBOARD_ATTEMPTS, Timer,
};
