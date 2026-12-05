//! Our record of a set of image windows (one image group): images,
//! positions, view state and annotations.
//!
//! ```text
//! "SPPN" · u32 version (1) · u32 count · count × window:
//!   QByteArray png · i32 x · i32 y · f64 zoom · u8 opacity · u32 rotation
//!   bool flip_h, flip_v, inverted, grayscale, smooth, shadow, thumbnail, topmost
//!   QByteArray annotations (sp_paint::codec)
//! ```
//!
//! Integers are big-endian (QDataStream conventions, `sp_formats::datastream`).

use sp_core::Point;
use sp_formats::datastream::{Reader, Writer};
use sp_image::Order;
use sp_image::codec::{PngCompression, PngOptions};

use crate::{Pin, Source};

pub const MAGIC: &[u8; 4] = b"SPPN";
const VERSION: u32 = 1;

/// Encodes windows (images as fast-compressed PNG).
pub fn encode<'a>(pins: impl ExactSizeIterator<Item = &'a Pin>) -> Vec<u8> {
    let mut w = Writer::new();
    w.buf.extend_from_slice(MAGIC);
    w.u32(VERSION).u32(pins.len() as u32);
    let opts = PngOptions { compression: PngCompression::Fast, drop_opaque_alpha: false, ..Default::default() };
    for p in pins {
        let png = sp_image::codec::encode_png(&p.image, &opts).unwrap_or_default();
        w.qbytearray(Some(&png)).i32(p.pos.x).i32(p.pos.y).f64(f64::from(p.zoom)).u8(p.opacity).u32(p.rotation);
        w.bool(p.flip_h).bool(p.flip_v).bool(p.inverted).bool(p.grayscale).bool(p.smooth).bool(p.shadow).bool(p.thumbnail).bool(p.topmost);
        w.qbytearray(Some(&sp_paint::codec::encode(p.scene.items().map(|(_, i)| i))));
    }
    w.buf
}

/// Number of windows in a record, from its header only.
pub fn count(data: &[u8]) -> Option<u32> {
    if data.get(..4)? != MAGIC {
        return None;
    }
    let mut r = Reader::new(&data[4..]);
    (r.u32().ok()? == VERSION).then_some(())?;
    r.u32().ok()
}

/// Decodes windows; a damaged tail is dropped.
pub fn decode(data: &[u8]) -> Vec<Pin> {
    let mut out = Vec::new();
    if data.get(..4) != Some(MAGIC.as_slice()) {
        return out;
    }
    let mut r = Reader::new(&data[4..]);
    if r.u32().ok() != Some(VERSION) {
        return out;
    }
    let n = r.u32().unwrap_or(0);
    for _ in 0..n {
        match decode_one(&mut r) {
            Some(p) => out.push(p),
            None => break,
        }
    }
    out
}

fn decode_one(r: &mut Reader) -> Option<Pin> {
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
    p.thumbnail = r.bool().ok()?;
    p.topmost = r.bool().ok()?;
    for it in sp_paint::codec::decode(r.qbytearray().ok()??).ok()? {
        p.scene.add(it);
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sp_core::Rgba;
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
        let b = Pin::new(img, Source::Image, Point::new(5, 6));
        let data = encode([&a, &b].into_iter());
        assert_eq!(count(&data), Some(2));
        let back = decode(&data);
        assert_eq!(back.len(), 2);
        let c = &back[0];
        assert_eq!((c.pos, c.zoom, c.opacity, c.rotation, c.flip_v, c.shadow), (a.pos, 1.5, 200, 3, true, false));
        assert_eq!(c.image.pixel(3, 4), a.image.pixel(3, 4));
        assert_eq!(c.scene.len(), 1);
        // A truncated record keeps the windows before the damage.
        assert_eq!(decode(&data[..data.len() - 10]).len(), 1);
        assert!(decode(b"nope").is_empty() && count(b"SPPN").is_none());
    }
}
