//! The CPU renderer: original image + annotations → pixels.
//!
//! Vector items are drawn with tiny-skia directly into a work buffer (a
//! crop of the target around the dirty rectangle); effects (mosaic, blur,
//! eraser, magnify) build an effect layer with `sp-image` and replace the
//! pixels under their coverage mask. The same code renders the snipping
//! window, image windows and every output, so what is seen is what is saved.
//! Works on RGBA and BGRA buffers (paint colors are swizzled for BGRA).

use sp_core::{Rect, Rgba};
use sp_image::composite::{Mask as AreaMask, replace_masked};
use sp_image::effects::{blur_footprint, blurred_with_origin, mosaicked_with_origin, sigma_for_radius};
use sp_image::resample::{Filter, resize};
use sp_image::{Image, Order};
use tiny_skia as sk;

use crate::item::{Area, Box2, Dash, EffectKind, Fill, Item, ItemKind, LineEnd, Pen, Pt, Shape, TextStyle};
use crate::smooth::{DEFAULT_TOLERANCE, catmull_rom, simplify};
use crate::text::{TextMask, TextShaper};

/// What the renderer needs besides the items.
pub struct RenderContext<'a> {
    /// The image without annotations (screenshot or pinned image); the
    /// target has the same size and channel order.
    pub original: &'a Image,
    pub shaper: &'a dyn TextShaper,
}

/// Length of an arrow head for a pen width.
pub fn arrow_size(width: f32) -> f32 {
    width * 3.0 + 9.0
}

fn to_rect(b: Box2) -> Rect {
    let x0 = b.x.floor() as i32;
    let y0 = b.y.floor() as i32;
    Rect::new(x0, y0, (b.x + b.w).ceil() as i32 - x0, (b.y + b.h).ceil() as i32 - y0)
}

/// How far outside its bounds an item reads pixels.
fn read_reach(item: &Item) -> i32 {
    match &item.kind {
        ItemKind::Effect { effect: EffectKind::Blur { radius }, .. } => blur_footprint(sigma_for_radius(*radius)),
        ItemKind::Effect { effect: EffectKind::Mosaic { tile }, .. } => *tile as i32,
        _ => 0,
    }
}

fn reads_beneath(item: &Item) -> Option<Rect> {
    match &item.kind {
        ItemKind::Effect { .. } => Some(to_rect(item.bounds()).inflate(read_reach(item))),
        ItemKind::Magnify { source, .. } => Some(to_rect(*source).union(to_rect(item.bounds()))),
        _ => None,
    }
}

/// Renders `ctx.original` plus `items` (bottom to top) into `target`, only
/// inside `clip`.
pub fn render<'i>(items: impl IntoIterator<Item = &'i Item>, ctx: &RenderContext<'_>, target: &mut Image, clip: Rect) {
    debug_assert_eq!((target.width(), target.height(), target.order()), (ctx.original.width(), ctx.original.height(), ctx.original.order()));
    let Some(clip) = clip.intersect(target.bounds()) else { return };
    let items: Vec<&Item> = items.into_iter().collect();
    // Grow the work region until it holds everything the effects inside it read.
    let mut region = clip;
    loop {
        let grown = items
            .iter()
            .filter(|it| to_rect(it.bounds()).intersect(region).is_some())
            .filter_map(|it| reads_beneath(it))
            .fold(region, |r, extra| r.union(extra))
            .intersect(target.bounds())
            .unwrap();
        if grown == region {
            break;
        }
        region = grown;
    }
    let mut work = ctx.original.crop(region);
    for item in items {
        if to_rect(item.bounds()).inflate(1).intersect(region).is_some() {
            draw_item(&mut work, (region.x, region.y), item, ctx);
        }
    }
    let part = work.crop(Rect::new(clip.x - region.x, clip.y - region.y, clip.width, clip.height));
    target.paste(&part, clip.x, clip.y);
}

/// Renders everything into a new image (outputs: copy, save, pin).
pub fn render_all<'i>(items: impl IntoIterator<Item = &'i Item>, ctx: &RenderContext<'_>) -> Image {
    let mut out = ctx.original.clone();
    let all = out.bounds();
    render(items, ctx, &mut out, all);
    out
}

fn color(c: Rgba, order: Order) -> sk::Color {
    let (r, b) = match order {
        Order::Rgba => (c.r, c.b),
        Order::Bgra => (c.b, c.r),
    };
    sk::Color::from_rgba8(r, c.g, b, c.a)
}

