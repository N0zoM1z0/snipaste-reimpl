//! Text shaping is platform work (fonts, fallback, bidi). The renderer asks
//! a [`TextShaper`] for an 8-bit coverage mask of a laid-out text block.

use crate::item::FontSpec;

/// Coverage of a laid-out text block; (0, 0) is the block's top-left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMask {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

pub trait TextShaper {
    /// Lays out `text` (lines separated by `\n`) and rasterizes it.
    fn rasterize(&self, text: &str, font: &FontSpec) -> TextMask;

    /// [`TextShaper::rasterize`] for text drawn in `color`: shapers may
    /// tune the coverage to the text's polarity (dark on light or light
    /// on dark).
    fn rasterize_colored(&self, text: &str, font: &FontSpec, color: sp_core::Rgba) -> TextMask {
        let _ = color;
        self.rasterize(text, font)
    }

    /// Whether a font family is installed (font fallback in rich text).
    fn has_family(&self, family: &str) -> bool {
        let _ = family;
        true
    }

    /// The size [`TextShaper::rasterize`] would produce (layout).
    fn measure(&self, text: &str, font: &FontSpec) -> (f32, f32) {
        let m = self.rasterize(text, font);
        (m.width as f32, m.height as f32)
    }
}

/// A deterministic stand-in used in tests and when no shaper is available:
/// every character is a hollow box of 0.6 em × 1 em, lines 1.3 em apart.
pub struct BoxShaper;

impl TextShaper for BoxShaper {
    fn measure(&self, text: &str, font: &FontSpec) -> (f32, f32) {
        let em = font.size.max(1.0);
        let (cw, lh) = ((em * 0.6).round(), (em * 1.3).round());
        let lines: Vec<&str> = text.split('\n').collect();
        let cols = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
        (cols * cw, lines.len() as f32 * lh)
    }

    fn rasterize(&self, text: &str, font: &FontSpec) -> TextMask {
        let em = font.size.max(1.0);
        let (cw, ch, lh) = ((em * 0.6).round() as u32, em.round() as u32, (em * 1.3).round() as u32);
        let lines: Vec<&str> = text.split('\n').collect();
        let cols = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u32;
        let (w, h) = (cols * cw, lines.len() as u32 * lh);
        let mut data = vec![0u8; (w * h) as usize];
        let stroke = if font.bold { 2 } else { 1 };
        for (row, line) in lines.iter().enumerate() {
            for (col, c) in line.chars().enumerate() {
                if c.is_whitespace() {
                    continue;
                }
                let (x0, y0) = (col as u32 * cw + 1, row as u32 * lh + 1);
                for y in y0..(y0 + ch).min(h) {
                    for x in x0..(x0 + cw - 2).min(w) {
                        let edge = x < x0 + stroke || x + stroke >= x0 + cw - 2 || y < y0 + stroke || y + stroke >= y0 + ch;
                        if edge {
                            data[(y * w + x) as usize] = 255;
                        }
                    }
                }
            }
        }
        TextMask { width: w, height: h, data }
    }
}
