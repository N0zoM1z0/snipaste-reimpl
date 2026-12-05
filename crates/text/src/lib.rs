//! Rich text: HTML fragments (from the clipboard, `paste --html`) parsed
//! leniently ([`dom`]), styled from element defaults, legacy attributes and
//! inline CSS ([`style`]), laid out into lines and boxes ([`layout`]) and
//! painted through a [`TextShaper`] into an image.
//!
//! Supported: paragraphs and headings, bold/italic/underline/strike, colors,
//! highlights, font family and size, alignment, `pre`/`code`, lists,
//! block quotes, rules, tables (borders, cell colors, column spans),
//! links, line breaks, inline `data:` images, CJK line breaking.

pub mod dom;
pub mod layout;
pub mod style;

use sp_core::Rgba;
use sp_image::{Image, Order};
use sp_paint::text::TextShaper;

use crate::layout::Cmd;
use crate::style::{Align, Space, TextStyle};

#[derive(Clone, Debug)]
pub struct Options {
    /// Default font family ("" = the shaper's default).
    pub family: String,
    /// Default size in pixels.
    pub size: f32,
    pub color: Rgba,
    pub background: Rgba,
    /// Space around the content, pixels.
    pub margin: u32,
    /// Lines wrap at this width (content pixels).
    pub max_width: f32,
    /// Output limit (pixels per side); larger content is cut.
    pub max_side: u32,
    /// Device pixels per CSS pixel (the display scale): `px`, `pt` and the
    /// built-in spacing scale with it, as in a browser. `size`, `margin` and
    /// `max_width` are device pixels already.
    pub scale: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self { family: String::new(), size: 16.0, color: Rgba::BLACK, background: Rgba::WHITE, margin: 8, max_width: 800.0, max_side: 8192, scale: 1.0 }
    }
}

/// Renders an HTML document or fragment.
pub fn render_html(html: &str, opts: &Options, shaper: &dyn TextShaper) -> Image {
    let root = dom::parse(html);
    let base = TextStyle {
        family: opts.family.clone(),
        size: opts.size,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        color: opts.color,
        background: None,
        align: Align::Left,
        space: Space::Normal,
    };
    let sheet: Vec<style::Rule> = root.attrs.iter().filter(|(n, _)| n == "#style").flat_map(|(_, css)| style::parse_sheet(css)).collect();
    let (l, page) = style::with_scale(opts.scale, || style::with_sheet(sheet, || (layout::layout(&root, &base, opts.max_width, shaper), page_background(&root, &base, opts.size))));
    // Content in one coloured container (code from an editor, a terminal)
    // fills the whole image with that colour, margins included.
    let opts = Options { background: page.unwrap_or(opts.background), ..opts.clone() };
    paint(&l, &opts, shaper)
}

/// The background of the element wrapping all of the content, if any.
fn page_background(root: &dom::Element, base: &TextStyle, size: f32) -> Option<Rgba> {
    let mut el = root;
    let mut st = base.clone();
    let mut found = None;
    loop {
        let mut content = el.children.iter().filter(|n| match n {
            dom::Node::Text(t) => !t.trim().is_empty(),
            dom::Node::Element(e) => !matches!(e.tag.as_str(), "meta" | "link" | "title" | "style" | "script"),
        });
        let (Some(dom::Node::Element(only)), None) = (content.next(), content.next()) else { return found };
        // Only block containers: a highlighted span stays a highlight.
        if !style::is_block(&only.tag) {
            return found;
        }
        let (t, b) = style::compute(only, &st, size);
        if let Some(bg) = b.background.or(t.background).filter(|c| c.a == 255) {
            found.get_or_insert(bg);
        }
        st = t;
        el = only;
    }
}

