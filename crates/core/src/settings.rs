//! User settings. Stored encrypted, so someone with write access to the file
//! cannot quietly turn off auto-lock.

/// All durations are in seconds; 0 means off/never.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How long a decrypted password stays cached after a copy. 0 decrypts on
    /// every press.
    pub plaintext_cache_secs: u32,
    /// Lock after this long without interacting with the app. 0 is never.
    pub auto_lock_secs: u32,
    /// Empty the clipboard this long after a copy. 0 is never.
    pub clipboard_clear_secs: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            plaintext_cache_secs: 5,
            auto_lock_secs: 300,
            clipboard_clear_secs: 30,
        }
    }
}

/// Which colours to use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// What the main window's X button does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloseAction {
    #[default]
    Tray,
    Quit,
}

/// Preferences that must apply before unlocking: the lock screen has a theme, and
/// X works while locked. Unlike [`Settings`] they are therefore not encrypted.
/// They reveal nothing about the vault's contents, and tampering with them can
/// change only how the app looks and how X behaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiPrefs {
    pub theme: ThemeChoice,
    pub close_action: CloseAction,
    /// One line for each row of the lists.
    pub compact: bool,
}

impl UiPrefs {
    pub(crate) fn encode(&self) -> [u8; 3] {
        let theme = match self.theme {
            ThemeChoice::System => 0,
            ThemeChoice::Light => 1,
            ThemeChoice::Dark => 2,
        };
        let close = match self.close_action {
            CloseAction::Tray => 0,
            CloseAction::Quit => 1,
        };
        [theme, close, u8::from(self.compact)]
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let theme = match *bytes.first()? {
            0 => ThemeChoice::System,
            1 => ThemeChoice::Light,
            2 => ThemeChoice::Dark,
            _ => return None,
        };
        let close_action = match *bytes.get(1)? {
            0 => CloseAction::Tray,
            1 => CloseAction::Quit,
            _ => return None,
        };
        Some(Self {
            theme,
            close_action,
            // Added later: missing or unknown is off, and resets nothing else.
            compact: bytes.get(2) == Some(&1),
        })
    }
}

const FORMAT: u8 = 1;
/// "Lock when Windows locks or sleeps" is a record of its own: v0.1.0 throws
/// away a longer [`Settings`] and with it every security setting.
const OS_LOCK_FORMAT: u8 = 1;

pub(crate) fn encode_os_lock(on: bool) -> [u8; 2] {
    [OS_LOCK_FORMAT, u8::from(on)]
}

/// Only a well-formed "off" turns it off.
pub(crate) fn decode_os_lock(bytes: &[u8]) -> bool {
    bytes != [OS_LOCK_FORMAT, 0]
}
const ENCODED_LEN: usize = 13;

impl Settings {
    pub(crate) fn encode(&self) -> [u8; ENCODED_LEN] {
        let mut out = [0u8; ENCODED_LEN];
        out[0] = FORMAT;
        out[1..5].copy_from_slice(&self.plaintext_cache_secs.to_le_bytes());
        out[5..9].copy_from_slice(&self.auto_lock_secs.to_le_bytes());
        out[9..13].copy_from_slice(&self.clipboard_clear_secs.to_le_bytes());
        out
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != ENCODED_LEN || bytes[0] != FORMAT {
            return None;
        }
        let field = |at: usize| Some(u32::from_le_bytes(bytes[at..at + 4].try_into().ok()?));
        Some(Self {
            plaintext_cache_secs: field(1)?,
            auto_lock_secs: field(5)?,
            clipboard_clear_secs: field(9)?,
        })
    }

    /// When the vault should lock, given the last interaction (milliseconds on
    /// any monotonic clock). `None` means it never should.
    pub fn auto_lock_deadline(&self, last_activity_ms: u64) -> Option<u64> {
        (self.auto_lock_secs > 0)
            .then(|| last_activity_ms.saturating_add(u64::from(self.auto_lock_secs) * 1000))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_roundtrips() {
        let s = Settings {
            plaintext_cache_secs: 1,
            auto_lock_secs: 2,
            clipboard_clear_secs: 3,
        };
        assert_eq!(Settings::decode(&s.encode()), Some(s));
        assert_eq!(Settings::decode(&[1, 2, 3]), None);
    }

    #[test]
    fn ui_prefs_roundtrip_and_reject_unknown_values() {
        for theme in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
            for close_action in [CloseAction::Tray, CloseAction::Quit] {
                for compact in [false, true] {
                    let prefs = UiPrefs {
                        theme,
                        close_action,
                        compact,
                    };
                    assert_eq!(UiPrefs::decode(&prefs.encode()), Some(prefs));
                }
            }
        }
        assert_eq!(UiPrefs::decode(&[]), None);
        assert_eq!(UiPrefs::decode(&[0]), None);
        assert_eq!(UiPrefs::decode(&[9, 0]), None);
        assert_eq!(UiPrefs::decode(&[0, 9]), None);
    }

    #[test]
    fn a_missing_or_unknown_compact_byte_is_off_and_resets_nothing_else() {
        let kept = UiPrefs {
            theme: ThemeChoice::Dark,
            close_action: CloseAction::Quit,
            compact: false,
        };
        for bytes in [
            &[2, 1][..],
            &[2, 1, 0],
            &[2, 1, 2],
            &[2, 1, 255],
            &[2, 1, 7, 9],
        ] {
            assert_eq!(UiPrefs::decode(bytes), Some(kept), "{bytes:?}");
        }
        let on = UiPrefs {
            compact: true,
            ..kept
        };
        assert_eq!(UiPrefs::decode(&[2, 1, 1]), Some(on));
        assert_eq!(
            UiPrefs::decode(&[2, 1, 1, 5]),
            Some(on),
            "a later build's byte"
        );
    }

    #[test]
    fn only_a_well_formed_off_turns_os_lock_off() {
        assert!(!decode_os_lock(&encode_os_lock(false)));
        assert!(decode_os_lock(&encode_os_lock(true)));
        for bytes in [
            &[][..],
            &[1],
            &[0],
            &[1, 2],
            &[1, 255],
            &[2, 0],
            &[0, 0],
            &[1, 0, 0],
        ] {
            assert!(decode_os_lock(bytes), "{bytes:?} must mean on");
        }
    }

    #[test]
    fn never_has_no_lock_deadline() {
        let every_minute = Settings {
            auto_lock_secs: 60,
            ..Settings::default()
        };
        assert_eq!(every_minute.auto_lock_deadline(1000), Some(61_000));
        let never = Settings {
            auto_lock_secs: 0,
            ..Settings::default()
        };
        assert_eq!(never.auto_lock_deadline(1000), None);
    }
}
