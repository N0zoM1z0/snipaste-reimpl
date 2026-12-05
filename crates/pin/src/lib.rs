//! An image window ("pin") without a window: the pinned image and its
//! annotations, view state (zoom, opacity, rotation, flips, color filters,
//! thumbnail, shadow, background), annotation mode and input handling. The
//! platform shell shows [`Pin::frame`] in a layered window covering
//! [`Pin::window_rect`] and performs the returned [`PinEffect`]s.
//!
//! In annotation mode (Space) the toolbar sits under the image inside the
//! same window; input is mapped back through zoom, flips and rotation, and
//! annotations are drawn in image pixels (they follow later zooming).

pub mod glow;
pub mod groups;
pub mod session;

use sp_core::{Point, Rect, Rgba};
use sp_image::resample::{Filter, resize};
use sp_image::{Image, Order};
use sp_paint::text::TextShaper;
use sp_paint::{RenderContext, Scene};
use sp_snip::editor::{Annotator, EditState};
use sp_snip::toolbar::{self, Action, Bar, Prop};
use sp_snip::{Button, CursorShape, Input, Key, Mods};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    Transparent,
    LightChecker,
    DarkChecker,
    Color(Rgba),
}

/// Where the content came from (for "Copy plain text", "Copy path", …).
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Image,
    Snip,
    Text(String),
    Html(String),
    Color(Rgba),
    File(String),
}

/// Animated content (GIF, APNG, WebP): frames, the original file (saved
/// with the session) and playback.
#[derive(Clone, Debug)]
pub struct Anim {
    /// Full frames and their display times (ms).
    pub frames: std::sync::Arc<Vec<(Image, u32)>>,
    pub source: std::sync::Arc<Vec<u8>>,
    pub index: usize,
    pub playing: bool,
    /// Playback speed factor.
    pub speed: f32,
}

/// Size, margin and color of a window shadow.
type ShadowKey = (u32, u32, i32, Rgba);

pub const ANIMATION_SPEEDS: [f32; 6] = [0.25, 0.5, 1.0, 1.5, 2.0, 4.0];

#[derive(Clone, Debug, PartialEq)]
pub enum PinEffect {
    /// Re-render the window bitmap.
    Redraw,
    /// The window moved to `pos` (keyboard or zoom anchoring).
    Moved,
    /// Begin a system drag of the window.
    BeginDrag,
    Close,
    Destroy,
    Copy,
    CopyUnscaled,
    CopyText(String),
    Save,
    QuickSave,
    Print,
    ReplaceFromClipboard,
    Menu(Point),
    /// Set the mouse cursor.
    Cursor(CursorShape),
    /// Open the text box at a window-local point.
    EditText { at: Point, size: f32, color: Rgba },
}

pub struct Pin {
    pub image: Image,
    pub scene: Scene,
    pub source: Source,
    /// Window top-left in screen coordinates (including the shadow margin).
    pub pos: Point,
    pub zoom: f32,
    pub opacity: u8,
    /// Clockwise quarter turns.
    pub rotation: u32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub inverted: bool,
    pub grayscale: bool,
    pub smooth: bool,
    pub shadow: bool,
    pub thumbnail: bool,
    pub click_through: bool,
    pub topmost: bool,
    pub background: Background,
    /// Display scale of the monitor (shadow width, thumbnail size).
    pub scale: f32,
    pub theme: Rgba,
    pub active: bool,
    /// Flash ring color (new windows flash red, yellow, green).
    pub flash: Option<Rgba>,
    /// Glow color while not active (`Paste/shadow_color`).
    pub shadow_color: Rgba,
    /// Annotation mode: the editor, its toolbar under the image.
    pub annot: Option<Annotator>,
    /// Work area of the window's monitor (where the toolbar fits).
    pub screen: Rect,
    /// Colors of the annotation property bar.
    pub palette: Vec<Rgba>,
    /// Frames of an animated image; `image` is the frame shown.
    pub anim: Option<Anim>,
    /// The last shadow (size, margin, color) — redrawing reuses it.
    shadow_cache: std::cell::RefCell<Option<(ShadowKey, Image)>>,
    prev_zoom: Option<f32>,
    hover: Option<Action>,
}

pub const ZOOM_STEPS: [f32; 15] = [0.1, 0.15, 0.25, 0.333, 0.5, 0.67, 0.8, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];

impl Pin {
    pub fn new(image: Image, source: Source, pos: Point) -> Self {
        Self {
            image,
            scene: Scene::new(),
            source,
            pos,
            zoom: 1.0,
            opacity: 255,
            rotation: 0,
            flip_h: false,
            flip_v: false,
            inverted: false,
            grayscale: false,
            smooth: true,
            shadow: true,
            thumbnail: false,
            click_through: false,
            topmost: true,
            background: Background::Transparent,
            scale: 1.0,
            theme: Rgba::rgb(32, 128, 240),
            active: false,
            flash: None,
            shadow_color: Rgba::BLACK,
            annot: None,
            screen: Rect::new(-100_000, -100_000, 200_000, 200_000),
            palette: toolbar::DEFAULT_PALETTE.to_vec(),
            anim: None,
            shadow_cache: std::cell::RefCell::new(None),
            prev_zoom: None,
            hover: None,
        }
    }

    /// Makes the window animated (playing from the first frame).
    pub fn set_animation(&mut self, frames: Vec<(Image, u32)>, source: Vec<u8>) {
        if frames.is_empty() {
            return;
        }
        self.image = frames[0].0.clone();
        self.anim = Some(Anim { frames: std::sync::Arc::new(frames), source: std::sync::Arc::new(source), index: 0, playing: true, speed: 1.0 });
    }

