//! Detection rectangles: windows and UI elements under the cursor before a
//! selection exists. The platform layer snapshots them when the snip starts
//! (top-level windows in z-order, their children as elements).

use sp_core::{Point, Rect};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// Desktop pixels.
    pub rect: Rect,
    /// Nesting depth: 0 = top-level window, 1+ = elements inside it.
    pub depth: u32,
    /// Index of the top-level window this region belongs to (z-order, 0 = topmost).
    pub window: u32,
}

/// Snapshot of detectable regions, top-level windows first in z-order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Regions {
    pub regions: Vec<Region>,
}

impl Regions {
    /// The topmost window containing `p`.
    pub fn window_at(&self, p: Point) -> Option<&Region> {
        self.regions.iter().filter(|r| r.depth == 0).find(|r| r.rect.contains(p))
    }

    /// The deepest element containing `p` inside the topmost window at `p`
    /// (falls back to the window itself). `level` walks outwards: 0 = deepest.
    pub fn element_at(&self, p: Point, level: u32) -> Option<&Region> {
        let win = self.window_at(p)?;
        let mut chain: Vec<&Region> =
            self.regions.iter().filter(|r| r.window == win.window && r.rect.contains(p)).collect();
        // Deepest first; among equal depth the smallest area.
        chain.sort_by_key(|r| (std::cmp::Reverse(r.depth), i64::from(r.rect.width) * i64::from(r.rect.height)));
        chain.dedup_by_key(|r| r.rect);
        let i = (level as usize).min(chain.len() - 1);
        Some(chain[i])
    }

    /// How many levels `element_at` can walk at `p`.
    pub fn levels_at(&self, p: Point) -> u32 {
        let Some(win) = self.window_at(p) else { return 0 };
        let mut rects: Vec<Rect> = self.regions.iter().filter(|r| r.window == win.window && r.rect.contains(p)).map(|r| r.rect).collect();
        rects.sort_by_key(|r| (r.x, r.y, r.width, r.height));
        rects.dedup();
        rects.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_and_elements() {
        let r = Regions {
            regions: vec![
                Region { rect: Rect::new(100, 100, 400, 300), depth: 0, window: 0 },
                Region { rect: Rect::new(110, 110, 100, 30), depth: 1, window: 0 },
                Region { rect: Rect::new(115, 115, 20, 20), depth: 2, window: 0 },
                Region { rect: Rect::new(0, 0, 800, 600), depth: 0, window: 1 },
            ],
        };
        assert_eq!(r.window_at(Point::new(120, 120)).unwrap().window, 0);
        assert_eq!(r.window_at(Point::new(50, 50)).unwrap().window, 1);
        assert_eq!(r.element_at(Point::new(120, 120), 0).unwrap().rect, Rect::new(115, 115, 20, 20));
        assert_eq!(r.element_at(Point::new(120, 120), 1).unwrap().rect, Rect::new(110, 110, 100, 30));
        assert_eq!(r.element_at(Point::new(120, 120), 9).unwrap().rect, Rect::new(100, 100, 400, 300));
        assert_eq!(r.levels_at(Point::new(120, 120)), 3);
        assert!(r.window_at(Point::new(900, 900)).is_none());
    }
}
