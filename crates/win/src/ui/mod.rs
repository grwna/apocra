//! The Win32 front end. All windows live on one thread with one message loop;
//! the only other thread runs the slow key derivation at unlock.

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
mod profiles;
mod startup;
mod suggest;
mod tray;

pub fn run() {
    app::run();
}