    /// Time until the next frame (ms) while playing.
    pub fn frame_delay(&self) -> Option<u32> {
        let a = self.anim.as_ref().filter(|a| a.playing)?;
        Some(((a.frames[a.index].1 as f32 / a.speed).round() as u32).max(10))
    }

    /// Shows the frame `delta` steps away (wrapping).
    pub fn step_frame(&mut self, delta: i32) {
        let Some(a) = self.anim.as_mut() else { return };
        let n = a.frames.len() as i64;
        a.index = (a.index as i64 + i64::from(delta)).rem_euclid(n) as usize;
        self.image = a.frames[a.index].0.clone();
    }

    pub fn set_playing(&mut self, on: bool) {
        if let Some(a) = self.anim.as_mut() {
            a.playing = on;
        }
    }

    pub fn set_speed(&mut self, speed: f32) {
        if let Some(a) = self.anim.as_mut() {
            a.speed = speed.clamp(0.1, 10.0);
        }
    }

    /// Margin around the image in window pixels: the shadow, or at least
    /// room for the border, which is drawn outside the image.
    pub fn margin(&self) -> i32 {
        if self.shadow { self.dpi(12.0) } else { self.dpi(2.0) }
    }

    /// The reference's DPI scaling of a length (`round(n·s − 0.01)`).
    pub fn dpi(&self, n: f32) -> i32 {
        (n * self.scale - 0.01).round() as i32
    }

    /// The content at 100 %: image + annotations, transformed and filtered.
    pub fn content(&self, shaper: &dyn TextShaper) -> Image {
        self.content_with(self.scene.items().map(|(_, i)| i).collect(), shaper)
    }

