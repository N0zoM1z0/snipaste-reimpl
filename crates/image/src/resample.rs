//! Resizing: nearest neighbour (pixel-exact zoom with smoothing off),
//! bilinear (zoom with smoothing) and area averaging (downscaling, thumbnails).
//! Bilinear and area are separable with 14-bit fixed-point weights; when
//! shrinking, the bilinear kernel widens with the scale so it never aliases.

use crate::buffer::Image;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Bilinear,
    Area,
}

const SHIFT: u32 = 14;
const ONE: i32 = 1 << SHIFT;

struct Contrib {
    start: usize,
    weights: Vec<i32>,
}

fn contributions(src: usize, dst: usize, filter: Filter) -> Vec<Contrib> {
    let scale = src as f64 / dst as f64;
    let support_scale = scale.max(1.0);
    let (radius, kernel): (f64, fn(f64) -> f64) = match filter {
        Filter::Bilinear => (1.0, |x| (1.0 - x.abs()).max(0.0)),
        _ => (0.5, |x| if x.abs() <= 0.5 { 1.0 } else { 0.0 }),
    };
    (0..dst)
        .map(|i| {
            let center = (i as f64 + 0.5) * scale;
            let reach = radius * support_scale;
            let lo = ((center - reach).floor().max(0.0)) as usize;
            let hi = ((center + reach).ceil() as usize).min(src);
            let mut w: Vec<f64> = (lo..hi)
                .map(|s| {
                    let x = (s as f64 + 0.5 - center) / support_scale;
                    if filter == Filter::Area {
                        // Exact overlap of [s, s+1) with the output pixel's footprint.
                        let a = (center - scale.max(1.0) / 2.0).max(s as f64);
                        let b = (center + scale.max(1.0) / 2.0).min(s as f64 + 1.0);
                        (b - a).max(0.0)
                    } else {
                        kernel(x)
                    }
                })
                .collect();
            let sum: f64 = w.iter().sum();
            if sum <= 0.0 {
                let nearest = (center as usize).min(src - 1);
                return Contrib { start: nearest, weights: vec![ONE] };
            }
            w.iter_mut().for_each(|v| *v /= sum);
            let mut fixed: Vec<i32> = w.iter().map(|v| (v * f64::from(ONE)).round() as i32).collect();
            // Make the weights sum exactly to ONE (put the error on the largest).
            let err = ONE - fixed.iter().sum::<i32>();
            if let Some(m) = (0..fixed.len()).max_by_key(|&k| fixed[k]) {
                fixed[m] += err;
            }
            // Drop zero weights at both ends (a bilinear window often has one).
            let first = fixed.iter().position(|&w| w != 0).unwrap_or(0);
            let last = fixed.iter().rposition(|&w| w != 0).unwrap_or(0);
            Contrib { start: lo + first, weights: fixed[first..=last].to_vec() }
        })
        .collect()
}

/// A 14-bit weight as an 8-bit one (0–256).
#[inline]
fn to_w8(w: i32) -> u16 {
    ((w + (1 << 5)) >> 6).clamp(0, 256) as u16
}

#[inline]
fn clamp8(v: i32) -> u8 {
    ((v + (ONE >> 1)) >> SHIFT).clamp(0, 255) as u8
}

