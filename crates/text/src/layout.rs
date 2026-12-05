//! Layout: blocks stacked vertically (margins, padding, borders, lists,
//! block quotes, rules, tables) and inline content broken into lines
//! (words, CJK characters, explicit breaks, inline images), producing a
//! display list. Measurements come from the text shaper and are cached.

use std::cell::RefCell;
use std::collections::HashMap;

use sp_core::Rgba;
use sp_image::Image;
use sp_paint::text::TextShaper;

use crate::dom::{Element, Node};
use crate::style::{self, Align, BoxStyle, Space, TextStyle};

/// A drawing command, in layout pixels from the content's top-left.
#[derive(Clone, Debug)]
pub enum Cmd {
    Fill { x: f32, y: f32, w: f32, h: f32, color: Rgba },
    /// A run of text in one style; `y` is the top of its line box.
    Text { x: f32, y: f32, text: String, style: TextStyle, width: f32, height: f32 },
    Image { x: f32, y: f32, w: f32, h: f32, image: Image },
}

pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub cmds: Vec<Cmd>,
}

/// Text, family, size bits, bold, italic.
type MeasureKey = (String, String, u32, bool, bool);

/// Fraction of a text box above the baseline (shaper boxes include leading).
const ASCENT: f32 = 0.78;

struct Ctx<'a> {
    shaper: &'a dyn TextShaper,
    base_size: f32,
    measures: RefCell<HashMap<MeasureKey, (f32, f32)>>,
    /// Family list → the family used.
    families: RefCell<HashMap<String, String>>,
    /// Emit commands (false: a measuring pass).
    emit: bool,
    cmds: Vec<Cmd>,
    /// Rightmost extent of any line or box (measuring passes).
    right: f32,
}

impl Ctx<'_> {
    fn measure(&self, text: &str, st: &TextStyle) -> (f32, f32) {
        let key = (text.to_string(), st.family.clone(), st.size.to_bits(), st.bold, st.italic);
        if let Some(m) = self.measures.borrow().get(&key) {
            return *m;
        }
        let m = self.shaper.measure(text, &st.font());
        self.measures.borrow_mut().insert(key, m);
        m
    }

    /// The first installed family of a CSS list; generic names map to
    /// Windows' usual faces ("" = the shaper's default).
    fn family(&self, list: &str) -> String {
        if let Some(f) = self.families.borrow().get(list) {
            return f.clone();
        }
        let mut chosen = String::new();
        for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            let generic = match name.to_ascii_lowercase().as_str() {
                // Names a browser on Windows does not know: skipped.
                "-apple-system" | "blinkmacsystemfont" | "ui-serif" | "ui-sans-serif" | "ui-monospace" | "ui-rounded" => continue,
                "sans-serif" | "system-ui" | "cursive" | "fantasy" | "emoji" | "math" => Some(""),
                "serif" => Some("Times New Roman"),
                "monospace" => Some("Consolas"),
                _ => None,
            };
            if let Some(g) = generic {
                chosen = g.to_string();
                break;
            }
            if self.shaper.has_family(name) {
                chosen = name.to_string();
                break;
            }
        }
        self.families.borrow_mut().insert(list.to_string(), chosen.clone());
        chosen
    }

    /// The style with its family list resolved.
    fn resolved(&self, st: &TextStyle) -> TextStyle {
        TextStyle { family: self.family(&st.family), ..st.clone() }
    }

    fn push(&mut self, c: Cmd) {
        if self.emit {
            self.cmds.push(c);
        }
    }
}

