//! The image window's glow, made like the reference's (`Paster`): an opaque
//! rectangle in a (3W+1)² square, inset by W, blurred with Qt's exponential
//! blur (radius W, two passes per row and column), its inside cleared; the
//! corners of that tile are used as they are and its middle rows and
//! columns are stretched along the edges. The alpha is ~40 % at the image
//! and fades out within about half of W. The color tints it (its RGB, the
//! tile's alpha), so the glow never covers the image.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use sp_core::Rgba;
use sp_image::{Image, Order};

/// `qt_blurImage`'s coefficient for a radius.
fn alpha_coef(radius: f32) -> i64 {
    let r = radius * 0.5;
    if r <= 1e-5 {
        return 4095;
    }
    (4096.0 * (1.0 - (2.0f32 / 255.0).powf(1.0 / r))).round() as i64
}

/// One exponential-blur pass forward and back over a line of alpha values.
fn blur_line(px: &mut [u8], a: i64) {
    const APREC: u32 = 12;
    const ZPREC: u32 = 10;
    let n = px.len();
    let mut z: i64 = 0;
    let mut step = |i: usize, px: &mut [u8]| {
        let v = (i64::from(px[i]) << ZPREC) & (0xff << ZPREC);
        z += a * (v - (z >> APREC));
        px[i] = ((z & (0xff << (ZPREC + APREC))) >> (ZPREC + APREC)) as u8;
    };
    for i in 0..n {
        step(i, px);
    }
    for i in (0..n.saturating_sub(1)).rev() {
        step(i, px);
    }
}

/// The alpha tile for margin `w`: side 3w+1, the image's place cleared.
fn tile(w: usize) -> Vec<u8> {
    let n = 3 * w + 1;
    let mut img = vec![0u8; n * n];
    for y in w..2 * w + 1 {
        img[y * n + w..y * n + 2 * w + 1].fill(255);
    }
    let a = alpha_coef(w as f32);
    for row in img.chunks_exact_mut(n) {
        blur_line(row, a);
        blur_line(row, a);
    }
    let mut col = vec![0u8; n];
    for x in 0..n {
        for y in 0..n {
            col[y] = img[y * n + x];
        }
        blur_line(&mut col, a);
        blur_line(&mut col, a);
        for y in 0..n {
            img[y * n + x] = col[y];
        }
    }
    for y in w..2 * w + 1 {
        img[y * n + w..y * n + 2 * w + 1].fill(0);
    }
    img
}

fn cached_tile(w: usize) -> Arc<Vec<u8>> {
    static TILES: Mutex<Option<HashMap<usize, Arc<Vec<u8>>>>> = Mutex::new(None);
    let mut t = TILES.lock().unwrap_or_else(|e| e.into_inner());
    t.get_or_insert_with(HashMap::new).entry(w).or_insert_with(|| Arc::new(tile(w))).clone()
}

/// The glow around a `width`×`height` image with margin `w`, in `color`.
pub fn glow(width: u32, height: u32, w: u32, color: Rgba) -> Image {
    let (iw, ih, wu) = (width as usize, height as usize, w as usize);
    let (ow, oh) = (iw + 2 * wu, ih + 2 * wu);
    let mut out = Image::new(ow as u32, oh as u32, Order::Bgra);
    if w == 0 {
        return out;
    }
    let t = cached_tile(wu);
    let n = 3 * wu + 1;
    let mid = n / 2;
    // Source tile coordinate for an output coordinate along one axis.
    let map = |o: usize, len: usize| -> usize {
        if o < wu {
            o
        } else if o >= wu + len {
            2 * wu + 1 + (o - wu - len)
        } else {
            mid
        }
    };
    let px = |a: u8| -> [u8; 4] {
        let k = u32::from(a);
        let c = |v: u8| ((u32::from(v) * k + 127) / 255) as u8;
        [c(color.b), c(color.g), c(color.r), a]
    };
    let data = out.data_mut();
    for y in 0..oh {
        let ty = map(y, ih);
        let inside_y = y >= wu && y < wu + ih;
        for x in 0..ow {
            if inside_y && x >= wu && x < wu + iw {
                continue;
            }
            let a = t[ty * n + map(x, iw)];
            if a != 0 {
                let i = (y * ow + x) * 4;
                data[i..i + 4].copy_from_slice(&px(a));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_matches_the_reference() {
        // The reference's edge profile at 100 % (W = 12): 93, 52, 26, 11, 4, 1, 0.
        let g = glow(40, 30, 12, Rgba::BLACK);
        let row = 12 + 15;
        let strip: Vec<u8> = (0..7).map(|d| g.pixel_raw(11 - d, row as u32)[3]).collect();
        assert_eq!(strip, [93, 52, 26, 11, 4, 1, 0]);
        // At 175 % (W = 21) the first values are 106, 79, 57.
        let g = glow(40, 30, 21, Rgba::BLACK);
        let strip: Vec<u8> = (0..3).map(|d| g.pixel_raw(20 - d, 36)[3]).collect();
        assert_eq!(strip, [106, 79, 57]);
        // The image's place is left clear; the colour tints the glow.
        assert_eq!(g.pixel_raw(30, 30), [0, 0, 0, 0]);
        let blue = glow(40, 30, 12, Rgba::rgb(32, 128, 240));
        let p = blue.pixel_raw(11, 27);
        assert_eq!(p[3], 93);
        assert!(p[0] > p[2], "blue dominates: {p:?}");
    }
}
