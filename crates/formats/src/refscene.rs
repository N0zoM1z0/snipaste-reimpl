//! The reference's annotation scenes, image-window records, group files
//! (`.sp2`) and restore file (`.sp0`), read for import. Layouts:
//! `docs/reverse-engineering/04-data-formats.md` (from its writers and
//! readers side by side; scenes checked against real snip records).
//!
//! A scene is an undo stack over a shared item table: `Add` commands append
//! items (each stored with its state at save time), `Delete` removes them;
//! the visible items are those added and not deleted before the undo index,
//! in z order. Modify and number commands only matter for undo/redo.

use sp_core::{Rect, Rgba};

use crate::datastream::{Reader, Result, StreamError};
use crate::reference::{MAGIC_GROUP, MAGIC_RESTORE, MAX_VERSION};

/// A point in item coordinates.
pub type PointF = (f64, f64);

/// `QFont` (stream version 17), the parts that matter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefFont {
    pub family: String,
    pub point_size: f64,
    pub pixel_size: i32,
    /// Qt 5 scale: 50 normal, 75 bold.
    pub weight: u8,
    pub italic: bool,
    pub underline: bool,
    pub strike_out: bool,
}

/// One annotation item (type ids: 1 rect/ellipse, 3 line strip, 4 arrow,
/// 5 pencil, 6 marker, 7 text, 8 mosaic, 9 eraser, 10 number, 11 magnifier).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefItem {
    pub kind: i32,
    pub points: Vec<PointF>,
    pub color: Option<Rgba>,
    pub outline_color: Option<Rgba>,
    pub background_color: Option<Rgba>,
    pub pen_width: f64,
    pub pen_style: i32,
    pub outline_width: f64,
    pub shape_styles: i32,
    pub shape_flags: i32,
    pub fill_mode: i32,
    /// 0 off, 1 automatic, 2 white, 3 black, 4 `outline_color`.
    pub outline_mode: i32,
    /// Rectangle 0, ellipse 1.
    pub sub_shape: i32,
    pub effect: i32,
    pub effect_level: i32,
    /// `points[0..2]` are opposite corners.
    pub box_mode: bool,
    pub pos: PointF,
    pub origin: PointF,
    /// m11 m12 m13 m21 m22 m23 dx dy m33.
    pub transform: [f64; 9],
    pub scale: f64,
    /// Degrees.
    pub rotation: f64,
    pub font: Option<RefFont>,
    pub text: String,
    pub legacy_blur: Option<(bool, i32)>,
    pub magnify_source: Option<PointF>,
    /// Number group of the Add command (−1 = the current one).
    pub number_group: i32,
}

impl RefItem {
    /// Item coordinates → scene coordinates (Qt's composition: around
    /// `origin` scale and rotate, then the item transform, then `pos`).
    pub fn to_scene(&self, p: PointF) -> PointF {
        let (mut x, mut y) = (p.0 - self.origin.0, p.1 - self.origin.1);
        x *= self.scale;
        y *= self.scale;
        let a = self.rotation.to_radians();
        let (s, c) = a.sin_cos();
        let (rx, ry) = (x * c - y * s, x * s + y * c);
        let (x, y) = (rx + self.origin.0, ry + self.origin.1);
        let m = &self.transform;
        (x * m[0] + y * m[3] + m[6] + self.pos.0, x * m[1] + y * m[4] + m[7] + self.pos.1)
    }
}

/// A scene: when it was made and its visible items, bottom first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefScene {
    pub created_ms: i64,
    pub items: Vec<RefItem>,
}

fn qpointf(r: &mut Reader) -> Result<PointF> {
    Ok((r.f64()?, r.f64()?))
}

fn qtransform(r: &mut Reader) -> Result<[f64; 9]> {
    let mut m = [0.0; 9];
    for v in &mut m {
        *v = r.f64()?;
    }
    Ok(m)
}