    /// What is shown: [`Pin::content`] with the annotation in progress; the
    /// image itself (no copy) when nothing changes it.
    fn shown_content(&self, shaper: &dyn TextShaper) -> std::borrow::Cow<'_, Image> {
        let items = match &self.annot {
            Some(a) => a.visible_items(&self.scene),
            None => self.scene.items().map(|(_, i)| i).collect(),
        };
        let untouched = items.is_empty() && !self.flip_h && !self.flip_v && self.rotation % 4 == 0 && !self.grayscale && !self.inverted;
        if untouched { std::borrow::Cow::Borrowed(&self.image) } else { std::borrow::Cow::Owned(self.content_with(items, shaper)) }
    }

    fn shadow(&self, w: u32, h: u32, m: i32, c: Rgba) -> Image {
        let key = (w, h, m, c);
        let mut cache = self.shadow_cache.borrow_mut();
        match cache.as_ref() {
            Some((k, img)) if *k == key => img.clone(),
            _ => {
                let img = glow::glow(w, h, m as u32, c);
                *cache = Some((key, img.clone()));
                img
            }
        }
    }

    fn content_with(&self, items: Vec<&sp_paint::Item>, shaper: &dyn TextShaper) -> Image {
        let ctx = RenderContext { original: &self.image, shaper };
        let mut img = if items.is_empty() { self.image.clone() } else { sp_paint::render_all(items, &ctx) };
        if self.flip_h {
            sp_image::transform::flip_horizontal(&mut img);
        }
        if self.flip_v {
            sp_image::transform::flip_vertical(&mut img);
        }
        if self.rotation % 4 != 0 {
            img = sp_image::transform::rotate90(&img, self.rotation);
        }
        if self.grayscale {
            sp_image::transform::grayscale(&mut img);
        }
        if self.inverted {
            sp_image::transform::invert(&mut img);
        }
        img
    }

    /// Size of the displayed image (without shadow).
    pub fn view_size(&self) -> (u32, u32) {
        let (mut w, mut h) = (self.image.width(), self.image.height());
        if self.rotation % 2 == 1 {
            std::mem::swap(&mut w, &mut h);
        }
        if self.thumbnail {
            let t = (120.0 * self.scale) as u32;
            let k = (t as f32 / w.max(h) as f32).min(1.0);
            return (((w as f32 * k).round() as u32).max(16), ((h as f32 * k).round() as u32).max(16));
        }
        (((w as f32 * self.zoom).round() as u32).max(1), ((h as f32 * self.zoom).round() as u32).max(1))
    }

    /// The image with its shadow margin, in screen coordinates (at `pos`).
    pub fn frame_rect(&self) -> Rect {
        let (w, h) = self.view_size();
        let m = self.margin();
        Rect::new(self.pos.x, self.pos.y, w as i32 + 2 * m, h as i32 + 2 * m)
    }

    /// The displayed image in screen coordinates.
    pub fn image_rect(&self) -> Rect {
        let (w, h) = self.view_size();
        let m = self.margin();
        Rect::new(self.pos.x + m, self.pos.y + m, w as i32, h as i32)
    }

    /// The annotation toolbar and property bar (screen coordinates).
    pub fn bars(&self) -> Option<(Bar<Action>, Option<Bar<Prop>>)> {
        let a = self.annot.as_ref()?;
        let tb = toolbar::layout_buttons(&toolbar::pin_buttons(), self.image_rect(), self.screen, self.scale);
        let pb = a.tool().map(|t| {
            let (sizes, colors, toggles) = a.prop_counts(t);
            toolbar::layout_props(&tb, self.screen, self.scale, sizes, colors, toggles)
        });
        Some((tb, pb))
    }

    /// Window rectangle in screen coordinates: the frame, plus the
    /// toolbars in annotation mode.
    pub fn window_rect(&self) -> Rect {
        let mut r = self.frame_rect();
        if let Some((tb, pb)) = self.bars() {
            r = r.union(tb.rect);
            if let Some(pb) = pb {
                r = r.union(pb.rect);
            }
        }
        r
    }

    /// The window's constant alpha (the toolbar stays opaque while annotating).
    pub fn window_alpha(&self) -> u8 {
        if self.annot.is_some() { 255 } else { self.opacity }
    }

    /// The window was moved so its top-left is at `origin`.
    pub fn move_window_to(&mut self, origin: Point) {
        let w = self.window_rect();
        self.pos = Point::new(self.pos.x + origin.x - w.x, self.pos.y + origin.y - w.y);
    }

    pub fn annotating(&self) -> bool {
        self.annot.is_some()
    }

    /// Enters or leaves annotation mode.
    pub fn set_annotating(&mut self, on: bool) {
        if on == self.annot.is_some() {
            return;
        }
        if on {
            self.thumbnail = false;
            self.annot = Some(Annotator::new(self.palette.clone(), self.theme));
        } else {
            if let Some(a) = self.annot.as_mut() {
                // A pending line strip is kept.
                a.set_tool(&mut self.scene, None);
            }
            self.annot = None;
            self.hover = None;
        }
    }

    /// Frame-local view point (relative to `pos`) → image pixel coordinates.
    pub fn view_to_image(&self, p: sp_paint::Pt) -> sp_paint::Pt {
        let (w, h) = self.view_size();
        let m = self.margin() as f32;
        let (u, v) = ((p.x - m) / w.max(1) as f32, (p.y - m) / h.max(1) as f32);
        // Undo the rotation (clockwise quarter turns), then the flips.
        let (mut x, mut y) = match self.rotation % 4 {
            1 => (v, 1.0 - u),
            2 => (1.0 - u, 1.0 - v),
            3 => (1.0 - v, u),
            _ => (u, v),
        };
        if self.flip_h {
            x = 1.0 - x;
        }
        if self.flip_v {
            y = 1.0 - y;
        }
        sp_paint::Pt::new(x * self.image.width() as f32, y * self.image.height() as f32)
    }

    /// Image pixel coordinates → frame-local view point.
    pub fn image_to_view(&self, p: sp_paint::Pt) -> sp_paint::Pt {
        let (mut x, mut y) = (p.x / self.image.width().max(1) as f32, p.y / self.image.height().max(1) as f32);
        if self.flip_h {
            x = 1.0 - x;
        }
        if self.flip_v {
            y = 1.0 - y;
        }
        let (u, v) = match self.rotation % 4 {
            1 => (1.0 - y, x),
            2 => (1.0 - x, 1.0 - y),
            3 => (y, 1.0 - x),
            _ => (x, y),
        };
        let (w, h) = self.view_size();
        let m = self.margin() as f32;
        sp_paint::Pt::new(m + u * w as f32, m + v * h as f32)
    }

    /// The window bitmap (premultiplied BGRA, [`Pin::window_rect`] sized):
    /// shadow, background, content, border and, while annotating, the
    /// toolbars. The window applies [`Pin::window_alpha`].
    pub fn frame(&self, shaper: &dyn TextShaper) -> Image {
        let body = self.frame_body(shaper);
        let Some((tb, pb)) = self.bars() else { return body };
        let win = self.window_rect();
        let mut out = Image::new(win.width as u32, win.height as u32, Order::Bgra);
        let mut body = body;
        if self.opacity < 255 {
            sp_image::transform::scale_alpha(&mut body, self.opacity);
        }
        out.paste(&body, self.pos.x - win.x, self.pos.y - win.y);
        let a = self.annot.as_ref().unwrap();
        let loc = |r: Rect| Rect::new(r.x - win.x, r.y - win.y, r.width, r.height);
        let mut tbl = tb.clone();
        tbl.rect = loc(tbl.rect);
        tbl.items.iter_mut().for_each(|(_, r)| *r = loc(*r));
        let (can_undo, can_redo) = (self.scene.can_undo(), self.scene.can_redo());
        let enabled = move |a: Action| match a {
            Action::Undo => can_undo,
            Action::Redo => can_redo,
            _ => true,
        };
        toolbar::draw_toolbar(&mut out, &tbl, a.tool(), self.hover, &enabled, self.theme);
        if let (Some(pb), Some(t)) = (pb, a.tool()) {
            let st = a.style(t);
            let mut pbl = pb.clone();
            pbl.rect = loc(pbl.rect);
            pbl.items.iter_mut().for_each(|(_, r)| *r = loc(*r));
            toolbar::draw_props(&mut out, &pbl, &st.sizes, st.size_index, &self.palette, Rgba::rgb(st.color.r, st.color.g, st.color.b), Action::Tool(t), self.theme);
        }
        out
    }

    /// The image part of the window: shadow, background, content and border.
    fn frame_body(&self, shaper: &dyn TextShaper) -> Image {
        let content = self.shown_content(shaper);
        let (w, h) = self.view_size();
        let shown = if (w, h) == (content.width(), content.height()) {
            content
        } else {
            let filter = if w < content.width() {
                Filter::Area
            } else if self.smooth {
                Filter::Bilinear
            } else {
                Filter::Nearest
            };
            std::borrow::Cow::Owned(resize(&content, w, h, filter))
        };
        let m = self.margin();
        let mut out = if self.shadow {
            // The glow takes the theme color while the window has focus.
            let c = if (self.active || self.annot.is_some()) && !self.click_through { self.theme } else { self.shadow_color };
            self.shadow(w, h, m, Rgba::rgb(c.r, c.g, c.b))
        } else {
            Image::new(w + 2 * m as u32, h + 2 * m as u32, Order::Bgra)
        };
        // The body replaces the shadow under it (transparent pixels stay see-through).
        match self.background {
            Background::Transparent => out.paste(&shown, m, m),
            bg => {
                let mut body = match bg {
                    Background::Color(c) => Image::filled(w, h, Order::Bgra, c),
                    _ => checker(w, h, bg == Background::DarkChecker),
                };
                sp_image::composite::blend(&mut body, &shown, 0, 0, 255);
                out.paste(&body, m, m);
            }
        }
        // No border line: the glow is the frame. A thumbnail gets the
        // four-colour ring around it; a flash, a ring on the image's
        // outermost pixels (around the thumbnail when small).
        let image = Rect::new(m, m, w as i32, h as i32);
        if self.thumbnail {
            let t = self.dpi(2.0).max(1);
            let ring = image.inflate(t);
            match self.flash {
                Some(c) => ring_in(&mut out, ring, t, |_, _| c),
                None => {
                    let (cx, cy) = (ring.x + ring.width / 2, ring.y + ring.height / 2);
                    let a = self.opacity;
                    ring_in(&mut out, ring, t, |x, y| match (x < cx, y < cy) {
                        (true, true) => Rgba::rgba(77, 144, 254, a),
                        (false, true) => Rgba::rgba(255, 199, 0, a),
                        (false, false) => Rgba::rgba(128, 195, 66, a),
                        (true, false) => Rgba::rgba(233, 66, 66, a),
                    });
                }
            }
        } else if let Some(c) = self.flash {
            ring_in(&mut out, image, self.dpi(1.0).max(1), |_, _| c);
        }
        out
    }

    /// Input in annotation mode; `None` leaves it to the normal handling.
    fn handle_annotation(&mut self, input: &Input) -> Option<Vec<PinEffect>> {
        use PinEffect::*;
        let win = self.window_rect();
        let screen = |p: sp_paint::Pt| Point::new(p.x.floor() as i32 + win.x, p.y.floor() as i32 + win.y);
        let image_pt = |pin: &Pin, p: sp_paint::Pt| pin.view_to_image(sp_paint::Pt::new(p.x + (win.x - pin.pos.x) as f32, p.y + (win.y - pin.pos.y) as f32));
        let bars = self.bars();
        let on_bars = |sp: Point| bars.as_ref().is_some_and(|(tb, pb)| tb.rect.contains(sp) || pb.as_ref().is_some_and(|pb| pb.rect.contains(sp)));
        let canvas = Rect::new(0, 0, self.image.width() as i32, self.image.height() as i32);
        let over_image = |pin: &Pin, sp: Point| pin.image_rect().contains(sp);
        let zoom_scale = self.scale / self.zoom.max(0.01);
        let a = self.annot.as_mut()?;
        a.scale = zoom_scale;
        let mut fx = Vec::new();
        match *input {
            Input::Down(p, Button::Left, _) => {
                let sp = screen(p);
                if let Some((tb, pb)) = &bars {
                    if let Some(action) = tb.hit(sp.x, sp.y) {
                        match action {
                            Action::Save => fx.push(Save),
                            Action::Done => {
                                self.set_annotating(false);
                                fx.push(Redraw);
                            }
                            other => {
                                a.action(&mut self.scene, other);
                                fx.push(Redraw);
                            }
                        }
                        return Some(fx);
                    }
                    if let Some(prop) = pb.as_ref().and_then(|pb| pb.hit(sp.x, sp.y)) {
                        a.prop(prop);
                        return Some(vec![Redraw]);
                    }
                    if on_bars(sp) {
                        return Some(fx);
                    }
                }
                if a.tool().is_none() && a.state() == &EditState::Idle {
                    return None; // drag the window
                }
                let ip = image_pt(self, p);
                let a = self.annot.as_mut()?;
                if let Some(req) = a.press(&mut self.scene, ip, canvas) {
                    let v = self.image_to_view(req.at);
                    let at = Point::new((v.x + (self.pos.x - win.x) as f32).round() as i32, (v.y + (self.pos.y - win.y) as f32).round() as i32);
                    fx.push(EditText { at, size: req.font.size * self.zoom, color: req.color });
                }
                fx.push(Redraw);
            }
            Input::Move(p) => {
                let sp = screen(p);
                let hover = bars.as_ref().and_then(|(tb, _)| tb.hit(sp.x, sp.y));
                if hover != self.hover {
                    self.hover = hover;
                    fx.push(Redraw);
                }
                let a = self.annot.as_ref()?;
                let cursor = if on_bars(sp) {
                    CursorShape::Arrow
                } else if over_image(self, sp) || a.state() != &EditState::Idle {
                    a.cursor().unwrap_or(CursorShape::Move)
                } else {
                    CursorShape::Move
                };
                fx.push(Cursor(cursor));
                if !matches!(a.state(), EditState::Idle | EditState::Text { .. }) {
                    let ip = image_pt(self, p);
                    self.annot.as_mut()?.drag(ip);
                    fx.push(Redraw);
                }
            }
            Input::Up(p, Button::Left, _) => {
                if matches!(a.state(), EditState::Idle | EditState::Text { .. }) {
                    return Some(fx);
                }
                let ip = image_pt(self, p);
                self.annot.as_mut()?.release(&mut self.scene, ip);
                fx.push(Redraw);
            }
            Input::DoubleClick(_, Button::Left, _) => {
                // Never closes the window while a tool is in use.
                if !a.double_click(&mut self.scene) && a.tool().is_none() {
                    return None;
                }
                fx.push(Redraw);
            }
            Input::Down(_, Button::Right, _) => {
                if !a.right_click(&mut self.scene) {
                    return None;
                }
                fx.push(Redraw);
            }
            Input::Wheel(_, d, _) => {
                if !a.wheel(d) {
                    return None;
                }
                fx.push(Redraw);
            }
            Input::KeyDown(k, m) => {
                if a.key(&mut self.scene, k, m) {
                    fx.push(Redraw);
                } else if matches!(k, Key::Esc | Key::Space) && !m.shift {
                    self.set_annotating(false);
                    fx.push(Redraw);
                } else {
                    return None;
                }
            }
            Input::TextCommitted(ref text) => {
                a.commit_text(&mut self.scene, text.clone());
                fx.push(Redraw);
            }
            Input::TextCancelled => {
                a.cancel_text();
                fx.push(Redraw);
            }
            _ => return None,
        }
        Some(fx)
    }

    fn zoom_to(&mut self, z: f32, anchor: Point) {
        let z = z.clamp(0.05, 16.0);
        let (ow, oh) = self.view_size();
        let m = self.margin();
        // Keep the image point under `anchor` (window-local) in place.
        let fx = ((anchor.x - m) as f32 / ow.max(1) as f32).clamp(0.0, 1.0);
        let fy = ((anchor.y - m) as f32 / oh.max(1) as f32).clamp(0.0, 1.0);
        self.zoom = z;
        let (nw, nh) = self.view_size();
        self.pos.x += (fx * ow as f32 - fx * nw as f32).round() as i32;
        self.pos.y += (fy * oh as f32 - fy * nh as f32).round() as i32;
    }

    fn step_zoom(&mut self, up: bool, anchor: Point) {
        let z = self.zoom;
        let next = if up {
            ZOOM_STEPS.iter().copied().find(|&s| s > z + 1e-3).unwrap_or(z * 1.25)
        } else {
            ZOOM_STEPS.iter().rev().copied().find(|&s| s < z - 1e-3).unwrap_or(z / 1.25)
        };
        self.zoom_to(next, anchor);
    }

    /// Resets size and opacity; a second reset restores the previous zoom.
    pub fn reset(&mut self, anchor: Point) {
        if self.zoom == 1.0 && self.opacity == 255 {
            if let Some(z) = self.prev_zoom.take() {
                self.zoom_to(z, anchor);
            }
            return;
        }
        self.prev_zoom = Some(self.zoom);
        self.zoom_to(1.0, anchor);
        self.opacity = 255;
        self.thumbnail = false;
    }

    fn opacity_step(&mut self, up: bool) {
        let o = i32::from(self.opacity) + if up { 26 } else { -26 };
        self.opacity = o.clamp(26, 255) as u8;
    }

    /// Handles input in window-local coordinates.
    pub fn handle(&mut self, input: Input) -> Vec<PinEffect> {
        use PinEffect::*;
        if self.annot.is_some() {
            if let Some(mut fx) = self.handle_annotation(&input) {
                if fx.contains(&Redraw) && !fx.contains(&Moved) {
                    fx.push(Moved);
                }
                return fx;
            }
        }
        // Window-local → frame-local (they differ while the toolbar is shown).
        let win = self.window_rect();
        let (ox, oy) = ((win.x - self.pos.x) as f32, (win.y - self.pos.y) as f32);
        if let Input::Down(p, Button::Right, _) = input {
            // The menu opens at the window-local point.
            return vec![Menu(ipt(p))];
        }
        let input = offset_input(input, ox, oy);
        let mut fx = Vec::new();
        let center = {
            let r = self.frame_rect();
            Point::new(r.width / 2, r.height / 2)
        };
        match input {
            Input::Down(_, Button::Left, _) => fx.push(BeginDrag),
            Input::Down(p, Button::Middle, _) => {
                self.reset(ipt(p));
                fx.push(Redraw);
            }
            Input::DoubleClick(_, Button::Left, m) if m.shift => {
                self.thumbnail = !self.thumbnail;
                fx.push(Redraw);
            }
            Input::DoubleClick(_, Button::Left, _) => fx.push(Close),
            Input::Wheel(p, d, m) => {
                if m.ctrl {
                    self.opacity_step(d > 0.0);
                } else {
                    self.step_zoom(d > 0.0, ipt(p));
                }
                fx.push(Redraw);
            }
            Input::KeyDown(k, m) => match (k, m) {
                (Key::Esc, Mods { shift: true, .. }) => fx.push(Destroy),
                (Key::Esc, _) | (Key::Char('w'), Mods { ctrl: true, .. }) => fx.push(Close),
                (Key::Char('1'), Mods { ctrl: false, .. }) => {
                    self.rotation = (self.rotation + 3) % 4;
                    fx.push(Redraw);
                }
                (Key::Char('2'), Mods { ctrl: false, .. }) => {
                    self.rotation = (self.rotation + 1) % 4;
                    fx.push(Redraw);
                }
                (Key::Char('3'), _) => {
                    self.flip_h = !self.flip_h;
                    fx.push(Redraw);
                }
                (Key::Char('4'), _) => {
                    self.flip_v = !self.flip_v;
                    fx.push(Redraw);
                }
                (Key::Char('6'), _) => {
                    self.inverted = !self.inverted;
                    fx.push(Redraw);
                }
                (Key::Char('5'), _) => {
                    self.grayscale = !self.grayscale;
                    fx.push(Redraw);
                }
                (Key::Char('=' | '+'), m) | (Key::Char('-'), m) => {
                    let up = k != Key::Char('-');
                    if m.ctrl {
                        self.opacity_step(up);
                    } else {
                        self.step_zoom(up, center);
                    }
                    fx.push(Redraw);
                }
                (Key::Char('c'), Mods { ctrl: true, shift: true, .. }) => {
                    match &self.source {
                        Source::Text(t) => fx.push(CopyText(t.clone())),
                        Source::Html(h) => fx.push(CopyText(sp_text::to_plain_text(h))),
                        _ => {}
                    }
                }
                (Key::Char('c'), Mods { ctrl: true, .. }) | (Key::Insert, Mods { ctrl: true, .. }) => fx.push(Copy),
                (Key::Char('s'), Mods { ctrl: true, shift: true, .. }) => fx.push(QuickSave),
                (Key::Char('s'), Mods { ctrl: true, .. }) => fx.push(Save),
                (Key::Char('p'), Mods { ctrl: true, .. }) => fx.push(Print),
                (Key::Char('v'), Mods { ctrl: true, .. }) => fx.push(ReplaceFromClipboard),
                (Key::Space, _) => {
                    self.set_annotating(true);
                    fx.push(Redraw);
                }
                (Key::Left | Key::Right | Key::Up | Key::Down, _) => {
                    let (dx, dy) = match k {
                        Key::Left => (-1, 0),
                        Key::Right => (1, 0),
                        Key::Up => (0, -1),
                        _ => (0, 1),
                    };
                    self.pos = Point::new(self.pos.x + dx, self.pos.y + dy);
                    fx.push(Moved);
                }
                _ => {}
            },
            _ => {}
        }
        if fx.contains(&Redraw) {
            fx.push(Moved);
        }
        fx
    }
}

