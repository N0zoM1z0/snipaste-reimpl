use sp_core::Rgba;
use sp_paint::text::BoxShaper;

use super::*;

fn opts(width: f32) -> Options {
    Options { size: 10.0, margin: 0, max_width: width, ..Options::default() }
}

/// BoxShaper: 6 px per character at 10 px, 13 px lines.
fn layout_of(html: &str, width: f32) -> layout::Layout {
    let o = opts(width);
    let base = TextStyle { family: String::new(), size: o.size, bold: false, italic: false, underline: false, strike: false, color: Rgba::BLACK, background: None, align: Align::Left, space: Space::Normal };
    layout::layout(&dom::parse(html), &base, width, &BoxShaper)
}

fn texts(l: &layout::Layout) -> Vec<(String, f32, f32)> {
    l.cmds.iter().filter_map(|c| if let Cmd::Text { x, y, text, .. } = c { Some((text.clone(), *x, *y)) } else { None }).collect()
}

#[test]
fn shrinks_to_fit_and_wraps() {
    let l = layout_of("hello world", 500.0);
    assert_eq!((l.width, l.height), (66.0, 13.0), "11 chars, one line");
    assert_eq!(texts(&l), [("hello world".to_string(), 0.0, 0.0)]);
    // 40 px: "hello " is 36 wide, "world" goes to the next line.
    let l = layout_of("hello world", 40.0);
    assert_eq!(l.height, 26.0);
    let t = texts(&l);
    assert_eq!(t.len(), 2);
    assert_eq!((t[1].0.as_str(), t[1].1, t[1].2), ("world", 0.0, 13.0));
}

#[test]
fn styles_split_runs_and_blocks_stack() {
    let l = layout_of("<p>a <b>bold</b> c</p><p style='text-align:center'>mid</p>", 120.0);
    let t = texts(&l);
    assert_eq!(t.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["a ", "bold", " c", "mid"]);
    // The second paragraph is below the first (13 px line + 6 px margin) and centred.
    let mid = &t[3];
    assert_eq!(mid.2, 19.0);
    assert!(mid.1 > 0.0);
    let bold = l.cmds.iter().find_map(|c| if let Cmd::Text { text, style, .. } = c { (text == "bold").then_some(style.bold) } else { None });
    assert_eq!(bold, Some(true));
}

#[test]
fn lists_get_markers_and_indent() {
    let l = layout_of("<ol><li>one<li>two</ol><ul><li>dot</ul>", 300.0);
    let t = texts(&l);
    let names: Vec<&str> = t.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(names, ["one", "1.", "two", "2.", "dot", "•"]);
    let one = t.iter().find(|x| x.0 == "one").unwrap();
    let m1 = t.iter().find(|x| x.0 == "1.").unwrap();
    assert!(one.1 >= 16.0 && m1.1 < one.1 && m1.2 == one.2, "{t:?}");
}

#[test]
fn breaks_pre_and_cjk() {
    let l = layout_of("a<br>b", 300.0);
    assert_eq!(texts(&l).iter().map(|x| x.2).collect::<Vec<_>>(), [0.0, 13.0]);
    let l = layout_of("<pre>x  y\n  z</pre>", 300.0);
    let t = texts(&l);
    assert_eq!(t[0].0, "x  y");
    assert_eq!(t[1].0, "  z");
    // CJK wraps between characters; closing punctuation stays with the
    // character before it. 40 px = 6 characters + 4 px: without that rule
    // "，" would start the second line.
    let l = layout_of("中文中文中文，中", 40.0);
    let lines: Vec<String> = texts(&l).into_iter().map(|x| x.0).collect();
    assert_eq!(lines, ["中文中文中", "文，中"]);
}

#[test]
fn tables_lay_cells_in_columns() {
    let l = layout_of("<table border=1><tr><td>a</td><td>bbbb</td></tr><tr><td>cc</td><td>d</td></tr></table>", 400.0);
    let t = texts(&l);
    let pos = |s: &str| t.iter().find(|x| x.0 == s).map(|x| (x.1, x.2)).unwrap();
    let (a, b, c, d) = (pos("a"), pos("bbbb"), pos("cc"), pos("d"));
    assert_eq!(a.0, c.0, "first column aligned");
    assert_eq!(b.0, d.0, "second column aligned");
    assert!(b.0 > a.0 + 12.0 && c.1 > a.1);
    assert!(l.cmds.iter().any(|c| matches!(c, Cmd::Fill { .. })), "borders drawn");
}

#[test]
fn renders_pixels_and_plain_text() {
    let img = render_html("<span style='color:#ff0000;background:#00ff00'>Hi</span>", &Options { size: 20.0, margin: 4, ..Options::default() }, &BoxShaper);
    assert!(img.width() > 8 && img.height() > 8);
    let px: Vec<Rgba> = (0..img.height()).flat_map(|y| (0..img.width()).map(move |x| (x, y))).map(|(x, y)| img.pixel(x, y)).collect();
    assert!(px.contains(&Rgba::rgb(0, 255, 0)), "highlight");
    assert!(px.contains(&Rgba::rgb(255, 0, 0)), "red text");
    assert!(px.contains(&Rgba::WHITE), "page background");
    assert_eq!(to_plain_text("<p>One <b>two</b></p><p>three<br>four</p><table><tr><td>a<td>b</table>"), "One two\nthree\nfour\na\tb");
    assert_eq!(to_plain_text("<pre>x  y\n z</pre>"), "x  y\n z");
}