/// Lays out a parsed document at most `max_width` wide; narrower when the
/// content is (shrink to fit).
pub fn layout(root: &Element, base: &TextStyle, max_width: f32, shaper: &dyn TextShaper) -> Layout {
    let mut ctx = Ctx { shaper, base_size: base.size, measures: RefCell::new(HashMap::new()), families: RefCell::new(HashMap::new()), emit: false, cmds: Vec::new(), right: 0.0 };
    let max_width = max_width.max(base.size * 4.0);
    block_children(&mut ctx, &root.children, base, 0.0, 0.0, max_width, &mut ListState::None);
    let width = ctx.right.clamp(1.0, max_width).ceil();
    ctx.emit = true;
    ctx.right = 0.0;
    let height = block_children(&mut ctx, &root.children, base, 0.0, 0.0, width, &mut ListState::None).0;
    Layout { width, height: height.ceil().max(1.0), cmds: ctx.cmds }
}

#[derive(Clone, Copy)]
enum ListState {
    None,
    Bullets,
    Numbers(u32),
}

/// Lays out a sequence of nodes as blocks (runs of inline nodes become
/// anonymous paragraphs). Returns (height, first baseline).
fn block_children(ctx: &mut Ctx, nodes: &[Node], st: &TextStyle, x: f32, y: f32, width: f32, list: &mut ListState) -> (f32, Option<f32>) {
    let mut cy = y;
    let mut first_baseline = None;
    let mut inline_run: Vec<&Node> = Vec::new();
    let mut prev_margin = 0.0f32;
    let flush = |ctx: &mut Ctx, run: &mut Vec<&Node>, cy: &mut f32, first: &mut Option<f32>| {
        if run.is_empty() {
            return;
        }
        let mut items = Vec::new();
        for n in run.drain(..) {
            collect_inline(ctx, n, st, &mut items);
        }
        trim_items(&mut items);
        if !items.is_empty() {
            let (h, base) = inline_lines(ctx, &items, st.align, x, *cy, width);
            if first.is_none() {
                *first = base;
            }
            *cy += h;
        }
    };
    for n in nodes {
        let is_block_node = matches!(n, Node::Element(e) if style::is_block(&e.tag) && e.tag != "br");
        if !is_block_node {
            inline_run.push(n);
            continue;
        }
        flush(ctx, &mut inline_run, &mut cy, &mut first_baseline);
        let Node::Element(e) = n else { continue };
        let (h, base, margin_bottom) = block(ctx, e, st, x, cy, width, list, prev_margin);
        if first_baseline.is_none() {
            first_baseline = base;
        }
        cy += h;
        prev_margin = margin_bottom;
    }
    flush(ctx, &mut inline_run, &mut cy, &mut first_baseline);
    (cy - y, first_baseline)
}