fn paint(c: Rgba, order: Order) -> sk::Paint<'static> {
    let mut p = sk::Paint::default();
    p.set_color(color(c, order));
    p.anti_alias = true;
    p
}

fn stroke(pen: &Pen, join: sk::LineJoin, cap: sk::LineCap) -> sk::Stroke {
    let w = pen.width.max(0.5);
    let dash = match pen.dash {
        Dash::Solid => None,
        Dash::Dashed => sk::StrokeDash::new(vec![w * 3.0, w * 2.0], 0.0),
        Dash::Dotted => sk::StrokeDash::new(vec![0.01, w * 2.0], 0.0),
    };
    let cap = if pen.dash == Dash::Dotted { sk::LineCap::Round } else { cap };
    sk::Stroke { width: w, miter_limit: 4.0, line_cap: cap, line_join: join, dash }
}

fn rounded_rect(b: Box2, r: f32) -> Option<sk::Path> {
    let r = r.min(b.w / 2.0).min(b.h / 2.0);
    if r <= 0.0 {
        return Some(sk::PathBuilder::from_rect(sk::Rect::from_xywh(b.x, b.y, b.w, b.h)?));
    }
    let k = 0.552_284_8 * r;
    let (x0, y0, x1, y1) = (b.x, b.y, b.x + b.w, b.y + b.h);
    let mut pb = sk::PathBuilder::new();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

fn shape_path(shape: Shape, b: Box2, corner: f32) -> Option<sk::Path> {
    let r = sk::Rect::from_xywh(b.x, b.y, b.w.max(0.01), b.h.max(0.01))?;
    match shape {
        Shape::Ellipse => sk::PathBuilder::from_oval(r),
        Shape::Rect => rounded_rect(b, corner),
    }
}

fn polyline(points: &[Pt]) -> Option<sk::Path> {
    let mut pb = sk::PathBuilder::new();
    pb.move_to(points.first()?.x, points[0].y);
    for p in &points[1..] {
        pb.line_to(p.x, p.y);
    }
    pb.finish()
}

fn smooth_path(points: &[Pt]) -> Option<sk::Path> {
    let pts = simplify(points, DEFAULT_TOLERANCE);
    let mut pb = sk::PathBuilder::new();
    pb.move_to(pts.first()?.x, pts[0].y);
    for (c1, c2, p) in catmull_rom(&pts) {
        pb.cubic_to(c1.x, c1.y, c2.x, c2.y, p.x, p.y);
    }
    pb.finish()
}

/// Path of an area: brush strokes are outlined so that they can be filled.
fn area_path(area: &Area) -> Option<sk::Path> {
    match area {
        Area::Shape { shape, bounds } => shape_path(*shape, *bounds, 0.0),
        Area::Brush { points, width } => {
            let pts: Vec<Pt> = if points.len() == 1 { vec![points[0], Pt::new(points[0].x + 0.01, points[0].y)] } else { points.clone() };
            let s = sk::Stroke { width: width.max(1.0), line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
            polyline(&pts)?.stroke(&s, 1.0)
        }
    }
}

/// Transform from image coordinates (with the item's rotation) into a
/// buffer whose top-left is at `origin` in image coordinates.
fn item_transform(item: &Item, origin: (i32, i32)) -> sk::Transform {
    let base = sk::Transform::from_translate(-origin.0 as f32, -origin.1 as f32);
    if item.rotation == 0.0 {
        return base;
    }
    let c = item.local_bounds().center();
    base.pre_concat(sk::Transform::from_rotate_at(item.rotation, c.x, c.y))
}

/// Coverage of an item's `path`, rasterized over the item's full absolute
/// rectangle `abs` (so the result never depends on the work region), then
/// cut to `local` (work-buffer coordinates, work origin `origin`).
fn coverage(path: &sk::Path, item: &Item, abs: Rect, local: Rect, origin: (i32, i32)) -> Option<AreaMask> {
    let mut m = sk::Mask::new(abs.width as u32, abs.height as u32)?;
    m.fill_path(path, sk::FillRule::Winding, true, item_transform(item, (abs.x, abs.y)));
    let mut out = AreaMask::new(local.width as u32, local.height as u32);
    let (dx, dy) = (local.x + origin.0 - abs.x, local.y + origin.1 - abs.y);
    for y in 0..local.height {
        let src = &m.data()[((dy + y) as usize * abs.width as usize + dx as usize)..][..local.width as usize];
        out.data[y as usize * local.width as usize..][..local.width as usize].copy_from_slice(src);
    }
    Some(out)
}

fn draw_item(work: &mut Image, origin: (i32, i32), item: &Item, ctx: &RenderContext<'_>) {
    let order = work.order();
    // The item's full rectangle in image coordinates, never clipped: every
    // rasterization happens in a buffer of exactly this placement.
    let abs = to_rect(item.bounds()).inflate(2);
    let Some(local) = Rect::new(abs.x - origin.0, abs.y - origin.1, abs.width, abs.height).intersect(work.bounds()) else {
        return;
    };

    match &item.kind {
        ItemKind::Effect { area, effect } => {
            let Some(path) = area_path(area) else { return };
            let Some(mask) = coverage(&path, item, abs, local, origin) else { return };
            let layer = match effect {
                EffectKind::Mosaic { tile } => mosaicked_with_origin(work, local, *tile, (-origin.0, -origin.1)),
                EffectKind::Blur { radius } => blurred_with_origin(work, local, sigma_for_radius(*radius), (-origin.0, -origin.1)),
            };
            replace_masked(work, &layer, &mask, local.x, local.y);
            return;
        }
        ItemKind::Eraser { area } => {
            let Some(path) = area_path(area) else { return };
            let Some(mask) = coverage(&path, item, abs, local, origin) else { return };
            let layer = ctx.original.crop(Rect::new(local.x + origin.0, local.y + origin.1, local.width, local.height));
            replace_masked(work, &layer, &mask, local.x, local.y);
            return;
        }
        ItemKind::Magnify { source, target, .. } => {
            let src_rect = Rect::new(source.x.round() as i32 - origin.0, source.y.round() as i32 - origin.1, source.w.round() as i32, source.h.round() as i32);
            if let Some(src_rect) = src_rect.intersect(work.bounds()) {
                let zoomed = resize(&work.crop(src_rect), target.w.round().max(1.0) as u32, target.h.round().max(1.0) as u32, Filter::Bilinear);
                work.paste(&zoomed, target.x.round() as i32 - origin.0, target.y.round() as i32 - origin.1);
            }
        }
        _ => {}
    }

    // Vector parts: draw into a transparent layer at `abs`, then composite.
    let Some(mut layer) = sk::Pixmap::new(abs.width as u32, abs.height as u32) else { return };
    let ts = item_transform(item, (abs.x, abs.y));
    {
        let mut pm = layer.as_mut();
        draw_vector(&mut pm, item, ts, order, ctx);
    }
    let layer = Image::from_raw(abs.width as u32, abs.height as u32, order, layer.take()).unwrap();
    sp_image::composite::blend(work, &layer, abs.x - origin.0, abs.y - origin.1, 255);
}

fn draw_vector(pm: &mut sk::PixmapMut<'_>, item: &Item, ts: sk::Transform, order: Order, ctx: &RenderContext<'_>) {
    match &item.kind {
        ItemKind::Shape { shape, bounds, pen, fill, fill_color, corner_radius } => {
            let Some(path) = shape_path(*shape, *bounds, *corner_radius) else { return };
            match fill {
                Fill::Filled => pm.fill_path(&path, &paint(pen.color, order), sk::FillRule::Winding, ts, None),
                Fill::FillWithStroke => pm.fill_path(&path, &paint(*fill_color, order), sk::FillRule::Winding, ts, None),
                Fill::Outline => {}
            }
            if *fill != Fill::Filled {
                let join = if *shape == Shape::Rect && *corner_radius <= 0.0 { sk::LineJoin::Miter } else { sk::LineJoin::Round };
                pm.stroke_path(&path, &paint(pen.color, order), &stroke(pen, join, sk::LineCap::Square), ts, None);
            }
        }
        ItemKind::Line { points, pen, start, end } => draw_line(pm, points, pen, *start, *end, ts, order),
        ItemKind::Pencil { points, pen, smooth } => {
            let pts: Vec<Pt> = if points.len() == 1 { vec![points[0], Pt::new(points[0].x + 0.01, points[0].y)] } else { points.clone() };
            let path = if *smooth && pts.len() > 2 { smooth_path(&pts) } else { polyline(&pts) };
            if let Some(path) = path {
                pm.stroke_path(&path, &paint(pen.color, order), &stroke(pen, sk::LineJoin::Round, sk::LineCap::Round), ts, None);
            }
        }
        ItemKind::Marker { area, color: c } => {
            // One fill through a mask: overlapping strokes do not darken.
            let Some(path) = area_path(area) else { return };
            let Some(mut m) = sk::Mask::new(pm.width(), pm.height()) else { return };
            m.fill_path(&path, sk::FillRule::Winding, true, ts);
            if let Some(r) = sk::Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32) {
                pm.fill_rect(r, &paint(*c, order), sk::Transform::identity(), Some(&m));
            }
        }
        ItemKind::Text { text, origin: at, style } => {
            let mask = ctx.shaper.rasterize_colored(text, &style.font, style.color);
            if let Some(pix) = text_pixmap(&mask, style, order) {
                let t = ts.pre_translate(at.x - TEXT_PAD as f32, at.y - TEXT_PAD as f32);
                pm.draw_pixmap(0, 0, pix.as_ref(), &sk::PixmapPaint::default(), t, None);
            }
        }
        ItemKind::Number { center, radius, value, color: c, text_color, .. } => {
            if let Some(p) = sk::PathBuilder::from_circle(center.x, center.y, *radius) {
                pm.fill_path(&p, &paint(*c, order), sk::FillRule::Winding, ts, None);
            }
            let font = crate::item::FontSpec { size: radius * 1.2, bold: true, ..Default::default() };
            let mask = ctx.shaper.rasterize_colored(&value.to_string(), &font, *text_color);
            let style = TextStyle { font, color: *text_color, outline: None, background: None, shadow: false };
            if let Some(pix) = text_pixmap(&mask, &style, order) {
                let t = ts.pre_translate(center.x - pix.width() as f32 / 2.0, center.y - pix.height() as f32 / 2.0);
                pm.draw_pixmap(0, 0, pix.as_ref(), &sk::PixmapPaint::default(), t, None);
            }
        }
        ItemKind::Magnify { target, pen, .. } => {
            if let Some(p) = shape_path(Shape::Rect, *target, 0.0) {
                pm.stroke_path(&p, &paint(pen.color, order), &stroke(pen, sk::LineJoin::Miter, sk::LineCap::Butt), ts, None);
            }
        }
        ItemKind::Effect { .. } | ItemKind::Eraser { .. } => {}
    }
}

fn draw_line(pm: &mut sk::PixmapMut<'_>, points: &[Pt], pen: &Pen, start: LineEnd, end: LineEnd, ts: sk::Transform, order: Order) {
    if points.len() < 2 {
        return;
    }
    let len = arrow_size(pen.width);
    let mut pts = points.to_vec();
    // Shorten the stroke under filled/hollow heads so it does not poke out of the tip.
    let trim = |tip: Pt, from: Pt, e: LineEnd| -> Pt {
        let d = tip.dist(from);
        if !matches!(e, LineEnd::Arrow | LineEnd::HollowArrow) || d < 1e-3 {
            return tip;
        }
        let k = (len * 0.7).min(d) / d;
        Pt::new(tip.x + (from.x - tip.x) * k, tip.y + (from.y - tip.y) * k)
    };
    let n = pts.len();
    pts[n - 1] = trim(points[n - 1], points[n - 2], end);
    pts[0] = trim(points[0], points[1], start);
    if let Some(path) = polyline(&pts) {
        pm.stroke_path(&path, &paint(pen.color, order), &stroke(pen, sk::LineJoin::Round, sk::LineCap::Round), ts, None);
    }
    draw_end(pm, points[n - 1], points[n - 2], end, pen, len, ts, order);
    draw_end(pm, points[0], points[1], start, pen, len, ts, order);
}

#[allow(clippy::too_many_arguments)]
fn draw_end(pm: &mut sk::PixmapMut<'_>, tip: Pt, from: Pt, e: LineEnd, pen: &Pen, len: f32, ts: sk::Transform, order: Order) {
    let d = tip.dist(from);
    if e == LineEnd::None || d < 1e-3 {
        return;
    }
    let (ux, uy) = ((tip.x - from.x) / d, (tip.y - from.y) / d);
    let half = len * 0.45;
    let base = Pt::new(tip.x - ux * len, tip.y - uy * len);
    let left = Pt::new(base.x - uy * half, base.y + ux * half);
    let right = Pt::new(base.x + uy * half, base.y - ux * half);
    let solid = Pen { dash: Dash::Solid, ..*pen };
    match e {
        LineEnd::Arrow | LineEnd::HollowArrow => {
            let mut pb = sk::PathBuilder::new();
            pb.move_to(tip.x, tip.y);
            pb.line_to(left.x, left.y);
            pb.line_to(right.x, right.y);
            pb.close();
            if let Some(p) = pb.finish() {
                if e == LineEnd::Arrow {
                    pm.fill_path(&p, &paint(pen.color, order), sk::FillRule::Winding, ts, None);
                } else {
                    pm.stroke_path(&p, &paint(pen.color, order), &stroke(&solid, sk::LineJoin::Miter, sk::LineCap::Butt), ts, None);
                }
            }
        }
        LineEnd::OpenArrow => {
            if let Some(p) = polyline(&[left, tip, right]) {
                pm.stroke_path(&p, &paint(pen.color, order), &stroke(&solid, sk::LineJoin::Round, sk::LineCap::Round), ts, None);
            }
        }
        LineEnd::Dot => {
            if let Some(p) = sk::PathBuilder::from_circle(tip.x, tip.y, (pen.width * 1.5).max(3.0)) {
                pm.fill_path(&p, &paint(pen.color, order), sk::FillRule::Winding, ts, None);
            }
        }
        LineEnd::None => {}
    }
}

/// Padding around text for outlines and shadows.
const TEXT_PAD: u32 = 4;

/// Background, shadow, outline and glyphs of a text block as one pixmap.
fn text_pixmap(mask: &TextMask, style: &TextStyle, order: Order) -> Option<sk::Pixmap> {
    let (w, h) = (mask.width + 2 * TEXT_PAD, mask.height + 2 * TEXT_PAD);
    let mut pix = sk::Pixmap::new(w.max(1), h.max(1))?;
    if let Some(bg) = style.background {
        pix.fill(color(bg, order));
    }
    let at = |dx: i32, dy: i32, cov: &mut Vec<u8>| {
        for y in 0..mask.height {
            for x in 0..mask.width {
                let v = mask.data[(y * mask.width + x) as usize];
                if v != 0 {
                    let (tx, ty) = ((x + TEXT_PAD) as i32 + dx, (y + TEXT_PAD) as i32 + dy);
                    if tx >= 0 && ty >= 0 && (tx as u32) < w && (ty as u32) < h {
                        let i = (ty as u32 * w + tx as u32) as usize;
                        cov[i] = cov[i].max(v);
                    }
                }
            }
        }
    };
    let fill = |pix: &mut sk::Pixmap, cov: &[u8], c: Rgba| {
        let c = color(c, order).premultiply().to_color_u8();
        for (px, &a) in pix.pixels_mut().iter_mut().zip(cov) {
            if a == 0 {
                continue;
            }
            let s = |v: u8| (u32::from(v) * u32::from(a) / 255) as u8;
            let (r, g, b, sa) = (s(c.red()), s(c.green()), s(c.blue()), s(c.alpha()));
            let inv = 255 - u32::from(sa);
            let d = |v: u8, sv: u8| (u32::from(sv) + u32::from(v) * inv / 255).min(255) as u8;
            let na = d(px.alpha(), sa);
            *px = sk::PremultipliedColorU8::from_rgba(d(px.red(), r).min(na), d(px.green(), g).min(na), d(px.blue(), b).min(na), na)
                .unwrap_or(*px);
        }
    };
    let n = (w * h) as usize;
    if style.shadow && style.color.a == 255 {
        let mut cov = vec![0u8; n];
        at(1, 1, &mut cov);
        cov.iter_mut().for_each(|v| *v /= 2);
        fill(&mut pix, &cov, Rgba::BLACK);
    }
    if let Some((oc, ow)) = style.outline {
        let r = ow.round().max(1.0) as i32;
        let mut cov = vec![0u8; n];
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r * r {
                    at(dx, dy, &mut cov);
                }
            }
        }
        fill(&mut pix, &cov, oc);
    }
    let mut cov = vec![0u8; n];
    at(0, 0, &mut cov);
    fill(&mut pix, &cov, style.color);
    Some(pix)
}