/// The text content of an HTML fragment (block ends as line breaks).
pub fn to_plain_text(html: &str) -> String {
    fn walk(n: &dom::Node, out: &mut String, pre: bool) {
        match n {
            dom::Node::Text(t) => {
                if pre {
                    out.push_str(t);
                } else {
                    let mut space = out.ends_with([' ', '\n']) || out.is_empty();
                    for c in t.chars() {
                        if c.is_whitespace() && c != '\u{a0}' {
                            if !space {
                                out.push(' ');
                                space = true;
                            }
                        } else {
                            out.push(if c == '\u{a0}' { ' ' } else { c });
                            space = false;
                        }
                    }
                }
            }
            dom::Node::Element(e) => {
                let block = style::is_block(&e.tag);
                if e.tag == "br" {
                    trim_space(out);
                    out.push('\n');
                    return;
                }
                if block && !out.is_empty() && !out.ends_with('\n') {
                    trim_space(out);
                    out.push('\n');
                }
                let pre = pre || e.tag == "pre";
                if e.tag == "tr" {
                    // Cells on one line, separated by tabs.
                    let cells = e.children.iter().filter(|c| matches!(c, dom::Node::Element(x) if x.tag == "td" || x.tag == "th"));
                    for (i, c) in cells.enumerate() {
                        if i > 0 {
                            trim_space(out);
                            out.push('\t');
                        }
                        walk_cell(c, out);
                    }
                } else {
                    for c in &e.children {
                        walk(c, out, pre);
                    }
                }
                if block && !out.ends_with('\n') {
                    trim_space(out);
                    out.push('\n');
                }
            }
        }
    }
    fn walk_cell(n: &dom::Node, out: &mut String) {
        if let dom::Node::Element(e) = n {
            for c in &e.children {
                walk(c, out, false);
            }
        }
    }
    fn trim_space(out: &mut String) {
        while out.ends_with(' ') {
            out.pop();
        }
    }
    let root = dom::parse(html);
    let mut out = String::new();
    for c in &root.children {
        walk(c, &mut out, false);
    }
    let lines: Vec<&str> = out.lines().map(|l| l.trim_end()).collect();
    let mut joined = lines.join("\n");
    while joined.contains("\n\n\n") {
        joined = joined.replace("\n\n\n", "\n\n");
    }
    joined.trim().to_string()
}

fn paint(l: &layout::Layout, opts: &Options, shaper: &dyn TextShaper) -> Image {
    let m = opts.margin as f32;
    let w = ((l.width + 2.0 * m).ceil() as u32).clamp(1, opts.max_side);
    let h = ((l.height + 2.0 * m).ceil() as u32).clamp(1, opts.max_side);
    let mut img = Image::filled(w, h, Order::Bgra, opts.background);
    for c in &l.cmds {
        match c {
            Cmd::Fill { x, y, w: fw, h: fh, color } => fill(&mut img, x + m, y + m, *fw, *fh, *color),
            Cmd::Image { x, y, w: iw, h: ih, image } => {
                let scaled = if (image.width() as f32 - iw).abs() < 0.5 && (image.height() as f32 - ih).abs() < 0.5 {
                    image.clone()
                } else {
                    sp_image::resample::resize(image, iw.round().max(1.0) as u32, ih.round().max(1.0) as u32, sp_image::resample::Filter::Area)
                };
                sp_image::composite::blend(&mut img, &scaled, (x + m).round() as i32, (y + m).round() as i32, 255);
            }
            Cmd::Text { x, y, text, style, width, height } => {
                let mask = shaper.rasterize_colored(text, &style.font(), style.color);
                let (ox, oy) = ((x + m).round() as i32, (y + m).round() as i32);
                blend_mask(&mut img, &mask, ox, oy, style.color);
                let t = (style.size / 14.0).round().max(1.0);
                if style.underline {
                    fill(&mut img, x + m, y + m + height * 0.78 + t, *width, t, style.color);
                }
                if style.strike {
                    fill(&mut img, x + m, y + m + height * 0.52, *width, t, style.color);
                }
            }
        }
    }
    img
}

fn fill(img: &mut Image, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
    let (x0, y0) = (x.round().max(0.0) as u32, y.round().max(0.0) as u32);
    let (x1, y1) = (((x + w).round().max(0.0) as u32).min(img.width()), ((y + h).round().max(0.0) as u32).min(img.height()));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let patch = Image::filled(x1 - x0, y1 - y0, Order::Bgra, c);
    sp_image::composite::blend(img, &patch, x0 as i32, y0 as i32, 255);
}

/// Text coverage in a color, "over" the image (premultiplied).
fn blend_mask(img: &mut Image, mask: &sp_paint::text::TextMask, ox: i32, oy: i32, color: Rgba) {
    let fg = sp_image::buffer::premultiply(color, Order::Bgra);
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    for my in 0..mask.height as i32 {
        let ty = oy + my;
        if ty < 0 || ty >= ih {
            continue;
        }
        let row = &mask.data[(my as u32 * mask.width) as usize..((my as u32 + 1) * mask.width) as usize];
        for (mx, &k) in row.iter().enumerate() {
            let tx = ox + mx as i32;
            if k == 0 || tx < 0 || tx >= iw {
                continue;
            }
            let k = u32::from(k);
            // Effective source alpha: color alpha × coverage.
            let sa = u32::from(fg[3]) * k / 255;
            let i = (ty as usize * iw as usize + tx as usize) * 4;
            let px = &mut img.data_mut()[i..i + 4];
            for ch in 0..4 {
                px[ch] = ((u32::from(fg[ch]) * k + u32::from(px[ch]) * (255 - sa) + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests;
