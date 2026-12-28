//! The "Start with Windows" entry: what is written, and what is made of what is
//! found there. The registry itself is `crates/win/src/ui/startup.rs`.

use apocra_app::startup::{
    CommandError, MAX_COMMAND_UNITS, StartupState, command, repair, state, stored_exe,
};
use apocra_app::{Location, Options};
use std::ffi::OsString;
use std::path::PathBuf;

const EXE: &str = r"C:\Program Files\Apocra\apocra.exe";

/// Splits a command line as the Windows C runtime and Rust's `args_os` do.
fn windows_args(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut at = 0;
    let mut program = String::new();
    let mut quoted = false;
    // The program's name has no backslash escapes.
    while at < chars.len() && (quoted || chars[at] != ' ') {
        if chars[at] == '"' {
            quoted = !quoted;
        } else {
            program.push(chars[at]);
        }
        at += 1;
    }
    let mut args = vec![program];
    loop {
        while at < chars.len() && chars[at] == ' ' {
            at += 1;
        }
        if at == chars.len() {
            return args;
        }
        let mut arg = String::new();
        let mut quoted = false;
        while at < chars.len() && (quoted || chars[at] != ' ') {
            let mut slashes = 0;
            while at < chars.len() && chars[at] == '\\' {
                slashes += 1;
                at += 1;
            }
            if at < chars.len() && chars[at] == '"' {
                arg.push_str(&"\\".repeat(slashes / 2));
                if slashes % 2 == 1 {
                    arg.push('"');
                } else {
                    quoted = !quoted;
                }
                at += 1;
            } else {
                arg.push_str(&"\\".repeat(slashes));
                if at < chars.len() && (quoted || chars[at] != ' ') {
                    arg.push(chars[at]);
                    at += 1;
                }
            }
        }
        args.push(arg);
    }
}

/// A `StartupApproved` value with this first byte.
fn approval(first: u8) -> Vec<u8> {
    let mut bytes = vec![0; 12];
    bytes[0] = first;
    bytes[4] = 0x5a; // part of the time it was changed
    bytes
}

#[test]
fn the_command_is_the_quoted_exe_and_tray() {
    assert_eq!(
        command(EXE, None).unwrap(),
        r#""C:\Program Files\Apocra\apocra.exe" --tray"#
    );
}

#[test]
fn every_path_comes_back_out_of_the_command_unchanged() {
    for dir in [
        r"C:\data",
        r"C:\my data\apocra",
        r"C:\",
        r"D:\ends in one\",
        r"D:\ends in two\\",
        r"\\server\share\apocra",
        "C:\\caf\u{e9} \u{65e5}\u{672c}",
        r"C:\100% done & (copy) ^ 'x'",
    ] {
        let line = command(EXE, Some(dir)).unwrap();
        assert_eq!(
            windows_args(&line),
            [EXE, "--tray", "--data-dir", dir],
            "{line}"
        );
        assert_eq!(stored_exe(&line), Some(EXE));
    }
}

#[test]
fn the_command_passes_the_strict_option_parser() {
    let line = command(EXE, Some("/srv/my data")).unwrap();
    let args = windows_args(&line).into_iter().skip(1).map(OsString::from);
    let options = Options::parse(args, || panic!("the default was not wanted")).unwrap();
    assert!(options.start_in_tray && options.data_dir_given);
    assert!(matches!(options.location, Location::DataDir(_)));

    let line = command(EXE, None).unwrap();
    let args = windows_args(&line).into_iter().skip(1).map(OsString::from);
    let options = Options::parse(args, || PathBuf::from("default")).unwrap();
    assert!(options.start_in_tray && !options.data_dir_given);
}

#[test]
fn a_path_that_cannot_be_quoted_is_refused() {
    assert_eq!(command("C:\\a\"b.exe", None), Err(CommandError::BadPath));
    assert_eq!(
        command(EXE, Some("C:\\x\" --vault \"y")),
        Err(CommandError::BadPath)
    );
    assert_eq!(command("", None), Err(CommandError::BadPath));
    assert_eq!(command(EXE, Some("C:\\a\0b")), Err(CommandError::BadPath));
}

