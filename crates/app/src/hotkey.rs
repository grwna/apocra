//! Platform-independent global popup hotkey model, validation, formatting, and
//! local file persistence (`hotkey.txt`).

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_MASK: u32 = MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN;

const MAX_FILE_BYTES: usize = 256;

/// A validated global hotkey combination using Win32 `RegisterHotKey` modifier
/// flags and virtual-key codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub modifiers: u32,
    pub vk: u32,
}

impl Hotkey {
    /// Validates and constructs a [`Hotkey`].
    ///
    /// - `F13`–`F24` are accepted with zero or more modifiers.
    /// - All other supported keys require at least one modifier.
    /// - Modifier keys, `Esc`, mouse buttons, and unsupported VKs are rejected.
    pub fn new(modifiers: u32, vk: u32) -> Option<Self> {
        if modifiers & !MOD_MASK != 0 {
            return None;
        }
        if vk == 0 || vk > 0xFE || vk == 0x1B || is_modifier_vk(vk) {
            return None;
        }
        if is_rare_function_key(vk) {
            return Some(Self { modifiers, vk });
        }
        if is_supported_modified_key(vk) && modifiers != 0 {
            return Some(Self { modifiers, vk });
        }
        None
    }
}

/// Returns whether `vk` is a modifier key (`Shift`, `Ctrl`, `Alt`, `Win`, or
/// their left/right variants).
pub fn is_modifier_vk(vk: u32) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

fn is_rare_function_key(vk: u32) -> bool {
    matches!(vk, 0x7C..=0x87)
}

fn is_supported_modified_key(vk: u32) -> bool {
    matches!(
        vk,
        // A-Z
        0x41..=0x5A
        // 0-9
        | 0x30..=0x39
        // F1-F12
        | 0x70..=0x7B
        // Space, Tab
        | 0x20 | 0x09
        // Insert, Delete, Home, End, PageUp, PageDown
        | 0x2D | 0x2E | 0x24 | 0x23 | 0x21 | 0x22
        // Arrow keys
        | 0x25..=0x28
        // Numpad
        | 0x60..=0x6F
        // OEM punctuation
        | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2
    )
}

fn key_name(vk: u32) -> Option<String> {
    let s = match vk {
        0x41..=0x5A => return Some((vk as u8 as char).to_string()),
        0x30..=0x39 => return Some((vk as u8 as char).to_string()),
        0x70..=0x87 => return Some(format!("F{}", vk - 0x6F)),
        0x20 => "Space",
        0x09 => "Tab",
        0x2D => "Insert",
        0x2E => "Delete",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x60..=0x69 => return Some(format!("Num{}", vk - 0x60)),
        0x6A => "Num*",
        0x6B => "Num+",
        0x6D => "Num-",
        0x6E => "Num.",
        0x6F => "Num/",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        0xDF | 0xE2 | 0x6C => return Some(format!("0x{vk:02X}")),
        _ => return None,
    };
    Some(s.to_owned())
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.modifiers & MOD_CONTROL != 0 {
            f.write_str("Ctrl+")?;
        }
        if self.modifiers & MOD_ALT != 0 {
            f.write_str("Alt+")?;
        }
        if self.modifiers & MOD_SHIFT != 0 {
            f.write_str("Shift+")?;
        }
        if self.modifiers & MOD_WIN != 0 {
            f.write_str("Win+")?;
        }
        let name = key_name(self.vk).unwrap_or_else(|| format!("0x{:02X}", self.vk));
        f.write_str(&name)
    }
}

/// Loads `hotkey.txt`. Missing, oversized, or corrupt files safely return
/// `None`.
pub fn load_hotkey(path: &Path) -> Option<Hotkey> {
    let text = fs::read_to_string(path).ok()?;
    if text.len() > MAX_FILE_BYTES {
        return None;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == "none" {
        return None;
    }
    let mut modifiers = None;
    let mut vk = None;
    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = line.split_once('=')?;
        match key.trim() {
            "modifiers" => modifiers = value.trim().parse::<u32>().ok(),
            "vk" => vk = value.trim().parse::<u32>().ok(),
            _ => return None,
        }
    }
    Hotkey::new(modifiers?, vk?)
}

