//! The Win32 front end. All windows live on one thread with one message loop;
//! the only other thread runs the slow key derivation at unlock.

mod app;
mod clipboard;
mod kit;
mod list;
mod pages;
mod tray;

pub fn run() {
    app::run();
}