/// One block element. Returns (height including margins, first baseline, bottom margin).
#[allow(clippy::too_many_arguments)]
fn block(ctx: &mut Ctx, e: &Element, parent: &TextStyle, x: f32, y: f32, width: f32, list: &mut ListState, prev_margin: f32) -> (f32, Option<f32>, f32) {
    let (st, bx) = style::compute(e, parent, ctx.base_size);
    if bx.hidden {
        return (0.0, None, 0.0);
    }
    // Adjacent vertical margins collapse.
    let top = (bx.margin[0] - prev_margin).max(0.0);
    let (bl, br) = (bx.margin[3] + bx.padding[3], bx.margin[1] + bx.padding[1]);
    let inner_x = x + bl;
    let inner_w = bx.width.map_or(width - bl - br, |w| w.min(width - bl - br)).max(1.0);
    let cy = y + top + bx.padding[0];
    let bg_index = ctx.cmds.len();
    // The content's extent, then this box's right padding and margin.
    let right_before = std::mem::replace(&mut ctx.right, 0.0);
    let (content_h, baseline) = match e.tag.as_str() {
        "hr" => {
            let color = Rgba::rgb(190, 190, 190);
            ctx.push(Cmd::Fill { x: inner_x, y: cy, w: inner_w, h: style::px(1.0).round().max(1.0), color });
            ctx.right = ctx.right.max(x + width.min(st.size * 10.0));
            (1.0, None)
        }
        "table" => (table(ctx, e, &st, &bx, inner_x, cy, inner_w), None),
        "ul" | "ol" => {
            let mut state = if e.tag == "ol" { ListState::Numbers(e.attr("start").and_then(|s| s.parse().ok()).unwrap_or(1)) } else { ListState::Bullets };
            block_children(ctx, &e.children, &st, inner_x, cy, inner_w, &mut state)
        }
        "li" => {
            let (h, base) = block_children(ctx, &e.children, &st, inner_x, cy, inner_w, &mut ListState::None);
            let marker = match list {
                ListState::Numbers(n) => {
                    let m = format!("{n}.");
                    *n += 1;
                    Some(m)
                }
                ListState::Bullets => Some("•".to_string()),
                ListState::None => None,
            };
            if let Some(m) = marker {
                let st = ctx.resolved(&st);
                let (mw, mh) = ctx.measure(&m, &st);
                let line_top = base.map_or(cy, |b| b - mh * ASCENT);
                ctx.push(Cmd::Text { x: inner_x - mw - st.size * 0.4, y: line_top, text: m, style: st.clone(), width: mw, height: mh });
                if h == 0.0 {
                    // An empty item still shows its marker.
                    (mh, Some(cy + mh * ASCENT))
                } else {
                    (h, base)
                }
            } else {
                (h, base)
            }
        }
        "blockquote" => {
            let (h, base) = block_children(ctx, &e.children, &st, inner_x, cy, inner_w, &mut ListState::None);
            ctx.push(Cmd::Fill { x: x + bx.margin[3], y: cy, w: style::px(3.0).round(), h, color: Rgba::rgb(200, 200, 200) });
            (h, base)
        }
        _ => block_children(ctx, &e.children, &st, inner_x, cy, inner_w, &mut ListState::None),
    };
    let inner_right = std::mem::replace(&mut ctx.right, right_before);
    if inner_right > 0.0 {
        ctx.right = ctx.right.max(inner_right + br);
    }
    let content_h = bx.height.map_or(content_h, |h| h.max(content_h));
    let box_h = content_h + bx.padding[0] + bx.padding[2];
    let box_x = x + bx.margin[3];
    let box_w = width - bx.margin[3] - bx.margin[1];
    // Background and border go under the content.
    if ctx.emit {
        let mut under = Vec::new();
        if let Some(bg) = bx.background.filter(|_| e.tag != "table") {
            under.push(Cmd::Fill { x: box_x, y: y + top, w: box_w, h: box_h, color: bg });
        }
        if let Some((bw, bc)) = bx.border.filter(|_| e.tag != "table") {
            under.extend(frame(box_x, y + top, box_w, box_h, bw, bc));
        }
        ctx.cmds.splice(bg_index..bg_index, under);
    }
    (top + box_h + bx.margin[2], baseline, bx.margin[2])
}

fn frame(x: f32, y: f32, w: f32, h: f32, t: f32, color: Rgba) -> [Cmd; 4] {
    [
        Cmd::Fill { x, y, w, h: t, color },
        Cmd::Fill { x, y: y + h - t, w, h: t, color },
        Cmd::Fill { x, y, w: t, h, color },
        Cmd::Fill { x: x + w - t, y, w: t, h, color },
    ]
}