fn qfont(r: &mut Reader) -> Result<RefFont> {
    let family = r.qstring()?.unwrap_or_default();
    let _style_name = r.qstring()?;
    let point_size = r.f64()?;
    let pixel_size = r.i32()?;
    let _style_hint = r.u8()?;
    let _strategy = r.u16()?;
    let _charset = r.u8()?;
    let weight = r.u8()?;
    let bits = r.u8()?;
    let _stretch = r.u16()?;
    let _extra = r.u8()?;
    let _letter = r.i32()?;
    let _word = r.i32()?;
    let _hinting = r.u8()?;
    let _capital = r.u8()?;
    Ok(RefFont { family, point_size, pixel_size, weight, italic: bits & 0x81 != 0, underline: bits & 2 != 0, strike_out: bits & 4 != 0 })
}

fn list<T>(r: &mut Reader, mut f: impl FnMut(&mut Reader) -> Result<T>) -> Result<Vec<T>> {
    let n = r.u32()?;
    if n > 1_000_000 {
        return Err(StreamError { offset: r.position(), what: "list too long" });
    }
    (0..n).map(|_| f(r)).collect()
}

/// Item base fields; returns (snapshot, finished).
fn item_base(r: &mut Reader, v: u32, it: &mut RefItem) -> Result<(bool, bool)> {
    let snapshot = if v >= 172 { r.bool()? } else { false };
    it.points = list(r, qpointf)?;
    it.color = r.qcolor()?;
    if v < 172 {
        if v < 148 {
            r.i32()?;
        }
    } else {
        if v >= 177 {
            it.outline_color = r.qcolor()?;
            it.background_color = r.qcolor()?;
        }
        if v >= 186 {
            let _pen_slot = r.i32()?;
        }
    }
    it.pen_width = if v >= 133 { r.f64()? } else { 2.0 };
    if v >= 176 {
        let _pen_radius = r.i32()?;
    }
    it.outline_width = 2.4;
    it.pen_style = 1;
    if v >= 179 {
        it.outline_width = r.f64()?;
        it.pen_style = r.i32()?;
    }
    if v >= 180 {
        it.shape_styles = r.i32()?;
    }
    if v >= 190 {
        it.shape_flags = r.i32()?;
        it.fill_mode = r.i32()?;
    } else if v >= 149 {
        let x = r.i32()?;
        it.fill_mode = if v < 168 { i32::from(x != 0) } else { x };
    }
    if v >= 199 {
        it.outline_mode = r.i32()?;
    } else if it.shape_flags & 1 != 0 {
        // Derived for older records from the flag and the colour.
        it.outline_mode = match it.outline_color {
            None => 1,
            Some(c) if c.r == 255 && c.g == 255 && c.b == 255 => 2,
            Some(c) if c.r == 0 && c.g == 0 && c.b == 0 => 3,
            Some(_) => 4,
        };
    }
    if v >= 187 {
        it.sub_shape = r.i32()?;
    }
    if v >= 189 {
        it.effect = r.i32()?;
        it.effect_level = r.i32()?;
    }
    it.box_mode = if v >= 155 { r.bool()? } else { it.fill_mode != 0 || matches!(it.kind, 1 | 7) };
    let _stroke_transform = qtransform(r)?;
    if v >= 153 {
        let _rotation_ref = r.f64()?;
    }
    it.pos = qpointf(r)?;
    it.origin = qpointf(r)?;
    it.transform = qtransform(r)?;
    it.scale = r.f64()?;
    it.rotation = r.f64()?;
    let mut finished = false;
    if !snapshot {
        if v >= 172 {
            let _states = list(r, |r| r.qbytearray().map(|_| ()))?;
            let _state_index = r.i32()?;
        }
        finished = r.bool()?;
    }
    Ok((snapshot, finished))
}

