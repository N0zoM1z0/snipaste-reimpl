//! Converts the reference's annotations and image windows (read by
//! `sp_formats::refscene`) into ours, for importing an existing Snipaste
//! profile. Scene coordinates are image pixels (the captured desktop for
//! snip records).
//!
//! Some values were read without their meaning being confirmed (fill
//! modes, arrow-head flags, mosaic levels); they map to the nearest of our
//! choices. Number markers are numbered in order within each group, as
//! the reference stores no numbers since its record version 184.

use std::path::Path;

use sp_core::Rgba;
use sp_formats::refscene::{RefItem, RefScene, RefWindow};
use sp_paint::{Area, Box2, Dash, EffectKind, Fill, FontSpec, Item, ItemKind, LineEnd, Pen, Pt, Shape, TextStyle};
use sp_pin::{Background, Pin, Source};

/// The reference's default pen colour.
const RED: Rgba = Rgba::rgb(237, 28, 36);

fn pt(p: (f64, f64)) -> Pt {
    Pt::new(p.0 as f32, p.1 as f32)
}

fn pen(it: &RefItem) -> Pen {
    let dash = match it.pen_style {
        2 | 4 | 5 => Dash::Dashed,
        3 => Dash::Dotted,
        _ => Dash::Solid,
    };
    Pen { color: it.color.unwrap_or(RED), width: (it.pen_width as f32).max(1.0), dash }
}

