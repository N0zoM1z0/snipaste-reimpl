//! Geometric and color transforms of whole images (image-window operations
//! and output decorations).

use sp_core::Rgba;

use crate::buffer::{Image, mul_div255};

/// Quarter turns clockwise.
pub fn rotate90(img: &Image, quarter_turns_cw: u32) -> Image {
    let (w, h) = (img.width(), img.height());
    match quarter_turns_cw % 4 {
        0 => img.clone(),
        2 => {
            let mut out = img.clone();
            reverse_pixels(out.data_mut());
            out
        }
        q => {
            let mut out = Image::new(h, w, img.order());
            for y in 0..h {
                for x in 0..w {
                    let (nx, ny) = if q == 1 { (h - 1 - y, x) } else { (y, w - 1 - x) };
                    let i = (ny as usize * h as usize + nx as usize) * 4;
                    out.data_mut()[i..i + 4].copy_from_slice(&img.pixel_raw(x, y));
                }
            }
            out
        }
    }
}

/// Reverses the order of 4-byte pixels.
fn reverse_pixels(data: &mut [u8]) {
    let n = data.len() / 4;
    for i in 0..n / 2 {
        let j = n - 1 - i;
        for c in 0..4 {
            data.swap(i * 4 + c, j * 4 + c);
        }
    }
}

pub fn flip_horizontal(img: &mut Image) {
    for y in 0..img.height() {
        reverse_pixels(img.row_mut(y));
    }
}

pub fn flip_vertical(img: &mut Image) {
    let h = img.height() as usize;
    let stride = img.stride();
    let data = img.data_mut();
    for y in 0..h / 2 {
        let (top, bottom) = data.split_at_mut((h - 1 - y) * stride);
        top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
    }
}

/// Qt's `qGray` weights (11 R + 16 G + 5 B) / 32; linear, so it applies to
/// premultiplied values directly.
pub fn grayscale(img: &mut Image) {
    let (ri, bi) = match img.order() {
        crate::Order::Rgba => (0, 2),
        crate::Order::Bgra => (2, 0),
    };
    for px in img.data_mut().chunks_exact_mut(4) {
        let g = ((u32::from(px[ri]) * 11 + u32::from(px[1]) * 16 + u32::from(px[bi]) * 5) / 32) as u8;
        px[0] = g;
        px[1] = g;
        px[2] = g;
    }
}

/// Inverts colors, keeping alpha (premultiplied: c' = a − c).
pub fn invert(img: &mut Image) {
    for px in img.data_mut().chunks_exact_mut(4) {
        let a = px[3];
        for c in &mut px[..3] {
            *c = a.saturating_sub(*c);
        }
    }
}

/// Clears the corners outside a rounded rectangle of `radius`, with
/// anti-aliased edges (4×4 supersampled coverage).
pub fn round_corners(img: &mut Image, radius: f32) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let r = radius.min(w / 2.0).min(h / 2.0);
    if r <= 0.0 {
        return;
    }
    let ri = r.ceil() as u32;
    let coverage = |px: f32, py: f32| -> u32 {
        // Distance test against the nearest corner circle, 16 samples.
        let mut inside = 0;
        for sy in 0..4 {
            for sx in 0..4 {
                let x = px + (sx as f32 + 0.5) / 4.0;
                let y = py + (sy as f32 + 0.5) / 4.0;
                let cx = x.clamp(r, w - r);
                let cy = y.clamp(r, h - r);
                let (dx, dy) = (x - cx, y - cy);
                if dx * dx + dy * dy <= r * r {
                    inside += 1;
                }
            }
        }
        inside * 255 / 16
    };
    let (iw, ih) = (img.width(), img.height());
    for y in (0..ri.min(ih)).chain(ih.saturating_sub(ri).max(ri)..ih) {
        for x in (0..ri.min(iw)).chain(iw.saturating_sub(ri).max(ri)..iw) {
            let cov = coverage(x as f32, y as f32);
            if cov == 255 {
                continue;
            }
            let i = (y as usize * iw as usize + x as usize) * 4;
            for c in &mut img.data_mut()[i..i + 4] {
                *c = mul_div255(u32::from(*c), cov) as u8;
            }
        }
    }
}