/// Legacy arrow style numbers → style flags.
fn legacy_arrow(i: i32) -> i32 {
    match i {
        1 => 2,
        2 => 4,
        3 => 8,
        4 => 0x10,
        5 => 0x100_0000,
        6 => 0x200_0000,
        7 => 0x400_0000,
        8 => 0x800_0000,
        9 => 0x1000_0000,
        10 => 0x100_0001,
        11 => 0x800_0008,
        12 => 0x1000_0010,
        _ => 1,
    }
}

/// One item: type tag and payload; `None` for the dropped legacy ellipse.
fn item(r: &mut Reader, v: u32) -> Result<Option<RefItem>> {
    let mut t = r.i32()?;
    if v <= 128 {
        t -= 0x10000;
    }
    if !(1..=11).contains(&t) {
        return Err(StreamError { offset: r.position(), what: "unknown annotation item type" });
    }
    if t == 2 && v >= 158 {
        return Ok(None);
    }
    let mut it = RefItem { kind: t, ..Default::default() };
    let (snapshot, finished) = item_base(r, v, &mut it)?;
    match t {
        1 | 2 => {
            if (158..187).contains(&v) {
                it.sub_shape = i32::from(r.bool()?);
            }
            if t == 2 {
                it.kind = 1;
                it.sub_shape = 1;
            }
        }
        4 => {
            let (_a, _b) = (r.f64()?, r.f64()?);
            if v < 132 {
                it.shape_styles = if r.bool()? { 2 } else { 1 };
            } else if v < 180 {
                it.shape_styles = legacy_arrow(r.i32()?);
            } else if v < 192 {
                it.shape_styles = legacy_arrow(it.shape_styles);
            }
        }
        5 => {
            if !it.box_mode && !it.points.is_empty() && (144..=168).contains(&v) {
                let _breaks = list(r, |r| r.i32())?;
            }
        }
        6 => {
            if v <= 137 {
                r.i32()?;
            }
        }
        7 => {
            it.font = Some(qfont(r)?);
            if v < 190 && r.bool()? {
                // The old "text background" switch: show the background colour.
                it.shape_flags |= 0x200;
            }
            it.text = r.qstring()?.unwrap_or_default();
            if (156..=171).contains(&v) && !finished {
                r.bool()?;
            }
            if !(snapshot || (v < 172 && finished)) {
                let (_anchor, _cursor) = (r.i32()?, r.i32()?);
            }
        }
        8 => {
            if v < 189 {
                it.legacy_blur = Some((r.bool()?, r.i32()?));
            }
            if v >= 188 {
                let _extra = r.i32()?;
            }
        }
        10 => {
            if v < 184 && !snapshot {
                r.i32()?;
            }
        }
        11 => {
            if v >= 190 {
                it.magnify_source = Some(qpointf(r)?);
            }
        }
        _ => {}
    }
    Ok(Some(it))
}

