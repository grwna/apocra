// No console window on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
use apocra_app as _;

#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    ui::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "Apocra's interface is Windows only. Build with `cargo win` and run the .exe on Windows."
    );
    std::process::exit(1);
}