/// Writes `hotkey.txt` atomically via a temporary file and rename.
pub fn save_hotkey(path: &Path, hotkey: Option<Hotkey>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = match hotkey {
        Some(hk) => format!("modifiers={}\nvk={}\n", hk.modifiers, hk.vk),
        None => "none\n".to_owned(),
    };
    let tmp = path.with_extension("txt.tmp");
    fs::write(&tmp, body.as_bytes())?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_rare_and_modified_hotkeys() {
        let f24_mod = Hotkey::new(MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x87).unwrap();
        assert_eq!(f24_mod.to_string(), "Ctrl+Alt+Shift+F24");

        let bare_f24 = Hotkey::new(0, 0x87).unwrap();
        assert_eq!(bare_f24.to_string(), "F24");

        let bare_f13 = Hotkey::new(0, 0x7C).unwrap();
        assert_eq!(bare_f13.to_string(), "F13");

        let ctrl_alt_p = Hotkey::new(MOD_CONTROL | MOD_ALT, b'P' as u32).unwrap();
        assert_eq!(ctrl_alt_p.to_string(), "Ctrl+Alt+P");

        let win_shift_space = Hotkey::new(MOD_WIN | MOD_SHIFT, 0x20).unwrap();
        assert_eq!(win_shift_space.to_string(), "Shift+Win+Space");

        let alt_num = Hotkey::new(MOD_ALT, 0x65).unwrap();
        assert_eq!(alt_num.to_string(), "Alt+Num5");

        let ctrl_oem = Hotkey::new(MOD_CONTROL, 0xC0).unwrap();
        assert_eq!(ctrl_oem.to_string(), "Ctrl+`");
    }

    #[test]
    fn rejects_invalid_hotkeys() {
        // Bare non-rare keys.
        assert_eq!(Hotkey::new(0, b'A' as u32), None);
        assert_eq!(Hotkey::new(0, 0x70), None); // F1
        assert_eq!(Hotkey::new(0, 0x20), None); // Space

        // Lone modifier keys.
        for vk in [
            0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5,
        ] {
            assert!(is_modifier_vk(vk));
            assert_eq!(Hotkey::new(MOD_CONTROL, vk), None);
        }

        // Escape rejected unconditionally.
        assert_eq!(Hotkey::new(0, 0x1B), None);
        assert_eq!(Hotkey::new(MOD_CONTROL | MOD_ALT, 0x1B), None);

        // Out-of-range modifiers or VKs.
        assert_eq!(Hotkey::new(0x10, 0x87), None);
        assert_eq!(Hotkey::new(MOD_CONTROL, 0), None);
        assert_eq!(Hotkey::new(MOD_CONTROL, 0xFF), None);

        // Unsupported VKs (mouse button, lock key).
        assert_eq!(Hotkey::new(MOD_CONTROL, 0x01), None);
        assert_eq!(Hotkey::new(MOD_CONTROL, 0x14), None);
    }

    #[test]
    fn persistence_round_trip_and_fallbacks() {
        let dir = std::env::temp_dir().join(format!("apocra-hotkey-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("hotkey.txt");

        assert_eq!(load_hotkey(&path), None);

        let hk = Hotkey::new(MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x87).unwrap();
        save_hotkey(&path, Some(hk)).unwrap();
        assert_eq!(load_hotkey(&path), Some(hk));

        save_hotkey(&path, None).unwrap();
        assert_eq!(load_hotkey(&path), None);

        fs::write(&path, "garbled\n").unwrap();
        assert_eq!(load_hotkey(&path), None);

        fs::write(&path, "modifiers=99\nvk=135\n").unwrap();
        assert_eq!(load_hotkey(&path), None);

        fs::write(&path, " ".repeat(MAX_FILE_BYTES + 1)).unwrap();
        assert_eq!(load_hotkey(&path), None);

        let _ = fs::remove_dir_all(&dir);
    }
}
