//! Observability: lets a debug view watch what the app does, without the app
//! knowing that anything is watching.
//!
//! The app reports [`Event`]s through [`emit`]; a [`Sink`], if one was installed
//! at startup, receives them. Nothing else connects the two:
//!
//! * App code calls only `emit`. It never formats, prints or opens anything.
//! * Sinks see only `Event`s. They never reach into the app.
//! * With no sink, `emit` does not even build the event.
//!
//! Secrets stay out of the log by construction rather than by care at each call
//! site. See [`event`] for how.

pub mod event;
mod format;
mod writer;

pub use event::{AccountRef, Actor, Blob, Event, ProfileRef, Window};
pub use writer::{BackgroundWriter, Output};

use std::sync::OnceLock;

/// Somewhere events can go.
///
/// `record` runs on the thread doing the app's work, so it must not block.
pub trait Sink: Send + Sync {
    fn record(&self, event: &Event);

    /// Waits briefly for recorded events to be written out.
    fn flush(&self) {}
}

static SINK: OnceLock<Box<dyn Sink>> = OnceLock::new();

/// Sets the process-wide sink. Returns false if one was already installed.
pub fn install(sink: Box<dyn Sink>) -> bool {
    SINK.set(sink).is_ok()
}

/// Reports an event. The closure runs only if something is listening.
pub fn emit(event: impl FnOnce() -> Event) {
    if let Some(sink) = SINK.get() {
        sink.record(&event());
    }
}

pub fn flush() {
    if let Some(sink) = SINK.get() {
        sink.flush();
    }
}
