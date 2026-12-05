//! Computed styles: the defaults of each element, legacy attributes
//! (`<font color size face>`, `bgcolor`, `align`) and inline CSS
//! (`style="…"`). No style sheets or selectors: clipboard fragments carry
//! their formatting inline.

use sp_core::Rgba;

use crate::dom::Element;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// Whitespace runs collapse; lines wrap.
    Normal,
    /// Spaces and line breaks are kept; lines wrap only at the width.
    Pre,
    /// Collapsed, never wrapped.
    NoWrap,
}

/// Inherited text properties.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub family: String,
    /// Pixels.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Rgba,
    /// Inline background (highlight).
    pub background: Option<Rgba>,
    pub align: Align,
    pub space: Space,
}

/// Per-element block properties (not inherited).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoxStyle {
    pub background: Option<Rgba>,
    /// Top, right, bottom, left (pixels).
    pub margin: [f32; 4],
    pub padding: [f32; 4],
    pub border: Option<(f32, Rgba)>,
    /// Explicit width (pixels), for tables, cells and images.
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub hidden: bool,
}

impl TextStyle {
    pub fn font(&self) -> sp_paint::FontSpec {
        sp_paint::FontSpec { family: self.family.clone(), size: self.size, bold: self.bold, italic: self.italic }
    }
}

/// Whether an element lays out as a block.
pub fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "ul"
            | "ol"
            | "li"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "pre"
            | "blockquote"
            | "table"
            | "tr"
            | "td"
            | "th"
            | "thead"
            | "tbody"
            | "tfoot"
            | "hr"
            | "dl"
            | "dt"
            | "dd"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "nav"
            | "aside"
            | "figure"
            | "figcaption"
            | "address"
            | "center"
            | "body"
            | "html"
            | "form"
            | "fieldset"
            | "caption"
            | "main"
    )
}

/// Applies an element's defaults, attributes and inline CSS: the text
/// style it passes on and its own box style.
pub fn compute(el: &Element, parent: &TextStyle, base_size: f32) -> (TextStyle, BoxStyle) {
    let mut t = parent.clone();
    t.background = None;
    let mut b = BoxStyle::default();
    let em = parent.size;
    let heading = |k: f32, t: &mut TextStyle, b: &mut BoxStyle| {
        t.size = base_size * k;
        t.bold = true;
        b.margin = [t.size * 0.6, 0.0, t.size * 0.3, 0.0];
    };
    match el.tag.as_str() {
        "b" | "strong" => t.bold = true,
        "i" | "em" | "cite" | "var" | "dfn" | "address" => t.italic = true,
        "u" | "ins" => t.underline = true,
        "s" | "strike" | "del" => t.strike = true,
        "a" if el.attr("href").is_some() => {
            t.color = Rgba::rgb(5, 99, 193);
            t.underline = true;
        }
        "small" => t.size = em * 0.83,
        "big" => t.size = em * 1.2,
        "sub" | "sup" => t.size = em * 0.75,
        "mark" => t.background = Some(Rgba::rgb(255, 255, 0)),
        "code" | "kbd" | "samp" | "tt" => t.family = "Consolas".into(),
        "pre" => {
            t.family = "Consolas".into();
            t.space = Space::Pre;
            b.margin = [em * 0.5, 0.0, em * 0.5, 0.0];
        }
        "h1" => heading(2.0, &mut t, &mut b),
        "h2" => heading(1.5, &mut t, &mut b),
        "h3" => heading(1.17, &mut t, &mut b),
        "h4" => heading(1.0, &mut t, &mut b),
        "h5" => heading(0.83, &mut t, &mut b),
        "h6" => heading(0.67, &mut t, &mut b),
        "p" | "dl" => b.margin = [0.0, 0.0, em * 0.6, 0.0],
        "ul" | "ol" => b.margin = [0.0, 0.0, em * 0.4, em * 1.6],
        "dd" => b.margin = [0.0, 0.0, 0.0, em * 2.0],
        "blockquote" => {
            b.margin = [em * 0.4, 0.0, em * 0.4, em * 0.5];
            b.padding = [0.0, 0.0, 0.0, em * 0.8];
            t.color = Rgba::rgb(90, 90, 90);
        }
        "center" => t.align = Align::Center,
        "td" | "th" => {
            b.padding = [px(3.0), px(6.0), px(3.0), px(6.0)];
            t.bold |= el.tag == "th";
        }
        "hr" => b.margin = [em * 0.4, 0.0, em * 0.4, 0.0],
        _ => {}
    }
    // Legacy presentational attributes.
    if el.tag == "font" {
        if let Some(c) = el.attr("color").and_then(parse_color) {
            t.color = c;
        }
        if let Some(f) = el.attr("face") {
            t.family = family_list(f);
        }
        if let Some(sz) = el.attr("size").and_then(|s| s.trim().parse::<f32>().ok()) {
            let k = [0.63, 0.82, 1.0, 1.13, 1.5, 2.0, 3.0];
            t.size = base_size * k[(sz.clamp(1.0, 7.0) as usize) - 1];
        }
    }
    if let Some(c) = el.attr("bgcolor").and_then(parse_color) {
        b.background = Some(c);
    }
    if let Some(a) = el.attr("align") {
        t.align = parse_align(a).unwrap_or(t.align);
    }
    if let Some(w) = el.attr("width").and_then(|w| length(w, em, None)) {
        b.width = Some(w);
    }
    if let Some(h) = el.attr("height").and_then(|h| length(h, em, None)) {
        b.height = Some(h);
    }
    if el.tag == "table" && el.attr("border").is_some_and(|v| v.trim() != "0") {
        b.border = Some((px(1.0).round().max(1.0), Rgba::rgb(160, 160, 160)));
    }
    if el.attr("hidden").is_some() {
        b.hidden = true;
    }
    // Style rules, least specific first, then the inline style.
    SHEET.with(|sheet| {
        let sheet = sheet.borrow();
        let mut matching: Vec<&Rule> = sheet.iter().filter(|r| r.matches(el)).collect();
        matching.sort_by_key(|r| r.specificity());
        for r in matching {
            apply_css(&r.declarations, &mut t, &mut b, em, base_size);
        }
    });
    if let Some(css) = el.attr("style") {
        apply_css(css, &mut t, &mut b, em, base_size);
    }
    (t, b)
}

