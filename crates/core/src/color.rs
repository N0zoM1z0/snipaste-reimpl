//! Colors with straight (non-premultiplied) alpha, as users see and type them,
//! and the value formats of the color picker.
//!
//! The picker formats follow the reference: HSV and HSL use Qt's
//! quantisation (16-bit channels, hue in hundredths of a degree) before the
//! values are rounded to integers; S, V, L and I range over 0–100; the hue of
//! achromatic colors is 0.

use std::fmt;

/// An 8-bit RGBA color with straight alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// The value formats offered by the color picker, in the reference's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorFormat {
    /// `237, 28, 36`
    Rgb,
    /// `0.93, 0.11, 0.14`
    RgbF,
    /// `358, 88, 93`
    Hsv,
    /// `358, 85, 52`
    Hsl,
    /// `358, 72, 39`
    Hsi,
    /// `#ED1C24`
    Hex,
    /// `ED1C24`
    HexNoHash,
}

impl ColorFormat {
    pub const ALL: [ColorFormat; 7] = [
        ColorFormat::Rgb,
        ColorFormat::RgbF,
        ColorFormat::Hsv,
        ColorFormat::Hsl,
        ColorFormat::Hsi,
        ColorFormat::Hex,
        ColorFormat::HexNoHash,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ColorFormat::Rgb => "RGB",
            ColorFormat::RgbF => "RGB",
            ColorFormat::Hsv => "HSV",
            ColorFormat::Hsl => "HSL",
            ColorFormat::Hsi => "HSI",
            ColorFormat::Hex | ColorFormat::HexNoHash => "HEX",
        }
    }
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::rgb(0, 0, 0);
    pub const WHITE: Rgba = Rgba::rgb(255, 255, 255);
    pub const TRANSPARENT: Rgba = Rgba::rgba(0, 0, 0, 0);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[allow(clippy::self_named_constructors)]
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

    /// Parses a color as the paste function accepts it from the clipboard:
    /// `#hex`, three integers 0–255 or three numbers 0–1 (separated by
    /// commas and/or whitespace, optionally in parentheses or after `rgb`).
    pub fn parse_loose(s: &str) -> Option<Self> {
        let t = s.trim();
        if t.starts_with('#') {
            return Self::parse_hex(t);
        }
        let t = t.strip_prefix("rgb").or_else(|| t.strip_prefix("RGB")).unwrap_or(t);
        let t = t.trim().trim_start_matches('(').trim_end_matches(')');
        let parts: Vec<&str> = t.split([',', ' ', '\t', ';']).filter(|p| !p.is_empty()).collect();
        if parts.len() != 3 {
            return None;
        }
        if parts.iter().all(|p| p.bytes().all(|c| c.is_ascii_digit())) {
            let v: Vec<u32> = parts.iter().map(|p| p.parse().ok()).collect::<Option<_>>()?;
            if v.iter().all(|&x| x <= 255) {
                return Some(Self::rgb(v[0] as u8, v[1] as u8, v[2] as u8));
            }
            return None;
        }
        let f: Vec<f64> = parts.iter().map(|p| p.parse().ok()).collect::<Option<_>>()?;
        if f.iter().all(|&x| (0.0..=1.0).contains(&x)) {
            let c = |x: f64| (x * 255.0).round() as u8;
            return Some(Self::rgb(c(f[0]), c(f[1]), c(f[2])));
        }
        None
    }

    /// `#RRGGBB`, upper or lower case hex digits.
    pub fn hex_rgb(self, uppercase: bool) -> String {
        if uppercase {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        }
    }

    /// Hue (0–359, 0 for gray), saturation and value (0–100).
    pub fn hsv(self) -> [i32; 3] {
        let q = QtHsx::from_rgb(self, Model::Hsv);
        [q.hue_degrees(), percent(q.sat), percent(q.third)]
    }

    /// Hue (0–359, 0 for gray), saturation and lightness (0–100).
    pub fn hsl(self) -> [i32; 3] {
        let q = QtHsx::from_rgb(self, Model::Hsl);
        [q.hue_degrees(), percent(q.sat), percent(q.third)]
    }

    /// Hue (as HSL), saturation `1 - min/I` and intensity `(r+g+b)/3`, 0–100.
    /// Black has saturation 0 (the reference divides by zero there).
    pub fn hsi(self) -> [i32; 3] {
        let hue = QtHsx::from_rgb(self, Model::Hsl).hue_degrees();
        let (r, g, b) = (f32::from(self.r) / 255.0, f32::from(self.g) / 255.0, f32::from(self.b) / 255.0);
        let i = (r + g + b) / 3.0;
        let s = if i > 0.0 { 1.0 - r.min(g).min(b) / i } else { 0.0 };
        [hue, round_half_away(s * 100.0), round_half_away(i * 100.0)]
    }

    /// The picker text for one format.
    pub fn format(self, f: ColorFormat) -> String {
        let join = |v: [i32; 3]| format!("{}, {}, {}", v[0], v[1], v[2]);
        match f {
            ColorFormat::Rgb => format!("{}, {}, {}", self.r, self.g, self.b),
            ColorFormat::RgbF => {
                let c = |v: u8| f64::from(v) / 255.0;
                format!("{:.2}, {:.2}, {:.2}", c(self.r), c(self.g), c(self.b))
            }
            ColorFormat::Hsv => join(self.hsv()),
            ColorFormat::Hsl => join(self.hsl()),
            ColorFormat::Hsi => join(self.hsi()),
            ColorFormat::Hex => self.hex_rgb(true),
            ColorFormat::HexNoHash => self.hex_rgb(true)[1..].to_string(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Hsv,
    Hsl,
}

/// Qt's HSV/HSL representation: hue in hundredths of a degree
/// (`u16::MAX` = achromatic), saturation and value/lightness in 0..=65535.
struct QtHsx {
    hue: u16,
    sat: u16,
    third: u16,
}

impl QtHsx {
    fn from_rgb(c: Rgba, model: Model) -> Self {
        // Qt stores 8-bit channels as 16-bit (`v * 257`) and converts in f32.
        let r = f32::from(c.r) * 257.0 / 65535.0;
        let g = f32::from(c.g) * 257.0 / 65535.0;
        let b = f32::from(c.b) * 257.0 / 65535.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let third = match model {
            Model::Hsv => q_round(max * 65535.0),
            Model::Hsl => q_round((max + min) * 0.5 * 65535.0),
        };
        if delta.abs() <= 0.000_01 {
            return Self { hue: u16::MAX, sat: 0, third: third as u16 };
        }
        let sat = match model {
            Model::Hsv => delta / max,
            Model::Hsl => {
                let sum = max + min;
                if sum <= 1.0 { delta / sum } else { delta / (2.0 - sum) }
            }
        };
        let mut hue = if fuzzy_eq(r, max) {
            (g - b) / delta
        } else if fuzzy_eq(g, max) {
            2.0 + (b - r) / delta
        } else {
            4.0 + (r - g) / delta
        };
        hue *= 60.0;
        if hue < 0.0 {
            hue += 360.0;
        }
        Self { hue: q_round(hue * 100.0) as u16, sat: q_round(sat * 65535.0) as u16, third: third as u16 }
    }

    fn hue_degrees(&self) -> i32 {
        if self.hue == u16::MAX {
            return 0;
        }
        let h = round_half_away(f64::from(self.hue) / 36000.0 * 360.0);
        h.max(0)
    }
}

fn fuzzy_eq(a: f32, b: f32) -> bool {
    (a - b).abs() * 100_000.0 <= a.abs().min(b.abs())
}

fn q_round(v: f32) -> i32 {
    if v >= 0.0 { (v + 0.5) as i32 } else { (v - 0.5) as i32 }
}

fn round_half_away<T: Into<f64>>(v: T) -> i32 {
    let v: f64 = v.into();
    if v < 0.0 { (v - 0.5) as i32 } else { (v + 0.5) as i32 }
}

fn percent(v: u16) -> i32 {
    round_half_away(f64::from(v) / 65535.0 * 100.0)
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

    #[test]
    fn loose_parsing() {
        assert_eq!(Rgba::parse_loose(" 237, 28, 36 "), Some(Rgba::rgb(237, 28, 36)));
        assert_eq!(Rgba::parse_loose("rgb(237 28 36)"), Some(Rgba::rgb(237, 28, 36)));
        assert_eq!(Rgba::parse_loose("0.5, 1, 0"), Some(Rgba::rgb(128, 255, 0)));
        assert_eq!(Rgba::parse_loose("#ED1C24"), Some(Rgba::rgb(237, 28, 36)));
        assert_eq!(Rgba::parse_loose("256, 0, 0"), None);
        assert_eq!(Rgba::parse_loose("1, 2"), None);
        assert_eq!(Rgba::parse_loose("hello world foo"), None);
    }

    #[test]
    fn picker_formats() {
        let red = Rgba::rgb(237, 28, 36);
        let all: Vec<String> = ColorFormat::ALL.iter().map(|&f| red.format(f)).collect();
        assert_eq!(all, ["237, 28, 36", "0.93, 0.11, 0.14", "358, 88, 93", "358, 85, 52", "358, 72, 39", "#ED1C24", "ED1C24"]);
        // Achromatic colors have hue 0, black has HSI saturation 0.
        assert_eq!(Rgba::rgb(128, 128, 128).hsv(), [0, 0, 50]);
        assert_eq!(Rgba::BLACK.hsi(), [0, 0, 0]);
        assert_eq!(Rgba::WHITE.hsl(), [0, 0, 100]);
        // Primary hues.
        assert_eq!(Rgba::rgb(0, 255, 0).hsv(), [120, 100, 100]);
        assert_eq!(Rgba::rgb(0, 0, 255).hsl(), [240, 100, 50]);
        assert_eq!(Rgba::rgb(255, 255, 0).hsi(), [60, 100, 67]);
    }
}