/// A table: columns sized from their cells' natural widths, scaled down to
/// fit; rows as tall as their tallest cell. Returns the height.
fn table(ctx: &mut Ctx, e: &Element, st: &TextStyle, bx: &BoxStyle, x: f32, y: f32, width: f32) -> f32 {
    let mut rows: Vec<&Element> = Vec::new();
    fn collect_rows<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
        for n in &e.children {
            if let Node::Element(c) = n {
                match c.tag.as_str() {
                    "tr" => out.push(c),
                    "thead" | "tbody" | "tfoot" => collect_rows(c, out),
                    _ => {}
                }
            }
        }
    }
    collect_rows(e, &mut rows);
    fn cells(r: &Element) -> Vec<&Element> {
        r.children.iter().filter_map(|n| if let Node::Element(c) = n { Some(c).filter(|c| c.tag == "td" || c.tag == "th") } else { None }).collect()
    }
    let ncols = rows.iter().map(|r| cells(r).iter().map(|c| span(c)).sum::<usize>()).max().unwrap_or(0);
    if ncols == 0 {
        return 0.0;
    }
    let border = bx.border;
    let grid = border.map_or(0.0, |(w, _)| w);
    // Natural width of each column (a measuring pass per cell).
    let mut natural = vec![0.0f32; ncols];
    let emit = ctx.emit;
    let saved_right = ctx.right;
    ctx.emit = false;
    for r in &rows {
        let mut col = 0;
        for c in cells(r) {
            let (cst, cbx) = style::compute(c, st, ctx.base_size);
            ctx.right = 0.0;
            block_children(ctx, &c.children, &cst, 0.0, 0.0, width, &mut ListState::None);
            let w = cbx.width.unwrap_or(ctx.right) + cbx.padding[1] + cbx.padding[3] + grid;
            let n = span(c);
            if n == 1 && col < ncols {
                natural[col] = natural[col].max(w);
            }
            col += n;
        }
    }
    ctx.emit = emit;
    ctx.right = saved_right;
    let total: f32 = natural.iter().sum::<f32>() + grid;
    let scale = if total > width { width / total } else { 1.0 };
    let cols: Vec<f32> = natural.iter().map(|w| (w * scale).max(st.size)).collect();
    let mut cy = y + grid;
    for r in &rows {
        let (_, rbx) = style::compute(r, st, ctx.base_size);
        let row_bg = rbx.background;
        let mut col = 0;
        let mut cx = x + grid;
        let mut row_h = 0.0f32;
        let mut placed = Vec::new();
        for c in cells(r) {
            let n = span(c).min(ncols - col.min(ncols));
            let w: f32 = cols[col.min(ncols - 1)..(col + n).min(ncols)].iter().sum();
            let (cst, cbx) = style::compute(c, st, ctx.base_size);
            let start = ctx.cmds.len();
            let (h, _) = block_children(ctx, &c.children, &cst, cx + cbx.padding[3], cy + cbx.padding[0], (w - cbx.padding[1] - cbx.padding[3] - grid).max(1.0), &mut ListState::None);
            let h = h + cbx.padding[0] + cbx.padding[2];
            row_h = row_h.max(cbx.height.map_or(h, |hh| hh.max(h)));
            placed.push((cx, w, cbx.background.or(row_bg), start));
            cx += w;
            col += n.max(1);
        }
        // Cell backgrounds under their content, then the grid.
        if ctx.emit {
            for (cx, w, bg, start) in placed.iter().rev() {
                if let Some(bg) = bg {
                    ctx.cmds.insert(*start, Cmd::Fill { x: *cx, y: cy, w: w - grid, h: row_h, color: *bg });
                }
            }
            if let Some((t, c)) = border {
                for (cx, w, _, _) in &placed {
                    ctx.cmds.extend(frame(cx - t, cy - t, w + t, row_h + 2.0 * t, t, c));
                }
            }
        }
        cy += row_h + grid;
    }
    let used: f32 = cols.iter().sum::<f32>() + grid;
    ctx.right = ctx.right.max(x + used);
    cy - y
}

fn span(c: &Element) -> usize {
    c.attr("colspan").and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 64)
}

// ---- inline content ----

#[derive(Clone, Debug)]
enum Item {
    Text(String, TextStyle),
    Break,
    Image(Image, f32, f32),
}