/// A CSS family list, normalized: names without quotes, comma separated.
/// The layout picks the first one installed (generic names mapped).
fn family_list(s: &str) -> String {
    s.split(',').map(|f| f.trim().trim_matches(|c| c == '"' || c == '\'').trim()).filter(|f| !f.is_empty()).collect::<Vec<_>>().join(",")
}

fn parse_align(s: &str) -> Option<Align> {
    match s.trim().to_ascii_lowercase().as_str() {
        "left" | "start" | "justify" => Some(Align::Left),
        "center" | "middle" => Some(Align::Center),
        "right" | "end" => Some(Align::Right),
        _ => None,
    }
}

thread_local! {
    /// Device pixels per CSS pixel during a layout (display scale).
    static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// The document's style rules during a layout.
    static SHEET: std::cell::RefCell<Vec<Rule>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A style rule with one simple selector: `tag`, `.class`, `tag.class` or `*`.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub tag: Option<String>,
    pub class: Option<String>,
    pub declarations: String,
}

impl Rule {
    fn specificity(&self) -> u8 {
        u8::from(self.tag.is_some()) + 2 * u8::from(self.class.is_some())
    }

    fn matches(&self, el: &Element) -> bool {
        self.tag.as_ref().is_none_or(|t| *t == el.tag) && self.class.as_ref().is_none_or(|c| el.attr("class").is_some_and(|cl| cl.split_whitespace().any(|x| x.eq_ignore_ascii_case(c))))
    }
}