fn offset_input(input: Input, dx: f32, dy: f32) -> Input {
    let o = |p: sp_paint::Pt| sp_paint::Pt::new(p.x + dx, p.y + dy);
    match input {
        Input::Move(p) => Input::Move(o(p)),
        Input::Down(p, b, m) => Input::Down(o(p), b, m),
        Input::Up(p, b, m) => Input::Up(o(p), b, m),
        Input::DoubleClick(p, b, m) => Input::DoubleClick(o(p), b, m),
        Input::Wheel(p, d, m) => Input::Wheel(o(p), d, m),
        other => other,
    }
}

fn ipt(p: sp_paint::Pt) -> Point {
    Point::new(p.x as i32, p.y as i32)
}

fn checker(w: u32, h: u32, dark: bool) -> Image {
    let (a, b) = if dark { (Rgba::rgb(40, 40, 40), Rgba::rgb(64, 64, 64)) } else { (Rgba::rgb(255, 255, 255), Rgba::rgb(204, 204, 204)) };
    let mut img = Image::new(w, h, Order::Bgra);
    for y in 0..h {
        for x in 0..w {
            img.set_pixel(x, y, if (x / 8 + y / 8) % 2 == 0 { a } else { b });
        }
    }
    img
}

/// A ring `t` pixels wide on the inside of `r`, colored per pixel.
fn ring_in(img: &mut Image, r: Rect, t: i32, color: impl Fn(i32, i32) -> Rgba) {
    let inner = r.inflate(-t);
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            if inner.contains(Point::new(x, y)) || !img.bounds().contains(Point::new(x, y)) {
                continue;
            }
            let c = color(x, y);
            let px = sp_image::buffer::premultiply(c, Order::Bgra);
            let i = (y as usize * img.width() as usize + x as usize) * 4;
            let d = &mut img.data_mut()[i..i + 4];
            let a = u32::from(px[3]);
            for k in 0..4 {
                d[k] = (u32::from(px[k]) + u32::from(d[k]) * (255 - a) / 255) as u8;
            }
        }
    }
}

