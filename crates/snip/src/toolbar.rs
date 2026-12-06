//! The annotation toolbar and its property bar: model, layout, hit testing
//! and drawing (icons are simple vector drawings).

use sp_core::{Rect, Rgba};
use sp_image::Image;
use tiny_skia as sk;

/// Annotation tools, in toolbar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Shape,
    Line,
    Pencil,
    Marker,
    Effect,
    Text,
    Eraser,
    Number,
    Magnify,
}

impl Tool {
    /// Setting names: `shape`, `line`, `pencil`, `marker`, `mosaic`, `text`,
    /// `eraser`, `number`, `magnifier`.
    pub fn parse(s: &str) -> Option<Tool> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "shape" | "rect" | "rectangle" | "ellipse" => Tool::Shape,
            "line" | "arrow" => Tool::Line,
            "pencil" => Tool::Pencil,
            "marker" => Tool::Marker,
            "mosaic" | "blur" | "effect" => Tool::Effect,
            "text" => Tool::Text,
            "eraser" => Tool::Eraser,
            "number" => Tool::Number,
            "magnifier" | "magnify" => Tool::Magnify,
            _ => return None,
        })
    }

    pub const ALL: [Tool; 9] =
        [Tool::Shape, Tool::Line, Tool::Pencil, Tool::Marker, Tool::Effect, Tool::Text, Tool::Eraser, Tool::Number, Tool::Magnify];
}

/// What a toolbar button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Tool(Tool),
    Undo,
    Redo,
    Ocr,
    Barcode,
    Close,
    Pin,
    Save,
    Copy,
    /// Leave annotation mode (image windows).
    Done,
}

/// The hover description of a toolbar button (with its key when `keys`).
pub fn action_tip(a: Action, keys: bool) -> String {
    let (text, key) = match a {
        Action::Tool(t) => {
            let name = match t {
                Tool::Shape => "Rectangle / Ellipse",
                Tool::Line => "Line / Arrow",
                Tool::Pencil => "Pencil",
                Tool::Marker => "Highlighter",
                Tool::Effect => "Mosaic / Blur",
                Tool::Text => "Text",
                Tool::Eraser => "Eraser",
                Tool::Number => "Step number",
                Tool::Magnify => "Magnifier",
            };
            let i = Tool::ALL.iter().position(|x| *x == t).unwrap_or(0) + 1;
            return if keys { format!("{name} (Ctrl+{i})") } else { name.to_string() };
        }
        Action::Undo => ("Undo", "Ctrl+Z"),
        Action::Redo => ("Redo", "Ctrl+Y"),
        Action::Ocr => ("Extract text (OCR)", ""),
        Action::Barcode => ("Scan QR / barcode", ""),
        Action::Close => ("Close", "Esc"),
        Action::Pin => ("Pin to screen", "Ctrl+T"),
        Action::Save => return if keys { "Save as (Ctrl+S) · Shift: quick save".into() } else { "Save as · Shift: quick save".into() },
        Action::Copy => ("Copy", "Ctrl+C"),
        Action::Done => ("Finish annotating", ""),
    };
    if keys && !key.is_empty() { format!("{text} ({key})") } else { text.to_string() }
}

/// The hover description of a property-bar control for a tool.
pub fn prop_tip(p: Prop, t: Tool) -> &'static str {
    match p {
        Prop::Size(_) => "Pen size",
        Prop::Color(_) => "Color",
        Prop::Custom => "Custom color...",
        Prop::Variant => match t {
            Tool::Shape | Tool::Marker | Tool::Eraser => "Rectangle / Ellipse",
            Tool::Line => "Arrow head on / off",
            Tool::Pencil => "Smooth stroke",
            Tool::Effect => "Mosaic / Blur",
            Tool::Text => "Text outline",
            _ => "Style",
        },
        Prop::Fill => match t {
            Tool::Shape => "Filled shape",
            _ => "Box instead of brush",
        },
    }
}