/// The item's box in scene coordinates (unrotated, around its mapped
/// centre) and its rotation in degrees.
fn placed_box(it: &RefItem) -> (Box2, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in it.points.iter().take(if it.box_mode { 2 } else { usize::MAX }) {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if it.points.is_empty() {
        (x0, y0, x1, y1) = (0.0, 0.0, 0.0, 0.0);
    }
    let c = it.to_scene(((x0 + x1) / 2.0, (y0 + y1) / 2.0));
    let m = &it.transform;
    let k = it.scale * (m[0] * m[4] - m[1] * m[3]).abs().sqrt().max(1e-6);
    let (w, h) = ((x1 - x0) * k, (y1 - y0) * k);
    let turn = it.rotation + m[1].atan2(m[0]).to_degrees();
    (Box2::new((c.0 - w / 2.0) as f32, (c.1 - h / 2.0) as f32, w as f32, h as f32), turn as f32)
}

fn scene_points(it: &RefItem) -> Vec<Pt> {
    it.points.iter().map(|&p| pt(it.to_scene(p))).collect()
}

/// Brush strokes, or a rectangle in box mode.
fn area(it: &RefItem) -> Area {
    if it.box_mode {
        Area::Shape { shape: if it.sub_shape == 1 { Shape::Ellipse } else { Shape::Rect }, bounds: placed_box(it).0 }
    } else {
        Area::Brush { points: scene_points(it), width: (it.pen_width as f32).max(1.0) }
    }
}

/// Arrow-head flags: the low byte for the end, the byte at bit 24 for
/// the start (`1` = the tool's default arrow head).
fn line_end(flags: i32) -> LineEnd {
    match flags & 0xFF {
        0x1 | 0x10 => LineEnd::Arrow,
        0x4 => LineEnd::HollowArrow,
        0x8 => LineEnd::OpenArrow,
        _ => LineEnd::None,
    }
}

fn outline(it: &RefItem) -> Option<(Rgba, f32)> {
    let c = match it.outline_mode {
        1 => {
            // Automatic: the opposite of the text's brightness.
            let t = it.color.unwrap_or(RED);
            if u32::from(t.r) * 299 + u32::from(t.g) * 587 + u32::from(t.b) * 114 > 128_000 { Rgba::BLACK } else { Rgba::WHITE }
        }
        2 => Rgba::WHITE,
        3 => Rgba::BLACK,
        4 => it.outline_color?,
        _ => return None,
    };
    Some((c, (it.outline_width as f32).clamp(0.5, 8.0)))
}

/// The visible annotations of a scene as our items.
pub fn items(scene: &RefScene) -> Vec<Item> {
    let mut numbers: Vec<(i32, i32)> = Vec::new();
    let mut out = Vec::new();
    for it in &scene.items {
        let (bounds, rotation) = placed_box(it);
        let kind = match it.kind {
            1 => {
                let fill = match it.fill_mode {
                    0 => Fill::Outline,
                    1 => Fill::Filled,
                    _ => Fill::FillWithStroke,
                };
                let fill_color = if it.fill_mode == 1 { it.color.unwrap_or(RED) } else { it.background_color.unwrap_or(it.color.unwrap_or(RED)) };
                ItemKind::Shape { shape: if it.sub_shape == 1 { Shape::Ellipse } else { Shape::Rect }, bounds, pen: pen(it), fill, fill_color, corner_radius: 0.0 }
            }
            3 | 4 => {
                let (start, end) = if it.kind == 3 { (LineEnd::None, LineEnd::None) } else { (line_end(it.shape_styles >> 24), line_end(it.shape_styles)) };
                ItemKind::Line { points: scene_points(it), pen: pen(it), start, end }
            }
            5 => ItemKind::Pencil { points: scene_points(it), pen: pen(it), smooth: false },
            6 => ItemKind::Marker { area: area(it), color: it.color.unwrap_or(Rgba::rgba(255, 255, 0, 128)) },
            7 => {
                let f = it.font.clone().unwrap_or_default();
                let size = if f.pixel_size > 0 { f.pixel_size as f32 } else { (f.point_size * 96.0 / 72.0) as f32 } * it.scale as f32;
                let background = (it.fill_mode != 0 || it.shape_flags & 0x200 != 0).then(|| it.background_color.unwrap_or(Rgba::WHITE));
                let style = TextStyle {
                    font: FontSpec { family: f.family, size: size.max(4.0), bold: f.weight >= 63, italic: f.italic },
                    color: it.color.unwrap_or(RED),
                    outline: outline(it),
                    background,
                    shadow: false,
                };
                ItemKind::Text { text: it.text.clone(), origin: Pt::new(bounds.x, bounds.y), style }
            }
            8 => {
                let blur = it.legacy_blur.map_or(it.effect == 1, |(b, _)| b);
                let level = it.legacy_blur.map_or(it.effect_level, |(_, l)| l).max(1) as u32;
                let effect = if blur { EffectKind::Blur { radius: (level * 2).clamp(2, 40) as f32 } } else { EffectKind::Mosaic { tile: (level * 4).clamp(4, 64) } };
                ItemKind::Effect { area: area(it), effect }
            }
            9 => ItemKind::Eraser { area: area(it) },
            10 => {
                let group = it.number_group;
                let value = match numbers.iter_mut().find(|(g, _)| *g == group) {
                    Some((_, n)) => {
                        *n += 1;
                        *n
                    }
                    None => {
                        numbers.push((group, 1));
                        1
                    }
                };
                let c = bounds.center();
                let radius = (bounds.w.min(bounds.h) / 2.0).max(4.0);
                ItemKind::Number { center: c, radius, value, group: 0, color: it.color.unwrap_or(RED), text_color: Rgba::WHITE }
            }
            11 => {
                let c = it.magnify_source.map_or(bounds.center(), |s| pt(it.to_scene(s)));
                let source = Box2::new(c.x - bounds.w / 4.0, c.y - bounds.h / 4.0, bounds.w / 2.0, bounds.h / 2.0);
                ItemKind::Magnify { source, target: bounds, pen: pen(it) }
            }
            _ => continue,
        };
        let mut item = Item::new(kind);
        if matches!(it.kind, 1 | 7 | 10 | 11) {
            item.rotation = rotation;
        }
        out.push(item);
    }
    out
}

/// An image window of a reference group as ours. `folder`: the group's
/// folder (the window image lives there); `scale`: the display scale, to
/// turn the reference's logical window position into pixels.
pub fn window(w: &RefWindow, folder: &Path, scale: f32) -> Option<Pin> {
    let bytes = std::fs::read(folder.join(&w.image_file)).ok()?;
    let img = sp_image::codec::decode(&bytes).ok()?.converted(sp_image::Order::Bgra);
    let source = if w.source_type == 3 && !w.source_path.is_empty() { Source::File(w.source_path.clone()) } else { Source::Image };
    let mut p = Pin::new(img, source, sp_core::Point::new(0, 0));
    if w.animated {
        if let Some(a) = sp_image::codec::decode_animation(&bytes, sp_pin::session::ANIMATION_BUDGET) {
            p.set_animation(a.frames, bytes);
        }
    }
    p.scale = scale;
    p.zoom = (w.zoom as f32).clamp(0.05, 16.0);
    p.rotation = (w.rotation / 90).rem_euclid(4) as u32;
    p.flip_h = w.mirror_h;
    p.flip_v = w.mirror_v;
    p.grayscale = w.grayscale;
    p.inverted = w.invert && !w.grayscale;
    p.smooth = w.smooth;
    p.shadow = w.shadow;
    p.topmost = w.topmost;
    p.click_through = w.click_through;
    p.background = Background::from_index(i64::from(w.background_mode), w.background_color.unwrap_or(Rgba::WHITE));
    for it in items(&w.scene) {
        p.scene.add(it);
    }
    // The reference's window top-left (logical) holds its dpi(12) margin.
    let m = p.margin();
    let image = ((w.pos.0 as f32 + 12.0) * scale, (w.pos.1 as f32 + 12.0) * scale);
    p.pos = sp_core::Point::new(image.0.round() as i32 - m, image.1.round() as i32 - m);
    Some(p)
}

/// The groups of a reference profile folder (the Snipaste folder or its
/// `history` folder): (title, windows), the windows bottom first. Without
/// a group list the windows of `history/.sp2` make one group.
pub fn groups(src: &Path, scale: f32) -> Vec<(String, Vec<Pin>)> {
    let history = if src.join("history").is_dir() { src.join("history") } else { src.to_path_buf() };
    let read_group = |folder: &Path| -> Vec<Pin> {
        let Ok(data) = std::fs::read(folder.join(".sp2")) else { return Vec::new() };
        let Ok((_, mut windows)) = sp_formats::refscene::group(&data) else { return Vec::new() };
        windows.sort_by_key(|w| w.activation);
        windows.iter().filter_map(|w| window(w, folder, scale)).collect()
    };
    let list = std::fs::read(history.join(".sp0")).ok().and_then(|d| sp_formats::refscene::restore(&d).ok()).map(|(g, _)| g).unwrap_or_default();
    let mut out = Vec::new();
    if list.is_empty() {
        let pins = read_group(&history);
        if !pins.is_empty() {
            out.push(("Snipaste".to_string(), pins));
        }
    }
    for g in list {
        let pins = read_group(&history.join(&g.id));
        if !pins.is_empty() {
            let title = if g.title.trim().is_empty() { g.id.clone() } else { g.title.clone() };
            out.push((title, pins));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sp_formats::refscene::RefFont;

    fn base(kind: i32, points: Vec<(f64, f64)>, box_mode: bool) -> RefItem {
        RefItem { kind, points, box_mode, scale: 1.0, transform: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], color: Some(Rgba::rgb(1, 2, 3)), pen_width: 4.0, pen_style: 1, ..Default::default() }
    }

    #[test]
    fn a_reference_profile_becomes_groups_of_ours() {
        let dir = std::env::temp_dir().join(format!("sp-refimport-{}", std::process::id()));
        let history = dir.join("history");
        std::fs::create_dir_all(&history).unwrap();
        // Without a group list (no .sp0) the windows of history/.sp2 make one group.
        let data = include_bytes!("../../formats/tests/data/synthetic.sp2");
        std::fs::write(history.join(".sp2"), data).unwrap();
        let (_, windows) = sp_formats::refscene::group(data).unwrap();
        for w in &windows {
            let img = sp_image::Image::filled(40, 20, sp_image::Order::Bgra, Rgba::rgb(9, 9, 9));
            let bytes = if w.image_file.ends_with(".gif") {
                sp_image::codec::encode_animated_gif(&[(img.clone(), 100), (img, 100)]).unwrap()
            } else {
                sp_image::codec::encode_png(&img, &Default::default()).unwrap()
            };
            std::fs::write(history.join(&w.image_file), bytes).unwrap();
        }
        let groups = groups(&dir, 1.0);
        assert_eq!(groups.len(), 1);
        let (name, pins) = &groups[0];
        assert_eq!((name.as_str(), pins.len()), ("Snipaste", 3));
        let p = pins.iter().find(|p| p.scene.len() == 2).expect("the annotated window");
        assert_eq!((p.zoom, p.rotation, p.flip_v), (0.5, 1, true));
        assert!(pins.iter().any(|p| p.anim.is_some()), "the GIF plays");
        // The record round-trips through our format.
        let back = sp_pin::session::decode(&sp_pin::session::encode(pins.iter()));
        assert_eq!(back.len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn items_map_to_ours() {
        let mut rect = base(1, vec![(0.0, 0.0), (100.0, 50.0)], true);
        rect.pos = (30.0, 40.0);
        rect.sub_shape = 1;
        let mut arrow = base(4, vec![(0.0, 0.0), (40.0, 40.0)], false);
        arrow.shape_styles = 1;
        let mut text = base(7, vec![(0.0, 0.0), (80.0, 20.0)], true);
        text.pos = (5.0, 60.0);
        text.text = "hello".into();
        text.font = Some(RefFont { family: "Arial".into(), point_size: 12.0, pixel_size: -1, weight: 75, ..Default::default() });
        let n1 = base(10, vec![(0.0, 0.0), (20.0, 20.0)], true);
        let n2 = base(10, vec![(30.0, 0.0), (50.0, 20.0)], true);
        let scene = RefScene { created_ms: 0, items: vec![rect, arrow, text, n1, n2] };
        let out = items(&scene);
        assert_eq!(out.len(), 5);
        match &out[0].kind {
            ItemKind::Shape { shape, bounds, pen, .. } => {
                assert_eq!(*shape, Shape::Ellipse);
                assert_eq!((bounds.x, bounds.y, bounds.w, bounds.h), (30.0, 40.0, 100.0, 50.0));
                assert_eq!((pen.color, pen.width), (Rgba::rgb(1, 2, 3), 4.0));
            }
            k => panic!("{k:?}"),
        }
        assert!(matches!(&out[1].kind, ItemKind::Line { end: LineEnd::Arrow, start: LineEnd::None, .. }));
        match &out[2].kind {
            ItemKind::Text { text, origin, style } => {
                assert_eq!((text.as_str(), origin.x, origin.y), ("hello", 5.0, 60.0));
                assert_eq!((style.font.size, style.font.bold), (16.0, true));
            }
            k => panic!("{k:?}"),
        }
        let values: Vec<i32> = out[3..].iter().map(|i| if let ItemKind::Number { value, .. } = i.kind { value } else { 0 }).collect();
        assert_eq!(values, [1, 2]);
    }
}