fn collect_inline(ctx: &Ctx, n: &Node, st: &TextStyle, out: &mut Vec<Item>) {
    match n {
        Node::Text(t) => {
            let t = match st.space {
                Space::Pre => t.replace("\r\n", "\n").replace('\t', "    "),
                _ => collapse(t),
            };
            let st = ctx.resolved(st);
            if st.space == Space::Pre {
                for (i, line) in t.split('\n').enumerate() {
                    if i > 0 {
                        out.push(Item::Break);
                    }
                    if !line.is_empty() {
                        push_text(out, line, &st);
                    }
                }
            } else if !t.is_empty() {
                push_text(out, &t, &st);
            }
        }
        Node::Element(e) => {
            let (cst, cbx) = style::compute(e, st, ctx.base_size);
            if cbx.hidden {
                return;
            }
            match e.tag.as_str() {
                "br" => out.push(Item::Break),
                "img" => {
                    if let Some(img) = e.attr("src").and_then(data_image) {
                        // Image pixels are CSS pixels.
                        let (nw, nh) = (style::px(img.width() as f32), style::px(img.height() as f32));
                        let (w, h) = match (cbx.width, cbx.height) {
                            (Some(w), Some(h)) => (w, h),
                            (Some(w), None) => (w, nh * w / nw.max(1.0)),
                            (None, Some(h)) => (nw * h / nh.max(1.0), h),
                            (None, None) => (nw, nh),
                        };
                        out.push(Item::Image(img, w.max(1.0), h.max(1.0)));
                    } else if let Some(alt) = e.attr("alt").filter(|a| !a.trim().is_empty()) {
                        let mut s = cst.clone();
                        s.color = Rgba::rgb(120, 120, 120);
                        out.push(Item::Text(format!("[{}]", alt.trim()), s));
                    }
                }
                _ => {
                    for c in &e.children {
                        collect_inline(ctx, c, &cst, out);
                    }
                }
            }
        }
    }
}

/// Families with CJK glyphs (lower-case fragments).
const CJK_FAMILIES: &[&str] = &[
    "yahei", "simsun", "simhei", "dengxian", "等线", "宋体", "黑体", "雅黑", "kaiti", "楷体", "fangsong", "仿宋", "jhenghei", "mingliu", "gothic", "mincho", "meiryo",
    "malgun", "gulim", "batang", "dotum", "cjk", "source han", "思源", "sarasa", "更纱", "lxgw", "霞鹜", "harmonyos", "pingfang", "hiragino", "noto sans sc", "noto sans tc",
    "noto serif sc", "wenquanyi", "文泉驿",
];

/// Text in a resolved style; with a family lacking CJK glyphs the CJK runs
/// use the default family (Microsoft YaHei UI on Windows), as browsers fall
/// back per character, instead of the system's font linking.
fn push_text(out: &mut Vec<Item>, text: &str, st: &TextStyle) {
    let f = st.family.to_lowercase();
    if f.is_empty() || CJK_FAMILIES.iter().any(|k| f.contains(k)) || !text.chars().any(is_cjk) {
        out.push(Item::Text(text.to_string(), st.clone()));
        return;
    }
    let cjk_style = TextStyle { family: String::new(), ..st.clone() };
    let mut run = String::new();
    let mut run_cjk = false;
    for c in text.chars() {
        let k = is_cjk(c);
        if k != run_cjk && !run.is_empty() {
            out.push(Item::Text(std::mem::take(&mut run), if run_cjk { cjk_style.clone() } else { st.clone() }));
        }
        run_cjk = k;
        run.push(c);
    }
    if !run.is_empty() {
        out.push(Item::Text(run, if run_cjk { cjk_style } else { st.clone() }));
    }
}