pub fn resize(src: &Image, width: u32, height: u32, filter: Filter) -> Image {
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    let (dw, dh) = (width as usize, height as usize);
    if dw == 0 || dh == 0 || sw == 0 || sh == 0 {
        return Image::new(width, height, src.order());
    }
    if dw == sw && dh == sh {
        return src.clone();
    }
    if filter == Filter::Nearest {
        let mut out = Image::new(width, height, src.order());
        let xs: Vec<usize> = (0..dw).map(|x| ((x * 2 + 1) * sw / (dw * 2)).min(sw - 1)).collect();
        for y in 0..dh {
            let sy = ((y * 2 + 1) * sh / (dh * 2)).min(sh - 1);
            let srow = src.row(sy as u32);
            let drow = out.row_mut(y as u32);
            for (x, &sx) in xs.iter().enumerate() {
                drow[x * 4..x * 4 + 4].copy_from_slice(&srow[sx * 4..sx * 4 + 4]);
            }
        }
        return out;
    }
    // Horizontal pass: sw×sh → dw×sh, with flat weight tables.
    let hc = contributions(sw, dw, filter);
    let taps = hc.iter().map(|c| c.weights.len()).max().unwrap_or(1);
    let mut starts = Vec::with_capacity(dw);
    let mut weights = vec![0i32; dw * taps];
    for (x, c) in hc.iter().enumerate() {
        // Pad to `taps` with zero weights, shifting the start left at the right edge.
        let start = c.start.min(sw - taps.min(sw));
        starts.push(start);
        for (k, &w) in c.weights.iter().enumerate() {
            weights[x * taps + (c.start - start) + k] = w;
        }
    }
    let taps = taps.min(sw);
    let mut mid = vec![0u8; dw * sh * 4];
    for y in 0..sh {
        let srow = src.row(y as u32);
        let mrow = &mut mid[y * dw * 4..(y + 1) * dw * 4];
        if taps == 2 {
            // Upscaling (and mild downscaling): two taps per pixel.
            for ((o, &start), wts) in mrow.chunks_exact_mut(4).zip(&starts).zip(weights.chunks_exact(2)) {
                let p: &[u8; 8] = srow[start * 4..start * 4 + 8].try_into().unwrap();
                let w1 = to_w8(wts[1]);
                let w0 = 256 - w1;
                for ch in 0..4 {
                    o[ch] = ((u16::from(p[ch]) * w0 + u16::from(p[ch + 4]) * w1 + 128) >> 8) as u8;
                }
            }
            continue;
        }
        for ((o, &start), wts) in mrow.chunks_exact_mut(4).zip(&starts).zip(weights.chunks_exact(taps.max(1))) {
            let mut acc = [0i32; 4];
            let pixels = &srow[start * 4..(start + taps) * 4];
            for (p, &w) in pixels.chunks_exact(4).zip(wts) {
                for ch in 0..4 {
                    acc[ch] += i32::from(p[ch]) * w;
                }
            }
            for ch in 0..4 {
                o[ch] = clamp8(acc[ch]);
            }
        }
    }
    // Vertical pass, whole rows at a time.
    let vc = contributions(sh, dh, filter);
    let mut out = Image::new(width, height, src.order());
    let stride = dw * 4;
    let mut acc = vec![0i32; stride];
    for (y, c) in vc.iter().enumerate() {
        let orow = out.row_mut(y as u32);
        if let [_, w1] = c.weights[..] {
            let w1 = to_w8(w1);
            let w0 = 256 - w1;
            let r0 = &mid[c.start * stride..(c.start + 1) * stride];
            let r1 = &mid[(c.start + 1) * stride..(c.start + 2) * stride];
            for ((o, &a), &b) in orow.iter_mut().zip(r0).zip(r1) {
                *o = ((u16::from(a) * w0 + u16::from(b) * w1 + 128) >> 8) as u8;
            }
            continue;
        }
        if let [w0] = c.weights[..] {
            let r0 = &mid[c.start * stride..(c.start + 1) * stride];
            for (o, &a) in orow.iter_mut().zip(r0) {
                *o = clamp8(i32::from(a) * w0);
            }
            continue;
        }
        acc.iter_mut().for_each(|a| *a = 0);
        for (k, &w) in c.weights.iter().enumerate() {
            let mrow = &mid[(c.start + k) * stride..(c.start + k + 1) * stride];
            for (a, &v) in acc.iter_mut().zip(mrow) {
                *a += i32::from(v) * w;
            }
        }
        for (o, &a) in orow.iter_mut().zip(&acc) {
            *o = clamp8(a);
        }
    }
    // All kernels have non-negative weights, so color ≤ alpha still holds.
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Order;
    use sp_core::Rgba;

    #[test]
    fn flat_images_stay_flat() {
        let img = Image::filled(37, 23, Order::Rgba, Rgba::rgba(200, 100, 50, 255));
        for f in [Filter::Nearest, Filter::Bilinear, Filter::Area] {
            for (w, h) in [(74, 46), (10, 7), (37, 5), (1, 1)] {
                let r = resize(&img, w, h, f);
                assert!(r.data().chunks_exact(4).all(|p| p == [200, 100, 50, 255]), "{f:?} {w}x{h}");
            }
        }
    }

    #[test]
    fn nearest_doubles_pixels_and_area_averages() {
        let mut img = Image::new(2, 1, Order::Rgba);
        img.set_pixel(0, 0, Rgba::rgb(0, 0, 0));
        img.set_pixel(1, 0, Rgba::rgb(255, 255, 255));
        let n = resize(&img, 4, 1, Filter::Nearest);
        assert_eq!([n.pixel(0, 0).r, n.pixel(1, 0).r, n.pixel(2, 0).r, n.pixel(3, 0).r], [0, 0, 255, 255]);
        let a = resize(&img, 1, 1, Filter::Area);
        assert_eq!(a.pixel(0, 0).r, 128);
        let b = resize(&img, 1, 1, Filter::Bilinear);
        assert_eq!(b.pixel(0, 0).r, 128);
    }
}
