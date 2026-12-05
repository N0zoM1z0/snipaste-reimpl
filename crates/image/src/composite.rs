//! Compositing premultiplied images: source-over with opacity, through an
//! 8-bit coverage mask, and masked replacement (for effect layers such as
//! blur and mosaic, which replace what is under them).

use crate::buffer::{Image, mul_div255};
use sp_core::Rect;

/// An 8-bit coverage mask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Mask {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, data: vec![0; width as usize * height as usize] }
    }

    pub fn full(width: u32, height: u32) -> Self {
        Self { width, height, data: vec![255; width as usize * height as usize] }
    }
}

/// Clip of a `w`×`h` source placed at (x, y) against `dst`: (dst rect, src offset).
fn clip(dst: &Image, x: i32, y: i32, w: u32, h: u32) -> Option<(Rect, i32, i32)> {
    let r = Rect::new(x, y, w as i32, h as i32).intersect(dst.bounds())?;
    Some((r, r.x - x, r.y - y))
}

/// Source-over of `src` onto `dst` at (x, y) with an extra opacity (0–255).
pub fn blend(dst: &mut Image, src: &Image, x: i32, y: i32, opacity: u8) {
    debug_assert_eq!(dst.order(), src.order());
    let Some((r, sx, sy)) = clip(dst, x, y, src.width(), src.height()) else { return };
    let op = u32::from(opacity);
    for row in 0..r.height {
        let s = &src.row((sy + row) as u32)[sx as usize * 4..(sx + r.width) as usize * 4];
        let d = &mut dst.row_mut((r.y + row) as u32)[r.x as usize * 4..r.right() as usize * 4];
        for (dp, sp) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
            over(dp, sp, op);
        }
    }
}

#[inline]
fn over(dp: &mut [u8], sp: &[u8], op: u32) {
    let sa = if op == 255 { u32::from(sp[3]) } else { mul_div255(u32::from(sp[3]), op) };
    if sa == 0 {
        return;
    }
    if sa == 255 && op == 255 {
        dp.copy_from_slice(sp);
        return;
    }
    let inv = 255 - sa;
    for c in 0..4 {
        let s = if op == 255 { u32::from(sp[c]) } else { mul_div255(u32::from(sp[c]), op) };
        dp[c] = (s + mul_div255(u32::from(dp[c]), inv)).min(255) as u8;
    }
}

/// Source-over through a coverage mask of the same size as `src`.
pub fn blend_masked(dst: &mut Image, src: &Image, mask: &Mask, x: i32, y: i32) {
    debug_assert_eq!((src.width(), src.height()), (mask.width, mask.height));
    let Some((r, sx, sy)) = clip(dst, x, y, src.width(), src.height()) else { return };
    for row in 0..r.height {
        let s = &src.row((sy + row) as u32)[sx as usize * 4..(sx + r.width) as usize * 4];
        let m = &mask.data[(sy + row) as usize * mask.width as usize + sx as usize..][..r.width as usize];
        let d = &mut dst.row_mut((r.y + row) as u32)[r.x as usize * 4..r.right() as usize * 4];
        for ((dp, sp), &cov) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)).zip(m) {
            if cov != 0 {
                over(dp, sp, u32::from(cov));
            }
        }
    }
}

/// Replaces `dst` by `src` where the mask covers it (linear interpolation by coverage).
pub fn replace_masked(dst: &mut Image, src: &Image, mask: &Mask, x: i32, y: i32) {
    debug_assert_eq!((src.width(), src.height()), (mask.width, mask.height));
    let Some((r, sx, sy)) = clip(dst, x, y, src.width(), src.height()) else { return };
    for row in 0..r.height {
        let s = &src.row((sy + row) as u32)[sx as usize * 4..(sx + r.width) as usize * 4];
        let m = &mask.data[(sy + row) as usize * mask.width as usize + sx as usize..][..r.width as usize];
        let d = &mut dst.row_mut((r.y + row) as u32)[r.x as usize * 4..r.right() as usize * 4];
        for ((dp, sp), &cov) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)).zip(m) {
            match cov {
                0 => {}
                255 => dp.copy_from_slice(sp),
                c => {
                    let c = u32::from(c);
                    for i in 0..4 {
                        dp[i] = (mul_div255(u32::from(sp[i]), c) + mul_div255(u32::from(dp[i]), 255 - c)) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Order;
    use sp_core::Rgba;

    #[test]
    fn source_over() {
        let mut dst = Image::filled(2, 2, Order::Rgba, Rgba::rgb(0, 0, 255));
        let src = Image::filled(1, 1, Order::Rgba, Rgba::rgba(255, 0, 0, 128));
        blend(&mut dst, &src, 1, 1, 255);
        assert_eq!(dst.pixel(0, 0), Rgba::rgb(0, 0, 255));
        assert_eq!(dst.pixel(1, 1), Rgba::rgb(128, 0, 127));
        let mut d2 = Image::filled(1, 1, Order::Rgba, Rgba::rgb(0, 0, 0));
        blend(&mut d2, &Image::filled(1, 1, Order::Rgba, Rgba::WHITE), 0, 0, 51);
        assert_eq!(d2.pixel(0, 0), Rgba::rgb(51, 51, 51));
        // Clipping at negative offsets.
        blend(&mut dst, &Image::filled(3, 3, Order::Rgba, Rgba::WHITE), -2, -2, 255);
        assert_eq!(dst.pixel(0, 0), Rgba::WHITE);
        assert_eq!(dst.pixel(1, 1), Rgba::rgb(128, 0, 127));
    }

    #[test]
    fn masked_replace() {
        let mut dst = Image::filled(2, 1, Order::Rgba, Rgba::BLACK);
        let src = Image::filled(2, 1, Order::Rgba, Rgba::WHITE);
        let mask = Mask { width: 2, height: 1, data: vec![255, 128] };
        replace_masked(&mut dst, &src, &mask, 0, 0);
        assert_eq!(dst.pixel(0, 0), Rgba::WHITE);
        assert_eq!(dst.pixel(1, 0), Rgba::rgb(128, 128, 128));
    }
}
