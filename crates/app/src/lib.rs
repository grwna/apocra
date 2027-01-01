//! Shared application logic, with no UI toolkit and no OS calls.

pub mod controller;
pub mod filter;
pub mod hotkey;
pub mod options;
pub mod page;
pub mod platform;
pub mod presets;
pub mod startup;
pub mod text;
pub mod update;

pub use apocra;
pub use controller::{
    Controller, CopyKind, CopyOutcome, DeleteApproval, EditFields, Generation, GeneratorChange,
    OsLockEvent, OsLockOutcome, PendingOffer, ProfileStatus, Replacing, SaveQuestion,
    SettingChange, TimerEffect, UiPrefChange, UnlockOutcome,
};
pub use hotkey::Hotkey;
pub use options::{Location, Options};
pub use page::{BackAction, ListTab, Page, SettingsSection};
pub use platform::{
    CLIPBOARD_RETRY_MS, Cleared, FEEDBACK_MS, Platform, REVEAL_MS, SHUTDOWN_CLIPBOARD_ATTEMPTS,
    Timer,
};
pub use update::{ReleaseInfo, UpdateDecision, UpdateState, Version};
