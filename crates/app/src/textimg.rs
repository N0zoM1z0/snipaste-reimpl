//! Text → image for pasting text and HTML (font, colors and margin from
//! `Paste/text_*`).

use sp_core::Rgba;
use sp_image::{Image, Order};
use sp_paint::FontSpec;
use sp_paint::text::TextShaper;

use crate::config::Config;

/// Font, colors and margin for pasted text (`Paste/text_*`).
pub struct TextLook {
    pub font: FontSpec,
    pub fg: Rgba,
    pub bg: Rgba,
    pub margin: u32,
}

/// The look at display scale `scale` (device pixels per logical pixel):
/// sizes from the settings are logical (points at 96 DPI).
pub fn look(cfg: &Config, scale: f32) -> TextLook {
    let s = &cfg.settings;
    let fg = s.color("Paste/text_color", Rgba::BLACK);
    let bg = s.color("Paste/text_backgroud_color", Rgba::WHITE);
    let margin = (s.int("Paste/text_margin", 10).clamp(0, 200) as f32 * scale).round() as u32;
    let family = s.string("Paste/text_font", "");
    // QFont::toString(): "Family,pointSize,…"; take family and size.
    let mut parts = family.split(',');
    let fam = parts.next().unwrap_or("").to_string();
    // Default 10.5 pt (14 px at 96 DPI).
    let size = parts.next().and_then(|p| p.parse::<f32>().ok()).map_or(14.0, |pt| pt * 96.0 / 72.0) * scale;
    TextLook { font: FontSpec { family: fam, size, ..Default::default() }, fg, bg, margin }
}

pub fn render(text: &str, cfg: &Config, scale: f32, shaper: &dyn TextShaper) -> Image {
    let l = look(cfg, scale);
    render_with(text, &l.font, l.fg, l.bg, l.margin, shaper)
}

/// The scale for HTML's CSS units: the display scale rounded down to a
/// half step, as the reference renders (at 175 % code pasted from an editor
/// comes out at 1.5×, about 85 % of the editor's size; 100 % stays 1×).
pub fn html_scale(scale: f32) -> f32 {
    ((scale * 2.0).floor() / 2.0).max(1.0)
}

/// HTML as rich text, wrapped at `max_width` device pixels.
pub fn render_html(html: &str, cfg: &Config, scale: f32, max_width: f32, shaper: &dyn TextShaper) -> Image {
    let css = html_scale(scale);
    let l = look(cfg, scale);
    let size = l.font.size * css / scale.max(0.1);
    let opts = sp_text::Options { family: l.font.family, size, color: l.fg, background: l.bg, margin: l.margin, max_width, max_side: 8192, scale: css };
    sp_text::render_html(html, &opts, shaper)
}

pub fn render_with(text: &str, font: &FontSpec, fg: Rgba, bg: Rgba, margin: u32, shaper: &dyn TextShaper) -> Image {
    let mask = shaper.rasterize_colored(text, font, fg);
    let (w, h) = (mask.width + 2 * margin, mask.height + 2 * margin);
    let mut img = Image::filled(w.max(1), h.max(1), Order::Bgra, bg);
    let fgp = sp_image::buffer::premultiply(fg, Order::Bgra);
    for y in 0..mask.height {
        for x in 0..mask.width {
            let cov = u32::from(mask.data[(y * mask.width + x) as usize]);
            if cov == 0 {
                continue;
            }
            let i = (((y + margin) * w + x + margin) * 4) as usize;
            let px = &mut img.data_mut()[i..i + 4];
            for c in 0..4 {
                px[c] = ((u32::from(fgp[c]) * cov + u32::from(px[c]) * (255 - cov) + 127) / 255) as u8;
            }
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_scale_rounds_down_to_half_steps() {
        assert_eq!([1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 0.8].map(html_scale), [1.0, 1.0, 1.5, 1.5, 2.0, 2.0, 1.0]);
    }

    #[test]
    fn text_image_has_margins_and_colors() {
        let img = render_with("Hi", &FontSpec::default(), Rgba::BLACK, Rgba::WHITE, 8, &sp_paint::text::BoxShaper);
        assert_eq!(img.pixel(0, 0), Rgba::WHITE);
        assert!(img.width() > 16 && img.height() > 16);
        assert!(img.data().chunks_exact(4).any(|p| p[0] == 0));
    }
}