/// Whitespace runs → one space (no-break spaces kept).
fn collapse(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() && c != '\u{a0}' {
            space = true;
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    if space {
        out.push(' ');
    }
    out
}

/// Leading/trailing collapsible spaces of a paragraph go.
fn trim_items(items: &mut Vec<Item>) {
    // Drop spaces next to breaks and at the ends, merge nothing else.
    let mut i = 0;
    while i < items.len() {
        let at_start = i == 0 || matches!(items[i - 1], Item::Break);
        if let Item::Text(t, st) = &mut items[i] {
            if st.space != Space::Pre && at_start {
                *t = t.trim_start().to_string();
            }
            if t.is_empty() {
                items.remove(i);
                continue;
            }
        }
        i += 1;
    }
    if let Some(Item::Text(t, st)) = items.last_mut() {
        if st.space != Space::Pre {
            *t = t.trim_end().to_string();
        }
    }
    items.retain(|it| !matches!(it, Item::Text(t, _) if t.is_empty()));
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0x303F | 0x3040..=0x30FF | 0x3100..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

/// Characters that never start a line (closing punctuation).
fn no_break_before(c: char) -> bool {
    "，。、；：？！）》」』】〕〉…—,.;:?!)]}%".contains(c)
}

/// Splits text into unbreakable pieces: words with their trailing space,
/// single CJK characters (with following closing punctuation).
fn pieces(text: &str, space: Space) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut after_space = false;
    for c in text.chars() {
        let cjk = is_cjk(c) && !no_break_before(c);
        if space == Space::NoWrap {
            cur.push(c);
            continue;
        }
        if (after_space && c != ' ') || (cjk && !cur.is_empty()) {
            out.push(std::mem::take(&mut cur));
            after_space = false;
        }
        if no_break_before(c) && cur.is_empty() {
            // Glue to the previous piece.
            if let Some(last) = out.last_mut() {
                last.push(c);
                continue;
            }
        }
        cur.push(c);
        if c == ' ' || c == '\u{200b}' {
            after_space = true;
        } else if cjk {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

struct Placed {
    x: f32,
    width: f32,
    /// Width without trailing spaces (line end).
    ink: f32,
    height: f32,
    kind: PlacedKind,
}

enum PlacedKind {
    Text(String, TextStyle),
    Image(Image),
}

/// Breaks items into lines at `width`; returns (height, first baseline).
fn inline_lines(ctx: &mut Ctx, items: &[Item], align: Align, x: f32, y: f32, width: f32) -> (f32, Option<f32>) {
    let mut lines: Vec<Vec<Placed>> = vec![Vec::new()];
    let mut line_w = 0.0f32;
    let new_line = |lines: &mut Vec<Vec<Placed>>, line_w: &mut f32| {
        lines.push(Vec::new());
        *line_w = 0.0;
    };
    for it in items {
        match it {
            Item::Break => {
                // An empty line still has the height of the current text.
                new_line(&mut lines, &mut line_w);
            }
            Item::Image(img, w, h) => {
                let (w, h) = if *w > width { (width, h * width / w) } else { (*w, *h) };
                if line_w > 0.0 && line_w + w > width {
                    new_line(&mut lines, &mut line_w);
                }
                lines.last_mut().unwrap().push(Placed { x: line_w, width: w, ink: w, height: h, kind: PlacedKind::Image(img.clone()) });
                line_w += w;
            }
            Item::Text(t, st) => {
                for p in pieces(t, st.space) {
                    let (w, h) = ctx.measure(&p, st);
                    let trimmed = p.trim_end_matches(' ');
                    let ink = if trimmed.len() == p.len() { w } else { ctx.measure(trimmed, st).0 };
                    if line_w > 0.0 && line_w + ink > width && st.space != Space::NoWrap {
                        new_line(&mut lines, &mut line_w);
                        if p.trim().is_empty() {
                            continue;
                        }
                    }
                    if ink > width && st.space != Space::NoWrap {
                        // A piece wider than the line (long URLs): break by characters.
                        let mut chunk = String::new();
                        for c in p.chars() {
                            chunk.push(c);
                            if ctx.measure(&chunk, st).0 > width - line_w && chunk.chars().count() > 1 {
                                chunk.pop();
                                let (cw, ch) = ctx.measure(&chunk, st);
                                lines.last_mut().unwrap().push(Placed { x: line_w, width: cw, ink: cw, height: ch, kind: PlacedKind::Text(std::mem::take(&mut chunk), st.clone()) });
                                new_line(&mut lines, &mut line_w);
                                chunk.push(c);
                            }
                        }
                        if !chunk.is_empty() {
                            let (cw, ch) = ctx.measure(&chunk, st);
                            lines.last_mut().unwrap().push(Placed { x: line_w, width: cw, ink: cw, height: ch, kind: PlacedKind::Text(chunk, st.clone()) });
                            line_w += cw;
                        }
                        continue;
                    }
                    lines.last_mut().unwrap().push(Placed { x: line_w, width: w, ink, height: h, kind: PlacedKind::Text(p, st.clone()) });
                    line_w += w;
                }
            }
        }
    }
    let empty_h = items.iter().find_map(|it| if let Item::Text(_, st) = it { Some(ctx.measure("X", st).1) } else { None }).unwrap_or(ctx.base_size * 1.3);
    let mut cy = y;
    let mut first = None;
    for line in lines {
        if line.is_empty() {
            cy += empty_h;
            continue;
        }
        let ascent = line.iter().map(|p| if matches!(p.kind, PlacedKind::Image(_)) { p.height } else { p.height * ASCENT }).fold(0.0, f32::max);
        let descent = line.iter().map(|p| if matches!(p.kind, PlacedKind::Image(_)) { 0.0 } else { p.height * (1.0 - ASCENT) }).fold(0.0, f32::max);
        let baseline = cy + ascent;
        first.get_or_insert(baseline);
        let last = line.last().unwrap();
        let used = last.x + last.ink;
        ctx.right = ctx.right.max(x + used);
        let dx = match align {
            Align::Left => 0.0,
            Align::Center => ((width - used) / 2.0).max(0.0),
            Align::Right => (width - used).max(0.0),
        };
        if ctx.emit {
            // Adjacent pieces in one style become one run (one rasterization, kerning kept).
            let mut runs: Vec<Placed> = Vec::new();
            for p in line {
                if let (Some(prev), PlacedKind::Text(t, st)) = (runs.last_mut(), &p.kind) {
                    if let PlacedKind::Text(pt, pst) = &mut prev.kind {
                        if pst == st && (prev.x + prev.width - p.x).abs() < 0.5 {
                            pt.push_str(t);
                            prev.width += p.width;
                            prev.ink = prev.width - p.width + p.ink;
                            prev.height = prev.height.max(p.height);
                            continue;
                        }
                    }
                }
                runs.push(p);
            }
            for r in runs {
                match r.kind {
                    PlacedKind::Text(text, st) => {
                        let (w, h) = ctx.measure(&text, &st);
                        let top = baseline - h * ASCENT;
                        if let Some(bg) = st.background {
                            ctx.cmds.push(Cmd::Fill { x: x + dx + r.x, y: top, w: r.ink, h, color: bg });
                        }
                        ctx.cmds.push(Cmd::Text { x: x + dx + r.x, y: top, text, style: st, width: w, height: h });
                    }
                    PlacedKind::Image(image) => ctx.cmds.push(Cmd::Image { x: x + dx + r.x, y: baseline - r.height, w: r.width, h: r.height, image }),
                }
            }
        }
        cy += ascent + descent;
    }
    (cy - y, first)
}

/// `data:image/…;base64,…` sources.
fn data_image(src: &str) -> Option<Image> {
    let rest = src.trim().strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    if !meta.ends_with(";base64") {
        return None;
    }
    let bytes = base64(data)?;
    Some(sp_image::codec::decode(&bytes).ok()?.converted(sp_image::Order::Bgra))
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_break_words_and_cjk() {
        assert_eq!(pieces("hello big world", Space::Normal), ["hello ", "big ", "world"]);
        assert_eq!(pieces("中文，测试。ok", Space::Normal), ["中", "文，", "测", "试。", "ok"]);
        assert_eq!(pieces("a b", Space::NoWrap), ["a b"]);
        assert_eq!(collapse("  a \n\t b  "), " a b ");
    }

    #[test]
    fn base64_decodes() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVs\nbG8").unwrap(), b"hello");
        assert!(base64("!!").is_none());
    }
}
