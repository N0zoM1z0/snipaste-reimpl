//! Binary encoding of annotation items (our history and pin records).
//! Versioned; every item is tagged and length-prefixed so readers can skip
//! kinds they do not know.

use sp_core::Rgba;
use sp_formats::datastream::{Reader, Result, StreamError, Writer};

use crate::item::*;

pub const VERSION: u32 = 1;

fn pt(w: &mut Writer, p: Pt) {
    w.f64(f64::from(p.x)).f64(f64::from(p.y));
}
fn rd_pt(r: &mut Reader) -> Result<Pt> {
    Ok(Pt::new(r.f64()? as f32, r.f64()? as f32))
}
fn bx(w: &mut Writer, b: Box2) {
    w.f64(f64::from(b.x)).f64(f64::from(b.y)).f64(f64::from(b.w)).f64(f64::from(b.h));
}
fn rd_bx(r: &mut Reader) -> Result<Box2> {
    Ok(Box2::new(r.f64()? as f32, r.f64()? as f32, r.f64()? as f32, r.f64()? as f32))
}
fn color(w: &mut Writer, c: Rgba) {
    w.u8(c.r).u8(c.g).u8(c.b).u8(c.a);
}
fn rd_color(r: &mut Reader) -> Result<Rgba> {
    Ok(Rgba::rgba(r.u8()?, r.u8()?, r.u8()?, r.u8()?))
}
fn pen(w: &mut Writer, p: &Pen) {
    color(w, p.color);
    w.f64(f64::from(p.width)).u8(p.dash as u8);
}
fn rd_pen(r: &mut Reader) -> Result<Pen> {
    let color = rd_color(r)?;
    let width = r.f64()? as f32;
    let dash = match r.u8()? {
        1 => Dash::Dashed,
        2 => Dash::Dotted,
        _ => Dash::Solid,
    };
    Ok(Pen { color, width, dash })
}
fn pts(w: &mut Writer, v: &[Pt]) {
    w.u32(v.len() as u32);
    v.iter().for_each(|p| pt(w, *p));
}
fn rd_pts(r: &mut Reader) -> Result<Vec<Pt>> {
    let n = r.u32()?.min(1 << 20);
    (0..n).map(|_| rd_pt(r)).collect()
}
fn shape(s: Shape) -> u8 {
    s as u8
}
fn rd_shape(v: u8) -> Shape {
    if v == 1 { Shape::Ellipse } else { Shape::Rect }
}
fn end(e: LineEnd) -> u8 {
    e as u8
}
fn rd_end(v: u8) -> LineEnd {
    match v {
        1 => LineEnd::Arrow,
        2 => LineEnd::HollowArrow,
        3 => LineEnd::OpenArrow,
        4 => LineEnd::Dot,
        _ => LineEnd::None,
    }
}
fn area(w: &mut Writer, a: &Area) {
    match a {
        Area::Brush { points, width } => {
            w.u8(0).f64(f64::from(*width));
            pts(w, points);
        }
        Area::Shape { shape: s, bounds } => {
            w.u8(1).u8(shape(*s));
            bx(w, *bounds);
        }
    }
}
fn rd_area(r: &mut Reader) -> Result<Area> {
    Ok(if r.u8()? == 0 {
        let width = r.f64()? as f32;
        Area::Brush { width, points: rd_pts(r)? }
    } else {
        let s = rd_shape(r.u8()?);
        Area::Shape { shape: s, bounds: rd_bx(r)? }
    })
}

fn encode_kind(w: &mut Writer, k: &ItemKind) -> u8 {
    match k {
        ItemKind::Shape { shape: s, bounds, pen: p, fill, fill_color, corner_radius } => {
            w.u8(shape(*s));
            bx(w, *bounds);
            pen(w, p);
            w.u8(*fill as u8);
            color(w, *fill_color);
            w.f64(f64::from(*corner_radius));
            1
        }
        ItemKind::Line { points, pen: p, start, end: e } => {
            pts(w, points);
            pen(w, p);
            w.u8(end(*start)).u8(end(*e));
            2
        }
        ItemKind::Pencil { points, pen: p, smooth } => {
            pts(w, points);
            pen(w, p);
            w.bool(*smooth);
            3
        }
        ItemKind::Marker { area: a, color: c } => {
            area(w, a);
            color(w, *c);
            4
        }
        ItemKind::Effect { area: a, effect } => {
            area(w, a);
            match effect {
                EffectKind::Mosaic { tile } => w.u8(0).f64(f64::from(*tile)),
                EffectKind::Blur { radius } => w.u8(1).f64(f64::from(*radius)),
            };
            5
        }
        ItemKind::Eraser { area: a } => {
            area(w, a);
            6
        }
        ItemKind::Text { text, origin, style } => {
            w.qstring(Some(text));
            pt(w, *origin);
            w.qstring(Some(&style.font.family)).f64(f64::from(style.font.size)).bool(style.font.bold).bool(style.font.italic);
            color(w, style.color);
            match style.outline {
                Some((c, ow)) => {
                    w.bool(true);
                    color(w, c);
                    w.f64(f64::from(ow));
                }
                None => {
                    w.bool(false);
                }
            }
            match style.background {
                Some(c) => {
                    w.bool(true);
                    color(w, c);
                }
                None => {
                    w.bool(false);
                }
            }
            w.bool(style.shadow);
            7
        }
        ItemKind::Number { center, radius, value, group, color: c, text_color } => {
            pt(w, *center);
            w.f64(f64::from(*radius)).i32(*value).u32(*group);
            color(w, *c);
            color(w, *text_color);
            8
        }
        ItemKind::Magnify { source, target, pen: p } => {
            bx(w, *source);
            bx(w, *target);
            pen(w, p);
            9
        }
    }
}