/// A scene (`v` = the record's version).
pub fn scene(r: &mut Reader, v: u32) -> Result<RefScene> {
    let created_ms = r.i64()?;
    if v >= 191 {
        let _cursor_visible = r.bool()?;
        let _composition = r.i32()?;
        if v >= 195 {
            r.qrectf()?;
            r.qimage_png()?;
        } else {
            r.qrect()?;
        }
        r.qimage_png()?;
    }
    // The item table (None: dropped legacy items) and the visible set.
    let mut table: Vec<Option<RefItem>> = Vec::new();
    let mut alive: Vec<(f64, usize)> = Vec::new();
    if v >= 165 {
        let n = r.i32()?;
        let mut commands = Vec::new();
        for _ in 0..n.max(0) {
            let kind = r.i32()?;
            match kind {
                0 => {
                    let k = r.i32()?.max(0) as usize;
                    let first = table.len();
                    for _ in 0..k {
                        table.push(item(r, v)?);
                    }
                    let z: Vec<f64> = (0..k).map(|_| r.f64()).collect::<Result<_>>()?;
                    let group = if v >= 196 { r.i32()? } else { -1 };
                    for it in table[first..].iter_mut().flatten() {
                        it.number_group = group;
                    }
                    commands.push((0, (first..first + k).zip(z).map(|(i, z)| (i as i64, z)).collect::<Vec<_>>()));
                }
                1 | 2 | 4 => {
                    let k = r.i32()?.max(0);
                    let idx: Vec<i64> = (0..k).map(|_| r.i32().map(i64::from)).collect::<Result<_>>()?;
                    if kind == 2 {
                        let _states = list(r, |r| r.i32())?;
                    } else if kind == 4 {
                        let (_op, _number) = (r.i32()?, r.i32()?);
                        if v >= 196 {
                            let (_new, _old) = (r.i32()?, r.i32()?);
                        }
                    }
                    commands.push((kind, idx.into_iter().map(|i| (i, 0.0)).collect()));
                }
                3 => commands.push((3, Vec::new())),
                _ => return Err(StreamError { offset: r.position(), what: "unknown annotation command" }),
            }
        }
        let undo_index = r.i32()?.max(0) as usize;
        let _selected = (0..r.i32()?.max(0)).map(|_| r.i32()).collect::<Result<Vec<_>>>()?;
        for (kind, items) in commands.into_iter().take(undo_index) {
            match kind {
                0 => alive.extend(items.into_iter().map(|(i, z)| (z, i as usize))),
                1 => alive.retain(|(_, i)| !items.iter().any(|(d, _)| *d == *i as i64)),
                _ => {}
            }
        }
    } else {
        let n = r.i32()?.max(0) as usize;
        for _ in 0..n {
            table.push(item(r, v)?);
        }
        let k = r.i32()?.max(0) as usize;
        alive.extend((0..n.saturating_sub(k)).map(|i| (0.0, i)));
    }
    if (136..=139).contains(&v) {
        r.f64()?;
        r.f64()?;
    }
    alive.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let items = alive.into_iter().filter_map(|(_, i)| table.get(i).cloned().flatten()).collect();
    Ok(RefScene { created_ms, items })
}

/// Skips the annotation toolbar state of a window record (v ≥ 189).
fn paintbar(r: &mut Reader, v: u32) -> Result<()> {
    if v < 189 {
        return Err(StreamError { offset: r.position(), what: "toolbar state before version 189" });
    }
    let n = r.i32()?;
    for _ in 0..n.max(0) {
        r.i32()?;
        r.i32()?;
        r.i32()?;
        if v >= 199 {
            r.i32()?;
            r.i32()?;
        }
        r.qcolor()?;
        r.qcolor()?;
        r.qcolor()?;
        r.i32()?;
        r.f64()?;
        r.i32()?;
        r.i32()?;
        if v >= 190 {
            r.i32()?;
        }
        r.i32()?;
        list(r, |r| r.f64())?;
        r.i32()?;
        list(r, |r| r.i32())?;
    }
    list(r, |r| r.qcolor())?;
    qfont(r)?;
    r.i32()?;
    r.i32()?;
    if v >= 193 {
        r.i32()?;
    }
    r.bool()?;
    r.bool()?;
    r.i32()?;
    r.i32()?;
    Ok(())
}

/// Skips a `QVariant` (the types a window's clipboard map may hold).
fn variant(r: &mut Reader) -> Result<()> {
    let t = r.u32()?;
    let _null = r.u8()?;
    match t {
        0 => {}
        1 => {
            r.bool()?;
        }
        2 | 3 => {
            r.u32()?;
        }
        4..=6 => {
            r.f64()?;
        }
        7 => {
            r.u16()?;
        }
        10 | 17 => {
            r.qstring()?;
        }
        12 => {
            r.qbytearray()?;
        }
        11 => {
            list(r, |r| r.qstring())?;
        }
        9 => {
            list(r, variant)?;
        }
        8 => {
            let n = r.u32()?;
            for _ in 0..n {
                r.qstring()?;
                variant(r)?;
            }
        }
        19 => {
            r.qrect()?;
        }
        20 => {
            r.qrectf()?;
        }
        21 | 25 => {
            r.i32()?;
            r.i32()?;
        }
        22 | 26 => {
            r.f64()?;
            r.f64()?;
        }
        64 => {
            qfont(r)?;
        }
        65 | 70 => {
            r.qimage_png()?;
        }
        67 => {
            r.qcolor()?;
        }
        _ => return Err(StreamError { offset: r.position(), what: "unsupported QVariant type" }),
    }
    Ok(())
}

