//! Text → image for pasting text (font, colors and margin from
//! `Paste/text_*`), and HTML → text until rich HTML rendering lands.

use sp_core::Rgba;
use sp_image::{Image, Order};
use sp_paint::FontSpec;
use sp_paint::text::TextShaper;

use crate::config::Config;

pub fn render(text: &str, cfg: &Config, shaper: &dyn TextShaper) -> Image {
    let s = &cfg.settings;
    let fg = s.color("Paste/text_color", Rgba::BLACK);
    let bg = s.color("Paste/text_backgroud_color", Rgba::WHITE);
    let margin = s.int("Paste/text_margin", 8).clamp(0, 200) as u32;
    let family = s.string("Paste/text_font", "");
    // QFont::toString(): "Family,pointSize,…"; take family and size.
    let mut parts = family.split(',');
    let fam = parts.next().unwrap_or("").to_string();
    let size = parts.next().and_then(|p| p.parse::<f32>().ok()).map_or(16.0, |pt| pt * 96.0 / 72.0);
    render_with(text, &FontSpec { family: fam, size, ..Default::default() }, fg, bg, margin, shaper)
}

pub fn render_with(text: &str, font: &FontSpec, fg: Rgba, bg: Rgba, margin: u32, shaper: &dyn TextShaper) -> Image {
    let mask = shaper.rasterize(text, font);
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

/// Tags removed, block ends as line breaks, common entities decoded.
pub fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            rest = &rest[i..];
            break;
        };
        let tag = rest[i + 1..i + j].trim().to_ascii_lowercase();
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        if matches!(name, "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre") && (tag.starts_with('/') || name == "br") {
            out.push('\n');
        }
        if name == "style" || name == "script" {
            // Skip the element's content.
            let close = format!("</{name}");
            if let Some(k) = rest[i + j..].to_ascii_lowercase().find(&close) {
                rest = &rest[i + j + k..];
                continue;
            }
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    let decoded = decode_entities(&out);
    // Collapse runs of blank lines left by nested blocks.
    let mut lines: Vec<&str> = decoded.lines().map(|l| l.trim_end()).collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(';').filter(|&e| e <= 10);
        let Some(e) = end else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..e];
        let ch = match ent {
            "nbsp" => Some(' '),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_to_text() {
        let html = "<html><style>p{x}</style><body><div><span style='color:red'>fn</span> main() {</div><div>&nbsp;&nbsp;x &lt; 1 &amp;&amp; y &#62; 2</div><p>a<br>b</p></body></html>";
        assert_eq!(strip_html(html), "fn main() {\n  x < 1 && y > 2\na\nb");
    }

    #[test]
    fn text_image_has_margins_and_colors() {
        let img = render_with("Hi", &FontSpec::default(), Rgba::BLACK, Rgba::WHITE, 8, &sp_paint::text::BoxShaper);
        assert_eq!(img.pixel(0, 0), Rgba::WHITE);
        assert!(img.width() > 16 && img.height() > 16);
        assert!(img.data().chunks_exact(4).any(|p| p[0] == 0));
    }
}
