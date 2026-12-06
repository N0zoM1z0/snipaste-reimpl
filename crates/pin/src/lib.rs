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
    /// Nothing behind transparent pixels (they are click-through).
    Transparent,
    /// Black at alpha 1/255 behind the image: looks transparent, but the
    /// whole image can be clicked and dragged (the reference's default).
    Pseudo,
    DarkChecker,
    LightChecker,
    /// A colour (kept in copies and saved files).
    Color(Rgba),
}

impl Background {
    /// The reference's value (`Paste2/default_background_mode`).
    pub fn index(self) -> u8 {
        match self {
            Background::Transparent => 0,
            Background::Pseudo => 1,
            Background::DarkChecker => 2,
            Background::LightChecker => 3,
            Background::Color(_) => 4,
        }
    }

    pub fn from_index(i: i64, color: Rgba) -> Background {
        match i {
            1 => Background::Pseudo,
            2 => Background::DarkChecker,
            3 => Background::LightChecker,
            4 => Background::Color(color),
            _ => Background::Transparent,
        }
    }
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
    /// Ctrl+Shift+P: the Preferences window (useful with the tray icon hidden).
    OpenPreferences,
    /// Ctrl+click: add the window to (or take it out of) the selection.
    ToggleSelect,
    /// Ctrl+A: select every visible image window.
    SelectAll,
    /// The colour dialog for the annotation tool (current colour).
    PickColor(Rgba),
}

/// Crop mode: the part to keep, in view pixels relative to the image's
/// top-left; the whole image when it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Crop {
    pub rect: Rect,
    drag: Option<(Grip, Point, Rect)>,
}

