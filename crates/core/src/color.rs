//! Colors with straight (non-premultiplied) alpha, as users see and type them.

use std::fmt;

/// An 8-bit RGBA color with straight alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `#RGB`, `#RRGGBB` or `#AARRGGBB` (alpha first, as Qt writes it).
    pub fn parse_hex(s: &str) -> Option<Self> {
        let h = s.strip_prefix('#')?;
        if !h.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        match h.len() {
            3 => {
                let e = |n: u32| ((n & 0xF) * 0x11) as u8;
                Some(Self::rgb(e(v >> 8), e(v >> 4), e(v)))
            }
            6 => Some(Self::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)),
            8 => Some(Self::rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8)),
            _ => None,
        }
    }

    /// `#RRGGBB`, upper or lower case hex digits.
    pub fn hex_rgb(self, uppercase: bool) -> String {
        if uppercase {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        }
    }
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.a == 255 {
            f.write_str(&self.hex_rgb(false))
        } else {
            write!(f, "#{:02x}{:02x}{:02x}{:02x}", self.a, self.r, self.g, self.b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        assert_eq!(Rgba::parse_hex("#ff0080"), Some(Rgba::rgb(255, 0, 128)));
        assert_eq!(Rgba::parse_hex("#F08"), Some(Rgba::rgb(255, 0, 136)));
        assert_eq!(Rgba::parse_hex("#80ff0000"), Some(Rgba::rgba(255, 0, 0, 128)));
        assert_eq!(Rgba::parse_hex("ff0000"), None);
        assert_eq!(Rgba::parse_hex("#ggg"), None);
        assert_eq!(Rgba::rgb(1, 171, 255).hex_rgb(true), "#01ABFF");
        assert_eq!(Rgba::rgba(255, 0, 0, 128).to_string(), "#80ff0000");
    }
}
