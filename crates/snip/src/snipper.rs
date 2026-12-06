//! The snipping window as a state machine.
//!
//! The shell feeds [`Input`]s and receives [`Effect`]s (repaint rectangles,
//! cursor shapes, outputs, …); [`Snipper::render`] composes any rectangle of
//! the frame into a BGRA buffer the size of the captured desktop.

use sp_core::{ColorFormat, Point, Rect, Rgba};
use sp_image::{Image, Order};
use sp_paint::text::TextShaper;
use sp_paint::{Box2, FontSpec, Item, Pt, RenderContext, Scene};
use tiny_skia as sk;

use crate::detect::Regions;
use crate::editor::{Annotator, DRAG_THRESHOLD, EditState, ToolStyle};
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
    /// Animated transitions between detected regions (88 ms, out-circ).
    pub animate_regions: bool,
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
    /// Unit of the size label (`Snip/size_unit`).
    pub size_unit: SizeUnit,
    /// Locked aspect ratio, width / height (`Snip/aspect_ratio`).
    pub aspect: Option<f32>,
    /// Tool picked up as soon as an area is selected (`Snip/default_tool`).
    pub default_tool: Option<Tool>,
}

/// Units of the size label: pixels, device-independent pixels, points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeUnit {
    Px,
    Dip,
    Pt,
}

impl SizeUnit {
    pub fn name(self) -> &'static str {
        match self {
            Self::Px => "px",
            Self::Dip => "dip",
            Self::Pt => "pt",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "dip" => Self::Dip,
            "pt" => Self::Pt,
            _ => Self::Px,
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Px => Self::Dip,
            Self::Dip => Self::Pt,
            Self::Pt => Self::Px,
        }
    }

    /// A length in pixels in this unit at display scale `scale`.
    pub fn of(self, px: i32, scale: f32) -> f32 {
        match self {
            Self::Px => px as f32,
            Self::Dip => px as f32 / scale,
            Self::Pt => px as f32 / scale * 0.75,
        }
    }
}

/// `"16:9"`, `"1.5"` → width / height.
pub fn parse_ratio(s: &str) -> Option<f32> {
    let s = s.trim();
    let r = match s.split_once(':') {
        Some((a, b)) => a.trim().parse::<f32>().ok()? / b.trim().parse::<f32>().ok()?,
        None => s.parse::<f32>().ok()?,
    };
    (r.is_finite() && r > 0.0).then_some(r)
}

/// The size label and its buttons (desktop pixels).
#[derive(Clone, Copy, Debug)]
struct LabelParts {
    all: Rect,
    text: Rect,
    unit: Rect,
    lock: Rect,
    corner: Rect,
}