/// Where a hover description of `text` goes: under `anchor` (above when
/// `above` or when there is no room), kept inside `screen`.
pub fn tip_rect(anchor: Rect, text: &str, scale: f32, screen: Rect, above: bool) -> Rect {
    let w = ((text.chars().count() as f32 * 6.6 + 16.0) * scale).round() as i32;
    let h = (22.0 * scale).round() as i32;
    let gap = (4.0 * scale).round() as i32;
    let below = anchor.bottom() + gap;
    let y = if !above && below + h <= screen.bottom() { below } else { (anchor.y - gap - h).max(screen.y) };
    let x = (anchor.x + anchor.width / 2 - w / 2).clamp(screen.x, (screen.right() - w).max(screen.x));
    Rect::new(x, y, w, h)
}

/// A property-bar control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prop {
    /// One of the preset sizes.
    Size(usize),
    /// A palette color.
    Color(usize),
    /// Tool-specific switch (rect/ellipse, line/arrow, mosaic/blur, fill, smoothing, outline).
    Variant,
    Fill,
    /// The current colour; a click opens the colour dialog.
    Custom,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar<T> {
    pub rect: Rect,
    pub items: Vec<(T, Rect)>,
}

impl<T: Copy> Bar<T> {
    pub fn hit(&self, x: i32, y: i32) -> Option<T> {
        self.items.iter().find(|(_, r)| r.contains(sp_core::Point::new(x, y))).map(|(a, _)| *a)
    }
}

pub fn buttons() -> Vec<Option<Action>> {
    let mut v: Vec<Option<Action>> = Tool::ALL.iter().map(|&t| Some(Action::Tool(t))).collect();
    v.push(None); // separator
    v.extend([Some(Action::Undo), Some(Action::Redo), None, Some(Action::Ocr), Some(Action::Barcode), None]);
    v.extend([Some(Action::Close), Some(Action::Pin), Some(Action::Save), Some(Action::Copy)]);
    v
}

/// An image window's annotation toolbar: tools, undo/redo, save, done.
pub fn pin_buttons() -> Vec<Option<Action>> {
    let mut v: Vec<Option<Action>> = Tool::ALL.iter().map(|&t| Some(Action::Tool(t))).collect();
    v.extend([None, Some(Action::Undo), Some(Action::Redo), None, Some(Action::Save), Some(Action::Done)]);
    v
}

/// Places the toolbar under the selection (right-aligned), above it when
/// there is no room below, or inside its bottom edge otherwise. `screen` is
/// the monitor the selection is on.
pub fn layout_toolbar(selection: Rect, screen: Rect, scale: f32) -> Bar<Action> {
    layout_buttons(&buttons(), selection, screen, scale)
}

/// [`layout_toolbar`] with a given button row (`None` = separator).
pub fn layout_buttons(btns: &[Option<Action>], selection: Rect, screen: Rect, scale: f32) -> Bar<Action> {
    let b = (30.0 * scale).round() as i32;
    let sep = (8.0 * scale).round() as i32;
    let pad = (3.0 * scale).round() as i32;
    let gap = (6.0 * scale).round() as i32;
    let width: i32 = btns.iter().map(|x| if x.is_some() { b } else { sep }).sum::<i32>() + 2 * pad;
    let height = b + 2 * pad;
    let x = (selection.right() - width).clamp(screen.x, (screen.right() - width).max(screen.x));
    let y = if selection.bottom() + gap + height <= screen.bottom() {
        selection.bottom() + gap
    } else if selection.y - gap - height >= screen.y {
        selection.y - gap - height
    } else {
        (selection.bottom() - gap - height).max(screen.y)
    };
    let mut items = Vec::new();
    let mut cx = x + pad;
    for &btn in btns {
        match btn {
            Some(a) => {
                items.push((a, Rect::new(cx, y + pad, b, b)));
                cx += b;
            }
            None => cx += sep,
        }
    }
    Bar { rect: Rect::new(x, y, width, height), items }
}

