//! Annotations as plain data.

use sp_core::Rgba;

/// A point in image pixels (fractional).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Pt {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn dist(self, o: Pt) -> f32 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }
}

/// An axis-aligned rectangle in image pixels (before the item's rotation).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Box2 {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    /// The box spanned by two corners in any order.
    pub fn from_corners(a: Pt, b: Pt) -> Self {
        Self::new(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
    }
    pub fn center(&self) -> Pt {
        Pt::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, p: Pt) -> bool {
        p.x >= self.x && p.y >= self.y && p.x <= self.x + self.w && p.y <= self.y + self.h
    }
    pub fn union(&self, o: &Box2) -> Box2 {
        let x0 = self.x.min(o.x);
        let y0 = self.y.min(o.y);
        Box2::new(x0, y0, (self.x + self.w).max(o.x + o.w) - x0, (self.y + self.h).max(o.y + o.h) - y0)
    }
    pub fn inflate(&self, d: f32) -> Box2 {
        Box2::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    pub fn of_points(points: &[Pt]) -> Box2 {
        let mut it = points.iter();
        let Some(first) = it.next() else { return Box2::default() };
        let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
        for p in it {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        Box2::new(x0, y0, x1 - x0, y1 - y0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Rect,
    Ellipse,
}

/// How a closed shape is painted (toolbar: outline, filled, fill with stroke).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fill {
    #[default]
    Outline,
    Filled,
    /// Filled with the fill color, outlined with the pen color.
    FillWithStroke,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    pub color: Rgba,
    pub width: f32,
    pub dash: Dash,
}

impl Default for Pen {
    fn default() -> Self {
        // The reference's default pen: #ED1C24, 2.4 px (seen in its records).
        Self { color: Rgba::rgb(237, 28, 36), width: 2.4, dash: Dash::Solid }
    }
}

/// Decoration at a line end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineEnd {
    #[default]
    None,
    /// Filled triangular head.
    Arrow,
    /// Outlined triangular head.
    HollowArrow,
    /// Two strokes (an open "V").
    OpenArrow,
    /// Filled dot.
    Dot,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectKind {
    /// Square tiles of this size in pixels.
    Mosaic { tile: u32 },
    /// Gaussian blur of this radius (σ = radius / 2.2).
    Blur { radius: f32 },
}

/// The area an effect, the eraser or the highlighter covers.
#[derive(Clone, Debug, PartialEq)]
pub enum Area {
    /// A freehand brush stroke of this width.
    Brush { points: Vec<Pt>, width: f32 },
    /// A rectangle or ellipse.
    Shape { shape: Shape, bounds: Box2 },
}

/// A font request; resolved by the platform text shaper.
#[derive(Clone, Debug, PartialEq)]
pub struct FontSpec {
    pub family: String,
    /// Pixel size.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
}

impl Default for FontSpec {
    fn default() -> Self {
        Self { family: String::new(), size: 18.0, bold: false, italic: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub font: FontSpec,
    pub color: Rgba,
    /// Outline drawn around the glyphs (color, width).
    pub outline: Option<(Rgba, f32)>,
    /// Box filled behind the text.
    pub background: Option<Rgba>,
    /// Drop shadow behind the glyphs (only drawn for opaque text).
    pub shadow: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    /// Rectangle, rounded rectangle or ellipse.
    Shape { shape: Shape, bounds: Box2, pen: Pen, fill: Fill, fill_color: Rgba, corner_radius: f32 },
    /// Line strip or single line, optionally with arrow heads.
    Line { points: Vec<Pt>, pen: Pen, start: LineEnd, end: LineEnd },
    /// Freehand pen; `smooth` fits curves through the simplified stroke.
    Pencil { points: Vec<Pt>, pen: Pen, smooth: bool },
    /// Translucent highlighter (the color carries the alpha).
    Marker { area: Area, color: Rgba },
    /// Mosaic or blur of what lies beneath.
    Effect { area: Area, effect: EffectKind },
    /// Restores the original image beneath (removing annotations).
    Eraser { area: Area },
    /// Text anchored at the top-left corner of `origin`.
    Text { text: String, origin: Pt, style: TextStyle },
    /// Numbered marker: a disc with its number. Markers count per `group`.
    Number { center: Pt, radius: f32, value: i32, group: u32, color: Rgba, text_color: Rgba },
    /// A magnified copy of `source` drawn into `target`, with a frame.
    Magnify { source: Box2, target: Box2, pen: Pen },
}

/// A placed annotation: what it is and how it is rotated.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: ItemKind,
    /// Rotation in degrees around the centre of the item's bounds.
    pub rotation: f32,
}

impl Item {
    pub fn new(kind: ItemKind) -> Self {
        Self { kind, rotation: 0.0 }
    }

    /// Bounds before rotation, including the stroke and decorations.
    pub fn local_bounds(&self) -> Box2 {
        match &self.kind {
            ItemKind::Shape { bounds, pen, .. } => bounds.inflate(pen.width / 2.0 + 1.0),
            ItemKind::Line { points, pen, start, end } => {
                let head = if *start != LineEnd::None || *end != LineEnd::None { crate::render::arrow_size(pen.width) } else { 0.0 };
                Box2::of_points(points).inflate(pen.width / 2.0 + head + 1.0)
            }
            ItemKind::Pencil { points, pen, .. } => Box2::of_points(points).inflate(pen.width / 2.0 + 1.0),
            ItemKind::Marker { area, .. } | ItemKind::Effect { area, .. } | ItemKind::Eraser { area } => area_bounds(area),
            ItemKind::Text { origin, style, text } => {
                // Rough estimate; the renderer uses the shaper's real extent.
                let lines = text.lines().count().max(1) as f32;
                let longest = text.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32;
                Box2::new(origin.x, origin.y, longest * style.font.size * 0.6 + 4.0, lines * style.font.size * 1.3 + 4.0)
            }
            ItemKind::Number { center, radius, .. } => Box2::new(center.x - radius, center.y - radius, 2.0 * radius, 2.0 * radius).inflate(1.0),
            ItemKind::Magnify { target, pen, .. } => target.inflate(pen.width / 2.0 + 1.0),
        }
    }

    /// Bounds after rotation (axis-aligned).
    pub fn bounds(&self) -> Box2 {
        let b = self.local_bounds();
        if self.rotation == 0.0 {
            return b;
        }
        let c = b.center();
        let corners = [Pt::new(b.x, b.y), Pt::new(b.x + b.w, b.y), Pt::new(b.x, b.y + b.h), Pt::new(b.x + b.w, b.y + b.h)];
        let rotated: Vec<Pt> = corners.iter().map(|&p| rotate(p, c, self.rotation)).collect();
        Box2::of_points(&rotated)
    }

    /// Moves the item by (dx, dy).
    pub fn translate(&mut self, dx: f32, dy: f32) {
        let mv = |p: &mut Pt| {
            p.x += dx;
            p.y += dy;
        };
        let mvb = |b: &mut Box2| {
            b.x += dx;
            b.y += dy;
        };
        match &mut self.kind {
            ItemKind::Shape { bounds, .. } => mvb(bounds),
            ItemKind::Line { points, .. } | ItemKind::Pencil { points, .. } => points.iter_mut().for_each(mv),
            ItemKind::Marker { area, .. } | ItemKind::Effect { area, .. } | ItemKind::Eraser { area } => match area {
                Area::Brush { points, .. } => points.iter_mut().for_each(mv),
                Area::Shape { bounds, .. } => mvb(bounds),
            },
            ItemKind::Text { origin, .. } => mv(origin),
            ItemKind::Number { center, .. } => mv(center),
            ItemKind::Magnify { target, .. } => mvb(target),
        }
    }
}

pub fn area_bounds(area: &Area) -> Box2 {
    match area {
        Area::Brush { points, width } => Box2::of_points(points).inflate(width / 2.0 + 1.0),
        Area::Shape { bounds, .. } => *bounds,
    }
}

/// Rotates `p` around `c` by `deg` degrees (clockwise on screen).
pub fn rotate(p: Pt, c: Pt, deg: f32) -> Pt {
    let (s, co) = deg.to_radians().sin_cos();
    let (dx, dy) = (p.x - c.x, p.y - c.y);
    Pt::new(c.x + dx * co - dy * s, c.y + dx * s + dy * co)
}
