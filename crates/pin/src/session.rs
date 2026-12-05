//! Our record of a set of image windows (one image group): images,
//! positions, view state and annotations.
//!
//! ```text
//! "SPPN" · u32 version (2) · u32 count · count × window:
//!   QByteArray png · i32 x · i32 y · f64 zoom · u8 opacity · u32 rotation
//!   bool flip_h, flip_v, inverted, grayscale, smooth, shadow, thumbnail, topmost
//!   QByteArray annotations (sp_paint::codec)
//!   QByteArray animated source file (null if still; version ≥ 2)
//!   version ≥ 3: u8 background mode (the reference's 0–4) · u8 r, g, b, a
//!   (its colour) · bool thumbnail · i32 x, y, w, h (the part shown, image
//!   pixels after rotation)
//! ```
//!
//! The thumbnail flag of versions 1–2 meant a scaled-down window and is ignored.
//!
//! Integers are big-endian (QDataStream conventions, `sp_formats::datastream`).

use sp_core::{Point, Rect, Rgba};
use sp_formats::datastream::{Reader, Writer};
use sp_image::Order;
use sp_image::codec::{PngCompression, PngOptions};

use crate::{Pin, Source};

pub const MAGIC: &[u8; 4] = b"SPPN";
const VERSION: u32 = 3;
/// Memory allowed for one window's decoded animation frames.
pub const ANIMATION_BUDGET: usize = 256 << 20;

/// Encodes windows (images as fast-compressed PNG).
pub fn encode<'a>(pins: impl ExactSizeIterator<Item = &'a Pin>) -> Vec<u8> {
    let mut w = Writer::new();
    w.buf.extend_from_slice(MAGIC);
    w.u32(VERSION).u32(pins.len() as u32);
    let opts = PngOptions { compression: PngCompression::Fast, drop_opaque_alpha: false, ..Default::default() };
    for p in pins {
        let png = sp_image::codec::encode_png(&p.image, &opts).unwrap_or_default();
        w.qbytearray(Some(&png)).i32(p.pos.x).i32(p.pos.y).f64(f64::from(p.zoom)).u8(p.opacity).u32(p.rotation);
        w.bool(p.flip_h).bool(p.flip_v).bool(p.inverted).bool(p.grayscale).bool(p.smooth).bool(p.shadow).bool(p.thumbnail()).bool(p.topmost);
        w.qbytearray(Some(&sp_paint::codec::encode(p.scene.items().map(|(_, i)| i))));
        w.qbytearray(p.anim.as_ref().map(|a| a.source.as_slice()));
        let c = if let crate::Background::Color(c) = p.background { c } else { Rgba::WHITE };
        w.u8(p.background.index()).u8(c.r).u8(c.g).u8(c.b).u8(c.a);
        let t = p.thumb.unwrap_or_default();
        w.bool(p.thumb.is_some()).i32(t.x).i32(t.y).i32(t.width).i32(t.height);
    }
    w.buf
}

/// Number of windows in a record, from its header only.
pub fn count(data: &[u8]) -> Option<u32> {
    if data.get(..4)? != MAGIC {
        return None;
    }
    let mut r = Reader::new(&data[4..]);
    (1..=VERSION).contains(&r.u32().ok()?).then_some(())?;
    r.u32().ok()
}

/// Decodes windows; a damaged tail is dropped.
pub fn decode(data: &[u8]) -> Vec<Pin> {
    let mut out = Vec::new();
    if data.get(..4) != Some(MAGIC.as_slice()) {
        return out;
    }
    let mut r = Reader::new(&data[4..]);
    let version = r.u32().unwrap_or(0);
    if !(1..=VERSION).contains(&version) {
        return out;
    }
    let n = r.u32().unwrap_or(0);
    for _ in 0..n {
        match decode_one(&mut r, version) {
            Some(p) => out.push(p),
            None => break,
        }
    }
    out
}