/// An image window of a group file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefWindow {
    /// The image's file name in the group folder (`@2x` = pixel ratio 2).
    pub image_file: String,
    /// The file it was loaded from (when it came from a file).
    pub source_path: String,
    pub source_type: i32,
    pub smooth: bool,
    /// 0 transparent, 1 pseudo transparent, 2 dark / 3 light checkerboard, 4 colour.
    pub background_mode: i32,
    pub background_color: Option<Rgba>,
    pub shadow: bool,
    pub zoom: f64,
    pub mirror_h: bool,
    pub mirror_v: bool,
    pub grayscale: bool,
    pub invert: bool,
    /// Degrees, a multiple of 90.
    pub rotation: i32,
    pub click_through: bool,
    pub topmost: bool,
    pub corner_radius: i32,
    /// Window top-left (logical screen coordinates, glow margin included).
    pub pos: (i32, i32),
    /// Higher = activated later.
    pub activation: i32,
    /// The window shows only this part (thumbnail), window coordinates.
    pub viewport: Option<Rect>,
    pub animated: bool,
    pub scene: RefScene,
}

fn window(r: &mut Reader, v: u32) -> Result<Option<RefWindow>> {
    let image_file = r.qstring()?.unwrap_or_default();
    if image_file.is_empty() {
        return Ok(None);
    }
    let mut w = RefWindow { image_file, topmost: true, zoom: 1.0, ..Default::default() };
    w.source_path = r.qstring()?.unwrap_or_default();
    if v >= 167 {
        r.qstring()?;
    }
    let n = r.i32()?;
    for _ in 0..n.max(0) {
        r.qstring()?;
        variant(r)?;
    }
    w.source_type = r.i32()?;
    let _ignore_format = r.bool()?;
    w.smooth = r.bool()?;
    if v >= 151 {
        w.background_mode = r.i32()?;
    }
    if v >= 169 {
        w.background_color = r.qcolor()?;
    }
    w.shadow = r.bool()?;
    let _zoom_ref = r.f64()?;
    w.zoom = r.f64()?;
    if v >= 163 {
        r.f64()?;
    }
    if v >= 174 {
        r.f64()?;
    }
    if v >= 134 {
        w.mirror_h = r.bool()?;
        w.mirror_v = r.bool()?;
    }
    if v >= 146 {
        w.grayscale = r.bool()?;
    }
    if v >= 175 {
        w.invert = r.bool()?;
        w.rotation = r.i32()?;
        let _opacity = r.f64()?;
        w.click_through = r.bool()?;
    } else {
        w.rotation = r.i32()?;
        let _opacity = r.f64()?;
        if v >= 147 {
            w.click_through = r.bool()?;
        }
    }
    if v >= 154 {
        w.topmost = r.bool()?;
    }
    if v >= 161 {
        r.bool()?;
    }
    if v >= 170 {
        r.i32()?;
    }
    if v >= 197 {
        w.corner_radius = r.i32()?;
    }
    w.pos = (r.i32()?, r.i32()?);
    w.activation = r.i32()?;
    if v >= 137 {
        let viewport = r.bool()?;
        let rect = r.qrect()?;
        if v >= 150 {
            if viewport {
                qtransform(r)?;
                qtransform(r)?;
            }
        } else {
            qtransform(r)?;
        }
        w.viewport = viewport.then_some(rect);
    }
    w.animated = r.bool()?;
    if w.animated {
        let _speed = r.i32()?;
        let state = r.i32()?;
        if (v <= 172 && state == 1) || (v > 172 && state != 2) {
            r.i32()?;
        }
    } else {
        let _editing = r.bool()?;
        paintbar(r, v)?;
    }
    w.scene = scene(r, v)?;
    Ok(Some(w))
}