/// What a crop drag changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    New,
    Move,
    /// Edges moved: left, top, right, bottom.
    Edges(bool, bool, bool, bool),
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
    /// Thumbnail mode: the part of the (rotated, flipped) image shown, in
    /// image pixels; the window shrinks to it, its pixels stay in place.
    pub thumb: Option<Rect>,
    /// Size of the last thumbnail (image pixels), reused by the next one.
    last_thumb: Option<(i32, i32)>,
    /// Fast thumbnail size in window pixels (`Paste/thumbnail_width/height`).
    pub thumb_size: (i32, i32),
    /// Selection thumbnail: right-drag (with this modifier) selects the
    /// part to keep (`Hotkey2/mouse_for_selection_thumbnail`); None = off.
    pub thumb_select: Option<Mods>,
    /// The right-drag in progress (view points: start, current).
    thumb_drag: Option<(Point, Point)>,
    /// Middle click leaves thumbnail mode (`Paste/reset_on_thumbnail`).
    pub reset_on_thumbnail: bool,
    /// The right press was used (annotation, crop): its release opens no menu.
    swallow_right_up: bool,
    pub click_through: bool,
    pub topmost: bool,
    pub background: Background,
    /// Display scale of the monitor (shadow width, thumbnail size).
    pub scale: f32,
    pub theme: Rgba,
    pub active: bool,
    /// Flash ring color (new windows flash red, yellow, green).
    pub flash: Option<Rgba>,
    /// Annotations shown (the menu can hide them; copies follow).
    pub show_annotations: bool,
    /// Crop mode.
    pub crop: Option<Crop>,
    /// Part of a multi-selection (drawn like a window with focus).
    pub selected: bool,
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
    hover_prop: Option<Prop>,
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
            thumb: None,
            last_thumb: None,
            thumb_size: (50, 50),
            thumb_select: Some(Mods::NONE),
            thumb_drag: None,
            reset_on_thumbnail: true,
            swallow_right_up: false,
            click_through: false,
            topmost: true,
            background: Background::Transparent,
            scale: 1.0,
            theme: Rgba::rgb(32, 128, 240),
            active: false,
            flash: None,
            show_annotations: true,
            crop: None,
            selected: false,
            shadow_color: Rgba::BLACK,
            annot: None,
            screen: Rect::new(-100_000, -100_000, 200_000, 200_000),
            palette: toolbar::DEFAULT_PALETTE.to_vec(),
            anim: None,
            shadow_cache: std::cell::RefCell::new(None),
            prev_zoom: None,
            hover: None,
            hover_prop: None,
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
        let items = if self.show_annotations { self.scene.items().map(|(_, i)| i).collect() } else { Vec::new() };
        self.content_with(items, shaper)
    }

    /// What is shown: [`Pin::content`] with the annotation in progress; the
    /// image itself (no copy) when nothing changes it.
    fn shown_content(&self, shaper: &dyn TextShaper) -> std::borrow::Cow<'_, Image> {
        let items = match &self.annot {
            Some(a) => a.visible_items(&self.scene),
            None if self.show_annotations => self.scene.items().map(|(_, i)| i).collect(),
            None => Vec::new(),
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

    /// Nothing changed since the window appeared (a downloaded image may
    /// take its place): no annotations, rotation, flips, filters,
    /// thumbnail or colour background.
    pub fn unmodified(&self) -> bool {
        self.scene.is_empty() && self.rotation % 4 == 0 && !self.flip_h && !self.flip_v && !self.grayscale && !self.inverted && self.thumb.is_none() && !matches!(self.background, Background::Color(_))
    }

    pub fn thumbnail(&self) -> bool {
        self.thumb.is_some()
    }

    /// The image's size after rotation (image pixels).
    fn oriented_size(&self) -> (u32, u32) {
        let (w, h) = (self.image.width(), self.image.height());
        if self.rotation % 2 == 1 { (h, w) } else { (w, h) }
    }

    /// Size of the whole image as shown at the current zoom.
    fn full_view_size(&self) -> (u32, u32) {
        let (w, h) = self.oriented_size();
        (((w as f32 * self.zoom).round() as u32).max(1), ((h as f32 * self.zoom).round() as u32).max(1))
    }

    /// Size of the displayed image (without shadow): the whole image, or
    /// the thumbnail's part of it.
    pub fn view_size(&self) -> (u32, u32) {
        match self.thumb {
            Some(t) => (((t.width as f32 * self.zoom).round() as u32).max(1), ((t.height as f32 * self.zoom).round() as u32).max(1)),
            None => self.full_view_size(),
        }
    }

    /// Where the shown part starts inside the whole view (thumbnails).
    fn view_offset(&self) -> (f32, f32) {
        self.thumb.map_or((0.0, 0.0), |t| (t.x as f32 * self.zoom, t.y as f32 * self.zoom))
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
            // Thumbnails can be annotated too (at their scale).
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

    /// The scale the image is shown at.
    pub fn shown_zoom(&self) -> f32 {
        self.zoom.max(0.01)
    }

    /// Enters thumbnail mode showing the view rectangle `r` (relative to
    /// the shown image's top-left, window pixels); the shown pixels stay
    /// where they are. Nested selections work inside a thumbnail.
    pub fn thumbnail_of(&mut self, r: Rect) {
        let (vw, vh) = self.view_size();
        let Some(r) = r.intersect(Rect::new(0, 0, vw as i32, vh as i32)) else { return };
        let (ox, oy) = self.view_offset();
        let z = self.zoom.max(0.01);
        let (iw, ih) = self.oriented_size();
        let x0 = (((r.x as f32 + ox) / z).floor() as i32).clamp(0, iw as i32 - 1);
        let y0 = (((r.y as f32 + oy) / z).floor() as i32).clamp(0, ih as i32 - 1);
        let x1 = (((r.right() as f32 + ox) / z).ceil() as i32).clamp(x0 + 1, iw as i32);
        let y1 = (((r.bottom() as f32 + oy) / z).ceil() as i32).clamp(y0 + 1, ih as i32);
        let t = Rect::new(x0, y0, x1 - x0, y1 - y0);
        // Keep the region's pixels in place on screen.
        let (nx, ny) = ((t.x as f32 * z - ox).round() as i32, (t.y as f32 * z - oy).round() as i32);
        self.pos = Point::new(self.pos.x + nx, self.pos.y + ny);
        self.thumb = Some(t);
        self.last_thumb = Some((t.width, t.height));
    }

    /// Leaves thumbnail mode; the shown part stays where it is.
    pub fn leave_thumbnail(&mut self) {
        let Some(t) = self.thumb.take() else { return };
        let z = self.zoom;
        self.pos = Point::new(self.pos.x - (t.x as f32 * z).round() as i32, self.pos.y - (t.y as f32 * z).round() as i32);
    }

    /// The fast thumbnail (Shift+double click): a part of the size of the
    /// last thumbnail, or `thumb_size`, centred on `at` (window-local).
    pub fn toggle_thumbnail(&mut self, at: Point) {
        if self.thumbnail() {
            self.leave_thumbnail();
            return;
        }
        let z = self.zoom.max(0.01);
        let (w, h) = match self.last_thumb {
            Some((w, h)) => ((w as f32 * z).round() as i32, (h as f32 * z).round() as i32),
            None => self.thumb_size,
        };
        let (vw, vh) = self.view_size();
        let (w, h) = (w.clamp(1, vw as i32), h.clamp(1, vh as i32));
        let m = self.margin();
        let (cx, cy) = (at.x - m, at.y - m);
        let x = (cx - w / 2).clamp(0, vw as i32 - w);
        let y = (cy - h / 2).clamp(0, vh as i32 - h);
        self.thumbnail_of(Rect::new(x, y, w, h));
    }

    /// Frame-local view point (relative to `pos`) → image pixel coordinates.
    pub fn view_to_image(&self, p: sp_paint::Pt) -> sp_paint::Pt {
        let (w, h) = self.full_view_size();
        let m = self.margin() as f32;
        let (ox, oy) = self.view_offset();
        let (u, v) = ((p.x - m + ox) / w.max(1) as f32, (p.y - m + oy) / h.max(1) as f32);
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
        let (w, h) = self.full_view_size();
        let m = self.margin() as f32;
        let (ox, oy) = self.view_offset();
        sp_paint::Pt::new(m + u * w as f32 - ox, m + v * h as f32 - oy)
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
        let mut pb_local = None;
        if let (Some(pb), Some(t)) = (pb, a.tool()) {
            let st = a.style(t);
            let mut pbl = pb.clone();
            pbl.rect = loc(pbl.rect);
            pbl.items.iter_mut().for_each(|(_, r)| *r = loc(*r));
            pb_local = Some(pbl.clone());
            toolbar::draw_props(&mut out, &pbl, &st.sizes, st.size_index, &self.palette, Rgba::rgb(st.color.r, st.color.g, st.color.b), Action::Tool(t), self.theme);
        }
        // The description of the hovered control, kept inside the window.
        let tip = match (self.hover, self.hover_prop, a.tool()) {
            (Some(h), _, _) => tbl.items.iter().find(|(x, _)| *x == h).map(|(_, r)| (*r, toolbar::action_tip(h, false))),
            (None, Some(p), Some(t)) => pb_local.and_then(|pbl| pbl.items.iter().find(|(x, _)| *x == p).map(|(_, r)| (*r, toolbar::prop_tip(p, t).to_string()))),
            _ => None,
        };
        if let Some((r, text)) = tip {
            let tr = toolbar::tip_rect(r, &text, self.scale, Rect::new(0, 0, win.width, win.height), true);
            let mut img = Image::new(tr.width as u32, tr.height as u32, Order::Bgra);
            let b = img.bounds();
            sp_snip::snipper::draw_label(&mut img, b, &text, (12.0 * self.scale).round(), Rgba::WHITE, Rgba::rgba(35, 35, 35, 235), shaper);
            sp_image::composite::blend(&mut out, &img, tr.x, tr.y, 255);
        }
        out
    }

    /// The image part of the window: shadow, background, content and border.
    fn frame_body(&self, shaper: &dyn TextShaper) -> Image {
        let content = self.shown_content(shaper);
        // A thumbnail shows its part of the image.
        let content = match self.thumb {
            Some(t) => std::borrow::Cow::Owned(content.crop(t)),
            None => content,
        };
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
            let c = if (self.active || self.selected || self.annot.is_some() || self.crop.is_some()) && !self.click_through { self.theme } else { self.shadow_color };
            self.shadow(w, h, m, Rgba::rgb(c.r, c.g, c.b))
        } else {
            Image::new(w + 2 * m as u32, h + 2 * m as u32, Order::Bgra)
        };
        // The body replaces the shadow under it (transparent pixels stay see-through).
        match self.background {
            Background::Transparent => out.paste(&shown, m, m),
            bg => {
                let mut body = self.background_image(bg, w, h).unwrap_or_else(|| Image::new(w, h, Order::Bgra));
                sp_image::composite::blend(&mut body, &shown, 0, 0, 255);
                out.paste(&body, m, m);
            }
        }
        // No border line: the glow is the frame. A thumbnail gets the
        // four-colour ring around it; a flash, a ring on the image's
        // outermost pixels (around the thumbnail when small).
        let image = Rect::new(m, m, w as i32, h as i32);
        if self.thumbnail() {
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
        if let Some(c) = &self.crop {
            self.draw_crop(&mut out, image, c.rect);
        }
        // The selection-thumbnail rubber band.
        if let Some((a, b)) = self.thumb_drag {
            let r = Rect::from_points(a, b).intersect(Rect::new(0, 0, w as i32, h as i32));
            if let Some(r) = r.filter(|r| r.width > 0 && r.height > 0) {
                let t = self.dpi(2.0).max(1);
                ring_in(&mut out, Rect::new(r.x + m, r.y + m, r.width, r.height).inflate(t), t, |_, _| self.theme);
            }
        }
        out
    }

    /// The fill behind the image for a background mode (None: nothing).
    /// Grayscale and inverted windows show it grey / inverted too.
    fn background_image(&self, bg: Background, w: u32, h: u32) -> Option<Image> {
        let mut img = match bg {
            Background::Transparent => return None,
            Background::Pseudo => return Some(Image::filled(w, h, Order::Bgra, Rgba::rgba(0, 0, 0, 1))),
            Background::Color(c) => Image::filled(w, h, Order::Bgra, c),
            Background::DarkChecker => checker(w, h, self.dpi(20.0).max(1) as u32, Rgba::rgb(32, 32, 32), Rgba::rgb(48, 48, 48)),
            Background::LightChecker => checker(w, h, self.dpi(20.0).max(1) as u32, Rgba::WHITE, Rgba::rgb(222, 222, 222)),
        };
        if self.grayscale {
            sp_image::transform::grayscale(&mut img);
        } else if self.inverted {
            sp_image::transform::invert(&mut img);
        }
        Some(img)
    }

    /// What copying and saving produce: the content at 100 %, over the
    /// window's colour when it has one (other backgrounds stay out).
    pub fn output(&self, shaper: &dyn TextShaper) -> Image {
        let content = self.content(shaper);
        match self.background {
            Background::Color(_) => {
                let mut body = self.background_image(self.background, content.width(), content.height()).unwrap_or_else(|| Image::new(content.width(), content.height(), Order::Bgra));
                sp_image::composite::blend(&mut body, &content, 0, 0, 255);
                body
            }
            _ => content,
        }
    }

    /// Crop mode: the part cut away dimmed, the kept part outlined, grips.
    fn draw_crop(&self, out: &mut Image, image: Rect, keep: Rect) {
        let keep = Rect::new(image.x + keep.x, image.y + keep.y, keep.width, keep.height);
        let ow = out.width() as usize;
        let data = out.data_mut();
        for y in image.y.max(0)..image.bottom() {
            for x in image.x.max(0)..image.right() {
                if keep.contains(Point::new(x, y)) {
                    continue;
                }
                let i = (y as usize * ow + x as usize) * 4;
                // 50 % black over the (premultiplied) pixel.
                for k in 0..3 {
                    data[i + k] /= 2;
                }
                data[i + 3] = (u32::from(data[i + 3]) / 2 + 128) as u8;
            }
        }
        let t = self.dpi(1.0).max(1);
        ring_in(out, keep.inflate(t), t, |_, _| self.theme);
        let g = self.dpi(3.0).max(2);
        for (gx, gy) in crop_grips(keep) {
            let r = Rect::new(gx - g, gy - g, 2 * g + 1, 2 * g + 1);
            ring_in(out, r, g + 1, |_, _| self.theme);
            ring_in(out, r, 1, |_, _| Rgba::WHITE);
        }
    }

    pub fn cropping(&self) -> bool {
        self.crop.is_some()
    }

    /// Starts crop mode with the whole image selected.
    pub fn begin_crop(&mut self) {
        self.set_annotating(false);
        self.leave_thumbnail();
        let (w, h) = self.view_size();
        self.crop = Some(Crop { rect: Rect::new(0, 0, w as i32, h as i32), drag: None });
    }

    /// Cuts the image to the crop rectangle and leaves crop mode; the kept
    /// part stays where it is on screen. Annotations move along.
    pub fn apply_crop(&mut self) {
        let Some(c) = self.crop.take() else { return };
        let (w, h) = self.view_size();
        let keep = c.rect.intersect(Rect::new(0, 0, w as i32, h as i32));
        let Some(keep) = keep.filter(|k| k.width >= 1 && k.height >= 1) else { return };
        if keep == Rect::new(0, 0, w as i32, h as i32) {
            return;
        }
        let m = self.margin() as f32;
        let a = self.view_to_image(sp_paint::Pt::new(m + keep.x as f32, m + keep.y as f32));
        let b = self.view_to_image(sp_paint::Pt::new(m + keep.right() as f32, m + keep.bottom() as f32));
        let (iw, ih) = (self.image.width() as i32, self.image.height() as i32);
        let x0 = (a.x.min(b.x).round() as i32).clamp(0, iw - 1);
        let y0 = (a.y.min(b.y).round() as i32).clamp(0, ih - 1);
        let x1 = (a.x.max(b.x).round() as i32).clamp(x0 + 1, iw);
        let y1 = (a.y.max(b.y).round() as i32).clamp(y0 + 1, ih);
        let src = Rect::new(x0, y0, x1 - x0, y1 - y0);
        self.image = self.image.crop(src);
        if let Some(an) = self.anim.as_mut() {
            let frames: Vec<(Image, u32)> = an.frames.iter().map(|(f, d)| (f.crop(src), *d)).collect();
            // The session keeps an encoded copy: the cropped frames as a GIF.
            an.source = std::sync::Arc::new(sp_image::codec::encode_animated_gif(&frames).unwrap_or_default());
            an.frames = std::sync::Arc::new(frames);
            self.image = an.frames[an.index.min(an.frames.len() - 1)].0.clone();
        }
        let mut scene = Scene::new();
        for (_, it) in self.scene.items() {
            let mut it = it.clone();
            it.translate(-x0 as f32, -y0 as f32);
            scene.add(it);
        }
        self.scene = scene;
        self.pos = Point::new(self.pos.x + keep.x, self.pos.y + keep.y);
    }

    /// Input in crop mode (window-local points).
    fn handle_crop(&mut self, input: &Input) -> Vec<PinEffect> {
        use PinEffect::*;
        let win = self.window_rect();
        let m = self.margin();
        let (w, h) = self.view_size();
        let bounds = Rect::new(0, 0, w as i32, h as i32);
        let local = |p: sp_paint::Pt| Point::new(p.x.floor() as i32 + win.x - self.pos.x - m, p.y.floor() as i32 + win.y - self.pos.y - m);
        let tol = self.dpi(6.0).max(3);
        let Some(c) = self.crop.as_mut() else { return Vec::new() };
        let grip_at = |r: Rect, p: Point| -> Grip {
            let near = |a: i32, b: i32| (a - b).abs() <= tol;
            let inside_y = p.y >= r.y - tol && p.y <= r.bottom() + tol;
            let inside_x = p.x >= r.x - tol && p.x <= r.right() + tol;
            let (l, t, rt, b) = (near(p.x, r.x) && inside_y, near(p.y, r.y) && inside_x, near(p.x, r.right()) && inside_y, near(p.y, r.bottom()) && inside_x);
            if l || t || rt || b {
                Grip::Edges(l, t, rt && !l, b && !t)
            } else if r.contains(p) {
                Grip::Move
            } else {
                Grip::New
            }
        };
        let cursor = |g: Grip| match g {
            Grip::New => sp_snip::CursorShape::Cross,
            Grip::Move => sp_snip::CursorShape::Move,
            Grip::Edges(l, t, r, b) => match (l || r, t || b) {
                (true, true) if (l && t) || (r && b) => sp_snip::CursorShape::SizeNWSE,
                (true, true) => sp_snip::CursorShape::SizeNESW,
                (true, false) => sp_snip::CursorShape::SizeWE,
                _ => sp_snip::CursorShape::SizeNS,
            },
        };
        match *input {
            Input::Down(p, Button::Left, _) => {
                let p = local(p);
                let g = grip_at(c.rect, p);
                c.drag = Some((g, p, c.rect));
                if g == Grip::New {
                    c.rect = Rect::new(p.x.clamp(0, bounds.width), p.y.clamp(0, bounds.height), 0, 0);
                    c.drag = Some((g, p, c.rect));
                }
                vec![Redraw]
            }
            Input::Move(p) => {
                let p = local(p);
                let Some((g, start, orig)) = c.drag else { return vec![Cursor(cursor(grip_at(c.rect, p)))] };
                let (dx, dy) = (p.x - start.x, p.y - start.y);
                c.rect = match g {
                    Grip::New => {
                        let q = Point::new(p.x.clamp(0, bounds.width), p.y.clamp(0, bounds.height));
                        Rect::new(orig.x.min(q.x), orig.y.min(q.y), (q.x - orig.x).abs(), (q.y - orig.y).abs())
                    }
                    Grip::Move => Rect::new((orig.x + dx).clamp(0, bounds.width - orig.width), (orig.y + dy).clamp(0, bounds.height - orig.height), orig.width, orig.height),
                    Grip::Edges(l, t, r, b) => {
                        let (mut x0, mut y0, mut x1, mut y1) = (orig.x, orig.y, orig.right(), orig.bottom());
                        if l {
                            x0 = (x0 + dx).clamp(0, bounds.width);
                        }
                        if r {
                            x1 = (x1 + dx).clamp(0, bounds.width);
                        }
                        if t {
                            y0 = (y0 + dy).clamp(0, bounds.height);
                        }
                        if b {
                            y1 = (y1 + dy).clamp(0, bounds.height);
                        }
                        Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
                    }
                };
                vec![Redraw]
            }
            Input::Up(..) => {
                c.drag = None;
                if c.rect.width < 2 || c.rect.height < 2 {
                    c.rect = bounds;
                }
                vec![Redraw]
            }
            Input::DoubleClick(_, Button::Left, _) | Input::KeyDown(Key::Enter, _) => {
                self.apply_crop();
                vec![Cursor(sp_snip::CursorShape::Arrow), Redraw, Moved]
            }
            Input::KeyDown(Key::Esc, _) | Input::Down(_, Button::Right, _) => {
                self.crop = None;
                vec![Cursor(sp_snip::CursorShape::Arrow), Redraw]
            }
            _ => Vec::new(),
        }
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
        let zoom_scale = self.scale / self.shown_zoom();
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
                        if prop == Prop::Custom {
                            return Some(a.tool().map(|t| vec![PickColor(a.style(t).color)]).unwrap_or_default());
                        }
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
                    fx.push(EditText { at, size: req.font.size * self.shown_zoom(), color: req.color });
                }
                fx.push(Redraw);
            }
            Input::Move(p) => {
                let sp = screen(p);
                let hover = bars.as_ref().and_then(|(tb, _)| tb.hit(sp.x, sp.y));
                let hover_prop = bars.as_ref().and_then(|(_, pb)| pb.as_ref().and_then(|pb| pb.hit(sp.x, sp.y)));
                if hover != self.hover || hover_prop != self.hover_prop {
                    self.hover = hover;
                    self.hover_prop = hover_prop;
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
            Input::ColorPicked(c) => {
                a.set_color(c);
                fx.push(Redraw);
            }
            _ => return None,
        }
        Some(fx)
    }

    /// A frame-local point → a point of the shown image (window pixels).
    fn view_point(&self, p: sp_paint::Pt) -> Point {
        let m = self.margin();
        Point::new(p.x.floor() as i32 - m, p.y.floor() as i32 - m)
    }

    /// Zooms keeping the window's centre in place (menu, custom zoom).
    pub fn zoom_centered(&mut self, z: f32) {
        let r = self.frame_rect();
        self.zoom_to(z, Point::new(r.width / 2, r.height / 2));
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
    }

    fn opacity_step(&mut self, up: bool) {
        let o = i32::from(self.opacity) + if up { 26 } else { -26 };
        self.opacity = o.clamp(26, 255) as u8;
    }

    /// Handles input in window-local coordinates.
    pub fn handle(&mut self, input: Input) -> Vec<PinEffect> {
        use PinEffect::*;
        let right_down = matches!(input, Input::Down(_, Button::Right, _));
        if self.crop.is_some() {
            self.swallow_right_up |= right_down;
            return self.handle_crop(&input);
        }
        if self.annot.is_some() {
            if let Some(mut fx) = self.handle_annotation(&input) {
                self.swallow_right_up |= right_down;
                if fx.contains(&Redraw) && !fx.contains(&Moved) {
                    fx.push(Moved);
                }
                return fx;
            }
        }
        // Window-local → frame-local (they differ while the toolbar is shown).
        let win = self.window_rect();
        let (ox, oy) = ((win.x - self.pos.x) as f32, (win.y - self.pos.y) as f32);
        let input = offset_input(input, ox, oy);
        // Right button: a drag selects a thumbnail (more than 100 px²),
        // otherwise the menu opens where it was released.
        match input {
            Input::Up(_, Button::Right, _) if std::mem::take(&mut self.swallow_right_up) => return Vec::new(),
            Input::Down(p, Button::Right, m) => {
                // Not while annotating.
                if self.annot.is_none() && self.thumb_select == Some(Mods { alt: m.alt, ctrl: m.ctrl, shift: m.shift, win: m.win }) {
                    let q = self.view_point(p);
                    self.thumb_drag = Some((q, q));
                }
                return Vec::new();
            }
            Input::Move(p) if self.thumb_drag.is_some() => {
                let q = self.view_point(p);
                if let Some(d) = self.thumb_drag.as_mut() {
                    d.1 = q;
                }
                return vec![Redraw];
            }
            Input::Up(p, Button::Right, _) => {
                let Some((a, b)) = self.thumb_drag.take() else { return vec![Menu(Point::new(p.x as i32 - ox as i32, p.y as i32 - oy as i32))] };
                let r = Rect::from_points(a, b);
                if i64::from(r.width) * i64::from(r.height) > 100 {
                    self.thumbnail_of(r);
                    return vec![Redraw, Moved];
                }
                return vec![Redraw, Menu(Point::new(p.x as i32 - ox as i32, p.y as i32 - oy as i32))];
            }
            _ => {}
        }
        let mut fx = Vec::new();
        let center = {
            let r = self.frame_rect();
            Point::new(r.width / 2, r.height / 2)
        };
        match input {
            Input::Down(_, Button::Left, m) if m.ctrl => fx.push(ToggleSelect),
            Input::Down(_, Button::Left, _) => fx.push(BeginDrag),
            Input::Down(p, Button::Middle, _) => {
                // On a thumbnail the reset only leaves thumbnail mode.
                if self.thumbnail() {
                    if self.reset_on_thumbnail {
                        self.leave_thumbnail();
                    }
                } else {
                    self.reset(ipt(p));
                }
                fx.push(Redraw);
            }
            Input::DoubleClick(p, Button::Left, m) if m.shift => {
                self.toggle_thumbnail(ipt(p));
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
                (Key::Char('1' | '2' | '3' | '4'), Mods { ctrl: false, .. }) if self.thumbnail() => {
                    // Rotating or flipping shows the whole image again.
                    self.leave_thumbnail();
                    return self.handle(Input::KeyDown(k, m));
                }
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
                (Key::Char('p'), Mods { ctrl: true, shift: true, .. }) => fx.push(OpenPreferences),
                (Key::Char('p'), Mods { ctrl: true, .. }) => fx.push(Print),
                (Key::Char('v'), Mods { ctrl: true, .. }) => fx.push(ReplaceFromClipboard),
                (Key::Char('a'), Mods { ctrl: true, .. }) => fx.push(SelectAll),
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

/// The reference's checkerboard: squares of side `s` in `square` at the
/// top-left and bottom-right of each 2s tile, `base` elsewhere.
fn checker(w: u32, h: u32, s: u32, base: Rgba, square: Rgba) -> Image {
    let mut img = Image::filled(w, h, Order::Bgra, base);
    for y in 0..h {
        for x in 0..w {
            if (x / s + y / s) % 2 == 0 {
                img.set_pixel(x, y, square);
            }
        }
    }
    img
}

/// Magnetic attachment: how far to shift a dragged image `img` so that
/// an edge lands on a work-area edge or on a facing edge of another image
/// window, when one is within `t` pixels (per axis; the nearest wins).
pub fn magnetic_offset(img: Rect, work: Rect, others: &[Rect], t: i32) -> (i32, i32) {
    let mut xs = vec![work.x, work.right()];
    let mut ys = vec![work.y, work.bottom()];
    for o in others {
        // Only edges the image could touch: the other window overlaps it
        // (within the threshold) along the other axis.
        if o.y < img.bottom() + t && img.y < o.bottom() + t {
            xs.extend([o.x, o.right()]);
        }
        if o.x < img.right() + t && img.x < o.right() + t {
            ys.extend([o.y, o.bottom()]);
        }
    }
    let snap = |lo: i32, hi: i32, lines: &[i32]| -> i32 {
        let mut best: Option<i32> = None;
        for &l in lines {
            for d in [l - lo, l - hi] {
                if d.abs() <= t && best.is_none_or(|b| d.abs() < b.abs()) {
                    best = Some(d);
                }
            }
        }
        best.unwrap_or(0)
    };
    (snap(img.x, img.right(), &xs), snap(img.y, img.bottom(), &ys))
}

/// The eight grip centres of a rectangle.
fn crop_grips(r: Rect) -> [(i32, i32); 8] {
    let (cx, cy) = (r.x + r.width / 2, r.y + r.height / 2);
    [(r.x, r.y), (cx, r.y), (r.right(), r.y), (r.right(), cy), (r.right(), r.bottom()), (cx, r.bottom()), (r.x, r.bottom()), (r.x, cy)]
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
        assert!(p.thumbnail());
    }

    #[test]
    fn crop_by_dragging_an_edge_and_moving() {
        let mut p = pin();
        p.begin_crop();
        assert!(p.cropping());
        let m = p.margin() as f32;
        // Drag the left edge 10 px right, the top edge 5 px down.
        p.handle(Input::Down(Pt::new(m + 0.5, m + 10.5), Button::Left, Mods::NONE));
        p.handle(Input::Move(Pt::new(m + 10.5, m + 10.5)));
        p.handle(Input::Up(Pt::new(m + 10.5, m + 10.5), Button::Left, Mods::NONE));
        p.handle(Input::Down(Pt::new(m + 20.5, m + 0.5), Button::Left, Mods::NONE));
        p.handle(Input::Move(Pt::new(m + 20.5, m + 5.5)));
        p.handle(Input::Up(Pt::new(m + 20.5, m + 5.5), Button::Left, Mods::NONE));
        assert_eq!(p.crop.as_ref().unwrap().rect, Rect::new(10, 5, 30, 15));
        // Esc cancels; the image is untouched.
        let mut q = pin();
        q.begin_crop();
        q.handle(Input::KeyDown(Key::Esc, Mods::NONE));
        assert!(!q.cropping());
        assert_eq!(q.image.width(), 40);
        let before = p.image_rect();
        let fx = p.handle(Input::KeyDown(Key::Enter, Mods::NONE));
        assert!(fx.contains(&PinEffect::Redraw));
        assert!(!p.cropping());
        assert_eq!((p.image.width(), p.image.height()), (30, 15));
        assert_eq!(p.image.pixel(0, 0), Rgba::rgb(60, 60, 50), "was (10, 5)");
        let after = p.image_rect();
        assert_eq!((after.x, after.y), (before.x + 10, before.y + 5), "the kept part stays in place");
    }

    #[test]
    fn crop_follows_rotation_zoom_and_annotations() {
        let mut p = pin();
        p.rotation = 1; // shown 20×40: view (x, y) = image (y, 19 − x)
        p.zoom = 2.0; // view 40×80
        p.scene.add(sp_paint::Item::new(sp_paint::ItemKind::Number { center: Pt::new(30.0, 10.0), radius: 2.0, value: 1, group: 0, color: Rgba::rgb(255, 0, 0), text_color: Rgba::WHITE }));
        p.begin_crop();
        // Keep the view's top half: image columns 0..20, all rows.
        p.crop.as_mut().unwrap().rect = Rect::new(0, 0, 40, 40);
        p.apply_crop();
        assert_eq!((p.image.width(), p.image.height()), (20, 20));
        assert_eq!(p.view_size(), (40, 40));
        // Nothing was cut from the left or top: annotations keep their place.
        let (_, it) = p.scene.items().next().unwrap();
        let b = it.bounds();
        assert!((b.x + b.w / 2.0 - 30.0).abs() < 0.01, "columns 0..20 kept: x unchanged ({b:?})");
        // Crop the right half of the rotated view instead → image rows 0..10.
        let mut q = pin();
        q.rotation = 1;
        q.begin_crop();
        q.crop.as_mut().unwrap().rect = Rect::new(10, 0, 10, 40);
        q.apply_crop();
        assert_eq!((q.image.width(), q.image.height()), (40, 10));
        assert_eq!(q.image.pixel(0, 0), pin().image.pixel(0, 0));
    }

    #[test]
    fn magnetic_attachment() {
        let work = Rect::new(0, 0, 1920, 1040);
        // Near the work area's left and top edges.
        assert_eq!(magnetic_offset(Rect::new(12, 15, 100, 50), work, &[], 20), (-12, -15));
        // Too far: no pull.
        assert_eq!(magnetic_offset(Rect::new(300, 300, 100, 50), work, &[], 20), (0, 0));
        // The right edge meets another window's left edge; tops align too.
        let other = Rect::new(500, 300, 200, 100);
        assert_eq!(magnetic_offset(Rect::new(390, 305, 100, 50), work, &[other], 20), (10, -5));
        // A window far below does not attract horizontally.
        assert_eq!(magnetic_offset(Rect::new(390, 800, 100, 50), work, &[other], 20), (0, 0));
    }

    fn big() -> Pin {
        let mut img = Image::new(400, 200, Order::Bgra);
        for y in 0..200 {
            for x in 0..400 {
                img.set_pixel(x, y, Rgba::rgb((x / 2) as u8, y as u8, 7));
            }
        }
        Pin::new(img, Source::Snip, Point::new(100, 100))
    }

    #[test]
    fn fast_thumbnail_is_a_part_around_the_cursor() {
        let mut p = big();
        let m = p.margin();
        let before = p.image_rect();
        // Shift+double click at image point (200, 100): a 50×50 part around it.
        p.handle(Input::DoubleClick(Pt::new((m + 200) as f32 + 0.5, (m + 100) as f32 + 0.5), Button::Left, Mods::SHIFT));
        assert_eq!(p.thumb, Some(Rect::new(175, 75, 50, 50)));
        assert_eq!(p.view_size(), (50, 50));
        let r = p.image_rect();
        assert_eq!((r.x, r.y), (before.x + 175, before.y + 75), "the part stays where it was");
        // Its pixels are the image's.
        let f = p.frame(&BoxShaper);
        assert_eq!(f.pixel(m as u32 + 10, m as u32 + 10), p.image.pixel(185, 85));
        // Middle click leaves thumbnail mode; the image is back in place.
        p.handle(Input::Down(Pt::new((m + 5) as f32, (m + 5) as f32), Button::Middle, Mods::NONE));
        assert!(!p.thumbnail());
        assert_eq!(p.image_rect(), before);
        // The next fast thumbnail reuses the last size.
        p.handle(Input::DoubleClick(Pt::new((m + 20) as f32, (m + 20) as f32), Button::Left, Mods::SHIFT));
        assert_eq!(p.thumb, Some(Rect::new(0, 0, 50, 50)));
    }

    #[test]
    fn selection_thumbnail_by_right_drag_and_menu_on_click() {
        let mut p = big();
        let m = p.margin() as f32;
        let before = p.image_rect();
        p.handle(Input::Down(Pt::new(m + 40.5, m + 30.5), Button::Right, Mods::NONE));
        p.handle(Input::Move(Pt::new(m + 140.5, m + 90.5)));
        let fx = p.handle(Input::Up(Pt::new(m + 140.5, m + 90.5), Button::Right, Mods::NONE));
        assert!(!fx.iter().any(|e| matches!(e, PinEffect::Menu(_))));
        assert_eq!(p.thumb, Some(Rect::new(40, 30, 100, 60)));
        assert_eq!((p.image_rect().x, p.image_rect().y), (before.x + 40, before.y + 30));
        // Nested: a part of the thumbnail.
        p.handle(Input::Down(Pt::new(m + 10.5, m + 10.5), Button::Right, Mods::NONE));
        p.handle(Input::Move(Pt::new(m + 30.5, m + 40.5)));
        p.handle(Input::Up(Pt::new(m + 30.5, m + 40.5), Button::Right, Mods::NONE));
        assert_eq!(p.thumb, Some(Rect::new(50, 40, 20, 30)));
        // A click (no drag) opens the menu.
        let fx = p.handle(Input::Down(Pt::new(m + 5.0, m + 5.0), Button::Right, Mods::NONE));
        assert!(fx.is_empty());
        let fx = p.handle(Input::Up(Pt::new(m + 5.0, m + 5.0), Button::Right, Mods::NONE));
        assert!(fx.iter().any(|e| matches!(e, PinEffect::Menu(_))));
        // Disabled: right-drag only opens the menu.
        let mut q = big();
        q.thumb_select = None;
        q.handle(Input::Down(Pt::new(m + 40.5, m + 30.5), Button::Right, Mods::NONE));
        q.handle(Input::Move(Pt::new(m + 140.5, m + 90.5)));
        let fx = q.handle(Input::Up(Pt::new(m + 140.5, m + 90.5), Button::Right, Mods::NONE));
        assert!(!q.thumbnail() && fx.iter().any(|e| matches!(e, PinEffect::Menu(_))));
    }

    #[test]
    fn thumbnails_can_be_annotated() {
        let mut p = big();
        p.thumbnail_of(Rect::new(100, 50, 100, 60));
        p.set_annotating(true);
        assert!(p.thumbnail() && p.annotating());
        // A point of the thumbnail maps to its image pixel.
        let m = p.margin() as f32;
        let q = p.view_to_image(Pt::new(m + 10.0, m + 20.0));
        assert!((q.x - 110.0).abs() < 0.01 && (q.y - 70.0).abs() < 0.01, "{q:?}");
        let v = p.image_to_view(Pt::new(110.0, 70.0));
        assert!((v.x - (m + 10.0)).abs() < 0.01 && (v.y - (m + 20.0)).abs() < 0.01, "{v:?}");
    }

    #[test]
    fn background_modes() {
        let mut p = Pin::new(Image::new(30, 20, Order::Bgra), Source::Snip, Point::new(0, 0));
        p.shadow = false;
        let m = p.margin() as u32;
        p.background = Background::Pseudo;
        assert_eq!(p.frame(&BoxShaper).pixel_raw(m + 3, m + 3), [0, 0, 0, 1], "clickable, looks transparent");
        assert_eq!(p.output(&BoxShaper).pixel_raw(3, 3)[3], 0, "not in copies");
        p.background = Background::DarkChecker;
        let f = p.frame(&BoxShaper);
        assert_eq!(f.pixel(m, m), Rgba::rgb(48, 48, 48));
        assert_eq!(f.pixel(m + 25, m), Rgba::rgb(32, 32, 32));
        p.background = Background::Color(Rgba::rgb(9, 99, 199));
        assert_eq!(p.output(&BoxShaper).pixel(3, 3), Rgba::rgb(9, 99, 199), "a colour is kept in copies");
        assert_eq!(Background::from_index(3, Rgba::WHITE), Background::LightChecker);
        assert_eq!(Background::from_index(4, Rgba::BLACK).index(), 4);
    }

    #[test]
    fn ctrl_click_toggles_selection() {
        let mut p = pin();
        assert_eq!(p.handle(Input::Down(Pt::new(15.0, 15.0), Button::Left, Mods::CTRL)), vec![PinEffect::ToggleSelect]);
        p.selected = true;
        let f = p.frame(&BoxShaper);
        let m = p.margin() as u32;
        let c = f.pixel_raw(m - 1, m + 10);
        assert!(c[0] > c[2], "selected windows glow in the theme colour: {c:?}");
    }

    #[test]
    fn preferences_key_hidden_annotations_and_centered_zoom() {
        let mut p = pin();
        assert_eq!(p.handle(Input::KeyDown(Key::Char('p'), Mods::CTRL_SHIFT)), vec![PinEffect::OpenPreferences]);
        assert_eq!(p.handle(Input::KeyDown(Key::Char('p'), Mods::CTRL)), vec![PinEffect::Print]);
        p.scene.add(sp_paint::Item::new(sp_paint::ItemKind::Number { center: Pt::new(10.0, 10.0), radius: 5.0, value: 1, group: 0, color: Rgba::rgb(255, 0, 0), text_color: Rgba::WHITE }));
        assert_ne!(p.content(&BoxShaper).pixel(10, 10), p.image.pixel(10, 10));
        p.show_annotations = false;
        assert_eq!(p.content(&BoxShaper).pixel(10, 10), p.image.pixel(10, 10));
        let before = p.image_rect();
        p.zoom_centered(2.0);
        let after = p.image_rect();
        assert_eq!(p.view_size(), (80, 40));
        let c = |r: Rect| (r.x + r.width / 2, r.y + r.height / 2);
        assert!((c(before).0 - c(after).0).abs() <= 1 && (c(before).1 - c(after).1).abs() <= 1, "{before:?} {after:?}");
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
        t.thumb = Some(Rect::new(0, 0, 40, 20));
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
