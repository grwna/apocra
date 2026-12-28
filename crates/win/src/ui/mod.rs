//! The Win32 front end. All windows live on the main thread with one message
//! loop; unlock key derivation runs on a dedicated worker thread, and the debug
//! log writer and console-close handler run on their own threads.

mod app;
mod clipboard;
mod debug_console;
mod filter_popup;
mod generator_popup;
mod inflate;
mod kit;
mod list;
mod options;
mod os_events;
mod pages;
mod popup;
mod profiles;
mod startup;
mod suggest;
mod tray;
mod update;

pub fn run() {
    app::run();
}
