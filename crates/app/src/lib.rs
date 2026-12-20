//! Shared application logic, with no UI toolkit and no OS calls.

pub mod controller;
pub mod filter;
pub mod options;
pub mod page;
pub mod platform;
pub mod presets;
pub mod text;

pub use controller::{Controller, CopyOutcome, TimerEffect};
pub use latchkey;
pub use options::Options;
pub use page::{BackAction, Page};
pub use platform::{
    CLIPBOARD_RETRY_MS, Cleared, FEEDBACK_MS, Platform, SHUTDOWN_CLIPBOARD_ATTEMPTS, Timer,
};