/// The property bar under (or above) the toolbar.
pub fn layout_props(toolbar: &Bar<Action>, screen: Rect, scale: f32, sizes: usize, colors: usize, toggles: usize) -> Bar<Prop> {
    let b = (24.0 * scale).round() as i32;
    let sw = (16.0 * scale).round() as i32;
    let pad = (4.0 * scale).round() as i32;
    let gap = (4.0 * scale).round() as i32;
    let rows = 2;
    let per_row = colors.div_ceil(rows) as i32;
    let custom = if colors > 0 { b + gap } else { 0 };
    let width = 2 * pad + sizes as i32 * b + gap + toggles as i32 * b + gap + custom + per_row * (sw + 2);
    let height = 2 * pad + b.max(rows as i32 * (sw + 2));
    let below = toolbar.rect.bottom() + gap + height <= screen.bottom();
    let y = if below { toolbar.rect.bottom() + gap } else { toolbar.rect.y - gap - height };
    let x = toolbar.rect.x.clamp(screen.x, (screen.right() - width).max(screen.x));
    let mut items = Vec::new();
    let mut cx = x + pad;
    let cy = y + (height - b) / 2;
    for i in 0..sizes {
        items.push((Prop::Size(i), Rect::new(cx, cy, b, b)));
        cx += b;
    }
    cx += gap;
    for t in 0..toggles {
        items.push((if t == 0 { Prop::Variant } else { Prop::Fill }, Rect::new(cx, cy, b, b)));
        cx += b;
    }
    cx += gap;
    if colors > 0 {
        items.push((Prop::Custom, Rect::new(cx, cy, b, b)));
        cx += b + gap;
    }
    for i in 0..colors {
        let (col, row) = ((i as i32) % per_row, (i as i32) / per_row);
        items.push((Prop::Color(i), Rect::new(cx + col * (sw + 2), y + pad + row * (sw + 2), sw, sw)));
    }
    Bar { rect: Rect::new(x, y, width, height), items }
}

pub fn color(c: Rgba) -> sk::Color {
    // Drawn into BGRA buffers: swap red and blue.
    sk::Color::from_rgba8(c.b, c.g, c.r, c.a)
}

pub fn paint(c: Rgba) -> sk::Paint<'static> {
    let mut p = sk::Paint::default();
    p.set_color(color(c));
    p.anti_alias = true;
    p
}

pub fn stroke(w: f32) -> sk::Stroke {
    sk::Stroke { width: w, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() }
}

