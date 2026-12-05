//! Hit testing for selecting annotations under the cursor.

use crate::item::{Area, Box2, Fill, Item, ItemKind, Pt, Shape, rotate};
use crate::smooth::polyline_dist;

fn in_ellipse(p: Pt, b: &Box2) -> bool {
    let c = b.center();
    let (rx, ry) = (b.w / 2.0, b.h / 2.0);
    rx > 0.0 && ry > 0.0 && ((p.x - c.x) / rx).powi(2) + ((p.y - c.y) / ry).powi(2) <= 1.0
}

fn near_outline(p: Pt, shape: Shape, b: &Box2, tol: f32) -> bool {
    match shape {
        Shape::Rect => {
            let outer = b.inflate(tol);
            let inner = b.inflate(-tol);
            outer.contains(p) && !(inner.w > 0.0 && inner.h > 0.0 && inner.contains(p))
        }
        Shape::Ellipse => in_ellipse(p, &b.inflate(tol)) && !in_ellipse(p, &b.inflate(-tol)),
    }
}

fn in_area(p: Pt, area: &Area, tol: f32) -> bool {
    match area {
        Area::Brush { points, width } => polyline_dist(p, points) <= width / 2.0 + tol,
        Area::Shape { shape: Shape::Rect, bounds } => bounds.inflate(tol).contains(p),
        Area::Shape { shape: Shape::Ellipse, bounds } => in_ellipse(p, &bounds.inflate(tol)),
    }
}

/// True when `p` touches the item: strokes within `tolerance` of the line,
/// outlined shapes near their outline, filled shapes and areas anywhere inside.
pub fn hit_test(item: &Item, p: Pt, tolerance: f32) -> bool {
    let p = if item.rotation != 0.0 { rotate(p, item.local_bounds().center(), -item.rotation) } else { p };
    match &item.kind {
        ItemKind::Shape { shape, bounds, pen, fill, .. } => {
            let tol = pen.width / 2.0 + tolerance;
            match fill {
                Fill::Outline => near_outline(p, *shape, bounds, tol),
                _ => match shape {
                    Shape::Rect => bounds.inflate(tol).contains(p),
                    Shape::Ellipse => in_ellipse(p, &bounds.inflate(tol)),
                },
            }
        }
        ItemKind::Line { points, pen, .. } | ItemKind::Pencil { points, pen, .. } => polyline_dist(p, points) <= pen.width / 2.0 + tolerance,
        ItemKind::Marker { area, .. } | ItemKind::Effect { area, .. } | ItemKind::Eraser { area } => in_area(p, area, tolerance),
        ItemKind::Text { .. } | ItemKind::Magnify { .. } => item.local_bounds().inflate(tolerance).contains(p),
        ItemKind::Number { center, radius, .. } => p.dist(*center) <= radius + tolerance,
    }
}