fn block(r: &mut Reader, file_version: u32, appended: bool, out: &mut Vec<RefWindow>) -> Result<()> {
    let n = r.i32()?;
    let v = if file_version >= 142 { r.u32()? } else if appended { MAX_VERSION } else { file_version };
    for _ in 0..n.max(0) {
        if let Some(w) = window(r, v)? {
            out.push(w);
        }
    }
    Ok(())
}

/// A group file (`.sp2`): whether its windows are shown, and the windows
/// (main block, then blocks appended while the group was not current).
pub fn group(data: &[u8]) -> Result<(bool, Vec<RefWindow>)> {
    let mut r = Reader::new(data);
    if r.qstring()?.as_deref() != Some(MAGIC_GROUP) {
        return Err(StreamError { offset: 0, what: "not a group record" });
    }
    let v = r.u32()?;
    let mut out = Vec::new();
    let shown;
    if v >= 160 {
        let main = r.qbytearray()?.unwrap_or(&[]);
        let mut h = Reader::new(main);
        shown = h.bool()?;
        block(&mut h, v, false, &mut out)?;
    } else {
        shown = r.bool()?;
        block(&mut r, v, false, &mut out)?;
    }
    while !r.at_end() {
        block(&mut r, v, true, &mut out)?;
    }
    Ok((shown, out))
}

/// An image group of the restore file.
#[derive(Clone, Debug, PartialEq)]
pub struct RefGroup {
    /// The group's folder name in the history folder.
    pub id: String,
    pub title: String,
    pub windows: i32,
}

/// The group list of the restore file (`.sp0`; empty when the reference
/// saved without groups) and the current group's index.
pub fn restore(data: &[u8]) -> Result<(Vec<RefGroup>, i32)> {
    let mut r = Reader::new(data);
    if r.qstring()?.as_deref() != Some(MAGIC_RESTORE) {
        return Err(StreamError { offset: 0, what: "not a restore record" });
    }
    let v = r.u32()?;
    let payload = r.qbytearray()?.unwrap_or(&[]);
    let mut p = Reader::new(payload);
    if v >= 200 {
        p.u32()?;
    }
    let has_tools = if v >= 201 { p.bool()? } else { true };
    if has_tools {
        paintbar(&mut p, v)?;
        if (141..=165).contains(&v) {
            p.i32()?;
        }
        if v >= 145 {
            list(&mut p, |r| r.qrect())?;
        } else if v >= 143 {
            p.qrect()?;
        }
        if v >= 185 {
            p.i32()?;
        }
    }
    let mut has_groups = true;
    if v >= 200 {
        p.qbytearray()?;
        has_groups = p.bool()?;
    }
    if !has_groups {
        return Ok((Vec::new(), -1));
    }
    let groups = if v >= 157 {
        let n = p.i32()?;
        (0..n.max(0)).map(|_| Ok(RefGroup { id: p.qstring()?.unwrap_or_default(), title: p.qstring()?.unwrap_or_default(), windows: p.i32()? })).collect::<Result<Vec<_>>>()?
    } else {
        let ids = list(&mut p, |r| r.qstring())?;
        let titles = list(&mut p, |r| r.qstring())?;
        let counts = list(&mut p, |r| r.i32())?;
        ids.into_iter().zip(titles).zip(counts).map(|((i, t), c)| RefGroup { id: i.unwrap_or_default(), title: t.unwrap_or_default(), windows: c }).collect()
    };
    let current = p.i32()?;
    Ok((groups, current))
}