/// Draws into a BGRA `target` region with tiny-skia (coordinates in target pixels).
pub fn with_canvas(target: &mut Image, f: impl FnOnce(&mut sk::PixmapMut<'_>)) {
    let (w, h) = (target.width(), target.height());
    if let Some(mut pm) = sk::PixmapMut::from_bytes(target.data_mut(), w, h) {
        f(&mut pm);
    }
}

pub fn rect_path(r: Rect) -> Option<sk::Path> {
    Some(sk::PathBuilder::from_rect(sk::Rect::from_xywh(r.x as f32, r.y as f32, r.width as f32, r.height as f32)?))
}

/// Draws an icon centred in `r`, in unit coordinates 0..1 scaled to the box.
pub fn draw_icon(pm: &mut sk::PixmapMut<'_>, action: Action, r: Rect, ink: Rgba, accent: Rgba) {
    let s = r.width.min(r.height) as f32 * 0.6;
    let ox = r.x as f32 + (r.width as f32 - s) / 2.0;
    let oy = r.y as f32 + (r.height as f32 - s) / 2.0;
    let p = |x: f32, y: f32| (ox + x * s, oy + y * s);
    let mut pb = sk::PathBuilder::new();
    let mut fill: Option<(sk::Path, Rgba)> = None;
    let line = |pb: &mut sk::PathBuilder, pts: &[(f32, f32)]| {
        let (x, y) = p(pts[0].0, pts[0].1);
        pb.move_to(x, y);
        for &(a, b) in &pts[1..] {
            let (x, y) = p(a, b);
            pb.line_to(x, y);
        }
    };
    match action {
        Action::Tool(Tool::Shape) => {
            line(&mut pb, &[(0.05, 0.15), (0.95, 0.15), (0.95, 0.85), (0.05, 0.85)]);
            pb.close();
        }
        Action::Tool(Tool::Line) => {
            line(&mut pb, &[(0.1, 0.9), (0.85, 0.15)]);
            line(&mut pb, &[(0.45, 0.15), (0.85, 0.15), (0.85, 0.55)]);
        }
        Action::Tool(Tool::Pencil) => {
            line(&mut pb, &[(0.15, 0.85), (0.25, 0.6), (0.8, 0.05), (0.95, 0.2), (0.4, 0.75), (0.15, 0.85)]);
        }
        Action::Tool(Tool::Marker) => {
            line(&mut pb, &[(0.3, 0.7), (0.75, 0.05), (0.95, 0.25), (0.5, 0.9), (0.3, 0.7)]);
            let mut hb = sk::PathBuilder::new();
            let (a, b) = p(0.0, 0.85);
            let (c, d) = p(1.0, 1.0);
            if let Some(rc) = sk::Rect::from_ltrb(a, b, c, d) {
                hb.push_rect(rc);
            }
            fill = hb.finish().map(|f| (f, accent));
        }
        Action::Tool(Tool::Effect) => {
            // Checker of four cells.
            let mut cb = sk::PathBuilder::new();
            for (cx, cy) in [(0.05, 0.1), (0.5, 0.55)] {
                let (a, b) = p(cx, cy);
                if let Some(rc) = sk::Rect::from_xywh(a, b, 0.45 * s, 0.4 * s) {
                    cb.push_rect(rc);
                }
            }
            fill = cb.finish().map(|f| (f, ink));
            line(&mut pb, &[(0.05, 0.1), (0.95, 0.1), (0.95, 0.95), (0.05, 0.95)]);
            pb.close();
        }
        Action::Tool(Tool::Text) => {
            line(&mut pb, &[(0.15, 0.1), (0.85, 0.1)]);
            line(&mut pb, &[(0.5, 0.1), (0.5, 0.92)]);
        }
        Action::Tool(Tool::Eraser) => {
            line(&mut pb, &[(0.1, 0.65), (0.55, 0.15), (0.92, 0.5), (0.5, 0.95), (0.3, 0.95), (0.1, 0.65)]);
            line(&mut pb, &[(0.3, 0.42), (0.7, 0.8)]);
        }
        Action::Tool(Tool::Number) => {
            let (cx, cy) = p(0.5, 0.5);
            pb.push_circle(cx, cy, 0.45 * s);
            line(&mut pb, &[(0.42, 0.33), (0.52, 0.25), (0.52, 0.75)]);
        }
        Action::Tool(Tool::Magnify) => {
            let (cx, cy) = p(0.42, 0.42);
            pb.push_circle(cx, cy, 0.32 * s);
            line(&mut pb, &[(0.66, 0.66), (0.95, 0.95)]);
        }
        Action::Undo | Action::Redo => {
            let flip = |x: f32| if action == Action::Undo { x } else { 1.0 - x };
            let (a, b) = p(flip(0.2), 0.45);
            pb.move_to(a, b);
            let (c1x, c1y) = p(flip(0.45), 0.15);
            let (c2x, c2y) = p(flip(0.95), 0.3);
            let (ex, ey) = p(flip(0.75), 0.85);
            pb.cubic_to(c1x, c1y, c2x, c2y, ex, ey);
            line(&mut pb, &[(flip(0.15), 0.15), (flip(0.2), 0.45), (flip(0.5), 0.45)]);
        }
        Action::Ocr => {
            line(&mut pb, &[(0.05, 0.3), (0.05, 0.05), (0.3, 0.05)]);
            line(&mut pb, &[(0.7, 0.05), (0.95, 0.05), (0.95, 0.3)]);
            line(&mut pb, &[(0.95, 0.7), (0.95, 0.95), (0.7, 0.95)]);
            line(&mut pb, &[(0.3, 0.95), (0.05, 0.95), (0.05, 0.7)]);
            line(&mut pb, &[(0.3, 0.32), (0.7, 0.32)]);
            line(&mut pb, &[(0.5, 0.32), (0.5, 0.72)]);
        }
        Action::Barcode => {
            // Three finder squares and a few modules.
            let mut cb = sk::PathBuilder::new();
            for (x, y) in [(0.05, 0.05), (0.6, 0.05), (0.05, 0.6)] {
                let (a, b) = p(x, y);
                if let Some(rc) = sk::Rect::from_xywh(a, b, 0.35 * s, 0.35 * s) {
                    cb.push_rect(rc);
                }
            }
            for (x, y) in [(0.62, 0.62), (0.82, 0.62), (0.72, 0.82)] {
                let (a, b) = p(x, y);
                if let Some(rc) = sk::Rect::from_xywh(a, b, 0.14 * s, 0.14 * s) {
                    cb.push_rect(rc);
                }
            }
            if let Some(path) = cb.finish() {
                pm.stroke_path(&path, &paint(ink), &stroke((s / 14.0).max(1.0)), sk::Transform::identity(), None);
            }
        }
        Action::Close => {
            line(&mut pb, &[(0.15, 0.15), (0.85, 0.85)]);
            line(&mut pb, &[(0.85, 0.15), (0.15, 0.85)]);
        }
        Action::Pin => {
            line(&mut pb, &[(0.35, 0.05), (0.65, 0.05), (0.6, 0.4), (0.8, 0.6), (0.2, 0.6), (0.4, 0.4), (0.35, 0.05)]);
            line(&mut pb, &[(0.5, 0.6), (0.5, 0.98)]);
        }
        Action::Save => {
            line(&mut pb, &[(0.08, 0.08), (0.75, 0.08), (0.92, 0.25), (0.92, 0.92), (0.08, 0.92), (0.08, 0.08)]);
            line(&mut pb, &[(0.28, 0.08), (0.28, 0.35), (0.65, 0.35), (0.65, 0.08)]);
            line(&mut pb, &[(0.25, 0.92), (0.25, 0.6), (0.75, 0.6), (0.75, 0.92)]);
        }
        Action::Copy | Action::Done => {
            line(&mut pb, &[(0.08, 0.55), (0.38, 0.85), (0.92, 0.2)]);
        }
    }
    if let Some((f, c)) = fill {
        pm.fill_path(&f, &paint(c), sk::FillRule::Winding, sk::Transform::identity(), None);
    }
    if let Some(path) = pb.finish() {
        let w = (s / 12.0).max(1.2);
        let ink = if matches!(action, Action::Copy | Action::Done) { accent } else { ink };
        pm.stroke_path(&path, &paint(ink), &stroke(w), sk::Transform::identity(), None);
    }
}

/// Paints a toolbar into `target` (desktop pixels, origin 0,0).
pub fn draw_toolbar(target: &mut Image, bar: &Bar<Action>, active: Option<Tool>, hover: Option<Action>, enabled: &dyn Fn(Action) -> bool, theme: Rgba) {
    let bg = Rgba::rgb(250, 250, 250);
    let ink = Rgba::rgb(60, 60, 60);
    let off = Rgba::rgb(190, 190, 190);
    with_canvas(target, |pm| {
        if let Some(p) = rect_path(bar.rect) {
            pm.fill_path(&p, &paint(bg), sk::FillRule::Winding, sk::Transform::identity(), None);
            pm.stroke_path(&p, &paint(Rgba::rgb(200, 200, 200)), &stroke(1.0), sk::Transform::identity(), None);
        }
        for &(a, r) in &bar.items {
            let is_active = matches!(a, Action::Tool(t) if Some(t) == active);
            if is_active || hover == Some(a) {
                let tint = if is_active { Rgba::rgba(theme.r, theme.g, theme.b, 60) } else { Rgba::rgb(228, 228, 228) };
                if let Some(p) = rect_path(r.inflate(-1)) {
                    pm.fill_path(&p, &paint(tint), sk::FillRule::Winding, sk::Transform::identity(), None);
                }
            }
            draw_icon(pm, a, r, if enabled(a) { ink } else { off }, theme);
        }
    });
}

/// Paints the property bar: size dots, variant/fill toggles, palette.
#[allow(clippy::too_many_arguments)]
pub fn draw_props(target: &mut Image, bar: &Bar<Prop>, sizes: &[f32], size_index: usize, palette: &[Rgba], color: Rgba, variant_icon: Action, theme: Rgba) {
    let ink = Rgba::rgb(60, 60, 60);
    with_canvas(target, |pm| {
        if let Some(p) = rect_path(bar.rect) {
            pm.fill_path(&p, &paint(Rgba::rgb(250, 250, 250)), sk::FillRule::Winding, sk::Transform::identity(), None);
            pm.stroke_path(&p, &paint(Rgba::rgb(200, 200, 200)), &stroke(1.0), sk::Transform::identity(), None);
        }
        let max = sizes.iter().cloned().fold(1.0f32, f32::max);
        for &(prop, r) in &bar.items {
            match prop {
                Prop::Size(i) => {
                    let rad = 2.0 + (r.width as f32 * 0.32 - 2.0) * (sizes.get(i).copied().unwrap_or(1.0) / max);
                    let (cx, cy) = (r.x as f32 + r.width as f32 / 2.0, r.y as f32 + r.height as f32 / 2.0);
                    if let Some(c) = sk::PathBuilder::from_circle(cx, cy, rad) {
                        pm.fill_path(&c, &paint(if i == size_index { theme } else { ink }), sk::FillRule::Winding, sk::Transform::identity(), None);
                    }
                }
                Prop::Variant => draw_icon(pm, variant_icon, r, ink, theme),
                Prop::Fill => {
                    if let Some(p) = rect_path(r.inflate(-r.width / 4)) {
                        pm.fill_path(&p, &paint(color), sk::FillRule::Winding, sk::Transform::identity(), None);
                    }
                }
                Prop::Custom => {
                    // The current colour, with a small rainbow corner.
                    let sq = r.inflate(-(r.width / 8));
                    if let Some(p) = rect_path(sq) {
                        pm.fill_path(&p, &paint(Rgba::rgb(color.r, color.g, color.b)), sk::FillRule::Winding, sk::Transform::identity(), None);
                        pm.stroke_path(&p, &paint(Rgba::rgb(150, 150, 150)), &stroke(1.0), sk::Transform::identity(), None);
                    }
                    let q = (sq.width / 3).max(3);
                    let corner = [Rgba::rgb(237, 28, 36), Rgba::rgb(255, 201, 14), Rgba::rgb(34, 177, 76), Rgba::rgb(0, 162, 232)];
                    for (k, c) in corner.iter().enumerate() {
                        let x = sq.right() - q + (k as i32 % 2) * q / 2;
                        let y = sq.bottom() - q + (k as i32 / 2) * q / 2;
                        if let Some(p) = rect_path(Rect::new(x, y, (q / 2).max(1), (q / 2).max(1))) {
                            pm.fill_path(&p, &paint(*c), sk::FillRule::Winding, sk::Transform::identity(), None);
                        }
                    }
                }
                Prop::Color(i) => {
                    let c = palette.get(i).copied().unwrap_or(Rgba::BLACK);
                    if let Some(p) = rect_path(r) {
                        pm.fill_path(&p, &paint(c), sk::FillRule::Winding, sk::Transform::identity(), None);
                        let edge = if c == color { theme } else { Rgba::rgb(170, 170, 170) };
                        pm.stroke_path(&p, &paint(edge), &stroke(if c == color { 2.0 } else { 1.0 }), sk::Transform::identity(), None);
                    }
                }
            }
        }
    });
}

/// mspaint's 20-color board, which the reference's palette follows.
pub const DEFAULT_PALETTE: [Rgba; 20] = [
    Rgba::rgb(0, 0, 0),
    Rgba::rgb(127, 127, 127),
    Rgba::rgb(136, 0, 21),
    Rgba::rgb(237, 28, 36),
    Rgba::rgb(255, 127, 39),
    Rgba::rgb(255, 242, 0),
    Rgba::rgb(34, 177, 76),
    Rgba::rgb(0, 162, 232),
    Rgba::rgb(63, 72, 204),
    Rgba::rgb(163, 73, 164),
    Rgba::rgb(255, 255, 255),
    Rgba::rgb(195, 195, 195),
    Rgba::rgb(185, 122, 87),
    Rgba::rgb(255, 174, 201),
    Rgba::rgb(255, 201, 14),
    Rgba::rgb(239, 228, 176),
    Rgba::rgb(181, 230, 29),
    Rgba::rgb(153, 217, 234),
    Rgba::rgb(112, 146, 190),
    Rgba::rgb(200, 191, 231),
];