fn decode_one(r: &mut Reader, version: u32) -> Option<Pin> {
    let png = r.qbytearray().ok()??;
    let img = sp_image::codec::decode(png).ok()?.converted(Order::Bgra);
    let mut p = Pin::new(img, Source::Image, Point::new(r.i32().ok()?, r.i32().ok()?));
    p.zoom = r.f64().ok()? as f32;
    p.opacity = r.u8().ok()?;
    p.rotation = r.u32().ok()?;
    p.flip_h = r.bool().ok()?;
    p.flip_v = r.bool().ok()?;
    p.inverted = r.bool().ok()?;
    p.grayscale = r.bool().ok()?;
    p.smooth = r.bool().ok()?;
    p.shadow = r.bool().ok()?;
    let _old_thumbnail = r.bool().ok()?;
    p.topmost = r.bool().ok()?;
    for it in sp_paint::codec::decode(r.qbytearray().ok()??).ok()? {
        p.scene.add(it);
    }
    if version >= 2 {
        if let Some(src) = r.qbytearray().ok()? {
            if let Some(a) = sp_image::codec::decode_animation(src, ANIMATION_BUDGET) {
                p.set_animation(a.frames, src.to_vec());
            }
        }
    }
    if version >= 3 {
        let mode = r.u8().ok()?;
        let c = Rgba::rgba(r.u8().ok()?, r.u8().ok()?, r.u8().ok()?, r.u8().ok()?);
        p.background = crate::Background::from_index(i64::from(mode), c);
        let thumb = r.bool().ok()?;
        let t = Rect::new(r.i32().ok()?, r.i32().ok()?, r.i32().ok()?, r.i32().ok()?);
        if thumb && t.width > 0 && t.height > 0 {
            p.thumb = Some(t);
        }
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sp_image::Image;
    use sp_paint::{Box2, Dash, Fill, Item, ItemKind, Pen, Shape};

    #[test]
    fn windows_round_trip() {
        let mut img = Image::new(30, 20, Order::Bgra);
        img.set_pixel(3, 4, Rgba::rgba(10, 20, 30, 128));
        let mut a = Pin::new(img.clone(), Source::Snip, Point::new(-40, 70));
        a.zoom = 1.5;
        a.opacity = 200;
        a.rotation = 3;
        a.flip_v = true;
        a.shadow = false;
        a.scene.add(Item::new(ItemKind::Shape {
            shape: Shape::Ellipse,
            bounds: Box2::new(1.0, 2.0, 10.0, 8.0),
            pen: Pen { color: Rgba::rgb(237, 28, 36), width: 2.0, dash: Dash::Solid },
            fill: Fill::Outline,
            fill_color: Rgba::BLACK,
            corner_radius: 0.0,
        }));
        a.background = crate::Background::Color(Rgba::rgba(1, 2, 3, 200));
        a.thumb = Some(sp_core::Rect::new(2, 3, 10, 5));
        let b = Pin::new(img, Source::Image, Point::new(5, 6));
        let data = encode([&a, &b].into_iter());
        // A version 1 record (no animation field) still reads: one still
        // window, its trailing null animation field (4 × 0xFF) and the
        // version 3 fields (5 + 17 bytes) removed.
        let mut v1 = encode([&b].into_iter());
        v1.truncate(v1.len() - 22);
        assert_eq!(v1[v1.len() - 4..], [0xFF; 4]);
        v1.truncate(v1.len() - 4);
        v1[4..8].copy_from_slice(&1u32.to_be_bytes());
        assert_eq!(decode(&v1).len(), 1);
        assert_eq!(count(&data), Some(2));
        let back = decode(&data);
        assert_eq!(back.len(), 2);
        let c = &back[0];
        assert_eq!((c.pos, c.zoom, c.opacity, c.rotation, c.flip_v, c.shadow), (a.pos, 1.5, 200, 3, true, false));
        assert_eq!(c.image.pixel(3, 4), a.image.pixel(3, 4));
        assert_eq!(c.scene.len(), 1);
        assert_eq!(c.background, crate::Background::Color(Rgba::rgba(1, 2, 3, 200)));
        assert_eq!(c.thumb, Some(sp_core::Rect::new(2, 3, 10, 5)));
        assert_eq!((back[1].background, back[1].thumb), (crate::Background::Transparent, None));
        // A truncated record keeps the windows before the damage.
        assert_eq!(decode(&data[..data.len() - 10]).len(), 1);
        assert!(decode(b"nope").is_empty() && count(b"SPPN").is_none());
    }

    #[test]
    fn animated_windows_round_trip() {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame, RgbaImage};
        let mut gif = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for i in 0..4u8 {
                let img = RgbaImage::from_pixel(10, 10, image::Rgba([i * 60, 0, 0, 255]));
                enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(80, 1))).unwrap();
            }
        }
        let anim = sp_image::codec::decode_animation(&gif, ANIMATION_BUDGET).unwrap();
        let mut p = Pin::new(Image::new(1, 1, Order::Bgra), Source::Image, Point::new(0, 0));
        p.set_animation(anim.frames, gif.clone());
        assert_eq!((p.image.width(), p.frame_delay()), (10, Some(80)));
        p.set_speed(2.0);
        assert_eq!(p.frame_delay(), Some(40));
        p.step_frame(-1);
        assert_eq!(p.anim.as_ref().unwrap().index, 3, "wraps backwards");
        assert!(p.image.pixel(5, 5).r > 150);
        p.set_playing(false);
        assert_eq!(p.frame_delay(), None);
        let back = decode(&encode([&p].into_iter()));
        let a = back[0].anim.as_ref().expect("still animated after a restart");
        assert_eq!((a.frames.len(), a.index, a.playing), (4, 0, true));
    }
}
