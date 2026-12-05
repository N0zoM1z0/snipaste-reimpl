//! Key chords encoded like Qt key combinations, which is how the reference
//! stores hotkeys in `config.ini`: `modifiers | key`, with Qt's modifier bits
//! and `Qt::Key` codes (Latin-1 upper case for printable keys,
//! `0x0100_00xx` for special keys).

use std::fmt;

/// Modifier bits (Qt values).
pub mod modifier {
    pub const SHIFT: u32 = 0x0200_0000;
    pub const CTRL: u32 = 0x0400_0000;
    pub const ALT: u32 = 0x0800_0000;
    /// Win on Windows, Cmd on macOS.
    pub const META: u32 = 0x1000_0000;
    pub const KEYPAD: u32 = 0x2000_0000;
    pub const MASK: u32 = SHIFT | CTRL | ALT | META | KEYPAD;
}

/// One key with modifiers, e.g. Ctrl+Alt+A.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub modifiers: u32,
    pub key: u32,
}

/// Names of special keys (Qt::Key codes), as the reference displays them.
const SPECIAL: &[(u32, &str)] = &[
    (0x0100_0000, "Esc"),
    (0x0100_0001, "Tab"),
    (0x0100_0002, "Backtab"),
    (0x0100_0003, "Backspace"),
    (0x0100_0004, "Return"),
    (0x0100_0005, "Enter"),
    (0x0100_0006, "Ins"),
    (0x0100_0007, "Del"),
    (0x0100_0008, "Pause"),
    (0x0100_0009, "Print"),
    (0x0100_000A, "SysReq"),
    (0x0100_000B, "Clear"),
    (0x0100_0010, "Home"),
    (0x0100_0011, "End"),
    (0x0100_0012, "Left"),
    (0x0100_0013, "Up"),
    (0x0100_0014, "Right"),
    (0x0100_0015, "Down"),
    (0x0100_0016, "PgUp"),
    (0x0100_0017, "PgDown"),
    (0x0100_0020, "Shift"),
    (0x0100_0021, "Ctrl"),
    (0x0100_0022, "Win"),
    (0x0100_0023, "Alt"),
    (0x0100_0024, "CapsLock"),
    (0x0100_0025, "NumLock"),
    (0x0100_0026, "ScrollLock"),
    (0x0100_0055, "Menu"),
    (0x0100_0058, "Help"),
    (0x20, "Space"),
];

/// Accepted alternative spellings when parsing.
const ALIASES: &[(&str, u32)] = &[
    ("escape", 0x0100_0000),
    ("ins", 0x0100_0006),
    ("insert", 0x0100_0006),
    ("del", 0x0100_0007),
    ("delete", 0x0100_0007),
    ("prtsc", 0x0100_0009),
    ("printscreen", 0x0100_0009),
    ("pageup", 0x0100_0016),
    ("pagedown", 0x0100_0017),
    ("pgdn", 0x0100_0017),
];

const F1: u32 = 0x0100_0030;
const F35: u32 = 0x0100_0052;

impl KeyChord {
    pub const fn new(modifiers: u32, key: u32) -> Self {
        Self { modifiers: modifiers & modifier::MASK, key }
    }

    /// Splits a Qt key combination integer.
    pub const fn from_qt(code: u32) -> Self {
        Self { modifiers: code & modifier::MASK, key: code & !modifier::MASK }
    }

    pub const fn to_qt(self) -> u32 {
        self.modifiers | self.key
    }

    /// Function key `n` (1–35).
    pub const fn f(n: u32) -> u32 {
        F1 + n - 1
    }

    pub fn has(self, m: u32) -> bool {
        self.modifiers & m == m
    }

    /// Parses `Ctrl+Alt+A`, `Shift+F3`, `Win+Shift+S`, `Ctrl++` (case-insensitive).
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut modifiers = 0;
        let mut rest = text;
        loop {
            let Some(pos) = rest.find('+') else { break };
            if pos == 0 {
                break; // "+" key itself
            }
            let m = match rest[..pos].trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifier::CTRL,
                "alt" => modifier::ALT,
                "shift" => modifier::SHIFT,
                "win" | "meta" | "cmd" | "super" => modifier::META,
                "num" => modifier::KEYPAD,
                _ => break,
            };
            modifiers |= m;
            rest = &rest[pos + 1..];
        }
        let key = parse_key(rest.trim())?;
        Some(Self::new(modifiers, key))
    }
}