impl Default for SnipConfig {
    fn default() -> Self {
        Self {
            mask: Rgba::rgba(0, 0, 0, 110),
            // The reference's default theme colour (#2080F0).
            theme: Rgba::rgb(32, 128, 240),
            border_width: 2.0,
            detect_windows: true,
            detect_elements: true,
            animate_regions: true,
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
            size_unit: SizeUnit::Px,
            aspect: None,
            default_tool: None,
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
    /// Look up the UI elements at a desktop point (element mode); the
    /// platform answers with `Input::Elements`.
    FindElements(Point),
    /// Store a setting changed by the size label's buttons.
    Remember(&'static str, String),
    /// Ask for the selection's place and size ("Adjust the snipping
    /// area": the selection in desktop pixels, the label's unit, the display
    /// scale); answered with `Input::SetArea`.
    EditArea { selection: Rect, unit: SizeUnit, scale: f32 },
    /// Show the colour dialog (current colour); answered with `Input::ColorPicked`.
    PickColor(Rgba),
    /// Send `Input::Tick` after this many milliseconds (animations, re-checks).
    Wake(u32),
}

/// A highlight moving from one region to another.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Transition {
    from: [f32; 4],
    to: Rect,
    /// Set by the first tick.
    start: Option<u64>,
}

const TRANSITION_MS: f32 = 88.0;
const RECHECK_MS: u32 = 66;
const FRAME_MS: u32 = 8;

fn rect4(r: Rect) -> [f32; 4] {
    [r.x as f32, r.y as f32, r.right() as f32, r.bottom() as f32]
}

impl Transition {
    fn at(&self, now: u64) -> ([f32; 4], bool) {
        let Some(start) = self.start else { return (self.from, false) };
        let t = ((now.saturating_sub(start)) as f32 / TRANSITION_MS).min(1.0);
        // QEasingCurve::OutCirc.
        let k = (1.0 - (t - 1.0) * (t - 1.0)).max(0.0).sqrt();
        let to = rect4(self.to);
        let v: [f32; 4] = std::array::from_fn(|i| self.from[i] + (to[i] - self.from[i]) * k);
        (v, t >= 1.0)
    }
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
    /// The platform's latest answer: where it was asked, the window it is
    /// for, the element chain.
    found: Option<(Point, u32, Vec<Rect>)>,
    /// A question is out: its point and whether it is a re-check.
    asking: Option<(Point, bool)>,
    /// Re-checks left for the pointer's current position (lazily built
    /// accessibility trees refine on a second look).
    rechecks: u8,
    /// A re-check is due at the next tick.
    recheck_due: bool,
    /// The highlight as drawn while it moves to `hover`.
    anim: Option<Transition>,
    /// Milliseconds from the last tick.
    now: u64,
    /// A wake-up is requested and not yet answered.
    waking: bool,
    pub scene: Scene,
    pub editor: Annotator,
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
    /// Radius the corner button turns back on.
    last_radius: f32,
    /// Chrome drawn by the last render, to repaint what moves.
    shown: Vec<Rect>,
}

impl Snipper {
    pub fn new(src: SnipSource, cfg: SnipConfig) -> Self {
        let format_index = ColorFormat::ALL.iter().position(|f| *f == cfg.color_format).unwrap_or(0);
        let mut s = Self {
            original: Image::new(0, 0, Order::Bgra),
            masked: Image::new(0, 0, Order::Bgra),
            src,
            phase: Phase::Detect,
            last_radius: if cfg.corner_radius > 0.0 { cfg.corner_radius } else { 8.0 },
            selection: None,
            pointer: Pt::new(-1000.0, -1000.0),
            hover: None,
            element_mode: cfg.detect_elements,
            element_level: 0,
            found: None,
            asking: None,
            rechecks: 0,
            recheck_due: false,
            anim: None,
            now: 0,
            waking: false,
            scene: Scene::new(),
            editor: Annotator::new(cfg.palette.clone(), cfg.theme),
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

    /// The detected region under the pointer (self-tests).
    /// The hover description shown now (tests).
    pub fn test_tip(&self) -> Option<(Rect, String)> {
        self.hover_tip()
    }

    pub fn test_hover(&self) -> Option<Rect> {
        self.hover
    }

    pub fn tool(&self) -> Option<Tool> {
        self.editor.tool()
    }

    pub fn style(&self, t: Tool) -> &ToolStyle {
        self.editor.style(t)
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

    /// The highlight as drawn: mid-transition while it moves.
    fn drawn_highlight(&self) -> Option<Rect> {
        if self.selection.is_none() && matches!(self.phase, Phase::Detect | Phase::Pending { .. }) {
            if let Some(a) = &self.anim {
                let (v, _) = a.at(self.now);
                let (x0, y0) = (v[0].round() as i32, v[1].round() as i32);
                return Some(Rect::new(x0, y0, (v[2].round() as i32 - x0).max(1), (v[3].round() as i32 - y0).max(1)));
            }
        }
        self.highlight()
    }

    /// Sets the detected region, starting a transition from what is drawn.
    fn set_hover(&mut self, r: Option<Rect>, fx: &mut Vec<Effect>) {
        if r == self.hover {
            return;
        }
        let drawn = self.drawn_highlight();
        self.hover = r;
        let animate = self.cfg.animate_regions
            && self.selection.is_none()
            && matches!(self.phase, Phase::Detect)
            && drawn.is_some_and(|d| d.width > 1 && d.height > 1)
            && r.is_some_and(|r| r.width > 1 && r.height > 1);
        self.anim = match (animate, drawn, r) {
            (true, Some(d), Some(to)) => Some(Transition { from: self.anim.map_or(rect4(d), |a| a.at(self.now).0), to, start: None }),
            _ => None,
        };
        if self.anim.is_some() {
            self.wake(0, fx);
        }
    }

    fn wake(&mut self, ms: u32, fx: &mut Vec<Effect>) {
        if !self.waking {
            self.waking = true;
            fx.push(Effect::Wake(ms));
        }
    }

    fn on_tick(&mut self, now: u64, fx: &mut Vec<Effect>) {
        self.now = now;
        self.waking = false;
        if let Some(a) = self.anim.as_mut() {
            a.start.get_or_insert(now);
            if a.at(now).1 {
                self.anim = None;
            } else {
                self.wake(FRAME_MS, fx);
            }
        }
        if std::mem::take(&mut self.recheck_due) && self.asking.is_none() && self.rechecks > 0 {
            let p = ipt(self.pointer);
            if self.element_mode && matches!(self.phase, Phase::Detect) && self.bounds().contains(p) {
                self.rechecks -= 1;
                self.asking = Some((p, true));
                fx.push(Effect::FindElements(p));
            }
        }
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
        let t = self.editor.tool()?;
        let screen = self.monitor_at(Point::new(tb.rect.x, tb.rect.y)).rect;
        let (sizes, colors, toggles) = self.editor.prop_counts(t);
        Some(toolbar::layout_props(tb, screen, self.scale(), sizes, colors, toggles))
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
        if let Some(mut tips) = self.editor.tips() {
            if self.editor.state() == &EditState::Idle {
                tips.push(("Enter", "Copy"));
            }
            return tips;
        }
        match &self.phase {
            Phase::Detect | Phase::Pending { .. } => vec![
                ("Drag", "Select an area"),
                ("Click", "Snip the highlighted window"),
                ("Tab / Wheel", "Windows ↔ UI elements"),
                ("Ctrl+A", "Whole screen"),
                ("W A S D", "Move the cursor 1 px"),
                (", .", "Earlier snips"),
                ("Alt", "Auxiliary lines"),
                ("Esc", "Quit"),
            ],
            Phase::Selecting { .. } => vec![("Shift", "Square"), ("Alt", "Auxiliary lines"), ("Right-click", "Cancel")],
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

    /// Whether the size label shows its buttons (a selection is made).
    fn label_buttons(&self) -> bool {
        self.selection.is_some() && matches!(self.phase, Phase::Selected | Phase::Moving { .. } | Phase::Resizing { .. })
    }

    fn label_text_width(&self) -> i32 {
        let w = if self.cfg.size_unit == SizeUnit::Px { 84.0 } else { 120.0 };
        (w * self.scale()).round() as i32
    }

    fn label_parts(&self) -> Option<LabelParts> {
        if !self.label_buttons() {
            return None;
        }
        let all = self.label_rect()?;
        let tw = self.label_text_width();
        let bw = (all.width - tw) / 3;
        let b = |i: i32| Rect::new(all.x + tw + i * bw, all.y, bw, all.height);
        Some(LabelParts { all, text: Rect::new(all.x, all.y, tw, all.height), unit: b(0), lock: b(1), corner: b(2) })
    }

    /// The label's text: the size in the label's unit.
    fn label_text(&self, h: Rect) -> String {
        let u = self.cfg.size_unit;
        let s = self.scale();
        match u {
            SizeUnit::Px => format!("{} × {}", h.width, h.height),
            _ => format!("{} × {} {}", fmt_len(u.of(h.width, s)), fmt_len(u.of(h.height, s)), u.name()),
        }
    }

    fn label_rect(&self) -> Option<Rect> {
        let h = self.highlight()?;
        let scale = self.scale();
        let lh = (20.0 * scale).round() as i32;
        let lw = if self.label_buttons() { self.label_text_width() + 3 * (22.0 * scale).round() as i32 } else { (110.0 * scale).round() as i32 };
        let bw = (self.cfg.border_width * scale).round() as i32;
        let above = h.y - bw - lh - 2;
        let y = if above >= self.bounds().y { above } else { h.y + 2 };
        Some(Rect::new(h.x - bw, y, lw, lh))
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

    /// The description of the control under the pointer and where it goes.
    fn hover_tip(&self) -> Option<(Rect, String)> {
        let p = ipt(self.pointer);
        let (scale, b) = (self.scale(), self.bounds());
        if let Some(tb) = self.toolbar() {
            if let Some(a) = tb.hit(p.x, p.y) {
                let r = tb.items.iter().find(|(x, _)| *x == a)?.1;
                let text = toolbar::action_tip(a, true);
                // Above the button when the property bar is below it.
                let bar_below = self.editor.tool().is_some() && self.propbar(&tb).is_some_and(|pb| pb.rect.y > tb.rect.y);
                return Some((toolbar::tip_rect(r, &text, scale, b, bar_below), text));
            }
            if let (Some(pb), Some(t)) = (self.propbar(&tb), self.editor.tool()) {
                if let Some(prop) = pb.hit(p.x, p.y) {
                    let r = pb.items.iter().find(|(x, _)| *x == prop)?.1;
                    let text = toolbar::prop_tip(prop, t).to_string();
                    return Some((toolbar::tip_rect(r, &text, scale, b, false), text));
                }
            }
        }
        let lp = self.label_parts().filter(|lp| lp.all.contains(p))?;
        let (r, text) = if lp.unit.contains(p) {
            (lp.unit, "Size unit: px / dip / pt")
        } else if lp.lock.contains(p) {
            (lp.lock, "Lock aspect ratio")
        } else if lp.corner.contains(p) {
            (lp.corner, "Rounded corners (wheel: radius)")
        } else {
            (lp.text, "Set position and size")
        };
        Some((toolbar::tip_rect(r, text, scale, b, true), text.to_string()))
    }

    /// Everything drawn on top of the screenshot, for damage tracking.
    fn chrome_rects(&self) -> Vec<Rect> {
        let mut v = Vec::new();
        v.extend(self.hover_tip().map(|(r, _)| r.inflate(1)));
        let reach = (self.cfg.border_width * self.scale()).round() as i32 + (6.0 * self.scale()).ceil() as i32 + 2;
        if let Some(h) = self.highlight() {
            v.push(h.inflate(reach));
        }
        if let Some(h) = self.drawn_highlight().filter(|_| self.anim.is_some()) {
            v.push(h.inflate(reach));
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
        if let Some(it) = self.editor.drawing() {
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
        self.editor.scale = self.scale();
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
            Input::TextCommitted(text) => self.editor.commit_text(&mut self.scene, text),
            Input::TextCancelled => self.editor.cancel_text(),
            Input::Elements(at, chain) => {
                let recheck = self.asking.is_some_and(|(_, r)| r);
                self.asking = None;
                let window = self.src.regions.window_at(at).map(|w| w.window).unwrap_or(u32::MAX);
                // A re-check may refine the highlight, never coarsen it.
                let coarser = recheck && chain.first().zip(self.hover).is_some_and(|(n, h)| n.intersect(h) == Some(h));
                if !coarser {
                    self.found = Some((at, window, chain));
                    if matches!(self.phase, Phase::Detect | Phase::Pending { .. }) && self.element_level == 0 {
                        let h = self.detect_at(ipt(self.pointer));
                        self.set_hover(h, &mut fx);
                    }
                }
                if ipt(self.pointer) == at {
                    if self.rechecks > 0 {
                        self.recheck_due = true;
                        self.wake(RECHECK_MS, &mut fx);
                    }
                } else {
                    // The pointer moved on meanwhile: ask about where it is now.
                    self.ask_elements(&mut fx);
                }
            }
            Input::Tick(now) => self.on_tick(now, &mut fx),
            Input::SetArea(at, size) => self.set_area(at, size, &mut fx),
            Input::ColorPicked(c) => {
                self.editor.set_color(c);
                fx.push(Effect::Redraw(self.bounds()));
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
                fx.push(Effect::Cursor(CursorShape::Cross));
                // A level chosen with the wheel stays while the pointer is inside it.
                let hold = self.element_mode && self.element_level > 0 && self.hover.is_some_and(|h| h.contains(ip));
                if !hold {
                    self.element_level = 0;
                    let h = self.detect_at(ip);
                    self.set_hover(h, fx);
                    self.rechecks = 2;
                    self.ask_elements(fx);
                }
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
                let r = match self.cfg.aspect {
                    Some(k) => resize_keeping(orig, handle, ip, k),
                    None => resize(orig, handle, ip),
                };
                self.selection = Some(r.intersect(self.bounds()).unwrap_or(orig));
            }
            Phase::Selected => {
                self.editor.drag(p);
                fx.push(Effect::Cursor(self.cursor_at(p)));
            }
        }
    }

    fn mods_square(&self) -> bool {
        self.shift_held
    }

    fn drag_rect(&self, a: Pt, b: Pt, square: bool) -> Rect {
        let (mut x1, mut y1) = (b.x, b.y);
        // Shift draws a square; a locked aspect ratio holds otherwise.
        if let Some(k) = if square { Some(1.0) } else { self.cfg.aspect } {
            let (mut w, mut h) = ((b.x - a.x).abs(), (b.y - a.y).abs());
            if w > h * k {
                h = w / k;
            } else {
                w = h * k;
            }
            x1 = a.x + w * (b.x - a.x).signum();
            y1 = a.y + h * (b.y - a.y).signum();
        }
        let r = Rect::from_points(ipt(a), Point::new(x1.round() as i32, y1.round() as i32));
        Rect::new(r.x, r.y, r.width.max(1), r.height.max(1)).intersect(self.bounds()).unwrap_or(r)
    }

    fn detect_at(&self, p: Point) -> Option<Rect> {
        if !self.cfg.detect_windows {
            return None;
        }
        let r = if self.element_mode {
            let chain = self.element_chain(p);
            chain.get((self.element_level as usize).min(chain.len().saturating_sub(1))).copied()
        } else {
            self.src.regions.window_at(p).map(|r| r.rect)
        };
        r.and_then(|r| r.intersect(self.bounds()))
    }

    /// Nested levels at `p`, smallest first, ending with the window: the
    /// platform's elements (where its answer is for this window) and the
    /// snapshot's child windows; a child window inside an element is a
    /// level of its own.
    fn element_chain(&self, p: Point) -> Vec<Rect> {
        let Some(win) = self.src.regions.window_at(p) else { return Vec::new() };
        let inside = |r: &Rect| r.contains(p) && r.intersect(win.rect) == Some(*r);
        let mut cands: Vec<Rect> = Vec::new();
        if let Some((_, w, found)) = &self.found {
            if *w == win.window {
                cands.extend(found.iter().copied().filter(inside));
            }
        }
        cands.extend(self.src.regions.regions.iter().filter(|r| r.window == win.window && r.depth > 0).map(|r| r.rect).filter(inside));
        cands.sort_by_key(|r| (i64::from(r.width) * i64::from(r.height), r.x, r.y));
        cands.dedup();
        // Keep a strictly nested chain: each level contains the one before.
        let mut chain: Vec<Rect> = Vec::new();
        for r in cands {
            if chain.last().is_none_or(|l| *l != r && r.intersect(*l) == Some(*l)) {
                chain.push(r);
            }
        }
        if chain.last() != Some(&win.rect) {
            chain.push(win.rect);
        }
        chain
    }

    /// In element mode, asks the platform for the elements under the pointer
    /// (one question at a time; the answer asks again if the pointer moved).
    fn ask_elements(&mut self, fx: &mut Vec<Effect>) {
        let p = ipt(self.pointer);
        if !self.element_mode || !self.cfg.detect_windows || !matches!(self.phase, Phase::Detect | Phase::Pending { .. }) || !self.bounds().contains(p) {
            return;
        }
        if self.asking.is_some() || self.found.as_ref().is_some_and(|(at, _, _)| *at == p) {
            return;
        }
        self.asking = Some((p, false));
        fx.push(Effect::FindElements(p));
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

    /// A click on the size label: edit the size, cycle the unit, lock the
    /// aspect ratio, toggle rounded corners.
    fn on_label(&mut self, lp: LabelParts, p: Point, fx: &mut Vec<Effect>) {
        let Some(sel) = self.selection else { return };
        if lp.text.contains(p) {
            fx.push(Effect::EditArea { selection: sel, unit: self.cfg.size_unit, scale: self.scale() });
        } else if lp.unit.contains(p) {
            self.cfg.size_unit = self.cfg.size_unit.next();
            fx.push(Effect::Remember("Snip/size_unit", self.cfg.size_unit.name().into()));
        } else if lp.lock.contains(p) {
            self.cfg.aspect = match self.cfg.aspect {
                Some(_) => None,
                None => Some(sel.width.max(1) as f32 / sel.height.max(1) as f32),
            };
            let v = if self.cfg.aspect.is_some() { format!("{}:{}", sel.width, sel.height) } else { String::new() };
            fx.push(Effect::Remember("Snip/aspect_ratio", v));
        } else if lp.corner.contains(p) {
            if self.cfg.corner_radius > 0.0 {
                self.last_radius = self.cfg.corner_radius;
                self.cfg.corner_radius = 0.0;
            } else {
                self.cfg.corner_radius = self.last_radius;
            }
            fx.push(Effect::Remember("Snip/corner_radius", format!("{}", self.cfg.corner_radius)));
        }
        // The label may grow (unit text); repaint where it is and was.
        fx.push(Effect::Redraw(lp.all.inflate((40.0 * self.scale()) as i32)));
    }

    /// A new selection picks up the default annotation tool.
    fn take_default_tool(&mut self) {
        if let (Some(t), None, true) = (self.cfg.default_tool, self.editor.tool(), self.scene.is_empty()) {
            self.editor.set_tool(&mut self.scene, Some(t));
        }
    }

    /// `Input::SetArea`: the selection moves to the given top-left and/or
    /// takes the given size, kept inside the capture; a locked aspect ratio
    /// follows the new rectangle.
    fn set_area(&mut self, at: Option<Point>, size: Option<(u32, u32)>, fx: &mut Vec<Effect>) {
        let Some(s) = self.selection else { return };
        let b = self.bounds();
        let (w, h) = size.map_or((s.width, s.height), |(w, h)| (w as i32, h as i32));
        let (w, h) = (w.clamp(1, b.width), h.clamp(1, b.height));
        let (x, y) = at.map_or((s.x, s.y), |p| (p.x, p.y));
        let x = x.min(b.right() - w).max(b.x);
        let y = y.min(b.bottom() - h).max(b.y);
        self.selection = Some(Rect::new(x, y, w, h));
        if self.cfg.aspect.is_some() {
            self.cfg.aspect = Some(w as f32 / h as f32);
            fx.push(Effect::Remember("Snip/aspect_ratio", format!("{w}:{h}")));
        }
        self.record_area();
        fx.push(Effect::Redraw(b));
    }

    fn cursor_at(&self, p: Pt) -> CursorShape {
        if self.label_parts().is_some_and(|lp| lp.all.contains(ipt(p))) {
            return CursorShape::Hand;
        }
        if let Some(tb) = self.toolbar() {
            if tb.rect.contains(ipt(p)) || self.propbar(&tb).is_some_and(|pb| pb.rect.contains(ipt(p))) {
                return CursorShape::Arrow;
            }
        }
        if self.editor.tool().is_none() {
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
        }
        self.editor.cursor().unwrap_or(CursorShape::Cross)
    }

    fn on_down(&mut self, p: Pt, b: Button, m: Mods, fx: &mut Vec<Effect>) {
        self.pointer = p;
        self.alt_pending = false;
        self.shift_held = m.shift;
        let ip = ipt(p);
        match b {
            Button::Right => {
                match self.phase {
                    _ if self.editor.right_click(&mut self.scene) => {}
                    _ if self.selection.is_some() && self.scene.is_empty() => {
                        self.selection = None;
                        self.phase = Phase::Detect;
                        self.anim = None;
                        self.element_level = 0;
                        self.hover = self.detect_at(ip);
                        self.rechecks = 2;
                        self.ask_elements(fx);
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
        if let Some(lp) = self.label_parts().filter(|lp| lp.all.contains(ip)) {
            self.on_label(lp, ip, fx);
            return;
        }
        // Toolbar and property bar.
        if let Some(tb) = self.toolbar() {
            if let Some(a) = tb.hit(ip.x, ip.y) {
                self.on_action(a, m, fx);
                return;
            }
            if let Some(pb) = self.propbar(&tb) {
                if let Some(prop) = pb.hit(ip.x, ip.y) {
                    if prop == Prop::Custom {
                        if let Some(t) = self.editor.tool() {
                            fx.push(Effect::PickColor(self.style(t).color));
                        }
                        return;
                    }
                    self.editor.prop(prop);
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
            Phase::Selected => {
                if self.editor.tool().is_some() || self.editor.state() != &EditState::Idle {
                    let area = self.selection.unwrap_or_default();
                    if let Some(req) = self.editor.press(&mut self.scene, p, area) {
                        fx.push(Effect::EditText(req));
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
                        self.anim = None;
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
                    self.take_default_tool();
                } else {
                    self.phase = Phase::Detect;
                }
            }
            Phase::Selecting { .. } => {
                self.phase = Phase::Selected;
                self.record_area();
                self.take_default_tool();
            }
            Phase::Moving { .. } | Phase::Resizing { .. } => {
                self.phase = Phase::Selected;
                self.record_area();
            }
            Phase::Selected => self.editor.release(&mut self.scene, p),
            _ => {}
        }
    }

    fn on_double(&mut self, p: Pt, b: Button, m: Mods, fx: &mut Vec<Effect>) {
        if b != Button::Left {
            return;
        }
        if self.editor.double_click(&mut self.scene) {
            return;
        }
        let on_toolbar = self.toolbar().is_some_and(|tb| tb.rect.contains(ipt(p)));
        if self.editor.tool().is_none() && !on_toolbar && self.selection.is_some_and(|s| s.contains(ipt(p))) {
            fx.push(Effect::Finish { kind: self.cfg.double_click_action, with_shadow: m.ctrl });
        }
    }

    fn on_wheel(&mut self, _p: Pt, d: f32, _m: Mods, fx: &mut Vec<Effect>) {
        // The wheel over the corner button sets the radius.
        if let Some(lp) = self.label_parts().filter(|lp| lp.corner.contains(ipt(self.pointer))) {
            let r = (self.cfg.corner_radius + d.signum()).clamp(0.0, 200.0);
            self.cfg.corner_radius = r;
            if r > 0.0 {
                self.last_radius = r;
            }
            fx.push(Effect::Remember("Snip/corner_radius", format!("{r}")));
            fx.push(Effect::Redraw(lp.all));
            return;
        }
        if self.editor.wheel(d) {
            return;
        }
        if self.selection.is_none() && self.cfg.detect_windows {
            let p = ipt(self.pointer);
            if !self.element_mode {
                // Window mode: wheel down enters element mode (deepest element).
                if d < 0.0 {
                    self.element_mode = true;
                    self.element_level = 0;
                    let h = self.detect_at(p);
                    self.set_hover(h, fx);
                    self.ask_elements(fx);
                }
                return;
            }
            // Element mode: up grows to the enclosing level, down goes back in.
            let chain = self.element_chain(p);
            let cur = self.hover.and_then(|h| chain.iter().position(|r| r.intersect(h) == Some(h))).unwrap_or(0);
            let next = if d > 0.0 { (cur + 1).min(chain.len().saturating_sub(1)) } else { cur.saturating_sub(1) };
            self.element_level = next as u32;
            let h = chain.get(next).and_then(|r| r.intersect(self.bounds()));
            self.set_hover(h, fx);
        }
    }

    fn on_action(&mut self, a: Action, m: Mods, fx: &mut Vec<Effect>) {
        if self.editor.action(&mut self.scene, a) {
            self.phase = Phase::Selected;
            return;
        }
        match a {
            Action::Tool(_) | Action::Undo | Action::Redo | Action::Done => {}
            Action::Ocr => fx.push(Effect::Finish { kind: OutputKind::Ocr, with_shadow: false }),
            Action::Barcode => fx.push(Effect::Finish { kind: OutputKind::Barcode, with_shadow: false }),
            Action::Close => fx.push(Effect::Abort),
            Action::Pin => fx.push(Effect::Finish { kind: OutputKind::Pin, with_shadow: m.ctrl }),
            Action::Save => fx.push(Effect::Finish { kind: if m.shift { OutputKind::QuickSave } else { OutputKind::Save }, with_shadow: m.ctrl }),
            Action::Copy => fx.push(Effect::Finish { kind: OutputKind::Copy, with_shadow: m.ctrl }),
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
        if self.editor.key(&mut self.scene, k, m) {
            return;
        }
        match (k, m.ctrl, m.shift) {
            (Key::Esc, ..) => fx.push(Effect::Abort),
            (Key::Enter, ..) if sel.is_some() => fx.push(Effect::Finish { kind: self.cfg.enter_action, with_shadow: m.ctrl }),
            (Key::Char('c'), true, false) | (Key::Insert, true, _) if sel.is_some() => {
                fx.push(Effect::Finish { kind: if m.alt { OutputKind::CopyAsFile } else { OutputKind::Copy }, with_shadow: false })
            }
            (Key::Char('s'), true, shift) if sel.is_some() => {
                fx.push(Effect::Finish { kind: if shift { OutputKind::QuickSave } else { OutputKind::Save }, with_shadow: false })
            }
            (Key::Char('t'), true, _) if sel.is_some() => fx.push(Effect::Finish { kind: OutputKind::Pin, with_shadow: false }),
            (Key::Char('p'), true, _) if sel.is_some() => fx.push(Effect::Finish { kind: OutputKind::Print, with_shadow: false }),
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
                        self.editor.set_tool(&mut self.scene, Some(t));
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
                if sel.is_none() {
                    self.element_mode = !self.element_mode;
                    self.element_level = 0;
                    let h = self.detect_at(ipt(self.pointer));
                    self.set_hover(h, fx);
                    self.ask_elements(fx);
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
            (Key::Char(c @ ('t' | 'b' | 'e')), false, false) if sel.is_some() => {
                let t = match c {
                    't' => Tool::Text,
                    'b' => Tool::Pencil,
                    _ => Tool::Eraser,
                };
                self.editor.set_tool(&mut self.scene, Some(t));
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
        let hl = self.drawn_highlight();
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
                let items = self.editor.visible_items(&self.scene);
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
        if let Some(h) = self.drawn_highlight() {
            // Like the reference: a solid, pixel-aligned frame entirely
            // outside the region, not antialiased.
            let bw = (self.cfg.border_width * scale).round().max(1.0) as i32;
            let a = (5.0 * scale).round();
            let margin = bw + a.ceil() as i32 + 1;
            let show_anchors = self.selection.is_some() && self.editor.tool().is_none() && h.width.min(h.height) >= self.cfg.anchors_threshold;
            let solid = Rgba::rgb(theme.r, theme.g, theme.b);
            for edge in [
                Rect::new(h.x - bw, h.y - bw, h.width + 2 * bw, bw),
                Rect::new(h.x - bw, h.bottom(), h.width + 2 * bw, bw),
                Rect::new(h.x - bw, h.y, bw, h.height),
                Rect::new(h.right(), h.y, bw, h.height),
            ] {
                layer(edge, &mut |img, _| *img = Image::filled(img.width(), img.height(), Order::Bgra, solid));
            }
            if show_anchors {
                layer(h.inflate(margin), &mut |img, ts| {
                    toolbar::with_canvas(img, |pm| {
                        for (x, y) in anchor_points(h) {
                            if let Some(rc) = sk::Rect::from_xywh(x as f32 - a / 2.0, y as f32 - a / 2.0, a, a) {
                                let path = sk::PathBuilder::from_rect(rc);
                                pm.fill_path(&path, &toolbar::paint(Rgba::WHITE), sk::FillRule::Winding, ts, None);
                                pm.stroke_path(&path, &toolbar::paint(theme), &sk::Stroke { width: 1.0, ..Default::default() }, ts, None);
                            }
                        }
                    });
                });
            }
            if let Some(lr) = self.label_rect() {
                let h = self.highlight().unwrap_or(h);
                let text = self.label_text(h);
                let parts = self.label_parts();
                let pointer = ipt(self.pointer);
                let (locked, rounded, unit) = (self.cfg.aspect.is_some(), self.cfg.corner_radius > 0.0, self.cfg.size_unit);
                layer(lr, &mut |img, _| {
                    let r = img.bounds();
                    draw_label(img, r, &text, (12.0 * scale).round(), Rgba::WHITE, Rgba::rgba(0, 0, 0, 190), shaper);
                    if let Some(lp) = parts {
                        let loc = |b: Rect| Rect::new(b.x - lr.x, b.y - lr.y, b.width, b.height);
                        if let Some(b) = [lp.unit, lp.lock, lp.corner].into_iter().find(|b| b.contains(pointer)) {
                            toolbar::with_canvas(img, |pm| {
                                if let Some(p) = toolbar::rect_path(loc(b)) {
                                    pm.fill_path(&p, &toolbar::paint(Rgba::rgba(255, 255, 255, 40)), sk::FillRule::Winding, sk::Transform::identity(), None);
                                }
                            });
                        }
                        draw_text_centered(img, loc(lp.unit), unit.name(), (11.0 * scale).round(), Rgba::rgba(255, 255, 255, 220), shaper);
                        draw_lock(img, loc(lp.lock), locked, if locked { theme } else { Rgba::rgba(255, 255, 255, 220) }, scale);
                        draw_corner(img, loc(lp.corner), if rounded { theme } else { Rgba::rgba(255, 255, 255, 220) }, scale);
                    }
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
                toolbar::draw_toolbar(img, &tbl, self.editor.tool(), hover, &enabled, theme);
            });
            if let (Some(pb), Some(t)) = (self.propbar(&tb), self.editor.tool()) {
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
        // The description of the control under the pointer, on top.
        if let Some((tr, text)) = self.hover_tip() {
            let size = (12.0 * scale).round();
            layer(tr, &mut |img, _| {
                let r = img.bounds();
                draw_label(img, r, &text, size, Rgba::WHITE, Rgba::rgba(35, 35, 35, 235), shaper);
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

/// Resizing with a locked aspect ratio `k` (width / height): a corner
/// keeps the opposite corner, an edge keeps the other axis centred.
fn resize_keeping(orig: Rect, h: Handle, p: Point, k: f32) -> Rect {
    let (x0, y0, x1, y1) = (orig.x, orig.y, orig.right(), orig.bottom());
    let fit = |ax: i32, ay: i32| {
        let (dx, dy) = ((p.x - ax) as f32, (p.y - ay) as f32);
        let (mut w, mut hh) = (dx.abs(), dy.abs());
        if w > hh * k {
            hh = w / k;
        } else {
            w = hh * k;
        }
        let (bx, by) = (ax + (w * dx.signum()).round() as i32, ay + (hh * dy.signum()).round() as i32);
        Rect::from_points(Point::new(ax, ay), Point::new(bx, by))
    };
    let r = match h {
        Handle::NW => fit(x1, y1),
        Handle::NE => fit(x0, y1),
        Handle::SW => fit(x1, y0),
        Handle::SE => fit(x0, y0),
        Handle::N | Handle::S => {
            let r = resize(orig, h, p);
            let w = (r.height as f32 * k).round() as i32;
            Rect::new(orig.x + orig.width / 2 - w / 2, r.y, w, r.height)
        }
        Handle::E | Handle::W => {
            let r = resize(orig, h, p);
            let hh = (r.width as f32 / k).round() as i32;
            Rect::new(r.x, orig.y + orig.height / 2 - hh / 2, r.width, hh)
        }
    };
    Rect::new(r.x, r.y, r.width.max(1), r.height.max(1))
}

/// A length in the label: whole numbers plain, otherwise one decimal.
fn fmt_len(v: f32) -> String {
    if (v - v.round()).abs() < 0.05 { format!("{}", v.round() as i64) } else { format!("{v:.1}") }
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
    let mask = shaper.rasterize_colored(text, &FontSpec { size, ..Default::default() }, fg);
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
/// Text centred in `r`.
fn draw_text_centered(work: &mut Image, r: Rect, text: &str, size: f32, fg: Rgba, shaper: &dyn TextShaper) {
    let mask = shaper.rasterize_colored(text, &FontSpec { size, ..Default::default() }, fg);
    let x = r.x + (r.width - mask.width as i32) / 2;
    let y = r.y + (r.height - mask.height as i32) / 2;
    blit_mask(work, &mask, x, y, r.right(), fg);
}

/// A padlock: closed when locked, the shackle lifted otherwise.
fn draw_lock(work: &mut Image, r: Rect, locked: bool, c: Rgba, scale: f32) {
    let (cx, cy) = (r.x as f32 + r.width as f32 / 2.0, r.y as f32 + r.height as f32 / 2.0);
    let u = scale;
    toolbar::with_canvas(work, |pm| {
        if let Some(body) = sk::Rect::from_xywh(cx - 4.5 * u, cy - 0.5 * u, 9.0 * u, 6.5 * u) {
            pm.fill_path(&sk::PathBuilder::from_rect(body), &toolbar::paint(c), sk::FillRule::Winding, sk::Transform::identity(), None);
        }
        let lift = if locked { 0.0 } else { 2.0 * u };
        let mut pb = sk::PathBuilder::new();
        let (l, rt, top) = (cx - 3.0 * u, cx + 3.0 * u, cy - 6.0 * u - lift);
        pb.move_to(l, cy - 0.5 * u);
        pb.line_to(l, top + 3.0 * u);
        pb.quad_to(l, top, cx, top);
        pb.quad_to(rt, top, rt, top + 3.0 * u);
        pb.line_to(rt, if locked { cy - 0.5 * u } else { top + 4.0 * u });
        if let Some(path) = pb.finish() {
            pm.stroke_path(&path, &toolbar::paint(c), &sk::Stroke { width: 1.6 * u, ..Default::default() }, sk::Transform::identity(), None);
        }
    });
}

/// A rounded corner.
fn draw_corner(work: &mut Image, r: Rect, c: Rgba, scale: f32) {
    let (cx, cy) = (r.x as f32 + r.width as f32 / 2.0, r.y as f32 + r.height as f32 / 2.0);
    let u = scale;
    toolbar::with_canvas(work, |pm| {
        let mut pb = sk::PathBuilder::new();
        let (x0, y0, x1, y1) = (cx - 5.0 * u, cy - 5.0 * u, cx + 5.0 * u, cy + 5.0 * u);
        pb.move_to(x0, y1);
        pb.line_to(x0, y0 + 5.0 * u);
        pb.quad_to(x0, y0, x0 + 5.0 * u, y0);
        pb.line_to(x1, y0);
        if let Some(path) = pb.finish() {
            pm.stroke_path(&path, &toolbar::paint(c), &sk::Stroke { width: 1.6 * u, ..Default::default() }, sk::Transform::identity(), None);
        }
    });
}

fn blit_mask(work: &mut Image, mask: &sp_paint::text::TextMask, x: i32, y: i32, clip_right: i32, fg: Rgba) {
    let fgp = sp_image::buffer::premultiply(fg, Order::Bgra);
    let wb = work.bounds();
    for my in 0..mask.height as i32 {
        for mx in 0..mask.width as i32 {
            let (tx, ty) = (x + mx, y + my);
            if tx >= clip_right || !wb.contains(Point::new(tx, ty)) {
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

pub fn draw_label(work: &mut Image, r: Rect, text: &str, size: f32, fg: Rgba, bg: Rgba, shaper: &dyn TextShaper) {
    toolbar::with_canvas(work, |pm| {
        if let Some(p) = toolbar::rect_path(r) {
            pm.fill_path(&p, &toolbar::paint(bg), sk::FillRule::Winding, sk::Transform::identity(), None);
        }
    });
    let mask = shaper.rasterize_colored(text, &FontSpec { size, ..Default::default() }, fg);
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
