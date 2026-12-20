//! The debug terminal: a console window opened next to the app, showing the
//! event log. This is the only code that knows the terminal exists. The app
//! starts it once, and from then on the two are connected only by
//! `observe::emit`.

use latchkey::observe::{self, BackgroundWriter, Output};
use std::fs::{File, OpenOptions};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::Globalization::CP_UTF8;
use windows_sys::Win32::System::Console::{
    AllocConsole, CONSOLE_MODE, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
    GetConsoleMode, SetConsoleCtrlHandler, SetConsoleMode, SetConsoleOutputCP, SetConsoleTitleW,
};
use windows_sys::core::BOOL;

use super::kit::wide;

const BANNER: &str = "\
Latchkey debug log

Shows what the app does and what moves between its parts. Passwords, the master
password, keys, account names and usernames are never shown. Accounts appear as
short ids, and stored data only as sizes and its outer ciphertext bytes.

Closing this terminal or pressing Ctrl+C quits Latchkey.

  time (s)      from   to         what
";

/// Asks the app to quit. Returns false if it can't yet.
pub type QuitRequest = fn() -> bool;

static QUIT: OnceLock<QuitRequest> = OnceLock::new();

/// Without this, closing the terminal would end the process on the spot, leaving
/// a copied password on the clipboard.
unsafe extern "system" fn on_console_event(_event: u32) -> BOOL {
    match QUIT.get() {
        Some(request) if request() => {
            // Returning from a close event ends the process, so stay here while
            // the app shuts down cleanly. It exits before this wait is over.
            std::thread::sleep(Duration::from_secs(4));
            1
        }
        _ => 0,
    }
}

fn open_console() -> std::io::Result<File> {
    // SAFETY: plain calls with no pointer arguments, or a local NUL-terminated
    // string and a function that lives for the whole program.
    unsafe {
        if AllocConsole() == 0 {
            return Err(std::io::Error::last_os_error());
        }
        SetConsoleTitleW(wide("Latchkey debug log").as_ptr());
        SetConsoleOutputCP(CP_UTF8);
        SetConsoleCtrlHandler(Some(on_console_event), 1);
    }
    let console = OpenOptions::new().read(true).write(true).open("CONOUT$")?;
    let handle = console.as_raw_handle();
    let mut mode: CONSOLE_MODE = 0;
    // SAFETY: the handle is open and `mode` outlives the calls. If this fails the
    // log still works, with escape codes showing.
    unsafe {
        GetConsoleMode(handle, &mut mode);
        SetConsoleMode(
            handle,
            mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        );
    }
    Ok(console)
}

/// Opens the terminal and connects it to the event log. Returns a description of
/// anything that went wrong: the app works regardless.
pub fn start(log_file: Option<&Path>, quit: QuitRequest) -> Option<String> {
    let _ = QUIT.set(quit);
    let mut outputs = Vec::new();
    let mut problem = None;

    match open_console() {
        Ok(console) => outputs.push(Output {
            writer: Box::new(console),
            color: true,
        }),
        Err(e) => problem = Some(format!("Could not open the debug terminal: {e}")),
    }
    if let Some(path) = log_file {
        match File::create(path) {
            Ok(file) => outputs.push(Output {
                writer: Box::new(file),
                color: false,
            }),
            Err(e) => problem = Some(format!("Could not create {}: {e}", path.display())),
        }
    }

    if !outputs.is_empty() {
        observe::install(Box::new(BackgroundWriter::new(outputs, BANNER.to_owned())));
    }
    problem
}