#[allow(dead_code)]
fn frame_rect(img: &mut Image, r: Rect, c: Rgba) {
    let px = sp_image::buffer::premultiply(c, Order::Bgra);
    let mut put = |x: i32, y: i32| {
        if img.bounds().contains(Point::new(x, y)) {
            let i = (y as usize * img.width() as usize + x as usize) * 4;
            let d = &mut img.data_mut()[i..i + 4];
            let a = u32::from(px[3]);
            for k in 0..4 {
                d[k] = (u32::from(px[k]) + u32::from(d[k]) * (255 - a) / 255) as u8;
            }
        }
    };
    for x in r.x..r.right() {
        put(x, r.y);
        put(x, r.bottom() - 1);
    }
    for y in r.y + 1..r.bottom() - 1 {
        put(r.x, y);
        put(r.right() - 1, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sp_paint::Pt;
    use sp_paint::text::BoxShaper;

    fn pin() -> Pin {
        let mut img = Image::new(40, 20, Order::Bgra);
        for y in 0..20 {
            for x in 0..40 {
                img.set_pixel(x, y, Rgba::rgb((x * 6) as u8, (y * 12) as u8, 50));
            }
        }
        Pin::new(img, Source::Snip, Point::new(100, 100))
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor() {
        let mut p = pin();
        p.shadow = false;
        // Wheel up at the image's right edge: the left edge moves left.
        p.handle(Input::Wheel(Pt::new(40.0, 10.0), 1.0, Mods::NONE));
        assert_eq!(p.zoom, 1.25);
        assert_eq!(p.view_size(), (50, 25));
        assert_eq!(p.pos, Point::new(90, 98)); // window point (40, 10) = image point (38, 8): 2 px border margin
        p.handle(Input::Down(Pt::new(5.0, 5.0), Button::Middle, Mods::NONE));
        assert_eq!(p.zoom, 1.0);
        // A second reset restores the previous zoom.
        p.handle(Input::Down(Pt::new(5.0, 5.0), Button::Middle, Mods::NONE));
        assert_eq!(p.zoom, 1.25);
    }

    #[test]
    fn transforms_and_keys() {
        let mut p = pin();
        assert!(p.handle(Input::KeyDown(Key::Char('2'), Mods::NONE)).contains(&PinEffect::Redraw));
        assert_eq!(p.view_size(), (20, 40));
        let c = p.content(&BoxShaper);
        // After a clockwise turn the old bottom-left pixel is top-left.
        assert_eq!(c.pixel(0, 0), p.image.pixel(0, 19));
        p.handle(Input::KeyDown(Key::Char('6'), Mods::NONE));
        let inv = p.content(&BoxShaper).pixel(0, 0);
        let orig = p.image.pixel(0, 19);
        assert_eq!(inv, Rgba::rgb(255 - orig.r, 255 - orig.g, 255 - orig.b));
        assert_eq!(p.handle(Input::KeyDown(Key::Esc, Mods::SHIFT)), vec![PinEffect::Destroy]);
        assert_eq!(p.handle(Input::KeyDown(Key::Esc, Mods::NONE)), vec![PinEffect::Close]);
        assert_eq!(p.handle(Input::KeyDown(Key::Char('c'), Mods::CTRL)), vec![PinEffect::Copy]);
        p.handle(Input::Wheel(Pt::new(1.0, 1.0), -1.0, Mods::CTRL));
        assert_eq!(p.opacity, 229);
        p.handle(Input::DoubleClick(Pt::new(1.0, 1.0), Button::Left, Mods::SHIFT));
        assert!(p.thumbnail);
    }

    #[test]
    fn frame_glow_flash_and_thumbnail_ring() {
        let mut p = pin();
        let f = p.frame(&BoxShaper);
        let m = p.margin() as u32;
        assert_eq!(m, 12);
        assert_eq!((f.width(), f.height()), (40 + 2 * m, 20 + 2 * m));
        assert_eq!(f.pixel(m + 10, m + 10), p.image.pixel(10, 10));
        assert_eq!(f.pixel(m, m), p.image.pixel(0, 0), "no line over the image");
        // Inactive: a black glow, ~93/255 next to the image, gone at the margin's edge.
        let near = f.pixel_raw(m - 1, m + 10);
        assert_eq!(near, [0, 0, 0, 93]);
        assert_eq!(f.pixel_raw(1, m + 10)[3], 0);
        // Active: the same glow in the theme colour.
        p.active = true;
        let fa = p.frame(&BoxShaper);
        let c = fa.pixel_raw(m - 1, m + 10);
        assert_eq!(c[3], 93);
        assert!(c[0] > c[2] && c[0] > 60, "theme blue: {c:?}");
        // A flash is a ring on the image's outermost pixels.
        p.flash = Some(Rgba::rgb(255, 0, 0));
        let ff = p.frame(&BoxShaper);
        assert_eq!(ff.pixel(m, m + 10), Rgba::rgb(255, 0, 0));
        assert_eq!(ff.pixel(m + 1, m + 10), p.image.pixel(1, 10));
        // Thumbnail: four colours around it.
        let mut t = pin();
        t.shadow = false;
        t.thumbnail = true;
        let tf = t.frame(&BoxShaper);
        let tm = t.margin() as u32;
        let (tw, th) = t.view_size();
        assert_eq!(tf.pixel(tm - 1, tm - 1), Rgba::rgb(77, 144, 254), "top left");
        assert_eq!(tf.pixel(tm + tw, tm + th), Rgba::rgb(128, 195, 66), "bottom right");
    }

    /// Window-local point of a screen point.
    fn local(p: &Pin, sp: Point) -> Pt {
        let w = p.window_rect();
        Pt::new((sp.x - w.x) as f32 + 0.5, (sp.y - w.y) as f32 + 0.5)
    }

    fn click_button(p: &mut Pin, a: Action) -> Vec<PinEffect> {
        let (tb, _) = p.bars().unwrap();
        let r = tb.items.iter().find(|(x, _)| *x == a).unwrap().1;
        let at = local(p, Point::new(r.x + r.width / 2, r.y + r.height / 2));
        p.handle(Input::Down(at, Button::Left, Mods::NONE))
    }

    #[test]
    fn view_and_image_points_round_trip() {
        let mut p = pin();
        p.zoom = 2.0;
        for rot in 0..4 {
            for (fh, fv) in [(false, false), (true, false), (false, true), (true, true)] {
                p.rotation = rot;
                p.flip_h = fh;
                p.flip_v = fv;
                for ip in [Pt::new(3.0, 4.0), Pt::new(37.5, 2.0), Pt::new(20.0, 19.0)] {
                    let back = p.view_to_image(p.image_to_view(ip));
                    assert!((back.x - ip.x).abs() < 1e-3 && (back.y - ip.y).abs() < 1e-3, "rot {rot} flips {fh},{fv}: {ip:?} -> {back:?}");
                }
            }
        }
        // The rendered content agrees: after a clockwise turn, image (0, 19)
        // is shown at the top-left.
        p.rotation = 1;
        p.flip_h = false;
        p.flip_v = false;
        let m = p.margin() as f32;
        let ip = p.view_to_image(Pt::new(m + 0.5, m + 0.5));
        assert_eq!((ip.x.floor(), ip.y.floor()), (0.0, 19.0));
    }

    #[test]
    fn annotating_draws_in_image_pixels() {
        let mut p = pin();
        p.screen = Rect::new(0, 0, 1920, 1080);
        p.zoom = 2.0;
        let plain = p.window_rect();
        assert_eq!(p.handle(Input::KeyDown(Key::Space, Mods::NONE)), vec![PinEffect::Redraw, PinEffect::Moved]);
        assert!(p.annotating());
        // The toolbar is below the image, inside the window.
        let (tb, pb) = p.bars().unwrap();
        assert!(pb.is_none());
        assert!(tb.rect.y > p.image_rect().bottom());
        let win = p.window_rect();
        assert_eq!(win, plain.union(tb.rect));
        let f = p.frame(&BoxShaper);
        assert_eq!((f.width() as i32, f.height() as i32), (win.width, win.height));
        let ir = p.image_rect();
        assert_eq!(f.pixel((ir.x - win.x) as u32, (ir.y - win.y) as u32), p.image.pixel(0, 0));

        // Pick the rectangle tool and drag on the image: (10,4)..(30,14) in image pixels.
        click_button(&mut p, Action::Tool(sp_snip::Tool::Shape));
        assert_eq!(p.annot.as_ref().unwrap().tool(), Some(sp_snip::Tool::Shape));
        assert!(p.bars().unwrap().1.is_some(), "the property bar appears");
        let at = |p: &Pin, x: i32, y: i32| local(p, Point::new(ir.x + x * 2, ir.y + y * 2));
        let (a, b) = (at(&p, 10, 4), at(&p, 30, 14));
        p.handle(Input::Down(a, Button::Left, Mods::NONE));
        p.handle(Input::Move(b));
        assert_eq!(p.annot.as_ref().unwrap().visible_items(&p.scene).len(), 1);
        p.handle(Input::Up(b, Button::Left, Mods::NONE));
        assert_eq!(p.scene.len(), 1);
        // Geometry in image pixels; pen width: 2 logical px at 200 % = 1 image px.
        let sp_paint::ItemKind::Shape { pen, bounds: bx, .. } = &p.scene.items().next().unwrap().1.kind else { panic!() };
        assert!((bx.x - 10.0).abs() < 0.5 && (bx.y - 4.0).abs() < 0.5 && (bx.w - 20.0).abs() < 0.5 && (bx.h - 10.0).abs() < 0.5, "{bx:?}");
        assert_eq!(pen.width, 1.0);
        // The annotation is part of the content (copy/save).
        assert_ne!(p.content(&BoxShaper).pixel(10, 8), p.image.pixel(10, 8));

        // A double click with a tool does not close; Esc puts the tool down,
        // a second Esc leaves annotation mode, a third closes.
        let dc = at(&p, 5, 5);
        assert!(!p.handle(Input::DoubleClick(dc, Button::Left, Mods::NONE)).contains(&PinEffect::Close));
        p.handle(Input::KeyDown(Key::Esc, Mods::NONE));
        assert!(p.annotating() && p.annot.as_ref().unwrap().tool().is_none());
        p.handle(Input::KeyDown(Key::Esc, Mods::NONE));
        assert!(!p.annotating());
        assert_eq!(p.window_rect(), plain);
        assert_eq!(p.handle(Input::KeyDown(Key::Esc, Mods::NONE)), vec![PinEffect::Close]);
    }

    #[test]
    fn annotation_text_and_window_moves() {
        let mut p = pin();
        p.screen = Rect::new(0, 0, 1920, 1080);
        p.zoom = 2.0;
        p.set_annotating(true);
        click_button(&mut p, Action::Tool(sp_snip::Tool::Text));
        let ir = p.image_rect();
        let at = local(&p, Point::new(ir.x + 20, ir.y + 10));
        let fx = p.handle(Input::Down(at, Button::Left, Mods::NONE));
        let Some(PinEffect::EditText { at: box_at, size, .. }) = fx.iter().find(|e| matches!(e, PinEffect::EditText { .. })).cloned() else { panic!("{fx:?}") };
        // The box opens where the click was, with the font at the shown size.
        assert!((box_at.x - at.x as i32).abs() <= 1 && (box_at.y - at.y as i32).abs() <= 1, "{box_at:?} vs {at:?}");
        assert_eq!(size, 16.0, "16 logical px on screen at any zoom");
        p.handle(Input::TextCommitted("note".into()));
        assert_eq!(p.scene.len(), 1);
        // Done leaves annotation mode; the toolbar's Save asks the shell.
        p.set_annotating(true);
        assert_eq!(click_button(&mut p, Action::Save), vec![PinEffect::Save]);
        click_button(&mut p, Action::Done);
        assert!(!p.annotating());
        // Moving the window (shell drag) keeps the image under it.
        p.set_annotating(true);
        let before = p.image_rect();
        let w = p.window_rect();
        p.move_window_to(Point::new(w.x + 7, w.y - 3));
        assert_eq!(p.image_rect(), Rect::new(before.x + 7, before.y - 3, before.width, before.height));
        // Clicking the image without a tool drags the window as usual.
        assert_eq!(p.handle(Input::Down(local(&p, Point::new(p.image_rect().x + 3, p.image_rect().y + 3)), Button::Left, Mods::NONE)), vec![PinEffect::BeginDrag]);
    }
}

#[cfg(test)]
mod timing {
    use super::*;
    use sp_paint::text::BoxShaper;

    /// `cargo test --release -p sp-pin frame_timing -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn frame_timing() {
        for (w, h) in [(640u32, 480u32), (1920, 1080)] {
            let p = Pin::new(Image::filled(w, h, Order::Bgra, Rgba::rgb(10, 20, 30)), Source::Image, Point::new(0, 0));
            let t = std::time::Instant::now();
            for _ in 0..10 {
                std::hint::black_box(p.frame(&BoxShaper));
            }
            eprintln!("{w}x{h}: {:?} per frame", t.elapsed() / 10);
        }
    }
}
