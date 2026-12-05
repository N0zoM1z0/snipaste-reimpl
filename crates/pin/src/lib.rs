//! An image window ("pin") without a window: the pinned image and its
//! annotations, view state (zoom, opacity, rotation, flips, color filters,
//! thumbnail, shadow, background) and input handling. The platform shell
//! shows [`Pin::frame`] in a layered window at [`Pin::pos`] and performs the
//! returned [`PinEffect`]s.

use sp_core::{Point, Rect, Rgba};
use sp_image::resample::{Filter, resize};
use sp_image::{Image, Order};
use sp_paint::text::TextShaper;
use sp_paint::{RenderContext, Scene};
use sp_snip::{Button, Input, Key, Mods};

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
    /// Show the annotation toolbar for this pin.
    Annotate,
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
    /// Border highlighted (new windows flash a few times).
    pub flash: bool,
    prev_zoom: Option<f32>,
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
            theme: Rgba::rgb(30, 144, 255),
            active: false,
            flash: false,
            prev_zoom: None,
        }
    }

    /// Margin around the image in window pixels: the shadow, or at least
    /// room for the border, which is drawn outside the image.
    pub fn margin(&self) -> i32 {
        if self.shadow { (12.0 * self.scale).round() as i32 } else { (2.0 * self.scale).ceil() as i32 }
    }

    /// The content at 100 %: image + annotations, transformed and filtered.
    pub fn content(&self, shaper: &dyn TextShaper) -> Image {
        let ctx = RenderContext { original: &self.image, shaper };
        let mut img = if self.scene.is_empty() { self.image.clone() } else { sp_paint::render_all(self.scene.items().map(|(_, i)| i), &ctx) };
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

    /// Window rectangle in screen coordinates.
    pub fn window_rect(&self) -> Rect {
        let (w, h) = self.view_size();
        let m = self.margin();
        Rect::new(self.pos.x, self.pos.y, w as i32 + 2 * m, h as i32 + 2 * m)
    }

    /// The window bitmap (premultiplied BGRA): shadow, background, content
    /// and a 1 px frame. Opacity is applied by the window (constant alpha).
    pub fn frame(&self, shaper: &dyn TextShaper) -> Image {
        let content = self.content(shaper);
        let (w, h) = self.view_size();
        let filter = if (w, h) == (content.width(), content.height()) {
            Filter::Nearest
        } else if w < content.width() {
            Filter::Area
        } else if self.smooth {
            Filter::Bilinear
        } else {
            Filter::Nearest
        };
        let shown = resize(&content, w, h, filter);
        let m = self.margin();
        let mut out = if self.shadow {
            let c = if self.active { Rgba::rgba(self.theme.r, self.theme.g, self.theme.b, 130) } else { Rgba::rgba(0, 0, 0, 90) };
            sp_image::effects::box_shadow(w, h, m as u32, c, Order::Bgra)
        } else {
            Image::new(w + 2 * m as u32, h + 2 * m as u32, Order::Bgra)
        };
        let mut body = match self.background {
            Background::Transparent => Image::new(w, h, Order::Bgra),
            Background::Color(c) => Image::filled(w, h, Order::Bgra, c),
            Background::LightChecker | Background::DarkChecker => checker(w, h, self.background == Background::DarkChecker),
        };
        sp_image::composite::blend(&mut body, &shown, 0, 0, 255);
        // Clear the shadow under the body, then place it (transparent pixels stay see-through).
        for y in 0..h as i32 {
            let row = out.row_mut((y + m) as u32);
            row[m as usize * 4..(m as usize + w as usize) * 4].fill(0);
        }
        out.paste(&body, m, m);
        // The border sits just outside the image (it never hides pixels):
        // theme color when active or flashing, a soft gray otherwise.
        let (edge, width) = if self.flash {
            (self.theme, (2.0 * self.scale).round().max(2.0) as i32)
        } else if self.active {
            (self.theme, 1)
        } else {
            (Rgba::rgba(150, 150, 150, 170), 1)
        };
        for k in 1..=width {
            frame_rect(&mut out, Rect::new(m - k, m - k, w as i32 + 2 * k, h as i32 + 2 * k), edge);
        }
        out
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
        let mut fx = Vec::new();
        let center = {
            let r = self.window_rect();
            Point::new(r.width / 2, r.height / 2)
        };
        match input {
            Input::Down(_, Button::Left, _) => fx.push(BeginDrag),
            Input::Down(p, Button::Middle, _) => {
                self.reset(ipt(p));
                fx.push(Redraw);
            }
            Input::Down(p, Button::Right, _) => fx.push(Menu(ipt(p))),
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
                    if let Source::Text(t) | Source::Html(t) = &self.source {
                        fx.push(CopyText(t.clone()));
                    }
                }
                (Key::Char('c'), Mods { ctrl: true, .. }) | (Key::Insert, Mods { ctrl: true, .. }) => fx.push(Copy),
                (Key::Char('s'), Mods { ctrl: true, shift: true, .. }) => fx.push(QuickSave),
                (Key::Char('s'), Mods { ctrl: true, .. }) => fx.push(Save),
                (Key::Char('p'), Mods { ctrl: true, .. }) => fx.push(Print),
                (Key::Char('v'), Mods { ctrl: true, .. }) => fx.push(ReplaceFromClipboard),
                (Key::Space, _) => fx.push(Annotate),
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
    fn frame_has_shadow_margin_and_content() {
        let p = pin();
        let f = p.frame(&BoxShaper);
        let m = p.margin() as u32;
        assert_eq!((f.width(), f.height()), (40 + 2 * m, 20 + 2 * m));
        assert_eq!(f.pixel(m + 10, m + 10), p.image.pixel(10, 10));
        assert!(f.pixel_raw(2, 2)[3] < 40, "shadow fades out");
        // The border is just outside the image; image pixels stay intact.
        assert_eq!(f.pixel(m, m), p.image.pixel(0, 0));
        assert!(f.pixel_raw(m - 1, m + 10)[3] > f.pixel_raw(m - 3, m + 10)[3], "border above the shadow");
        let mut plain = pin();
        plain.shadow = false;
        let pf = plain.frame(&BoxShaper);
        let pm = plain.margin() as u32;
        let b = pf.pixel(pm - 1, pm + 10);
        assert!(b.a == 170 && b.r.abs_diff(150) <= 1, "{b:?}");
        assert_eq!(pf.pixel(pm, pm), plain.image.pixel(0, 0));
        let mut flash = pin();
        flash.flash = true;
        let ff = flash.frame(&BoxShaper);
        assert_eq!(ff.pixel(m - 1, m + 10).r, flash.theme.r);
    }
}