#[test]
fn inline_data_images() {
    // A 2×1 PNG (red, blue).
    let mut im = sp_image::Image::new(2, 1, sp_image::Order::Bgra);
    im.set_pixel(0, 0, Rgba::rgb(255, 0, 0));
    im.set_pixel(1, 0, Rgba::rgb(0, 0, 255));
    let png = sp_image::codec::encode_png(&im, &Default::default()).unwrap();
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b64 = String::new();
    for ch in png.chunks(3) {
        let n = (u32::from(ch[0]) << 16) | (u32::from(*ch.get(1).unwrap_or(&0)) << 8) | u32::from(*ch.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= ch.len() {
                b64.push(T[((n >> (18 - 6 * k)) & 63) as usize] as char);
            } else {
                b64.push('=');
            }
        }
    }
    let l = layout_of(&format!(r#"x<img src="data:image/png;base64,{b64}" width="20" height="10">"#), 300.0);
    let img = l.cmds.iter().find_map(|c| if let Cmd::Image { w, h, .. } = c { Some((*w, *h)) } else { None });
    assert_eq!(img, Some((20.0, 10.0)));
}

#[test]
fn clipboard_html_to_text() {
    let html = "Version:0.9\r\nStartHTML:1\r\n<html><style>p{x}</style><body><!--StartFragment--><div><span style='color:red'>fn</span> main() {</div><div>&nbsp;&nbsp;x &lt; 1 &amp;&amp; y &#62; 2</div><p>a<br>b</p><!--EndFragment--></body></html>";
    assert_eq!(to_plain_text(html), "fn main() {\n  x < 1 && y > 2\na\nb");
}

/// A box shaper that knows a few installed families.
struct Fonts;

impl sp_paint::text::TextShaper for Fonts {
    fn rasterize(&self, text: &str, font: &sp_paint::FontSpec) -> sp_paint::text::TextMask {
        BoxShaper.rasterize(text, font)
    }
    fn measure(&self, text: &str, font: &sp_paint::FontSpec) -> (f32, f32) {
        BoxShaper.measure(text, font)
    }
    fn has_family(&self, family: &str) -> bool {
        ["Segoe UI", "Consolas", "Cascadia Mono"].iter().any(|f| f.eq_ignore_ascii_case(family))
    }
}

fn families(html: &str) -> Vec<(String, String)> {
    let base = TextStyle { family: String::new(), size: 10.0, bold: false, italic: false, underline: false, strike: false, color: Rgba::BLACK, background: None, align: Align::Left, space: Space::Normal };
    let l = layout::layout(&dom::parse(html), &base, 600.0, &Fonts);
    l.cmds.iter().filter_map(|c| if let Cmd::Text { text, style, .. } = c { Some((text.clone(), style.family.clone())) } else { None }).collect()
}

#[test]
fn font_lists_resolve_to_installed_families() {
    // Mac-only names are skipped; generic names map; missing fonts fall through.
    assert_eq!(families(r#"<p style='font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'>Hi</p>"#), [("Hi".to_string(), "Segoe UI".to_string())]);
    assert_eq!(families("<p style='font-family: ui-monospace, Menlo, monospace'>x</p>"), [("x".to_string(), "Consolas".to_string())]);
    assert_eq!(families("<p style='font-family: ui-serif, Georgia, serif'>x</p>"), [("x".to_string(), "Times New Roman".to_string())]);
    assert_eq!(families("<p style='font-family: Nope, sans-serif'>x</p>"), [("x".to_string(), String::new())]);
    // CJK in a family without CJK glyphs uses the default family.
    assert_eq!(
        families("<p style='font-family: Cascadia Mono'>ab中文cd</p>"),
        [("ab".to_string(), "Cascadia Mono".to_string()), ("中文".to_string(), String::new()), ("cd".to_string(), "Cascadia Mono".to_string())]
    );
}

#[test]
fn display_scale_scales_css_lengths() {
    let html = "<p style='font-size: 10px; margin: 0'>abc</p>";
    let at = |scale: f32| {
        let img = render_html(html, &Options { size: 10.0, margin: 0, scale, ..Options::default() }, &BoxShaper);
        (img.width(), img.height())
    };
    let (w1, h1) = at(1.0);
    let (w2, h2) = at(2.0);
    assert_eq!((w1, h1), (18, 13), "3 × 6 px, 13 px line");
    assert_eq!((w2, h2), (36, 26));
}

#[test]
fn one_coloured_container_fills_the_page() {
    let html = "<meta charset='utf-8'><div style='color:#ccc;background-color:#1f1f1f;white-space:pre'><div><span>fn</span> main()</div></div>";
    let img = render_html(html, &Options { size: 10.0, margin: 6, ..Options::default() }, &BoxShaper);
    assert_eq!(img.pixel(0, 0), Rgba::rgb(0x1f, 0x1f, 0x1f), "the margin takes the container's colour");
    let plain = render_html("<p>x</p><div style='background:#123456'>y</div>", &Options { size: 10.0, margin: 6, ..Options::default() }, &BoxShaper);
    assert_eq!(plain.pixel(0, 0), Rgba::WHITE, "mixed content keeps the page colour");
}