fn decode_kind(tag: u8, r: &mut Reader) -> Result<Option<ItemKind>> {
    Ok(Some(match tag {
        1 => {
            let s = rd_shape(r.u8()?);
            let bounds = rd_bx(r)?;
            let p = rd_pen(r)?;
            let fill = match r.u8()? {
                1 => Fill::Filled,
                2 => Fill::FillWithStroke,
                _ => Fill::Outline,
            };
            ItemKind::Shape { shape: s, bounds, pen: p, fill, fill_color: rd_color(r)?, corner_radius: r.f64()? as f32 }
        }
        2 => {
            let points = rd_pts(r)?;
            let p = rd_pen(r)?;
            ItemKind::Line { points, pen: p, start: rd_end(r.u8()?), end: rd_end(r.u8()?) }
        }
        3 => {
            let points = rd_pts(r)?;
            let p = rd_pen(r)?;
            ItemKind::Pencil { points, pen: p, smooth: r.bool()? }
        }
        4 => {
            let a = rd_area(r)?;
            ItemKind::Marker { area: a, color: rd_color(r)? }
        }
        5 => {
            let a = rd_area(r)?;
            let effect = if r.u8()? == 0 { EffectKind::Mosaic { tile: r.f64()? as u32 } } else { EffectKind::Blur { radius: r.f64()? as f32 } };
            ItemKind::Effect { area: a, effect }
        }
        6 => ItemKind::Eraser { area: rd_area(r)? },
        7 => {
            let text = r.qstring()?.unwrap_or_default();
            let origin = rd_pt(r)?;
            let family = r.qstring()?.unwrap_or_default();
            let font = FontSpec { family, size: r.f64()? as f32, bold: r.bool()?, italic: r.bool()? };
            let color = rd_color(r)?;
            let outline = if r.bool()? { Some((rd_color(r)?, r.f64()? as f32)) } else { None };
            let background = if r.bool()? { Some(rd_color(r)?) } else { None };
            let shadow = r.bool()?;
            ItemKind::Text { text, origin, style: TextStyle { font, color, outline, background, shadow } }
        }
        8 => {
            let center = rd_pt(r)?;
            let radius = r.f64()? as f32;
            let value = r.i32()?;
            let group = r.u32()?;
            ItemKind::Number { center, radius, value, group, color: rd_color(r)?, text_color: rd_color(r)? }
        }
        9 => {
            let source = rd_bx(r)?;
            let target = rd_bx(r)?;
            ItemKind::Magnify { source, target, pen: rd_pen(r)? }
        }
        _ => return Ok(None),
    }))
}

/// Encodes items (bottom to top).
pub fn encode<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(VERSION);
    let items: Vec<&Item> = items.into_iter().collect();
    w.u32(items.len() as u32);
    for it in items {
        let mut body = Writer::new();
        let tag = encode_kind(&mut body, &it.kind);
        w.u8(tag).f64(f64::from(it.rotation)).qbytearray(Some(&body.buf));
    }
    w.buf
}

/// Decodes items; unknown kinds are skipped.
pub fn decode(data: &[u8]) -> Result<Vec<Item>> {
    let mut r = Reader::new(data);
    if r.u32()? > VERSION {
        return Err(StreamError { offset: 0, what: "item records from a newer version" });
    }
    let n = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..n {
        let tag = r.u8()?;
        let rotation = r.f64()? as f32;
        let body = r.qbytearray()?.unwrap_or(&[]);
        if let Some(kind) = decode_kind(tag, &mut Reader::new(body))? {
            out.push(Item { kind, rotation });
        }
    }
    Ok(out)
}