/// Parses style sheets: comments and @-rules skipped, selectors other than
/// the simple ones ignored.
pub fn parse_sheet(css: &str) -> Vec<Rule> {
    // Comments (and the <!-- --> wrapping Word uses) out.
    let mut text = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        text.push_str(&rest[..i]);
        rest = rest[i..].find("*/").map_or("", |e| &rest[i + e + 2..]);
    }
    text.push_str(rest);
    let text = text.replace("<!--", " ").replace("-->", " ");
    let mut rules = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let Some(open) = text[i..].find('{').map(|k| i + k) else { break };
        let selector = text[i..open].trim();
        // The block, with nested braces (@media) skipped as a whole.
        let mut depth = 0;
        let mut close = open;
        for (k, &c) in b[open..].iter().enumerate() {
            match c {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = open + k;
                        break;
                    }
                }
                _ => {}
            }
        }
        if close == open {
            break;
        }
        if !selector.starts_with('@') {
            let decls = text[open + 1..close].trim().to_string();
            for sel in selector.split(',').map(str::trim) {
                if sel.is_empty() || sel.contains(|c: char| c.is_whitespace() || ":>+~[#".contains(c)) {
                    continue;
                }
                let (tag, class) = match sel.split_once('.') {
                    Some((t, c)) if !c.contains('.') => (t, Some(c.to_string())),
                    Some(_) => continue,
                    None => (sel, None),
                };
                let tag = match tag {
                    "" | "*" => None,
                    t => Some(t.to_ascii_lowercase()),
                };
                rules.push(Rule { tag, class, declarations: decls.clone() });
            }
        }
        i = close + 1;
    }
    rules
}

/// Runs `f` with these style rules in effect.
pub fn with_sheet<R>(rules: Vec<Rule>, f: impl FnOnce() -> R) -> R {
    let prev = SHEET.with(|s| s.replace(rules));
    let r = f();
    SHEET.with(|s| *s.borrow_mut() = prev);
    r
}

/// Runs `f` with CSS pixels worth `scale` device pixels (like a browser on
/// a scaled display): absolute lengths and built-in spacing scale, em and
/// percentages stay relative.
pub fn with_scale<R>(scale: f32, f: impl FnOnce() -> R) -> R {
    let prev = SCALE.with(|s| s.replace(scale.max(0.1)));
    let r = f();
    SCALE.with(|s| s.set(prev));
    r
}

/// Device pixels for `v` CSS pixels.
pub fn px(v: f32) -> f32 {
    v * SCALE.with(|s| s.get())
}

/// A CSS length in device pixels: px, pt, cm, in (scaled, see [`with_scale`]),
/// em, rem (≈ em), % (of `percent_of`), bare numbers as px.
pub fn length(v: &str, em: f32, percent_of: Option<f32>) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    let num = |s: &str| s.trim().parse::<f32>().ok();
    if let Some(n) = v.strip_suffix("px") {
        num(n).map(px)
    } else if let Some(n) = v.strip_suffix("pt") {
        num(n).map(|x| px(x * 96.0 / 72.0))
    } else if let Some(n) = v.strip_suffix("rem").or_else(|| v.strip_suffix("em")) {
        num(n).map(|x| x * em)
    } else if let Some(n) = v.strip_suffix('%') {
        Some(num(n)? / 100.0 * percent_of?)
    } else if let Some(n) = v.strip_suffix("cm") {
        num(n).map(|x| px(x * 96.0 / 2.54))
    } else if let Some(n) = v.strip_suffix("in") {
        num(n).map(|x| px(x * 96.0))
    } else {
        num(&v).map(px)
    }
}