/// A new image with a solid border of `width` pixels around `img`.
pub fn with_border(img: &Image, width: u32, color: Rgba) -> Image {
    let mut out = Image::filled(img.width() + 2 * width, img.height() + 2 * width, img.order(), color);
    out.paste(img, width as i32, width as i32);
    out
}

/// Multiplies the opacity by `alpha / 255` (premultiplied: every channel scales).
pub fn scale_alpha(img: &mut Image, alpha: u8) {
    if alpha == 255 {
        return;
    }
    let k = u16::from(alpha) + 1;
    for v in img.data_mut() {
        *v = ((u16::from(*v) * k) >> 8) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Order;

    fn numbered(w: u32, h: u32) -> Image {
        let mut img = Image::new(w, h, Order::Rgba);
        for y in 0..h {
            for x in 0..w {
                img.set_pixel(x, y, Rgba::rgb(x as u8, y as u8, 0));
            }
        }
        img
    }

    #[test]
    fn rotations_and_flips() {
        let img = numbered(3, 2);
        let cw = rotate90(&img, 1);
        assert_eq!((cw.width(), cw.height()), (2, 3));
        // Top-left after a clockwise turn is the old bottom-left.
        assert_eq!(cw.pixel(0, 0), Rgba::rgb(0, 1, 0));
        assert_eq!(rotate90(&cw, 3), img);
        assert_eq!(rotate90(&rotate90(&img, 2), 2), img);
        assert_eq!(rotate90(&img, 2).pixel(0, 0), Rgba::rgb(2, 1, 0));
        let mut f = img.clone();
        flip_horizontal(&mut f);
        assert_eq!(f.pixel(0, 0), Rgba::rgb(2, 0, 0));
        let mut v = img.clone();
        flip_vertical(&mut v);
        assert_eq!(v.pixel(1, 0), Rgba::rgb(1, 1, 0));
    }

    #[test]
    fn colors() {
        let mut img = Image::filled(1, 1, Order::Bgra, Rgba::rgb(237, 28, 36));
        let mut g = img.clone();
        grayscale(&mut g);
        assert_eq!(g.pixel(0, 0), Rgba::rgb(101, 101, 101)); // (237·11 + 28·16 + 36·5) / 32
        invert(&mut img);
        assert_eq!(img.pixel(0, 0), Rgba::rgb(18, 227, 219));
    }

    #[test]
    fn corners_and_border() {
        let mut img = Image::filled(20, 20, Order::Rgba, Rgba::WHITE);
        round_corners(&mut img, 6.0);
        assert_eq!(img.pixel_raw(0, 0)[3], 0);
        assert_eq!(img.pixel_raw(10, 10)[3], 255);
        assert_eq!(img.pixel_raw(10, 0)[3], 255);
        assert!(img.pixel_raw(1, 2)[3] > 0 && img.pixel_raw(1, 2)[3] < 255);
        let b = with_border(&Image::filled(4, 4, Order::Rgba, Rgba::WHITE), 2, Rgba::rgb(255, 0, 0));
        assert_eq!((b.width(), b.height()), (8, 8));
        assert_eq!(b.pixel(0, 0), Rgba::rgb(255, 0, 0));
        assert_eq!(b.pixel(3, 3), Rgba::WHITE);
    }

    #[test]
    fn scale_alpha_scales_premultiplied_pixels() {
        let mut img = Image::filled(2, 1, Order::Bgra, Rgba::rgba(200, 100, 50, 255));
        scale_alpha(&mut img, 128);
        let px = img.pixel_raw(0, 0);
        assert_eq!(px[3], 128);
        assert!(px[0].abs_diff(25) <= 1 && px[2].abs_diff(100) <= 1, "{px:?}");
        scale_alpha(&mut img, 255);
        assert_eq!(img.pixel_raw(1, 0)[3], 128);
    }
}
