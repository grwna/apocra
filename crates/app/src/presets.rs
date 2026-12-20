//! Setting presets and conversions shared by every front end.

use latchkey::{CloseAction, ThemeChoice};

pub const CACHE_PRESETS: &[(u32, &str)] = &[
    (0, "Off (decrypt on every press)"),
    (2, "2 seconds"),
    (5, "5 seconds"),
    (10, "10 seconds"),
    (30, "30 seconds"),
    (60, "1 minute"),
];

pub const LOCK_PRESETS: &[(u32, &str)] = &[
    (60, "1 minute"),
    (300, "5 minutes"),
    (900, "15 minutes"),
    (1800, "30 minutes"),
    (3600, "1 hour"),
    (14400, "4 hours"),
    (0, "Never"),
];

pub const CLIP_PRESETS: &[(u32, &str)] = &[
    (10, "10 seconds"),
    (30, "30 seconds"),
    (60, "1 minute"),
    (120, "2 minutes"),
    (0, "Never"),
];

pub const THEME_PRESETS: &[(u32, &str)] = &[(0, "Same as Windows"), (1, "Light"), (2, "Dark")];

pub const CLOSE_PRESETS: &[(u32, &str)] = &[(0, "Send it to the tray"), (1, "Close the app")];

pub fn theme_to_id(choice: ThemeChoice) -> u32 {
    match choice {
        ThemeChoice::System => 0,
        ThemeChoice::Light => 1,
        ThemeChoice::Dark => 2,
    }
}

pub fn theme_from_id(id: u32) -> ThemeChoice {
    match id {
        1 => ThemeChoice::Light,
        2 => ThemeChoice::Dark,
        _ => ThemeChoice::System,
    }
}

pub fn close_action_to_id(action: CloseAction) -> u32 {
    match action {
        CloseAction::Tray => 0,
        CloseAction::Quit => 1,
    }
}

pub fn close_action_from_id(id: u32) -> CloseAction {
    match id {
        1 => CloseAction::Quit,
        _ => CloseAction::Tray,
    }
}

/// Returns the display label for a duration outside the built-in presets.
pub fn custom_seconds_label(secs: u32) -> String {
    format!("{secs} seconds")
}