fn apply_css(css: &str, t: &mut TextStyle, b: &mut BoxStyle, em: f32, base: f32) {
    for decl in css.split(';') {
        let Some((prop, value)) = decl.split_once(':') else { continue };
        let prop = prop.trim().to_ascii_lowercase();
        let value = value.trim().trim_end_matches("!important").trim();
        let lower = value.to_ascii_lowercase();
        match prop.as_str() {
            "color" => {
                if let Some(c) = parse_color(value) {
                    t.color = c;
                }
            }
            "background" | "background-color" => {
                if let Some(c) = parse_color(value).or_else(|| value.split_whitespace().find_map(parse_color)) {
                    if c.a > 0 {
                        t.background = Some(c);
                        b.background = Some(c);
                    }
                }
            }
            "font-size" => {
                let size = match lower.as_str() {
                    "xx-small" => Some(base * 0.6),
                    "x-small" => Some(base * 0.75),
                    "small" => Some(base * 0.89),
                    "medium" => Some(base),
                    "large" => Some(base * 1.2),
                    "x-large" => Some(base * 1.5),
                    "xx-large" => Some(base * 2.0),
                    "smaller" => Some(em * 0.83),
                    "larger" => Some(em * 1.2),
                    _ => length(value, em, Some(em)),
                };
                if let Some(s) = size.filter(|s| *s > 1.0) {
                    t.size = s.min(px(200.0));
                }
            }
            "font-weight" => t.bold = matches!(lower.as_str(), "bold" | "bolder") || lower.parse::<u32>().is_ok_and(|w| w >= 600),
            "font-style" => t.italic = lower.contains("italic") || lower.contains("oblique"),
            "font-family" => {
                let f = family_list(value);
                if !f.is_empty() {
                    t.family = f;
                }
            }
            "font" => {
                // Shorthand: pick out style, weight, size and family.
                for part in value.split_whitespace() {
                    let p = part.to_ascii_lowercase();
                    if p == "bold" || p.parse::<u32>().is_ok_and(|w| w >= 600) {
                        t.bold = true;
                    } else if p == "italic" {
                        t.italic = true;
                    } else if let Some(s) = length(p.split('/').next().unwrap_or(""), em, Some(em)).filter(|_| p.chars().next().is_some_and(|c| c.is_ascii_digit())) {
                        t.size = s.clamp(1.0, 200.0);
                    }
                }
            }
            "text-decoration" | "text-decoration-line" => {
                t.underline = lower.contains("underline");
                t.strike = lower.contains("line-through");
            }
            "text-align" => t.align = parse_align(value).unwrap_or(t.align),
            "white-space" => {
                t.space = match lower.as_str() {
                    "pre" | "pre-wrap" | "break-spaces" => Space::Pre,
                    "nowrap" => Space::NoWrap,
                    _ => Space::Normal,
                }
            }
            "display" if lower == "none" => b.hidden = true,
            "visibility" if lower == "hidden" => b.hidden = true,
            "width" => b.width = length(value, em, None),
            "height" => b.height = length(value, em, None),
            "margin" => b.margin = sides(value, em),
            "margin-top" => b.margin[0] = length(value, em, None).unwrap_or(0.0),
            "margin-right" => b.margin[1] = length(value, em, None).unwrap_or(0.0),
            "margin-bottom" => b.margin[2] = length(value, em, None).unwrap_or(0.0),
            "margin-left" => b.margin[3] = length(value, em, None).unwrap_or(0.0),
            "padding" => b.padding = sides(value, em),
            "padding-top" => b.padding[0] = length(value, em, None).unwrap_or(0.0),
            "padding-right" => b.padding[1] = length(value, em, None).unwrap_or(0.0),
            "padding-bottom" => b.padding[2] = length(value, em, None).unwrap_or(0.0),
            "padding-left" => b.padding[3] = length(value, em, None).unwrap_or(0.0),
            "border" | "border-bottom" | "border-top" | "border-left" | "border-right" => {
                if lower.contains("none") || lower.split_whitespace().next() == Some("0") {
                    continue;
                }
                let w = value.split_whitespace().find_map(|p| length(p, em, None).filter(|_| p.chars().next().is_some_and(|c| c.is_ascii_digit()))).unwrap_or(px(1.0));
                let c = value.split_whitespace().find_map(parse_color).unwrap_or(Rgba::rgb(160, 160, 160));
                if w > 0.0 {
                    b.border = Some((w.round().clamp(1.0, px(10.0)), c));
                }
            }
            _ => {}
        }
    }
}

fn sides(v: &str, em: f32) -> [f32; 4] {
    let p: Vec<f32> = v.split_whitespace().map(|x| length(x, em, None).unwrap_or(0.0).max(0.0)).collect();
    match p.len() {
        1 => [p[0]; 4],
        2 => [p[0], p[1], p[0], p[1]],
        3 => [p[0], p[1], p[2], p[1]],
        4 => [p[0], p[1], p[2], p[3]],
        _ => [0.0; 4],
    }
}

