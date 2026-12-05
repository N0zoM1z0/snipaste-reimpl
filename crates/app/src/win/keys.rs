//! Key translation: Qt key combinations (config) → RegisterHotKey, and
//! virtual keys → snipping-window keys.

use sp_core::KeyChord;
use sp_core::keys::modifier;
use sp_snip::{Key, Mods};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VkKeyScanW};

/// Modifiers and virtual key for a Qt key combination.
pub fn hotkey(k: KeyChord) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut m = MOD_NOREPEAT;
    if k.has(modifier::CTRL) {
        m |= MOD_CONTROL;
    }
    if k.has(modifier::ALT) {
        m |= MOD_ALT;
    }
    if k.has(modifier::SHIFT) {
        m |= MOD_SHIFT;
    }
    if k.has(modifier::META) {
        m |= MOD_WIN;
    }
    let vk = match k.key {
        c @ 0x30..=0x39 | c @ 0x41..=0x5A => c,
        0x20 => 0x20,
        c @ 0x0100_0030..=0x0100_0047 => 0x70 + (c - 0x0100_0030),
        0x0100_0000 => 0x1B,
        0x0100_0001 => 0x09,
        0x0100_0003 => 0x08,
        0x0100_0004 | 0x0100_0005 => 0x0D,
        0x0100_0006 => 0x2D,
        0x0100_0007 => 0x2E,
        0x0100_0008 => 0x13,
        0x0100_0009 => 0x2C,
        0x0100_0010 => 0x24,
        0x0100_0011 => 0x23,
        0x0100_0012 => 0x25,
        0x0100_0013 => 0x26,
        0x0100_0014 => 0x27,
        0x0100_0015 => 0x28,
        0x0100_0016 => 0x21,
        0x0100_0017 => 0x22,
        c if c < 0x10000 => {
            let r = unsafe { VkKeyScanW(c as u16) };
            if r == -1 {
                return None;
            }
            (r as u16 & 0xFF) as u32
        }
        _ => return None,
    };
    Some((m, vk))
}

pub fn down(vk: i32) -> bool {
    unsafe { GetKeyState(vk) as u16 & 0x8000 != 0 }
}

pub fn mods() -> Mods {
    Mods { shift: down(0x10), ctrl: down(0x11), alt: down(0x12), win: down(0x5B) || down(0x5C) }
}

/// A virtual key as a snipping-window key.
pub fn key(vk: u32) -> Option<Key> {
    Some(match vk {
        0x1B => Key::Esc,
        0x0D => Key::Enter,
        0x09 => Key::Tab,
        0x20 => Key::Space,
        0x08 => Key::Backspace,
        0x2E => Key::Delete,
        0x2D => Key::Insert,
        0x25 => Key::Left,
        0x27 => Key::Right,
        0x26 => Key::Up,
        0x28 => Key::Down,
        0x10 | 0xA0 | 0xA1 => Key::Shift,
        0x11 | 0xA2 | 0xA3 => Key::Ctrl,
        0x12 | 0xA4 | 0xA5 => Key::Alt,
        v @ 0x70..=0x87 => Key::F((v - 0x6F) as u8),
        v @ (0x30..=0x39) => Key::Char(char::from(v as u8)),
        v @ (0x41..=0x5A) => Key::Char(char::from(v as u8).to_ascii_lowercase()),
        0xBC => Key::Char(','),
        0xBE => Key::Char('.'),
        0xDB => Key::Char('['),
        0xDD => Key::Char(']'),
        0xC0 => Key::Char('`'),
        0xBB => Key::Char('='),
        0xBD => Key::Char('-'),
        _ => return None,
    })
}
