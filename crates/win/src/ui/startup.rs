//! Reads and writes the "Start with Windows" registry entry. The rules are
//! `apocra_app::startup`. The registry is the only record of the setting.

use super::kit::wide;
use apocra::observe::{self, Event};
use apocra_app::startup::{self as rules, CommandError, StartupState, VALUE_NAME};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, GetLastError, HWND,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_NOEXPAND, RRF_RT_REG_BINARY,
    RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows records turning an entry off. Undocumented, so never written.
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const WINDOWS_STARTUP_PAGE: &str = "ms-settings:startupapps";

const ERR_WRITE: &str = "Windows did not save the change.";
const ERR_OPEN: &str = "Open Settings, then Apps, then Startup in Windows.";

fn read(key: &str, flags: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let (key, name) = (wide(key), wide(VALUE_NAME));
    let mut size = 0u32;
    // SAFETY: NUL-terminated strings that outlive the calls, and a buffer of
    // `size` bytes.
    unsafe {
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            null_mut(),
            null_mut(),
            &mut size,
        );
        if status != ERROR_SUCCESS {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            null_mut(),
            bytes.as_mut_ptr().cast(),
            &mut size,
        );
        if status != ERROR_SUCCESS {
            return None;
        }
        bytes.truncate(size as usize);
        Some(bytes)
    }
}

fn stored_command() -> Option<String> {
    let bytes = read(RUN_KEY, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND)?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

fn approval() -> Option<Vec<u8>> {
    read(APPROVED_KEY, RRF_RT_REG_BINARY)
}

fn write(command: &str) -> bool {
    let (key, name, data) = (wide(RUN_KEY), wide(VALUE_NAME), wide(command));
    // SAFETY: NUL-terminated strings that outlive the call, and their length in bytes.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        ) == ERROR_SUCCESS
    }
}

fn remove() -> bool {
    let (key, name) = (wide(RUN_KEY), wide(VALUE_NAME));
    // SAFETY: NUL-terminated strings that outlive the call.
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
    status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND
}

/// Whether `path`, a plain drive path, is definitely gone. Only a fixed drive
/// that is there can say so: a share or removable drive may just be away, and
/// asking a share could stall the start at sign-in. `Path::try_exists` won't
/// do, as it also says "no" for those.
fn is_missing(path: &str) -> bool {
    let Some(root) = path.get(..3) else {
        return false;
    };
    let (root, path) = (wide(root), wide(path));
    // SAFETY: NUL-terminated strings that outlive the calls.
    unsafe {
        GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED
            && GetFileAttributesW(root.as_ptr()) != INVALID_FILE_ATTRIBUTES
            && GetFileAttributesW(path.as_ptr()) == INVALID_FILE_ATTRIBUTES
            && matches!(GetLastError(), ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
    }
}

fn report(state: &'static str) {
    observe::emit(|| Event::StartupEntry { state });
}

pub fn state() -> StartupState {
    rules::state(stored_command().as_deref(), approval().as_deref())
}

/// This exe, as text that can go in the registry.
fn this_exe() -> Option<String> {
    std::env::current_exe().ok()?.to_str().map(str::to_owned)
}

/// The entry as this process would write it. There is none under `--vault`.
pub struct Entry {
    /// Given with `--data-dir`, so to be given again at sign-in.
    data_dir: Option<PathBuf>,
}

impl Entry {
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self { data_dir }
    }

    fn command(&self) -> Result<String, CommandError> {
        let exe = this_exe().ok_or(CommandError::BadPath)?;
        let dir = match &self.data_dir {
            Some(path) => Some(path.to_str().ok_or(CommandError::BadPath)?),
            None => None,
        };
        rules::command(&exe, dir)
    }

    pub fn turn_on(&self) -> Result<(), &'static str> {
        let command = self.command().map_err(CommandError::message)?;
        if !write(&command) {
            observe::emit(|| Event::Failed {
                during: "writing the startup entry",
                error: ERR_WRITE,
            });
            return Err(ERR_WRITE);
        }
        report("on");
        Ok(())
    }

    pub fn turn_off(&self) -> Result<(), &'static str> {
        if !remove() {
            observe::emit(|| Event::Failed {
                during: "removing the startup entry",
                error: ERR_WRITE,
            });
            return Err(ERR_WRITE);
        }
        report("off");
        Ok(())
    }

    /// At launch: points an entry whose exe is gone at this one.
    pub fn repair(&self) {
        let Some(exe) = this_exe() else {
            return;
        };
        let command = rules::repair(
            stored_command().as_deref(),
            approval().as_deref(),
            &exe,
            is_missing,
        );
        if let Some(command) = command {
            report(if write(&command) {
                "repaired, the exe had moved"
            } else {
                "repair FAILED"
            });
        }
    }
}

/// Opens Windows' own list of startup apps.
pub fn open_windows_settings(owner: HWND) -> Result<(), &'static str> {
    // SAFETY: fixed, NUL-terminated strings.
    let result = unsafe {
        ShellExecuteW(
            owner,
            wide("open").as_ptr(),
            wide(WINDOWS_STARTUP_PAGE).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    // The documented test for success.
    if result as usize > 32 {
        Ok(())
    } else {
        Err(ERR_OPEN)
    }
}

#[cfg(test)]
mod tests {
    use super::rules;
    use super::wide;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

    #[test]
    fn only_a_file_gone_from_a_drive_that_is_there_is_missing() {
        let exe = std::env::current_exe().unwrap();
        let exe = exe.to_str().unwrap();
        assert!(!super::is_missing(exe));
        assert!(super::is_missing(&format!(r"{exe}.gone")));
        assert!(super::is_missing(&format!(
            r"{}no such folder\apocra.exe",
            &exe[..3]
        )));
        assert!(!super::is_missing(r"Q:\unmounted\apocra.exe"));
    }

    #[test]
    fn windows_itself_reads_the_command_back_unchanged() {
        let exe = r"C:\Program Files\Apocra\apocra.exe";
        for dir in [
            r"C:\",
            r"D:\my data\",
            r"D:\two\\",
            r"\\server\share",
            r"C:\100% & ^",
        ] {
            let line = wide(&rules::command(exe, Some(dir)).unwrap());
            let mut count = 0;
            // SAFETY: `line` is NUL-terminated. The array holds `count` strings
            // and is freed once, after they are read.
            let args: Vec<String> = unsafe {
                let argv = CommandLineToArgvW(line.as_ptr(), &mut count);
                assert!(!argv.is_null());
                let args = (0..count as usize)
                    .map(|i| {
                        let arg = *argv.add(i);
                        let len = (0..).take_while(|&n| *arg.add(n) != 0).count();
                        String::from_utf16_lossy(std::slice::from_raw_parts(arg, len))
                    })
                    .collect();
                LocalFree(argv.cast());
                args
            };
            assert_eq!(args, [exe, "--tray", "--data-dir", dir]);
        }
    }
}