/// CSS colors: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, common names.
pub fn parse_color(v: &str) -> Option<Rgba> {
    let v = v.trim().to_ascii_lowercase();
    if v == "transparent" {
        return Some(Rgba::rgba(0, 0, 0, 0));
    }
    if let Some(hex) = v.strip_prefix('#') {
        let h = |s: &str| u8::from_str_radix(s, 16).ok();
        return match hex.len() {
            3 => {
                let c: Vec<u8> = hex.chars().filter_map(|c| u8::from_str_radix(&c.to_string(), 16).ok()).collect();
                (c.len() == 3).then(|| Rgba::rgb(c[0] * 17, c[1] * 17, c[2] * 17))
            }
            6 => Some(Rgba::rgb(h(&hex[0..2])?, h(&hex[2..4])?, h(&hex[4..6])?)),
            8 => Some(Rgba::rgba(h(&hex[0..2])?, h(&hex[2..4])?, h(&hex[4..6])?, h(&hex[6..8])?)),
            _ => None,
        };
    }
    if let Some(args) = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb(")).and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = args.split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
        let ch = |p: &str| -> Option<u8> {
            if let Some(pc) = p.strip_suffix('%') {
                Some((pc.parse::<f32>().ok()? * 2.55).round().clamp(0.0, 255.0) as u8)
            } else {
                Some(p.parse::<f32>().ok()?.round().clamp(0.0, 255.0) as u8)
            }
        };
        let a = match parts.get(3) {
            Some(p) => match p.strip_suffix('%') {
                Some(pc) => (pc.parse::<f32>().ok()? * 2.55).round() as u8,
                None => (p.parse::<f32>().ok()? * 255.0).round().clamp(0.0, 255.0) as u8,
            },
            None => 255,
        };
        return Some(Rgba::rgba(ch(parts.first()?)?, ch(parts.get(1)?)?, ch(parts.get(2)?)?, a));
    }
    let named = match v.as_str() {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "lime" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "maroon" => (128, 0, 0),
        "olive" => (128, 128, 0),
        "navy" => (0, 0, 128),
        "purple" => (128, 0, 128),
        "teal" => (0, 128, 128),
        "orange" => (255, 165, 0),
        "pink" => (255, 192, 203),
        "brown" => (165, 42, 42),
        "darkred" => (139, 0, 0),
        "darkgreen" => (0, 100, 0),
        "darkblue" => (0, 0, 139),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "gold" => (255, 215, 0),
        "indigo" => (75, 0, 130),
        "violet" => (238, 130, 238),
        "crimson" => (220, 20, 60),
        "coral" => (255, 127, 80),
        "tomato" => (255, 99, 71),
        "orangered" => (255, 69, 0),
        "royalblue" => (65, 105, 225),
        "steelblue" => (70, 130, 180),
        "skyblue" => (135, 206, 235),
        "lightblue" => (173, 216, 230),
        "lightyellow" => (255, 255, 224),
        "lightgreen" => (144, 238, 144),
        "whitesmoke" => (245, 245, 245),
        "dimgray" | "dimgrey" => (105, 105, 105),
        "slategray" | "slategrey" => (112, 128, 144),
        _ => return None,
    };
    Some(Rgba::rgb(named.0, named.1, named.2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::parse;

    fn base() -> TextStyle {
        TextStyle { family: String::new(), size: 16.0, bold: false, italic: false, underline: false, strike: false, color: Rgba::BLACK, background: None, align: Align::Left, space: Space::Normal }
    }

    fn first(html: &str) -> Element {
        match parse(html).children.into_iter().next() {
            Some(crate::dom::Node::Element(e)) => e,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn colors_and_lengths() {
        assert_eq!(parse_color("#0a0"), Some(Rgba::rgb(0, 170, 0)));
        assert_eq!(parse_color(" #1E90FF "), Some(Rgba::rgb(30, 144, 255)));
        assert_eq!(parse_color("rgb(10, 20, 30)"), Some(Rgba::rgb(10, 20, 30)));
        assert_eq!(parse_color("rgba(10,20,30,0.5)"), Some(Rgba::rgba(10, 20, 30, 128)));
        assert_eq!(parse_color("rgb(10 20 30 / 50%)"), Some(Rgba::rgba(10, 20, 30, 128)));
        assert_eq!(parse_color("Navy"), Some(Rgba::rgb(0, 0, 128)));
        assert_eq!(parse_color("nope"), None);
        assert_eq!(length("12pt", 16.0, None), Some(16.0));
        assert_eq!(length("1.5em", 10.0, None), Some(15.0));
        assert_eq!(length("50%", 10.0, Some(200.0)), Some(100.0));
        assert_eq!(length("7", 10.0, None), Some(7.0));
    }

    #[test]
    fn element_defaults_attributes_and_css() {
        let (t, _) = compute(&first("<b>x</b>"), &base(), 16.0);
        assert!(t.bold);
        let (t, b) = compute(&first("<h1>x</h1>"), &base(), 16.0);
        assert!(t.bold && t.size == 32.0 && b.margin[0] > 0.0);
        let (t, _) = compute(&first(r#"<a href="u">x</a>"#), &base(), 16.0);
        assert!(t.underline && t.color == Rgba::rgb(5, 99, 193));
        let (t, _) = compute(&first(r#"<font color="red" size="5" face="Arial, sans">x</font>"#), &base(), 16.0);
        assert_eq!((t.color, t.size, t.family.as_str()), (Rgba::rgb(255, 0, 0), 24.0, "Arial,sans"));
        let (t, b) = compute(
            &first(r#"<span style="color:#123456; font-size: 12pt; font-weight: 700; font-style: italic; text-decoration: underline line-through; background: yellow; font-family: 'Segoe UI', sans-serif">x</span>"#),
            &base(),
            16.0,
        );
        assert_eq!((t.color, t.size, t.bold, t.italic, t.underline, t.strike), (Rgba::rgb(0x12, 0x34, 0x56), 16.0, true, true, true, true));
        assert_eq!((t.background, b.background, t.family.as_str()), (Some(Rgba::rgb(255, 255, 0)), Some(Rgba::rgb(255, 255, 0)), "Segoe UI,sans-serif"));
        let (_, b) = compute(&first(r#"<div style="display:none; margin: 4px 8px; padding: 2px; border: 2px solid #f00; width: 100px">x</div>"#), &base(), 16.0);
        assert!(b.hidden);
        assert_eq!((b.margin, b.padding, b.border, b.width), ([4.0, 8.0, 4.0, 8.0], [2.0; 4], Some((2.0, Rgba::rgb(255, 0, 0))), Some(100.0)));
        let (t, _) = compute(&first(r#"<pre>x</pre>"#), &base(), 16.0);
        assert_eq!((t.space, t.family.as_str()), (Space::Pre, "Consolas"));
        let (t, _) = compute(&first(r#"<p align="center" style="font-size: larger">x</p>"#), &base(), 16.0);
        assert_eq!((t.align, t.size), (Align::Center, 19.2));
    }
}

#[cfg(test)]
mod sheet_tests {
    use super::*;

    #[test]
    fn simple_rules_apply_in_order() {
        let css = "<!-- /* Font Definitions */ @font-face {font-family:等线; panose-1:2 1 6 0;} p.MsoNormal, li.MsoNormal {margin:0cm; font-size:10.5pt;} @media print { p { color: red } } .warn {color:#c00} p {margin-bottom: 9px} a:hover {color: blue} div p {color: green} -->";
        let rules = parse_sheet(css);
        let sel: Vec<(Option<&str>, Option<&str>)> = rules.iter().map(|r| (r.tag.as_deref(), r.class.as_deref())).collect();
        assert_eq!(sel, [(Some("p"), Some("MsoNormal")), (Some("li"), Some("MsoNormal")), (None, Some("warn")), (Some("p"), None)]);
        let doc = crate::dom::parse(r#"<p class="MsoNormal warn">x</p>"#);
        let crate::dom::Node::Element(p) = &doc.children[0] else { panic!() };
        let base = TextStyle { family: String::new(), size: 16.0, bold: false, italic: false, underline: false, strike: false, color: Rgba::BLACK, background: None, align: Align::Left, space: Space::Normal };
        let (t, b) = with_sheet(rules, || compute(p, &base, 16.0));
        // p (margin-bottom 9px) < .warn (color) < p.MsoNormal (margin 0, 10.5pt).
        assert_eq!((b.margin, t.size, t.color), ([0.0; 4], 14.0, Rgba::rgb(0xcc, 0, 0)));
    }
}
