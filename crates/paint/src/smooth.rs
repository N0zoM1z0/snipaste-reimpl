//! Freehand stroke smoothing: Ramer–Douglas–Peucker simplification, then a
//! Catmull–Rom spline through the remaining points (as cubic Béziers).

use crate::item::Pt;

/// Default simplification tolerance in pixels.
pub const DEFAULT_TOLERANCE: f32 = 0.8;

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return p.dist(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    p.dist(Pt::new(a.x + t * dx, a.y + t * dy))
}

/// Distance from `p` to a polyline.
pub fn polyline_dist(p: Pt, pts: &[Pt]) -> f32 {
    match pts {
        [] => f32::INFINITY,
        [a] => p.dist(*a),
        _ => pts.windows(2).map(|w| seg_dist(p, w[0], w[1])).fold(f32::INFINITY, f32::min),
    }
}

pub fn simplify(points: &[Pt], tolerance: f32) -> Vec<Pt> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (mut idx, mut max) = (0, 0.0f32);
        for i in a + 1..b {
            let d = seg_dist(points[i], points[a], points[b]);
            if d > max {
                max = d;
                idx = i;
            }
        }
        if max > tolerance {
            keep[idx] = true;
            stack.push((a, idx));
            stack.push((idx, b));
        }
    }
    points.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Cubic segments `(c1, c2, end)` of a Catmull–Rom spline through `pts`
/// (starting at `pts[0]`).
pub fn catmull_rom(pts: &[Pt]) -> Vec<(Pt, Pt, Pt)> {
    let n = pts.len();
    (0..n.saturating_sub(1))
        .map(|i| {
            let p0 = pts[i.saturating_sub(1)];
            let (p1, p2) = (pts[i], pts[i + 1]);
            let p3 = pts[(i + 2).min(n - 1)];
            let c1 = Pt::new(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0);
            let c2 = Pt::new(p2.x - (p3.x - p1.x) / 6.0, p2.y - (p3.y - p1.y) / 6.0);
            (c1, c2, p2)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplification_keeps_corners() {
        let mut pts: Vec<Pt> = (0..=10).map(|i| Pt::new(i as f32, 0.0)).collect();
        pts.extend((1..=10).map(|i| Pt::new(10.0, i as f32)));
        let s = simplify(&pts, 0.5);
        assert_eq!(s, vec![Pt::new(0.0, 0.0), Pt::new(10.0, 0.0), Pt::new(10.0, 10.0)]);
        assert_eq!(catmull_rom(&s).len(), 2);
        assert!((polyline_dist(Pt::new(5.0, 1.0), &s) - 1.0).abs() < 1e-6);
    }
}