#[test]
fn the_limit_is_260_utf16_units() {
    assert_eq!(MAX_COMMAND_UNITS, 260);
    let fixed = r#""" --tray"#.len();
    let fits = "x".repeat(260 - fixed);
    assert_eq!(command(&fits, None).unwrap().len(), 260);
    assert_eq!(
        command(&format!("{fits}x"), None),
        Err(CommandError::TooLong)
    );
    // Two UTF-16 units each.
    let wide = "\u{1f511}".repeat((260 - fixed) / 2 + 1);
    assert_eq!(command(&wide, None), Err(CommandError::TooLong));
    assert_eq!(
        command(EXE, Some(&"d".repeat(260))),
        Err(CommandError::TooLong)
    );
}

#[test]
fn the_state_table() {
    let entry = command(EXE, None).unwrap();
    let disabled = [0x01, 0x03, 0x07];
    for first in 0..=255u8 {
        let bytes = approval(first);
        let expected = if disabled.contains(&first) {
            StartupState::DisabledInWindows
        } else {
            StartupState::On
        };
        assert_eq!(state(Some(&entry), Some(&bytes)), expected, "{first:#x}");
        assert_eq!(state(None, Some(&bytes)), StartupState::Off, "{first:#x}");
    }
    for unknown in [
        &[][..],
        &[3],
        &[3, 0, 0, 0],
        &[3; 13],
        &[3, 9, 9, 9, 0, 0, 0, 0, 0, 0, 0, 0],
    ] {
        assert_eq!(
            state(Some(&entry), Some(unknown)),
            StartupState::On,
            "{unknown:?}"
        );
    }
    assert_eq!(state(Some(&entry), None), StartupState::On);
    assert_eq!(state(Some("anything at all"), None), StartupState::On);
    assert_eq!(state(None, None), StartupState::Off);
}

#[test]
fn repair_only_when_enabled_and_the_stored_exe_is_missing() {
    let new = r"D:\moved\apocra.exe";
    let old = command(EXE, None).unwrap();
    let missing = |_: &str| true;
    let present = |_: &str| false;
    let enabled = approval(2);
    let disabled = approval(3);
    let fixed = command(new, None).unwrap();

    assert_eq!(repair(Some(&old), None, new, missing), Some(fixed.clone()));
    assert_eq!(
        repair(Some(&old), Some(&enabled), new, missing),
        Some(fixed)
    );
    assert_eq!(
        repair(Some(&old), None, new, present),
        None,
        "not taken over"
    );
    assert_eq!(repair(Some(&old), Some(&disabled), new, missing), None);
    assert_eq!(repair(None, None, new, missing), None);
    assert_eq!(
        repair(Some(&old), None, EXE, missing),
        None,
        "nothing to change"
    );
    for unreadable in [
        "",
        "\"",
        "\"\" --tray",
        r"C:\apocra.exe --tray",
        r#""C:\never closed"#,
        r#""C:\Program"" Files\Apocra\apocra.exe" --tray"#,
        r#""C:\Program Files"\Apocra\apocra.exe --tray"#,
    ] {
        assert_eq!(
            repair(Some(unreadable), None, new, missing),
            None,
            "{unreadable}"
        );
    }
}

#[test]
fn repair_asks_about_the_stored_exe_and_keeps_its_arguments() {
    let new = r"D:\moved\apocra.exe";
    let old = command(EXE, Some(r"E:\their data\")).unwrap();
    let fixed = repair(Some(&old), None, new, |path| {
        assert_eq!(path, EXE);
        true
    });
    // A copy run with another data folder must not redirect the entry.
    assert_eq!(fixed, Some(command(new, Some(r"E:\their data\")).unwrap()));
}

#[test]
fn repair_never_writes_a_command_windows_would_cut_short() {
    let old = command(EXE, None).unwrap();
    let long = format!(r"D:\{}\apocra.exe", "x".repeat(260));
    assert_eq!(repair(Some(&old), None, &long, |_| true), None);
}

#[test]
fn only_a_plain_drive_path_can_be_repaired() {
    let new = r"D:\moved\apocra.exe";
    for stored in [
        r"%LOCALAPPDATA%\Apocra\apocra.exe",
        r"C:\%DIR%\apocra.exe",
        r"\\server\share\apocra.exe",
        r"\\?\C:\apocra.exe",
        r"apocra.exe",
        r"..\apocra.exe",
        r"C:apocra.exe",
        r"\apocra.exe",
        "\u{e9}:\\apocra.exe",
    ] {
        let entry = format!("\"{stored}\" --tray");
        let fixed = repair(Some(&entry), None, new, |path| {
            panic!("{path} must not even be looked up")
        });
        assert_eq!(fixed, None, "{stored}");
    }
}
