//! The snipping window as a state machine.
//!
//! The shell feeds [`Input`]s and receives [`Effect`]s (repaint rectangles,
//! cursor shapes, outputs, …); [`Snipper::render`] composes any rectangle of
//! the frame into a BGRA buffer the size of the captured desktop.

use sp_core::{ColorFormat, Point, Rect, Rgba};
use sp_image::{Image, Order};
use sp_paint::text::TextShaper;
use sp_paint::{Area, Box2, Dash, EffectKind, Fill, FontSpec, Item, ItemId, ItemKind, LineEnd, Pen, Pt, RenderContext, Scene, Shape, TextStyle};
use tiny_skia as sk;

use crate::detect::Regions;
use crate::input::{Button, Input, Key, Mods};
use crate::toolbar::{self, Action, Bar, Prop, Tool, DEFAULT_PALETTE};

/// One monitor of the virtual desktop, in desktop pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub rect: Rect,
    /// DPI scale (1.0 = 96 DPI).
    pub scale: f32,
}

/// What a snip starts from.
#[derive(Clone, Debug)]
pub struct SnipSource {
    /// The whole virtual desktop, BGRA.
    pub screen: Image,
    pub monitors: Vec<Monitor>,
    pub regions: Regions,
    /// Cursor image and its top-left position in desktop pixels.
    pub cursor: Option<(Image, Point)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnipConfig {
    pub mask: Rgba,
    pub theme: Rgba,
    pub border_width: f32,
    pub detect_windows: bool,
    pub detect_elements: bool,
    pub show_cursor: bool,
    pub magnifier: bool,
    pub magnifier_pixels: u32,
    pub magnifier_grid: bool,
    pub color_format: ColorFormat,
    pub copy_without_hash: bool,
    pub aux_lines: bool,
    pub anchors_threshold: i32,
    pub enter_action: OutputKind,
    pub double_click_action: OutputKind,
    pub middle_click_action: OutputKind,
    pub corner_radius: f32,
    pub palette: Vec<Rgba>,
    /// Key-binding tips panel.
    pub show_tips: bool,
    /// The magnifier's key hint line.
    pub magnifier_tips: bool,
    /// Alt never toggles auxiliary lines.
    pub no_aux_toggle: bool,
}

impl Default for SnipConfig {
    fn default() -> Self {
        Self {
            mask: Rgba::rgba(0, 0, 0, 110),
            theme: Rgba::rgb(30, 144, 255),
            border_width: 1.0,
            detect_windows: true,
            detect_elements: false,
            show_cursor: false,
            magnifier: true,
            magnifier_pixels: 17,
            magnifier_grid: false,
            color_format: ColorFormat::Rgb,
            copy_without_hash: false,
            aux_lines: false,
            anchors_threshold: 0,
            enter_action: OutputKind::Copy,
            double_click_action: OutputKind::Copy,
            middle_click_action: OutputKind::Pin,
            corner_radius: 0.0,
            palette: DEFAULT_PALETTE.to_vec(),
            show_tips: true,
            magnifier_tips: true,
            no_aux_toggle: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    Copy,
    Save,
    QuickSave,
    Pin,
    Print,
    CopyAsFile,
    Ocr,
    Barcode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Arrow,
    Cross,
    Move,
    SizeNS,
    SizeWE,
    SizeNWSE,
    SizeNESW,
    Hand,
    IBeam,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextRequest {
    /// Top-left of the text in desktop pixels.
    pub at: Pt,
    pub font: FontSpec,
    pub color: Rgba,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Redraw(Rect),
    Cursor(CursorShape),
    /// Move the system cursor by this many pixels (W/A/S/D).
    MoveCursor(i32, i32),
    /// The user chose an output; render with [`Snipper::output_image`].
    Finish { kind: OutputKind, with_shadow: bool },
    Abort,
    CopyText(String),
    EditText(TextRequest),
    /// Previous (-1) or next (+1) history record.
    History(i32),
    /// Recapture the screen, keeping selection and annotations.
    Refresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    Detect,
    Pending { start: Pt },
    Selecting { anchor: Pt },
    Selected,
    Moving { grab: Pt, orig: Rect },
    Resizing { handle: Handle, orig: Rect },
    Drawing { start: Pt },
    /// Line strip being built point by point.
    Strip,
    DraggingItem { id: ItemId, grab: Pt, orig: Item },
    EditingText { at: Pt, replaces: Option<ItemId> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolStyle {
    pub sizes: [f32; 3],
    pub size_index: usize,
    pub width: f32,
    pub color: Rgba,
    /// Rect→ellipse, line→arrow, mosaic→blur, pencil smoothing, text outline.
    pub variant: bool,
    /// Filled shape / rectangle-area mode for marker, effect and eraser.
    pub fill: bool,
}

impl ToolStyle {
    fn new(sizes: [f32; 3], color: Rgba, variant: bool) -> Self {
        Self { sizes, size_index: 0, width: sizes[0], color, variant, fill: false }
    }
}

fn default_style(t: Tool) -> ToolStyle {
    let red = Rgba::rgb(237, 28, 36);
    match t {
        Tool::Shape => ToolStyle::new([2.0, 4.0, 8.0], red, false),
        Tool::Line => ToolStyle::new([2.0, 4.0, 8.0], red, true),
        Tool::Pencil => ToolStyle::new([2.0, 4.0, 8.0], red, true),
        Tool::Marker => ToolStyle::new([10.0, 16.0, 26.0], Rgba::rgba(255, 242, 0, 110), false),
        Tool::Effect => ToolStyle::new([8.0, 14.0, 22.0], Rgba::BLACK, false),
        Tool::Text => ToolStyle::new([16.0, 22.0, 30.0], red, false),
        Tool::Eraser => ToolStyle::new([12.0, 24.0, 40.0], Rgba::BLACK, false),
        Tool::Number => ToolStyle::new([10.0, 14.0, 20.0], red, false),
        Tool::Magnify => ToolStyle::new([2.0, 3.0, 4.0], Rgba::rgb(30, 144, 255), false),
    }
}

pub struct Snipper {
    pub cfg: SnipConfig,
    src: SnipSource,
    /// Screenshot as shown and output (with the cursor when enabled).
    original: Image,
    /// `original` darkened by the mask color.
    masked: Image,
    phase: Phase,
    selection: Option<Rect>,
    pointer: Pt,
    hover: Option<Rect>,
    element_mode: bool,
    element_level: u32,
    pub scene: Scene,
    tool: Option<Tool>,
    styles: Vec<(Tool, ToolStyle)>,
    drawing: Option<Item>,
    strip: Vec<Pt>,
    toolbar_visible: bool,
    magnifier_forced: bool,
    /// Full-screen auxiliary lines (a single Alt press toggles them).
    aux_on: bool,
    /// Alt is down and nothing else happened yet (a tap, not a modifier).
    alt_pending: bool,
    history_areas: Vec<Rect>,
    area_index: usize,
    format_index: usize,
    shift_held: bool,
    /// Chrome drawn by the last render, to repaint what moves.
    shown: Vec<Rect>,
}

const DRAG_THRESHOLD: f32 = 3.0;

impl Snipper {
    pub fn new(src: SnipSource, cfg: SnipConfig) -> Self {
        let format_index = ColorFormat::ALL.iter().position(|f| *f == cfg.color_format).unwrap_or(0);
        let mut s = Self {
            original: Image::new(0, 0, Order::Bgra),
            masked: Image::new(0, 0, Order::Bgra),
            src,
            phase: Phase::Detect,
            selection: None,
            pointer: Pt::new(-1000.0, -1000.0),
            hover: None,
            element_mode: cfg.detect_elements,
            element_level: 0,
            scene: Scene::new(),
            tool: None,
            styles: Tool::ALL.iter().map(|&t| (t, default_style(t))).collect(),
            drawing: None,
            strip: Vec::new(),
            toolbar_visible: true,
            magnifier_forced: false,
            aux_on: cfg.aux_lines,
            alt_pending: false,
            history_areas: Vec::new(),
            area_index: 0,
            format_index,
            shift_held: false,
            shown: Vec::new(),
            cfg,
        };
        s.prepare();
        s
    }

    /// Rebuilds the shown and masked screenshots (new capture or cursor toggle).
    fn prepare(&mut self) {
        // Without a cursor the shown image is the capture itself (no copy).
        self.original = match (&self.src.cursor, self.cfg.show_cursor) {
            (Some((img, at)), true) => {
                let mut o = self.src.screen.clone();
                sp_image::composite::blend(&mut o, img, at.x, at.y, 255);
                o
            }
            _ => Image::new(0, 0, Order::Bgra),
        };
        let shown = if self.original.width() == 0 { &self.src.screen } else { &self.original };
        // masked = shown·(1−a) + mask·a in 8.8 fixed point (vectorizable u16 math).
        let m = self.cfg.mask;
        let a = u16::from(m.a);
        let k = (((255 - a) as u32 * 256 + 127) / 255) as u16;
        let mc = sp_image::buffer::premultiply(Rgba::rgb(m.r, m.g, m.b), Order::Bgra);
        let b: [u16; 4] = std::array::from_fn(|c| if c == 3 { 0 } else { ((u32::from(mc[c]) * u32::from(a) * 256 / 255) as u16).saturating_add(128) });
        let src = shown.data();
        let mut data = vec![0u8; src.len()];
        for (o, p) in data.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
            for c in 0..3 {
                o[c] = ((u16::from(p[c]) * k + b[c]) >> 8) as u8;
            }
            o[3] = 255;
        }
        self.masked = Image::from_raw(shown.width(), shown.height(), Order::Bgra, data).unwrap();
    }

    /// The screenshot as shown and output (with the cursor when enabled).
    fn shown(&self) -> &Image {
        if self.original.width() == 0 { &self.src.screen } else { &self.original }
    }

    pub fn source(&self) -> &SnipSource {
        &self.src
    }

    pub fn bounds(&self) -> Rect {
        self.shown().bounds()
    }

    pub fn selection(&self) -> Option<Rect> {
        self.selection
    }

    pub fn tool(&self) -> Option<Tool> {
        self.tool
    }

    pub fn style(&self, t: Tool) -> &ToolStyle {
        &self.styles.iter().find(|(x, _)| *x == t).unwrap().1
    }

    fn style_mut(&mut self, t: Tool) -> &mut ToolStyle {
        &mut self.styles.iter_mut().find(|(x, _)| *x == t).unwrap().1
    }

    /// Remembered areas of earlier snips (R / Shift+R).
    pub fn set_history_areas(&mut self, areas: Vec<Rect>) {
        self.history_areas = areas;
    }

    /// Starts with a fixed selection (`snip --area`, `--last`, `--full`).
    pub fn set_selection(&mut self, r: Rect) -> Vec<Effect> {
        let before = self.chrome_rects();
        self.selection = r.intersect(self.bounds());
        self.phase = if self.selection.is_some() { Phase::Selected } else { Phase::Detect };
        self.damage(before)
    }

    /// Replaces the screenshot (refresh or history replay), keeping selection and scene.
    pub fn replace_source(&mut self, src: SnipSource) -> Vec<Effect> {
        self.src = src;
        self.prepare();
        vec![Effect::Redraw(self.bounds())]
    }

    fn monitor_at(&self, p: Point) -> Monitor {
        self.src
            .monitors
            .iter()
            .find(|m| m.rect.contains(p))
            .or_else(|| self.src.monitors.first())
            .copied()
            .unwrap_or(Monitor { rect: self.bounds(), scale: 1.0 })
    }

    fn scale(&self) -> f32 {
        let p = self.selection.map(|r| Point::new(r.x + r.width / 2, r.y + r.height / 2)).unwrap_or(ipt(self.pointer));
        self.monitor_at(p).scale
    }

    fn highlight(&self) -> Option<Rect> {
        self.selection.or(if matches!(self.phase, Phase::Detect | Phase::Pending { .. }) { self.hover } else { None })
    }

    fn toolbar(&self) -> Option<Bar<Action>> {
        let sel = self.selection?;
        if !self.toolbar_visible || matches!(self.phase, Phase::Selecting { .. } | Phase::Detect | Phase::Pending { .. }) {
            return None;
        }
        let screen = self.monitor_at(Point::new(sel.x + sel.width / 2, sel.y + sel.height / 2)).rect;
        Some(toolbar::layout_toolbar(sel, screen, self.scale()))
    }

    fn propbar(&self, tb: &Bar<Action>) -> Option<Bar<Prop>> {
        let t = self.tool?;
        let screen = self.monitor_at(Point::new(tb.rect.x, tb.rect.y)).rect;
        let toggles = match t {
            Tool::Shape | Tool::Marker | Tool::Effect | Tool::Eraser => 2,
            Tool::Line | Tool::Pencil | Tool::Text => 1,
            Tool::Number | Tool::Magnify => 0,
        };
        let colors = if matches!(t, Tool::Effect | Tool::Eraser) { 0 } else { self.cfg.palette.len() };
        Some(toolbar::layout_props(tb, screen, self.scale(), 3, colors, toggles))
    }

    fn magnifier_rect(&self) -> Option<Rect> {
        let show = self.magnifier_forced
            || (self.cfg.magnifier && matches!(self.phase, Phase::Detect | Phase::Pending { .. } | Phase::Selecting { .. } | Phase::Resizing { .. }));
        if !show || !self.bounds().contains(ipt(self.pointer)) {
            return None;
        }
        let scale = self.scale();
        let cell = (7.0 * scale).round() as i32;
        let n = self.cfg.magnifier_pixels as i32;
        let w = n * cell;
        let lines = if self.cfg.magnifier_tips { 3.0 } else { 2.0 };
        let h = w + (20.0 * lines * scale).round() as i32;
        let screen = self.monitor_at(ipt(self.pointer)).rect;
        let off = (20.0 * scale) as i32;
        let p = ipt(self.pointer);
        let x = if p.x + off + w <= screen.right() { p.x + off } else { p.x - off - w };
        let y = if p.y + off + h <= screen.bottom() { p.y + off } else { p.y - off - h };
        Some(Rect::new(x, y, w, h))
    }

    /// Key-binding tips for the current state.
    fn tips(&self) -> Vec<(&'static str, &'static str)> {
        match (&self.phase, self.tool) {
            (Phase::Detect | Phase::Pending { .. }, _) => vec![
                ("Drag", "Select an area"),
                ("Click", "Snip the highlighted window"),
                ("Tab / Wheel", "Windows ↔ UI elements"),
                ("Ctrl+A", "Whole screen"),
                ("W A S D", "Move the cursor 1 px"),
                (", .", "Earlier snips"),
                ("Alt", "Auxiliary lines"),
                ("Esc", "Quit"),
            ],
            (Phase::Selecting { .. }, _) => vec![("Shift", "Square"), ("Alt", "Auxiliary lines"), ("Right-click", "Cancel")],
            (Phase::Strip, _) => vec![("Click", "Add a point"), ("Right-click / Enter", "Finish the line"), ("Esc", "Finish the line")],
            (Phase::EditingText { .. }, _) => vec![("Esc / click outside", "Finish the text")],
            (_, Some(t)) => {
                let variant = match t {
                    Tool::Shape => "Rectangle ↔ ellipse",
                    Tool::Line => "Line ↔ arrow",
                    Tool::Effect => "Mosaic ↔ blur",
                    Tool::Pencil => "Smoothing on/off",
                    _ => "Variant",
                };
                vec![
                    ("Wheel / 1 2", "Pen width"),
                    ("Tab", variant),
                    ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
                    ("Delete", "Remove the dragged shape"),
                    ("Right-click / Esc", "Done with the tool"),
                    ("Enter", "Copy"),
                ]
            }
            _ => vec![
                ("Enter / Double-click", "Copy"),
                ("Ctrl+S / Ctrl+Shift+S", "Save / quick save"),
                ("Ctrl+T / Middle-click", "Pin to screen"),
                ("Arrows", "Move 1 px"),
                ("Ctrl / Shift+Arrows", "Grow / shrink 1 px"),
                ("Ctrl+1…9", "Annotation tools"),
                ("Space", "Show / hide the toolbar"),
                ("Right-click", "Select again"),
            ],
        }
    }

    fn tips_layout(&self) -> Option<(Rect, f32, i32, i32)> {
        if !self.cfg.show_tips {
            return None;
        }
        let tips = self.tips();
        let scale = self.scale();
        let screen = self.monitor_at(ipt(self.pointer)).rect;
        let line_h = (19.0 * scale).round() as i32;
        let key_w = (150.0 * scale).round() as i32;
        let act_w = (175.0 * scale).round() as i32;
        let pad = (8.0 * scale).round() as i32;
        let (w, h) = (key_w + act_w + 2 * pad, tips.len() as i32 * line_h + 2 * pad);
        let margin = (14.0 * scale).round() as i32;
        let (x0, x1) = (screen.x + margin, screen.right() - margin - w);
        let (y0, y1) = (screen.y + margin, screen.bottom() - margin - h);
        // Corners in order of preference; skip any near the cursor or over
        // the selection, the toolbars or the magnifier.
        let mut avoid: Vec<Rect> = self.selection.into_iter().collect();
        if let Some(tb) = self.toolbar() {
            avoid.push(tb.rect);
            if let Some(pb) = self.propbar(&tb) {
                avoid.push(pb.rect);
            }
        }
        avoid.extend(self.magnifier_rect());
        let near = (40.0 * scale) as i32;
        let free = |r: &Rect| !r.inflate(near).contains(ipt(self.pointer)) && avoid.iter().all(|a| a.intersect(*r).is_none());
        let r = [Rect::new(x0, y1, w, h), Rect::new(x1, y1, w, h), Rect::new(x0, y0, w, h), Rect::new(x1, y0, w, h)].into_iter().find(free)?;
        Some((r, 12.0 * scale, line_h, key_w))
    }

    fn label_rect(&self) -> Option<Rect> {
        let h = self.highlight()?;
        let scale = self.scale();
        let lh = (20.0 * scale).round() as i32;
        let lw = (110.0 * scale).round() as i32;
        let y = if h.y - lh - 2 >= self.bounds().y { h.y - lh - 2 } else { h.y + 2 };
        Some(Rect::new(h.x, y, lw, lh))
    }

    /// Auxiliary lines: a cross through the cursor and, with a selection,
    /// its edges extended across the desktop (fainter).
    fn aux_lines(&self) -> Vec<(Rect, u8)> {
        if !self.aux_on {
            return Vec::new();
        }
        let b = self.bounds();
        let p = ipt(self.pointer);
        let mut v = Vec::new();
        if b.contains(p) {
            v.push((Rect::new(b.x, p.y, b.width, 1), 170));
            v.push((Rect::new(p.x, b.y, 1, b.height), 170));
        }
        if let Some(s) = self.selection {
            for r in [
                Rect::new(b.x, s.y, b.width, 1),
                Rect::new(b.x, s.bottom() - 1, b.width, 1),
                Rect::new(s.x, b.y, 1, b.height),
                Rect::new(s.right() - 1, b.y, 1, b.height),
            ] {
                v.push((r, 70));
            }
        }
        v
    }

    /// Everything drawn on top of the screenshot, for damage tracking.
    fn chrome_rects(&self) -> Vec<Rect> {
        let mut v = Vec::new();
        if let Some(h) = self.highlight() {
            v.push(h.inflate((6.0 * self.scale()).ceil() as i32 + 2));
        }
        v.extend(self.label_rect());
        if let Some(tb) = self.toolbar() {
            v.push(tb.rect.inflate(1));
            if let Some(pb) = self.propbar(&tb) {
                v.push(pb.rect.inflate(1));
            }
        }
        v.extend(self.magnifier_rect().map(|r| r.inflate(2)));
        v.extend(self.aux_lines().into_iter().map(|(r, _)| r.inflate(1)));
        v.extend(self.tips_layout().map(|(r, ..)| r.inflate(1)));
        if let Some(it) = &self.drawing {
            v.push(to_rect(it.bounds()).inflate(2));
        }
        v
    }

    fn damage(&mut self, before: Vec<Rect>) -> Vec<Effect> {
        let after = self.chrome_rects();
        let mut out: Vec<Effect> = Vec::new();
        for r in before.iter().chain(after.iter()) {
            if let Some(r) = r.intersect(self.bounds()) {
                out.push(Effect::Redraw(r));
            }
        }
        self.shown = after;
        out
    }

    /// Handles one input event.
    pub fn handle(&mut self, input: Input) -> Vec<Effect> {
        let before = self.chrome_rects();
        let scene_before = self.scene.len();
        let mut fx = Vec::new();
        match input {
            Input::Move(p) => self.on_move(p, &mut fx),
            Input::Down(p, b, m) => self.on_down(p, b, m, &mut fx),
            Input::Up(p, b, m) => self.on_up(p, b, m, &mut fx),
            Input::DoubleClick(p, b, m) => self.on_double(p, b, m, &mut fx),
            Input::Wheel(p, d, m) => self.on_wheel(p, d, m, &mut fx),
            Input::KeyDown(k, m) => self.on_key(k, m, &mut fx),
            Input::KeyUp(k, _) => {
                if k == Key::Alt {
                    self.magnifier_forced = false;
                    if std::mem::take(&mut self.alt_pending) && !self.cfg.no_aux_toggle {
                        self.aux_on = !self.aux_on;
                    }
                }
                if k == Key::Shift {
                    self.shift_held = false;
                }
            }
            Input::TextCommitted(text) => self.commit_text(text),
            Input::TextCancelled => {
                if let Phase::EditingText { .. } = self.phase {
                    self.phase = Phase::Selected;
                }
            }
        }
        let mut damage = self.damage(before);
        if self.scene.len() != scene_before || matches!(fx.last(), Some(Effect::Redraw(_))) {
            if let Some(s) = self.selection {
                damage.push(Effect::Redraw(s));
            }
        }
        fx.extend(damage);
        fx
    }

    fn on_move(&mut self, p: Pt, fx: &mut Vec<Effect>) {
        self.pointer = p;
        let ip = ipt(p);
        match self.phase.clone() {
            Phase::Detect => {
                self.hover = self.detect_at(ip);
                fx.push(Effect::Cursor(CursorShape::Cross));
            }
            Phase::Pending { start } => {
                if start.dist(p) >= DRAG_THRESHOLD {
                    self.phase = Phase::Selecting { anchor: start };
                    self.on_move(p, fx);
                }
            }
            Phase::Selecting { anchor } => {
                self.selection = Some(self.drag_rect(anchor, p, self.mods_square()));
            }
            Phase::Moving { grab, orig } => {
                let (dx, dy) = ((p.x - grab.x).round() as i32, (p.y - grab.y).round() as i32);
                let b = self.bounds();
                let x = (orig.x + dx).clamp(b.x, b.right() - orig.width);
                let y = (orig.y + dy).clamp(b.y, b.bottom() - orig.height);
                self.selection = Some(Rect::new(x, y, orig.width, orig.height));
            }
            Phase::Resizing { handle, orig } => {
                self.selection = Some(resize(orig, handle, ip).intersect(self.bounds()).unwrap_or(orig));
            }
            Phase::Drawing { start } => self.update_drawing(start, p),
            Phase::DraggingItem { id, grab, orig } => {
                let mut it = orig.clone();
                it.translate(p.x - grab.x, p.y - grab.y);
                self.drawing = Some(it);
                let _ = id;
            }
            Phase::Strip => {
                if let Some(last) = self.strip.last().copied() {
                    let mut pts = self.strip.clone();
                    pts.push(p);
                    let _ = last;
                    self.drawing = Some(self.line_item(pts));
                }
            }
            Phase::Selected | Phase::EditingText { .. } => {
                fx.push(Effect::Cursor(self.cursor_at(p)));
            }
        }
    }

    fn mods_square(&self) -> bool {
        self.shift_held
    }

    fn drag_rect(&self, a: Pt, b: Pt, square: bool) -> Rect {
        let (mut x1, mut y1) = (b.x, b.y);
        if square {
            let s = (b.x - a.x).abs().max((b.y - a.y).abs());
            x1 = a.x + s * (b.x - a.x).signum();
            y1 = a.y + s * (b.y - a.y).signum();
        }
        let r = Rect::from_points(ipt(a), Point::new(x1.round() as i32, y1.round() as i32));
        Rect::new(r.x, r.y, r.width.max(1), r.height.max(1)).intersect(self.bounds()).unwrap_or(r)
    }

    fn detect_at(&self, p: Point) -> Option<Rect> {
        if !self.cfg.detect_windows && !self.element_mode {
            return None;
        }
        let r = if self.element_mode {
            self.src.regions.element_at(p, self.element_level)
        } else {
            self.src.regions.window_at(p)
        };
        r.and_then(|r| r.rect.intersect(self.bounds()))
    }

    fn handle_at(&self, p: Pt) -> Option<Handle> {
        let s = self.selection?;
        let tol = (6.0 * self.scale()).max(4.0);
        let (x, y) = (p.x, p.y);
        let near = |a: f32, b: i32| (a - b as f32).abs() <= tol;
        let within_x = x >= s.x as f32 - tol && x <= s.right() as f32 + tol;
        let within_y = y >= s.y as f32 - tol && y <= s.bottom() as f32 + tol;
        let (l, r, t, b) = (near(x, s.x), near(x, s.right()), near(y, s.y), near(y, s.bottom()));
        Some(match (l, r, t, b) {
            (true, _, true, _) => Handle::NW,
            (_, true, true, _) => Handle::NE,
            (true, _, _, true) => Handle::SW,
            (_, true, _, true) => Handle::SE,
            (true, _, _, _) if within_y => Handle::W,
            (_, true, _, _) if within_y => Handle::E,
            (_, _, true, _) if within_x => Handle::N,
            (_, _, _, true) if within_x => Handle::S,
            _ => return None,
        })
    }

    fn cursor_at(&self, p: Pt) -> CursorShape {
        if let Some(tb) = self.toolbar() {
            if tb.rect.contains(ipt(p)) || self.propbar(&tb).is_some_and(|pb| pb.rect.contains(ipt(p))) {
                return CursorShape::Arrow;
            }
        }
        if self.tool.is_none() {
            if let Some(h) = self.handle_at(p) {
                return match h {
                    Handle::N | Handle::S => CursorShape::SizeNS,
                    Handle::E | Handle::W => CursorShape::SizeWE,
                    Handle::NW | Handle::SE => CursorShape::SizeNWSE,
                    Handle::NE | Handle::SW => CursorShape::SizeNESW,
                };
            }
            if self.selection.is_some_and(|s| s.contains(ipt(p))) {
                return CursorShape::Move;
            }
        } else if self.tool == Some(Tool::Text) {
            return CursorShape::IBeam;
        }
        CursorShape::Cross
    }

    fn on_down(&mut self, p: Pt, b: Button, m: Mods, fx: &mut Vec<Effect>) {
        self.pointer = p;
        self.alt_pending = false;
        self.shift_held = m.shift;
        let ip = ipt(p);
        match b {
            Button::Right => {
                match self.phase {
                    Phase::Strip => self.finish_strip(),
                    Phase::Drawing { .. } => {}
                    _ if self.tool.is_some() => {
                        self.tool = None;
                        self.drawing = None;
                    }
                    _ if self.selection.is_some() && self.scene.is_empty() => {
                        self.selection = None;
                        self.phase = Phase::Detect;
                        self.hover = self.detect_at(ip);
                    }
                    _ if self.selection.is_some() => {}
                    _ => fx.push(Effect::Abort),
                }
                return;
            }
            Button::Middle => {
                if self.selection.is_some_and(|s| s.contains(ip)) {
                    fx.push(Effect::Finish { kind: self.cfg.middle_click_action, with_shadow: m.ctrl });
                }
                return;
            }
            Button::Left => {}
        }
        // Toolbar and property bar.
        if let Some(tb) = self.toolbar() {
            if let Some(a) = tb.hit(ip.x, ip.y) {
                self.on_action(a, m, fx);
                return;
            }
            if let Some(pb) = self.propbar(&tb) {
                if let Some(prop) = pb.hit(ip.x, ip.y) {
                    self.on_prop(prop);
                    return;
                }
                if pb.rect.contains(ip) {
                    return;
                }
            }
            if tb.rect.contains(ip) {
                return;
            }
        }
        match self.phase.clone() {
            Phase::Detect => self.phase = Phase::Pending { start: p },
            Phase::Strip => {
                self.strip.push(p);
                self.drawing = Some(self.line_item(self.strip.clone()));
            }
            Phase::Selected | Phase::EditingText { .. } => {
                if let Some(t) = self.tool {
                    let inside = self.selection.is_some_and(|s| s.contains(ip));
                    if !inside {
                        return;
                    }
                    if let Some(id) = self.scene.item_at(p, 3.0).filter(|_| t != Tool::Text && t != Tool::Number) {
                        let orig = self.scene.get(id).cloned().unwrap();
                        self.phase = Phase::DraggingItem { id, grab: p, orig };
                        return;
                    }
                    match t {
                        Tool::Text => {
                            let st = self.style(Tool::Text).clone();
                            let font = FontSpec { size: st.width * self.scale(), ..Default::default() };
                            self.phase = Phase::EditingText { at: p, replaces: None };
                            fx.push(Effect::EditText(TextRequest { at: p, font, color: st.color, text: String::new() }));
                        }
                        Tool::Number => {
                            let st = self.style(Tool::Number).clone();
                            let value = self.scene.next_number(0, 1);
                            self.scene.add(Item::new(ItemKind::Number {
                                center: p,
                                radius: st.width * self.scale(),
                                value,
                                group: 0,
                                color: st.color,
                                text_color: Rgba::WHITE,
                            }));
                        }
                        _ => {
                            self.phase = Phase::Drawing { start: p };
                            self.update_drawing(p, p);
                        }
                    }
                    return;
                }
                match self.handle_at(p) {
                    Some(h) => self.phase = Phase::Resizing { handle: h, orig: self.selection.unwrap() },
                    None if self.selection.is_some_and(|s| s.contains(ip)) => {
                        self.phase = Phase::Moving { grab: p, orig: self.selection.unwrap() }
                    }
                    None if self.scene.is_empty() => {
                        self.selection = None;
                        self.phase = Phase::Pending { start: p };
                        self.hover = None;
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }

    fn on_up(&mut self, p: Pt, b: Button, _m: Mods, _fx: &mut Vec<Effect>) {
        if b != Button::Left {
            return;
        }
        self.pointer = p;
        match self.phase.clone() {
            Phase::Pending { .. } => {
                // A click: take the detected region, if any.
                if let Some(h) = self.hover {
                    self.selection = Some(h);
                    self.phase = Phase::Selected;
                } else {
                    self.phase = Phase::Detect;
                }
            }
            Phase::Selecting { .. } | Phase::Moving { .. } | Phase::Resizing { .. } => {
                self.phase = Phase::Selected;
                self.record_area();
            }
            Phase::Drawing { start } => {
                let item = self.drawing.take();
                self.phase = Phase::Selected;
                if self.tool == Some(Tool::Line) && start.dist(p) < DRAG_THRESHOLD {
                    // A click starts a line strip.
                    self.strip = vec![start];
                    self.phase = Phase::Strip;
                    return;
                }
                if let Some(item) = item {
                    if meaningful(&item) {
                        self.scene.add(item);
                    }
                }
            }
            Phase::DraggingItem { id, .. } => {
                if let Some(item) = self.drawing.take() {
                    self.scene.modify(id, item);
                }
                self.phase = Phase::Selected;
            }
            _ => {}
        }
    }

    fn on_double(&mut self, p: Pt, b: Button, m: Mods, fx: &mut Vec<Effect>) {
        if b != Button::Left {
            return;
        }
        if self.phase == Phase::Strip {
            self.finish_strip();
            return;
        }
        let on_toolbar = self.toolbar().is_some_and(|tb| tb.rect.contains(ipt(p)));
        if self.tool.is_none() && !on_toolbar && self.selection.is_some_and(|s| s.contains(ipt(p))) {
            fx.push(Effect::Finish { kind: self.cfg.double_click_action, with_shadow: m.ctrl });
        }
    }

    fn on_wheel(&mut self, _p: Pt, d: f32, _m: Mods, _fx: &mut Vec<Effect>) {
        if let Some(t) = self.tool {
            let st = self.style_mut(t);
            st.width = (st.width + d.signum()).clamp(1.0, 200.0);
            return;
        }
        if self.selection.is_none() {
            // The wheel walks UI elements (enters element mode).
            self.element_mode = true;
            let levels = self.src.regions.levels_at(ipt(self.pointer));
            if d > 0.0 {
                self.element_level = (self.element_level + 1).min(levels.saturating_sub(1));
            } else {
                self.element_level = self.element_level.saturating_sub(1);
            }
            self.hover = self.detect_at(ipt(self.pointer));
        }
    }

    fn on_action(&mut self, a: Action, m: Mods, fx: &mut Vec<Effect>) {
        match a {
            Action::Tool(t) => {
                if self.tool == Some(t) {
                    // Clicking the active tool switches its variant (rect/ellipse, line/arrow, …).
                    let st = self.style_mut(t);
                    st.variant = !st.variant;
                } else {
                    self.tool = Some(t);
                }
                self.phase = Phase::Selected;
            }
            Action::Undo => {
                self.scene.undo();
            }
            Action::Redo => {
                self.scene.redo();
            }
            Action::Ocr => fx.push(Effect::Finish { kind: OutputKind::Ocr, with_shadow: false }),
            Action::Barcode => fx.push(Effect::Finish { kind: OutputKind::Barcode, with_shadow: false }),
            Action::Close => fx.push(Effect::Abort),
            Action::Pin => fx.push(Effect::Finish { kind: OutputKind::Pin, with_shadow: m.ctrl }),
            Action::Save => fx.push(Effect::Finish { kind: if m.shift { OutputKind::QuickSave } else { OutputKind::Save }, with_shadow: m.ctrl }),
            Action::Copy => fx.push(Effect::Finish { kind: OutputKind::Copy, with_shadow: m.ctrl }),
        }
    }

    fn on_prop(&mut self, prop: Prop) {
        let Some(t) = self.tool else { return };
        let palette = self.cfg.palette.clone();
        let st = self.style_mut(t);
        match prop {
            Prop::Size(i) => {
                st.size_index = i;
                st.width = st.sizes[i];
            }
            Prop::Color(i) => {
                let c = palette[i];
                // Keep the highlighter translucent.
                st.color = if t == Tool::Marker { Rgba::rgba(c.r, c.g, c.b, st.color.a) } else { c };
            }
            Prop::Variant => st.variant = !st.variant,
            Prop::Fill => st.fill = !st.fill,
        }
    }

    fn on_key(&mut self, k: Key, m: Mods, fx: &mut Vec<Effect>) {
        let sel = self.selection;
        if k != Key::Alt {
            self.alt_pending = false;
        }
        if k == Key::Shift {
            self.shift_held = true;
        }
        match (k, m.ctrl, m.shift) {
            (Key::Esc, ..) => {
                if self.phase == Phase::Strip {
                    self.finish_strip();
                } else if self.tool.is_some() {
                    self.tool = None;
                } else {
                    fx.push(Effect::Abort);
                }
            }
            (Key::Enter, ..) if sel.is_some() => {
                if self.phase == Phase::Strip {
                    self.finish_strip();
                } else {
                    fx.push(Effect::Finish { kind: self.cfg.enter_action, with_shadow: m.ctrl });
                }
            }
            (Key::Char('c'), true, false) | (Key::Insert, true, _) if sel.is_some() => {
                fx.push(Effect::Finish { kind: if m.alt { OutputKind::CopyAsFile } else { OutputKind::Copy }, with_shadow: false })
            }
            (Key::Char('s'), true, shift) if sel.is_some() => {
                fx.push(Effect::Finish { kind: if shift { OutputKind::QuickSave } else { OutputKind::Save }, with_shadow: false })
            }
            (Key::Char('t'), true, _) if sel.is_some() => fx.push(Effect::Finish { kind: OutputKind::Pin, with_shadow: false }),
            (Key::Char('p'), true, _) if sel.is_some() => fx.push(Effect::Finish { kind: OutputKind::Print, with_shadow: false }),
            (Key::Char('z'), true, false) => {
                self.scene.undo();
            }
            (Key::Char('y'), true, _) | (Key::Char('z'), true, true) => {
                self.scene.redo();
            }
            (Key::Char('a'), true, _) => {
                let screen = self.monitor_at(ipt(self.pointer)).rect;
                let next = if sel == Some(screen) { self.bounds() } else { screen };
                self.selection = Some(next);
                self.phase = Phase::Selected;
            }
            (Key::Char(c @ '1'..='9'), true, _) => {
                let i = c as usize - '1' as usize;
                if let Some(&t) = Tool::ALL.get(i) {
                    if sel.is_some() {
                        self.tool = Some(t);
                    }
                }
            }
            (Key::Left | Key::Right | Key::Up | Key::Down, ctrl, shift) => {
                let (dx, dy) = match k {
                    Key::Left => (-1, 0),
                    Key::Right => (1, 0),
                    Key::Up => (0, -1),
                    _ => (0, 1),
                };
                match sel {
                    Some(s) => {
                        let r = if ctrl {
                            grow(s, dx, dy, 1)
                        } else if shift {
                            grow(s, -dx, -dy, -1)
                        } else {
                            Rect::new(s.x + dx, s.y + dy, s.width, s.height)
                        };
                        if let Some(r) = r.intersect(self.bounds()).filter(|r| r.width > 0 && r.height > 0) {
                            self.selection = Some(r);
                        }
                    }
                    None => fx.push(Effect::MoveCursor(dx, dy)),
                }
            }
            (Key::Char(c @ ('w' | 'a' | 's' | 'd')), false, _) => {
                let (dx, dy) = match c {
                    'w' => (0, -1),
                    's' => (0, 1),
                    'a' => (-1, 0),
                    _ => (1, 0),
                };
                fx.push(Effect::MoveCursor(dx, dy));
            }
            (Key::Tab, false, _) => {
                if let Some(t) = self.tool {
                    let st = self.style_mut(t);
                    st.variant = !st.variant;
                } else if sel.is_none() {
                    self.element_mode = !self.element_mode;
                    self.element_level = 0;
                    self.hover = self.detect_at(ipt(self.pointer));
                }
            }
            (Key::Space, false, _) => self.toolbar_visible = !self.toolbar_visible,
            (Key::Alt, ..) => {
                self.magnifier_forced = true;
                self.alt_pending = true;
            }
            (Key::Shift, false, true) if self.magnifier_rect().is_some() && !matches!(self.phase, Phase::Selecting { .. }) => {
                self.format_index = (self.format_index + 1) % ColorFormat::ALL.len();
            }
            (Key::Char('c'), false, false) if self.magnifier_rect().is_some() => {
                let c = self.pixel(ipt(self.pointer));
                let mut text = c.format(ColorFormat::ALL[self.format_index]);
                if self.cfg.copy_without_hash {
                    text = text.trim_start_matches('#').to_string();
                }
                fx.push(Effect::CopyText(text));
            }
            (Key::Char('v'), false, false) if sel.is_some() => {
                let s = sel.unwrap();
                fx.push(Effect::CopyText(format!("{} × {}", s.width, s.height)));
            }
            (Key::Char('`' | '!'), false, _) => {
                self.cfg.show_cursor = !self.cfg.show_cursor;
                self.prepare();
                fx.push(Effect::Redraw(self.bounds()));
            }
            (Key::Char('r'), false, shift) if !self.history_areas.is_empty() => {
                let n = self.history_areas.len();
                self.area_index = if shift { (self.area_index + n - 1) % n } else { (self.area_index + 1) % n };
                let a = self.history_areas[(self.area_index + n - 1) % n];
                self.selection = a.intersect(self.bounds());
                self.phase = Phase::Selected;
            }
            (Key::Char(','), false, _) => fx.push(Effect::History(-1)),
            (Key::Char('.'), false, _) => fx.push(Effect::History(1)),
            (Key::F(5), ..) => fx.push(Effect::Refresh),
            (Key::Char('1' | '['), false, _) if self.tool.is_some() => {
                let st = self.style_mut(self.tool.unwrap());
                st.width = (st.width - 1.0).max(1.0);
            }
            (Key::Char('2' | ']'), false, _) if self.tool.is_some() => {
                let st = self.style_mut(self.tool.unwrap());
                st.width = (st.width + 1.0).min(200.0);
            }
            (Key::Char('t'), false, false) if sel.is_some() => self.tool = Some(Tool::Text),
            (Key::Char('b'), false, false) if sel.is_some() => self.tool = Some(Tool::Pencil),
            (Key::Char('e'), false, false) if sel.is_some() => self.tool = Some(Tool::Eraser),
            (Key::Delete | Key::Backspace, ..) => {
                if let Phase::DraggingItem { id, .. } = self.phase {
                    self.scene.delete(&[id]);
                    self.phase = Phase::Selected;
                    self.drawing = None;
                }
            }
            _ => {}
        }
    }

    fn record_area(&mut self) {
        if let Some(s) = self.selection {
            self.history_areas.retain(|a| *a != s);
            self.history_areas.push(s);
        }
    }

    fn pixel(&self, p: Point) -> Rgba {
        let b = self.bounds();
        if !b.contains(p) {
            return Rgba::BLACK;
        }
        self.shown().pixel(p.x as u32, p.y as u32)
    }

    fn line_item(&self, points: Vec<Pt>) -> Item {
        let st = self.style(Tool::Line);
        Item::new(ItemKind::Line {
            points,
            pen: Pen { color: st.color, width: st.width * self.scale(), dash: Dash::Solid },
            start: LineEnd::None,
            end: if st.variant { LineEnd::Arrow } else { LineEnd::None },
        })
    }

    fn finish_strip(&mut self) {
        let item = self.drawing.take();
        if self.strip.len() >= 2 {
            let pts = self.strip.clone();
            self.scene.add(self.line_item(pts));
        } else if let Some(item) = item.filter(meaningful) {
            self.scene.add(item);
        }
        self.strip.clear();
        self.phase = Phase::Selected;
    }

    fn update_drawing(&mut self, start: Pt, p: Pt) {
        let Some(t) = self.tool else { return };
        let st = self.style(t).clone();
        let scale = self.scale();
        let w = st.width * scale;
        let bx = Box2::from_corners(start, p);
        let grow_points = |prev: Option<&Item>| -> Vec<Pt> {
            let mut pts = match prev.map(|i| &i.kind) {
                Some(ItemKind::Pencil { points, .. }) => points.clone(),
                Some(ItemKind::Marker { area: Area::Brush { points, .. }, .. })
                | Some(ItemKind::Effect { area: Area::Brush { points, .. }, .. })
                | Some(ItemKind::Eraser { area: Area::Brush { points, .. } }) => points.clone(),
                _ => vec![start],
            };
            if pts.last().is_none_or(|l| l.dist(p) >= 0.5) {
                pts.push(p);
            }
            pts
        };
        let area = |prev: Option<&Item>, width: f32| {
            if st.fill {
                Area::Shape { shape: if t == Tool::Marker || !st.variant { Shape::Rect } else { Shape::Ellipse }, bounds: bx }
            } else {
                Area::Brush { points: grow_points(prev), width }
            }
        };
        let prev = self.drawing.take();
        let kind = match t {
            Tool::Shape => ItemKind::Shape {
                shape: if st.variant { Shape::Ellipse } else { Shape::Rect },
                bounds: bx,
                pen: Pen { color: st.color, width: w, dash: Dash::Solid },
                fill: if st.fill { Fill::Filled } else { Fill::Outline },
                fill_color: st.color,
                corner_radius: 0.0,
            },
            Tool::Line => return self.drawing = Some(self.line_item(vec![start, p])),
            Tool::Pencil => ItemKind::Pencil { points: grow_points(prev.as_ref()), pen: Pen { color: st.color, width: w, dash: Dash::Solid }, smooth: st.variant },
            Tool::Marker => ItemKind::Marker { area: area(prev.as_ref(), w), color: st.color },
            Tool::Effect => ItemKind::Effect {
                area: area(prev.as_ref(), w * 2.5),
                effect: if st.variant { EffectKind::Blur { radius: st.width * scale } } else { EffectKind::Mosaic { tile: (st.width * scale).round().max(2.0) as u32 } },
            },
            Tool::Eraser => ItemKind::Eraser { area: area(prev.as_ref(), w) },
            Tool::Magnify => {
                let target = Box2::new(bx.x + bx.w + 10.0 * scale, bx.y, bx.w * 2.0, bx.h * 2.0);
                ItemKind::Magnify { source: bx, target, pen: Pen { color: self.cfg.theme, width: w, dash: Dash::Solid } }
            }
            Tool::Text | Tool::Number => return,
        };
        self.drawing = Some(Item::new(kind));
    }

    fn commit_text(&mut self, text: String) {
        if let Phase::EditingText { at, replaces } = self.phase.clone() {
            self.phase = Phase::Selected;
            if text.trim().is_empty() {
                if let Some(id) = replaces {
                    self.scene.delete(&[id]);
                }
                return;
            }
            let st = self.style(Tool::Text).clone();
            let style = TextStyle {
                font: FontSpec { size: st.width * self.scale(), ..Default::default() },
                color: st.color,
                outline: st.variant.then_some((Rgba::WHITE, 2.0)),
                background: None,
                shadow: false,
            };
            let item = Item::new(ItemKind::Text { text, origin: at, style });
            match replaces {
                Some(id) => self.scene.modify(id, item),
                None => {
                    self.scene.add(item);
                }
            }
        }
    }

    /// The result of the snip: original plus annotations, cut to the selection.
    pub fn output_image(&self, shaper: &dyn TextShaper) -> Option<Image> {
        let sel = self.selection?;
        let ctx = RenderContext { original: self.shown(), shaper };
        let mut full = self.shown().clone();
        let items: Vec<&Item> = self.scene.items().map(|(_, i)| i).collect();
        sp_paint::render(items, &ctx, &mut full, sel);
        let mut out = full.crop(sel);
        if self.cfg.corner_radius > 0.0 {
            sp_image::transform::round_corners(&mut out, self.cfg.corner_radius);
        }
        Some(out)
    }

    /// Composes `clip` of the frame into `target` (desktop-sized, BGRA).
    pub fn render(&self, target: &mut Image, clip: Rect, shaper: &dyn TextShaper) {
        let Some(clip) = clip.intersect(self.bounds()) else { return };
        let hl = self.highlight();
        // 1. Masked screenshot, the highlighted area unmasked.
        let w4 = clip.width as usize * 4;
        for y in clip.y..clip.bottom() {
            let x0 = clip.x as usize * 4;
            target.row_mut(y as u32)[x0..x0 + w4].copy_from_slice(&self.masked.row(y as u32)[x0..x0 + w4]);
            if let Some(h) = hl.and_then(|h| h.intersect(clip)).filter(|h| y >= h.y && y < h.bottom()) {
                let a = h.x as usize * 4;
                let n = h.width as usize * 4;
                target.row_mut(y as u32)[a..a + n].copy_from_slice(&self.shown().row(y as u32)[a..a + n]);
            }
        }
        // 2. Annotations inside the selection.
        if let Some(sel) = self.selection {
            if let Some(area) = sel.intersect(clip) {
                let mut items: Vec<&Item> = self.scene.items().map(|(_, i)| i).collect();
                if let Phase::DraggingItem { id, .. } = &self.phase {
                    let dragged = self.scene.get(*id);
                    items.retain(|i| Some(*i) != dragged);
                }
                items.extend(self.drawing.iter());
                if !items.is_empty() {
                    let ctx = RenderContext { original: self.shown(), shaper };
                    sp_paint::render(items, &ctx, target, area);
                }
            }
        }
        // 3. Chrome, drawn into a crop of the clip so nothing outside it changes.
        let mut work = target.crop(clip);
        let o = (clip.x, clip.y);
        self.draw_chrome(&mut work, o, shaper);
        target.paste(&work, clip.x, clip.y);
    }

    fn draw_chrome(&self, work: &mut Image, o: (i32, i32), shaper: &dyn TextShaper) {
        let theme = self.cfg.theme;
        let scale = self.scale();
        let clip = Rect::new(o.0, o.1, work.width() as i32, work.height() as i32);
        // Each element is drawn into its own layer at its absolute position
        // (never cut by the clip), then the part inside the clip is composited:
        // tiled repaints equal full repaints.
        let mut layer = |rect: Rect, f: &mut dyn FnMut(&mut Image, sk::Transform)| {
            if rect.intersect(clip).is_none() || rect.width <= 0 || rect.height <= 0 {
                return;
            }
            let mut img = Image::new(rect.width as u32, rect.height as u32, Order::Bgra);
            f(&mut img, sk::Transform::from_translate(-rect.x as f32, -rect.y as f32));
            sp_image::composite::blend(work, &img, rect.x - o.0, rect.y - o.1, 255);
        };
        for (r, alpha) in self.aux_lines() {
            layer(r, &mut |img, _| {
                let c = Rgba::rgba(theme.r, theme.g, theme.b, alpha);
                *img = Image::filled(img.width(), img.height(), Order::Bgra, c);
            });
        }
        if let Some(h) = self.highlight() {
            let bw = (self.cfg.border_width * scale).max(1.0);
            let a = (5.0 * scale).round();
            let margin = (bw + a).ceil() as i32 + 1;
            let show_anchors = self.selection.is_some() && self.tool.is_none() && h.width.min(h.height) >= self.cfg.anchors_threshold;
            layer(h.inflate(margin), &mut |img, ts| {
                toolbar::with_canvas(img, |pm| {
                    let r = sk::Rect::from_xywh(h.x as f32 - bw / 2.0, h.y as f32 - bw / 2.0, h.width as f32 + bw, h.height as f32 + bw);
                    if let Some(path) = r.map(sk::PathBuilder::from_rect) {
                        pm.stroke_path(&path, &toolbar::paint(theme), &sk::Stroke { width: bw, ..Default::default() }, ts, None);
                    }
                    if show_anchors {
                        for (x, y) in anchor_points(h) {
                            if let Some(rc) = sk::Rect::from_xywh(x as f32 - a / 2.0, y as f32 - a / 2.0, a, a) {
                                let path = sk::PathBuilder::from_rect(rc);
                                pm.fill_path(&path, &toolbar::paint(Rgba::WHITE), sk::FillRule::Winding, ts, None);
                                pm.stroke_path(&path, &toolbar::paint(theme), &sk::Stroke { width: 1.0, ..Default::default() }, ts, None);
                            }
                        }
                    }
                });
            });
            if let Some(lr) = self.label_rect() {
                let text = format!("{} × {}", h.width, h.height);
                layer(lr, &mut |img, _| {
                    let r = img.bounds();
                    draw_label(img, r, &text, (12.0 * scale).round(), Rgba::WHITE, Rgba::rgba(0, 0, 0, 190), shaper);
                });
            }
        }
        if let Some(tb) = self.toolbar() {
            let can_undo = self.scene.can_undo();
            let can_redo = self.scene.can_redo();
            let enabled = move |a: Action| match a {
                Action::Undo => can_undo,
                Action::Redo => can_redo,
                _ => true,
            };
            let hover = tb.hit(ipt(self.pointer).x, ipt(self.pointer).y);
            let rect = tb.rect.inflate(1);
            layer(rect, &mut |img, _| {
                let mut tbl = tb.clone();
                let loc = |r: Rect| Rect::new(r.x - rect.x, r.y - rect.y, r.width, r.height);
                tbl.rect = loc(tbl.rect);
                tbl.items.iter_mut().for_each(|(_, r)| *r = loc(*r));
                toolbar::draw_toolbar(img, &tbl, self.tool, hover, &enabled, theme);
            });
            if let (Some(pb), Some(t)) = (self.propbar(&tb), self.tool) {
                let st = self.style(t);
                let rect = pb.rect.inflate(1);
                layer(rect, &mut |img, _| {
                    let mut pbl = pb.clone();
                    let loc = |r: Rect| Rect::new(r.x - rect.x, r.y - rect.y, r.width, r.height);
                    pbl.rect = loc(pbl.rect);
                    pbl.items.iter_mut().for_each(|(_, r)| *r = loc(*r));
                    toolbar::draw_props(img, &pbl, &st.sizes, st.size_index, &self.cfg.palette, Rgba::rgb(st.color.r, st.color.g, st.color.b), Action::Tool(t), theme);
                });
            }
        }
        if let Some((tr, size, line_h, key_w)) = self.tips_layout() {
            let tips = self.tips();
            layer(tr, &mut |img, _| {
                let r = img.bounds();
                toolbar::with_canvas(img, |pm| {
                    if let Some(path) = toolbar::rect_path(r) {
                        pm.fill_path(&path, &toolbar::paint(Rgba::rgba(0, 0, 0, 165)), sk::FillRule::Winding, sk::Transform::identity(), None);
                    }
                });
                let pad = (r.height - tips.len() as i32 * line_h) / 2;
                let key_color = Rgba::rgb(theme.r / 2 + 128, theme.g / 2 + 128, theme.b / 2 + 128);
                for (i, (k, a)) in tips.iter().enumerate() {
                    let y = pad + i as i32 * line_h;
                    blend_text(img, pad, y, line_h, k, size, key_color, shaper);
                    blend_text(img, pad + key_w, y, line_h, a, size, Rgba::rgb(235, 235, 235), shaper);
                }
            });
        }
        if let Some(mr) = self.magnifier_rect() {
            layer(mr, &mut |img, _| {
                let r = img.bounds();
                self.draw_magnifier(img, r, shaper);
            });
        }
    }

    fn draw_magnifier(&self, work: &mut Image, r: Rect, shaper: &dyn TextShaper) {
        let n = self.cfg.magnifier_pixels as i32;
        let cell = r.width / n;
        let p = ipt(self.pointer);
        let half = n / 2;
        let b = self.bounds();
        let theme = self.cfg.theme;
        toolbar::with_canvas(work, |pm| {
            if let Some(bg) = toolbar::rect_path(r) {
                pm.fill_path(&bg, &toolbar::paint(Rgba::rgb(20, 20, 20)), sk::FillRule::Winding, sk::Transform::identity(), None);
            }
            for j in 0..n {
                for i in 0..n {
                    let (sx, sy) = (p.x - half + i, p.y - half + j);
                    let c = if b.contains(Point::new(sx, sy)) { self.shown().pixel(sx as u32, sy as u32) } else { Rgba::BLACK };
                    if let Some(rc) = sk::Rect::from_xywh((r.x + i * cell) as f32, (r.y + j * cell) as f32, cell as f32, cell as f32) {
                        pm.fill_rect(rc, &toolbar::paint(Rgba::rgb(c.r, c.g, c.b)), sk::Transform::identity(), None);
                    }
                }
            }
            if self.cfg.magnifier_grid || self.aux_on {
                for k in 0..=n {
                    for rc in [
                        sk::Rect::from_xywh((r.x + k * cell) as f32, r.y as f32, 1.0, (n * cell) as f32),
                        sk::Rect::from_xywh(r.x as f32, (r.y + k * cell) as f32, (n * cell) as f32, 1.0),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        pm.fill_rect(rc, &toolbar::paint(Rgba::rgba(0, 0, 0, 60)), sk::Transform::identity(), None);
                    }
                }
            }
            let c0 = (r.x + half * cell) as f32;
            let c1 = (r.y + half * cell) as f32;
            for rc in [
                sk::Rect::from_xywh(r.x as f32, c1 + cell as f32 / 2.0 - 1.0, (n * cell) as f32, 2.0),
                sk::Rect::from_xywh(c0 + cell as f32 / 2.0 - 1.0, r.y as f32, 2.0, (n * cell) as f32),
            ]
            .into_iter()
            .flatten()
            {
                pm.fill_rect(rc, &toolbar::paint(Rgba::rgba(theme.r, theme.g, theme.b, 140)), sk::Transform::identity(), None);
            }
            if let Some(path) = toolbar::rect_path(Rect::new(c0 as i32, c1 as i32, cell, cell)) {
                pm.stroke_path(&path, &toolbar::paint(Rgba::WHITE), &sk::Stroke { width: 1.0, ..Default::default() }, sk::Transform::identity(), None);
            }
            if let Some(frame) = toolbar::rect_path(r) {
                pm.stroke_path(&frame, &toolbar::paint(Rgba::rgb(200, 200, 200)), &sk::Stroke { width: 1.0, ..Default::default() }, sk::Transform::identity(), None);
            }
        });
        let c = self.pixel(p);
        let fmt = ColorFormat::ALL[self.format_index];
        let info_y = r.y + n * cell;
        let lines = if self.cfg.magnifier_tips { 3 } else { 2 };
        let line_h = (r.height - n * cell) / lines;
        let size = (line_h as f32 * 0.6).max(8.0);
        let lw = r.width;
        draw_label(work, Rect::new(r.x, info_y, lw, line_h), &format!("({}, {})", p.x, p.y), size, Rgba::WHITE, Rgba::rgb(20, 20, 20), shaper);
        draw_label(work, Rect::new(r.x, info_y + line_h, lw, line_h), &format!("{}: {}", fmt.label(), c.format(fmt)), size, Rgba::WHITE, Rgba::rgb(20, 20, 20), shaper);
        if self.cfg.magnifier_tips {
            let hint = Rgba::rgb(150, 150, 150);
            draw_label(work, Rect::new(r.x, info_y + 2 * line_h, lw, line_h), "C copy · Shift format", size * 0.9, hint, Rgba::rgb(20, 20, 20), shaper);
        }
    }
}

fn anchor_points(r: Rect) -> [(i32, i32); 8] {
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
    [(x0, y0), (cx, y0), (x1, y0), (x0, cy), (x1, cy), (x0, y1), (cx, y1), (x1, y1)]
}

fn resize(orig: Rect, h: Handle, p: Point) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (orig.x, orig.y, orig.right(), orig.bottom());
    match h {
        Handle::N => y0 = p.y,
        Handle::S => y1 = p.y,
        Handle::W => x0 = p.x,
        Handle::E => x1 = p.x,
        Handle::NW => (x0, y0) = (p.x, p.y),
        Handle::NE => (x1, y0) = (p.x, p.y),
        Handle::SW => (x0, y1) = (p.x, p.y),
        Handle::SE => (x1, y1) = (p.x, p.y),
    }
    let r = Rect::from_points(Point::new(x0, y0), Point::new(x1, y1));
    Rect::new(r.x, r.y, r.width.max(1), r.height.max(1))
}

/// Grows (`by` = 1) or shrinks (`by` = -1) the edge in direction (dx, dy).
fn grow(s: Rect, dx: i32, dy: i32, by: i32) -> Rect {
    let _ = by;
    match (dx, dy) {
        (-1, 0) => Rect::new(s.x - 1, s.y, s.width + 1, s.height),
        (1, 0) => Rect::new(s.x, s.y, s.width + 1, s.height),
        (0, -1) => Rect::new(s.x, s.y - 1, s.width, s.height + 1),
        (0, 1) => Rect::new(s.x, s.y, s.width, s.height + 1),
        _ => s,
    }
}

fn meaningful(item: &Item) -> bool {
    let b = item.local_bounds();
    match &item.kind {
        ItemKind::Shape { bounds, .. } => bounds.w >= 2.0 && bounds.h >= 2.0,
        ItemKind::Line { points, .. } => points.len() >= 2 && points[0].dist(*points.last().unwrap()) >= 2.0,
        ItemKind::Magnify { source, .. } => source.w >= 4.0 && source.h >= 4.0,
        _ => b.w > 0.0 && b.h > 0.0,
    }
}

fn ipt(p: Pt) -> Point {
    Point::new(p.x.floor() as i32, p.y.floor() as i32)
}

fn to_rect(b: Box2) -> Rect {
    let x0 = b.x.floor() as i32;
    let y0 = b.y.floor() as i32;
    Rect::new(x0, y0, (b.x + b.w).ceil() as i32 - x0 + 1, (b.y + b.h).ceil() as i32 - y0 + 1)
}

/// Text at (x, y) vertically centred in a line of `line_h`, without background.
#[allow(clippy::too_many_arguments)]
pub fn blend_text(work: &mut Image, x: i32, y: i32, line_h: i32, text: &str, size: f32, fg: Rgba, shaper: &dyn TextShaper) {
    let mask = shaper.rasterize(text, &FontSpec { size, ..Default::default() });
    let y = y + (line_h - mask.height as i32) / 2;
    let fgp = sp_image::buffer::premultiply(fg, Order::Bgra);
    let wb = work.bounds();
    for my in 0..mask.height as i32 {
        for mx in 0..mask.width as i32 {
            let (tx, ty) = (x + mx, y + my);
            if !wb.contains(Point::new(tx, ty)) {
                continue;
            }
            let cov = u32::from(mask.data[(my as u32 * mask.width + mx as u32) as usize]);
            if cov == 0 {
                continue;
            }
            let i = (ty as usize * work.width() as usize + tx as usize) * 4;
            let px = &mut work.data_mut()[i..i + 4];
            for c in 0..4 {
                px[c] = ((u32::from(fgp[c]) * cov + u32::from(px[c]) * (255 - cov) + 127) / 255) as u8;
            }
        }
    }
}

/// A one-line text label on a background box.
pub fn draw_label(work: &mut Image, r: Rect, text: &str, size: f32, fg: Rgba, bg: Rgba, shaper: &dyn TextShaper) {
    toolbar::with_canvas(work, |pm| {
        if let Some(p) = toolbar::rect_path(r) {
            pm.fill_path(&p, &toolbar::paint(bg), sk::FillRule::Winding, sk::Transform::identity(), None);
        }
    });
    let mask = shaper.rasterize(text, &FontSpec { size, ..Default::default() });
    let x = r.x + 6;
    let y = r.y + (r.height - mask.height as i32) / 2;
    let fgp = sp_image::buffer::premultiply(fg, Order::Bgra);
    let wb = work.bounds();
    for my in 0..mask.height as i32 {
        for mx in 0..mask.width as i32 {
            let (tx, ty) = (x + mx, y + my);
            if tx >= r.right() || !wb.contains(Point::new(tx, ty)) {
                continue;
            }
            let cov = u32::from(mask.data[(my as u32 * mask.width + mx as u32) as usize]);
            if cov == 0 {
                continue;
            }
            let i = (ty as usize * work.width() as usize + tx as usize) * 4;
            let px = &mut work.data_mut()[i..i + 4];
            for c in 0..4 {
                px[c] = ((u32::from(fgp[c]) * cov + u32::from(px[c]) * (255 - cov) + 127) / 255) as u8;
            }
        }
    }
}