fn parse_key(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    if let Some(&(code, _)) = SPECIAL.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)) {
        return Some(code);
    }
    if let Some(&(_, code)) = ALIASES.iter().find(|(n, _)| *n == lower) {
        return Some(code);
    }
    if let Some(n) = lower.strip_prefix('f').and_then(|d| d.parse::<u32>().ok()) {
        if (1..=35).contains(&n) {
            return Some(KeyChord::f(n));
        }
    }
    let mut chars = name.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    // Printable keys use the upper-case Latin-1 / Unicode code point.
    let up = c.to_uppercase().next()?;
    Some(up as u32)
}

impl fmt::Display for KeyChord {
    /// Portable text in Qt's modifier order, with the Win key named "Win".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bit, name) in [
            (modifier::CTRL, "Ctrl+"),
            (modifier::ALT, "Alt+"),
            (modifier::SHIFT, "Shift+"),
            (modifier::META, "Win+"),
            (modifier::KEYPAD, "Num+"),
        ] {
            if self.modifiers & bit != 0 {
                f.write_str(name)?;
            }
        }
        if let Some((_, n)) = SPECIAL.iter().find(|(c, _)| *c == self.key) {
            return f.write_str(n);
        }
        if (F1..=F35).contains(&self.key) {
            return write!(f, "F{}", self.key - F1 + 1);
        }
        match char::from_u32(self.key) {
            Some(c) if !c.is_control() => write!(f, "{c}"),
            _ => write!(f, "0x{:x}", self.key),
        }
    }
}

/// Parses a hotkey setting value: comma-separated Qt key combination
/// integers (`"201326657, 201326657"`). Zero entries mean "unset" and are
/// dropped; malformed entries make the whole value invalid.
pub fn parse_hotkey_setting(value: &str) -> Option<Vec<KeyChord>> {
    let mut out = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let code: i64 = part.parse().ok()?;
        let code = u32::try_from(code).ok()?;
        if code != 0 {
            out.push(KeyChord::from_qt(code));
        }
    }
    Some(out)
}

/// Formats hotkeys the way the reference writes them.
pub fn format_hotkey_setting(keys: &[KeyChord]) -> String {
    keys.iter().map(|k| k.to_qt().to_string()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qt_codes() {
        let k = KeyChord::from_qt(201_326_657);
        assert_eq!(k, KeyChord::new(modifier::CTRL | modifier::ALT, 'A' as u32));
        assert_eq!(k.to_string(), "Ctrl+Alt+A");
        assert_eq!(KeyChord::new(0, KeyChord::f(1)).to_qt(), 0x0100_0030);
        assert_eq!(KeyChord::parse("shift+f3").unwrap().to_string(), "Shift+F3");
        assert_eq!(KeyChord::parse("Win+Shift+S").unwrap().to_string(), "Shift+Win+S");
        assert_eq!(KeyChord::parse("Ctrl++").unwrap(), KeyChord::new(modifier::CTRL, '+' as u32));
        assert_eq!(KeyChord::parse("PrtSc").unwrap().to_string(), "Print");
        assert_eq!(KeyChord::parse("Ctrl+`").unwrap().to_qt(), modifier::CTRL | 0x60);
        assert_eq!(KeyChord::parse("Ctrl+Bogus"), None);
        assert_eq!(KeyChord::parse(""), None);
    }

    #[test]
    fn hotkey_settings() {
        let keys = parse_hotkey_setting("201326657, 201326657").unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(format_hotkey_setting(&keys), "201326657, 201326657");
        assert_eq!(parse_hotkey_setting("").unwrap(), vec![]);
        assert_eq!(parse_hotkey_setting("0").unwrap(), vec![]);
        assert_eq!(parse_hotkey_setting("abc"), None);
    }
}
