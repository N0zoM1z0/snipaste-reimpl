//! Blur, mosaic and shadows.
//!
//! - Gaussian blur: the reference uses a true Gaussian with
//!   `σ = clamp(radius / 2.2, 0.02, 100)` in two OpenGL passes (cost ∝ radius).
//!   Here three box filters per axis approximate the same Gaussian; each
//!   pass is a running sum, so the cost per pixel is independent of σ.
//! - Mosaic: tiles on a grid anchored at the image origin (stable while a
//!   brush extends the area), each filled with the average of its pixels.
//! - Shadows: the shadow of a box is separable, so it is computed
//!   analytically from two 1-D error-function profiles.

use sp_core::{Rect, Rgba};

use crate::buffer::{Image, Order, premultiply};

/// The standard deviation the reference uses for a blur radius.
pub fn sigma_for_radius(radius: f32) -> f32 {
    (radius / 2.2).clamp(0.02, 100.0)
}

/// Radii of three box filters whose cascade approximates a Gaussian of σ.
fn box_radii(sigma: f32) -> [usize; 3] {
    let s2 = f64::from(sigma) * f64::from(sigma);
    let n = 3.0;
    let ideal = (12.0 * s2 / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i64;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wl = wl.max(1);
    let wu = wl + 2;
    let wlf = wl as f64;
    let m = ((12.0 * s2 - n * wlf * wlf - 4.0 * n * wlf - 3.0 * n) / (-4.0 * wlf - 4.0)).round() as i64;
    let mut out = [0usize; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let w = if (i as i64) < m { wl } else { wu };
        *o = ((w - 1) / 2) as usize;
    }
    out
}

/// Total reach of the blur kernel in pixels (how far outside a region it reads).
pub fn blur_reach(sigma: f32) -> i32 {
    box_radii(sigma).iter().sum::<usize>() as i32
}

/// Gaussian-blurs `region` of `img` in place. Pixels within reach outside the
/// region are read (clamped at the image edges) but not modified.
pub fn blur_region(img: &mut Image, region: Rect, sigma: f32) {
    let Some(region) = region.intersect(img.bounds()) else { return };
    let layer = blurred(img, region, sigma);
    img.paste(&layer, region.x, region.y);
}

/// A blurred copy of `region` (the effect layer of a blur annotation).
///
/// Wide blurs (σ ≥ 4) are computed on a 2×, 4× or 8× area-downsampled copy
/// (σ/f stays ≥ 2) and upsampled bilinearly: the result is smooth either
/// way and the cost drops by f².
pub fn blurred(img: &Image, region: Rect, sigma: f32) -> Image {
    blurred_with_origin(img, region, sigma, (0, 0))
}

fn downsample_factor(sigma: f32) -> u32 {
    [8u32, 4, 2].into_iter().find(|&f| sigma / f as f32 >= 2.0).unwrap_or(1)
}

/// How far outside a region [`blurred`] may read (kernel reach plus the
/// alignment of the downsampling grid).
pub fn blur_footprint(sigma: f32) -> i32 {
    blur_reach(sigma) + 2 * downsample_factor(sigma) as i32 + 1
}

/// Like [`blurred`] with the downsampling grid anchored at `origin` (for a
/// crop of a larger image, so partial renders equal full ones).
pub fn blurred_with_origin(img: &Image, region: Rect, sigma: f32, origin: (i32, i32)) -> Image {
    let Some(region) = region.intersect(img.bounds()) else {
        return Image::new(0, 0, img.order());
    };
    let factor = downsample_factor(sigma);
    if factor > 1 && region.width >= 4 * factor as i32 && region.height >= 4 * factor as i32 {
        return blurred_downsampled(img, region, sigma, factor, origin);
    }
    blurred_direct(img, region, sigma)
}

fn blurred_downsampled(img: &Image, region: Rect, sigma: f32, f: u32, origin: (i32, i32)) -> Image {
    use crate::resample::{Filter, resize};
    let reach = blur_reach(sigma);
    // Window aligned to the factor (in absolute coordinates) so the small
    // image maps exactly onto it.
    let fi = f as i32;
    let win = region.inflate(reach).intersect(img.bounds()).unwrap();
    let (ox, oy) = (origin.0.rem_euclid(fi), origin.1.rem_euclid(fi));
    let x0 = win.x - (win.x - ox).rem_euclid(fi);
    let y0 = win.y - (win.y - oy).rem_euclid(fi);
    let x1 = x0 + (win.right() - x0 + fi - 1) / fi * fi;
    let y1 = y0 + (win.bottom() - y0 + fi - 1) / fi * fi;
    let window = Rect::new(x0, y0, x1 - x0, y1 - y0);
    let src = crop_clamped(img, window);
    let small = downsample_box(&src, f);
    let small_blurred = blurred_direct(&small, small.bounds(), sigma / f as f32);
    let big = resize(&small_blurred, window.width as u32, window.height as u32, Filter::Bilinear);
    big.crop(Rect::new(region.x - window.x, region.y - window.y, region.width, region.height))
}

/// Crop that extends past the image by repeating edge pixels.
fn crop_clamped(img: &Image, r: Rect) -> Image {
    let mut out = Image::new(r.width as u32, r.height as u32, img.order());
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    // Columns inside the image are copied in one piece; the rest repeat the edge.
    let inner_x0 = r.x.clamp(0, iw);
    let inner_x1 = r.right().clamp(0, iw);
    for y in 0..r.height {
        let srow = img.row((r.y + y).clamp(0, ih - 1) as u32);
        let drow = out.row_mut(y as u32);
        if inner_x1 > inner_x0 {
            let d0 = (inner_x0 - r.x) as usize * 4;
            let n = (inner_x1 - inner_x0) as usize * 4;
            drow[d0..d0 + n].copy_from_slice(&srow[inner_x0 as usize * 4..inner_x0 as usize * 4 + n]);
        }
        for x in (0..r.width).filter(|&x| r.x + x < inner_x0 || r.x + x >= inner_x1) {
            let sx = (r.x + x).clamp(0, iw - 1) as usize;
            drow[x as usize * 4..x as usize * 4 + 4].copy_from_slice(&srow[sx * 4..sx * 4 + 4]);
        }
    }
    out
}

/// Exact f×f block averages (dimensions must be multiples of f).
fn downsample_box(img: &Image, f: u32) -> Image {
    let (w, h) = (img.width() / f, img.height() / f);
    let mut out = Image::new(w, h, img.order());
    let n = f * f;
    let mut acc = vec![0u32; w as usize * 4];
    for oy in 0..h {
        acc.iter_mut().for_each(|a| *a = 0);
        for dy in 0..f {
            let row = img.row(oy * f + dy);
            for (ox, a) in acc.chunks_exact_mut(4).enumerate() {
                for p in row[ox * f as usize * 4..(ox + 1) * f as usize * 4].chunks_exact(4) {
                    for c in 0..4 {
                        a[c] += u32::from(p[c]);
                    }
                }
            }
        }
        for (o, &a) in out.row_mut(oy).iter_mut().zip(&acc) {
            *o = ((a + n / 2) / n) as u8;
        }
    }
    out
}

fn blurred_direct(img: &Image, region: Rect, sigma: f32) -> Image {
    let radii = box_radii(sigma);
    if radii.iter().all(|&r| r == 0) {
        return img.crop(region);
    }
    let window = region.inflate(radii.iter().sum::<usize>() as i32).intersect(img.bounds()).unwrap();
    let (w, h) = (window.width as usize, window.height as usize);
    let mut a = img.crop(window).into_raw();
    let mut b = vec![0u8; a.len()];
    for &r in &radii {
        box_rows(&a, &mut b, w, h, r);
        std::mem::swap(&mut a, &mut b);
    }
    for &r in &radii {
        box_cols(&a, &mut b, w, h, r);
        std::mem::swap(&mut a, &mut b);
    }
    let blurred_window = Image::from_raw(w as u32, h as u32, img.order(), a).unwrap();
    blurred_window.crop(Rect::new(region.x - window.x, region.y - window.y, region.width, region.height))
}

#[inline]
fn reciprocal(d: usize) -> u32 {
    ((65536 + d / 2) / d) as u32
}

/// Horizontal box filter of radius `r` (edges clamped). The interior of
/// each row runs without clamping so the per-pixel work vectorizes.
fn box_rows(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    if r == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let inv = reciprocal(2 * r + 1);
    let last = w - 1;
    let px = |s: &[u8], x: usize| -> [u32; 4] {
        let p = &s[x * 4..x * 4 + 4];
        [u32::from(p[0]), u32::from(p[1]), u32::from(p[2]), u32::from(p[3])]
    };
    #[inline(always)]
    fn out(d: &mut [u8], acc: [u32; 4], inv: u32) {
        for c in 0..4 {
            d[c] = ((acc[c] * inv + 32768) >> 16) as u8;
        }
    }
    for (s, d) in src.chunks_exact(w * 4).zip(dst.chunks_exact_mut(w * 4)).take(h) {
        let mut acc = [0u32; 4];
        for k in 0..=2 * r {
            let p = px(s, k.saturating_sub(r).min(last));
            for c in 0..4 {
                acc[c] += p[c];
            }
        }
        // Left edge (subtracting clamped pixel 0) and right edge (adding the
        // clamped last pixel) are handled separately from the interior.
        let interior_start = r.min(w);
        let interior_end = w.saturating_sub(r + 1).max(interior_start);
        let mut x = 0;
        while x < w {
            out(&mut d[x * 4..x * 4 + 4], acc, inv);
            if x == interior_start && x < interior_end {
                // x - r >= 0 and x + r + 1 <= last for every x in the run.
                let n = interior_end - x;
                let add = &s[(x + r + 1) * 4..(x + r + 1 + n) * 4];
                let sub = &s[(x - r) * 4..(x - r + n) * 4];
                let dd = &mut d[(x + 1) * 4..(x + 1 + n) * 4];
                for ((a, m), o) in add.chunks_exact(4).zip(sub.chunks_exact(4)).zip(dd.chunks_exact_mut(4)) {
                    for c in 0..4 {
                        acc[c] = acc[c] + u32::from(a[c]) - u32::from(m[c]);
                        o[c] = ((acc[c] * inv + 32768) >> 16) as u8;
                    }
                }
                x += n + 1;
                if x >= w {
                    break;
                }
                // `acc` now belongs to pixel x - 1; advance it to x below.
                let p_add = px(s, (x + r).min(last));
                let p_sub = px(s, (x - 1).saturating_sub(r));
                for c in 0..4 {
                    acc[c] = acc[c] + p_add[c] - p_sub[c];
                }
                continue;
            }
            let p_add = px(s, (x + r + 1).min(last));
            let p_sub = px(s, x.saturating_sub(r));
            for c in 0..4 {
                acc[c] = acc[c] + p_add[c] - p_sub[c];
            }
            x += 1;
        }
    }
}

/// Vertical box filter of radius `r` (edges clamped), whole rows at a time.
fn box_cols(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    if r == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let inv = reciprocal(2 * r + 1);
    let stride = w * 4;
    let last = h - 1;
    let mut acc = vec![0u32; stride];
    for k in 0..=2 * r {
        let y = k.saturating_sub(r).min(last);
        for (a, &v) in acc.iter_mut().zip(&src[y * stride..(y + 1) * stride]) {
            *a += u32::from(v);
        }
    }
    for y in 0..h {
        for (o, &a) in dst[y * stride..(y + 1) * stride].iter_mut().zip(&acc) {
            *o = ((a * inv + 32768) >> 16) as u8;
        }
        let add = &src[(y + r + 1).min(last) * stride..][..stride];
        let sub = &src[y.saturating_sub(r) * stride..][..stride];
        for ((a, &p), &m) in acc.iter_mut().zip(add).zip(sub) {
            *a = *a + u32::from(p) - u32::from(m);
        }
    }
}

/// Mosaics `region` of `img` in place with square tiles of `tile` pixels.
pub fn mosaic_region(img: &mut Image, region: Rect, tile: u32) {
    let Some(region) = region.intersect(img.bounds()) else { return };
    let layer = mosaicked(img, region, tile);
    img.paste(&layer, region.x, region.y);
}

/// A mosaicked copy of `region`: tiles aligned to the image's grid, each the
/// average of the whole tile (clipped to the image only).
pub fn mosaicked(img: &Image, region: Rect, tile: u32) -> Image {
    mosaicked_with_origin(img, region, tile, (0, 0))
}

/// Like [`mosaicked`], with tile boundaries at `origin + k·tile` (used when
/// `img` is a crop of a larger image whose grid must be kept).
pub fn mosaicked_with_origin(img: &Image, region: Rect, tile: u32, origin: (i32, i32)) -> Image {
    let Some(region) = region.intersect(img.bounds()) else {
        return Image::new(0, 0, img.order());
    };
    let t = tile.max(1) as i32;
    let (ox, oy) = (origin.0.rem_euclid(t), origin.1.rem_euclid(t));
    let mut out = Image::new(region.width as u32, region.height as u32, img.order());
    let bounds = img.bounds();
    let ty0 = (region.y - oy).div_euclid(t);
    let ty1 = (region.bottom() - 1 - oy).div_euclid(t);
    let tx0 = (region.x - ox).div_euclid(t);
    let tx1 = (region.right() - 1 - ox).div_euclid(t);
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let Some(cell) = Rect::new(ox + tx * t, oy + ty * t, t, t).intersect(bounds) else { continue };
            let mut sum = [0u32; 4];
            for y in cell.y..cell.bottom() {
                let row = &img.row(y as u32)[cell.x as usize * 4..cell.right() as usize * 4];
                for px in row.chunks_exact(4) {
                    for c in 0..4 {
                        sum[c] += u32::from(px[c]);
                    }
                }
            }
            let n = (cell.width * cell.height) as u32;
            let avg: [u8; 4] = std::array::from_fn(|c| ((sum[c] + n / 2) / n) as u8);
            let Some(fill) = cell.intersect(region) else { continue };
            for y in fill.y..fill.bottom() {
                let row = out.row_mut((y - region.y) as u32);
                for x in fill.x..fill.right() {
                    let i = (x - region.x) as usize * 4;
                    row[i..i + 4].copy_from_slice(&avg);
                }
            }
        }
    }
    out
}

/// Abramowitz & Stegun 7.1.26 (|error| < 1.5e-7).
fn erf(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t + 0.254_829_592) * t * (-x * x).exp();
    sign * y
}

/// Coverage profile of the segment `[a, b)` blurred by σ, sampled at pixel centres.
fn profile(len: usize, a: f64, b: f64, sigma: f64) -> Vec<f32> {
    let k = 1.0 / (sigma * std::f64::consts::SQRT_2);
    (0..len)
        .map(|i| {
            let x = i as f64 + 0.5;
            (0.5 * (erf((x - a) * k) - erf((x - b) * k))) as f32
        })
        .collect()
}

/// The soft shadow of a `width`×`height` box, extending `spread` pixels on
/// every side (the returned image is `width + 2·spread` × `height + 2·spread`).
pub fn box_shadow(width: u32, height: u32, spread: u32, color: Rgba, order: Order) -> Image {
    let (s, w, h) = (spread as usize, width as usize, height as usize);
    let (tw, th) = (w + 2 * s, h + 2 * s);
    let mut out = Image::new(tw as u32, th as u32, order);
    if spread == 0 {
        out = Image::filled(width, height, order, color);
        return out;
    }
    let sigma = (f64::from(spread) / 3.0).max(0.5);
    let fx = profile(tw, s as f64, (s + w) as f64, sigma);
    let fy = profile(th, s as f64, (s + h) as f64, sigma);
    let base = premultiply(Rgba::rgb(color.r, color.g, color.b), order);
    let alpha = f32::from(color.a);
    for (y, &vy) in fy.iter().enumerate() {
        let row = out.row_mut(y as u32);
        for (x, &vx) in fx.iter().enumerate() {
            let a = (alpha * vx * vy + 0.5) as u32;
            if a == 0 {
                continue;
            }
            let i = x * 4;
            for c in 0..3 {
                row[i + c] = crate::buffer::mul_div255(u32::from(base[c]), a) as u8;
            }
            row[i + 3] = a as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(w: u32, h: u32) -> Image {
        let mut img = Image::new(w, h, Order::Rgba);
        for y in 0..h {
            for x in 0..w {
                let v = if (x / 4 + y / 4) % 2 == 0 { 255 } else { 0 };
                img.set_pixel(x, y, Rgba::rgb(v, v, v));
            }
        }
        img
    }

    #[test]
    fn box_radii_match_sigma() {
        // Variance of the cascade ≈ σ²: Σ ((2r+1)² - 1) / 12.
        for sigma in [1.0f32, 2.0, 4.5, 10.0, 45.0] {
            let v: f64 = box_radii(sigma).iter().map(|&r| (((2 * r + 1) * (2 * r + 1)) as f64 - 1.0) / 12.0).sum();
            let rel = (v.sqrt() - f64::from(sigma)).abs() / f64::from(sigma);
            assert!(rel < 0.2, "sigma {sigma}: got {}", v.sqrt());
        }
        assert_eq!(box_radii(0.02), [0, 0, 0]);
    }

    #[test]
    fn blur_keeps_flat_areas_and_mean() {
        let mut img = Image::filled(40, 30, Order::Bgra, Rgba::rgb(10, 200, 30));
        let all = img.bounds();
        blur_region(&mut img, all, 5.0);
        assert!(img.data().chunks_exact(4).all(|p| p == [30, 200, 10, 255]));
        let src = checker(64, 64);
        let mut img = src.clone();
        let all = img.bounds();
        blur_region(&mut img, all, 3.0);
        let mean = |i: &Image| i.data().chunks_exact(4).map(|p| u64::from(p[0])).sum::<u64>() / 4096;
        assert!((mean(&img) as i64 - mean(&src) as i64).abs() <= 2);
        // Interior of a 4px checker blurred with σ=3 is close to mid gray.
        let p = img.pixel(32, 32);
        assert!((100..=155).contains(&p.r), "{p:?}");
    }

    #[test]
    fn blur_only_touches_the_region() {
        let src = checker(64, 64);
        let mut img = src.clone();
        let r = Rect::new(10, 12, 20, 16);
        blur_region(&mut img, r, 4.0);
        for y in 0..64 {
            for x in 0..64 {
                if !r.contains(sp_core::Point::new(x, y)) {
                    assert_eq!(img.pixel_raw(x as u32, y as u32), src.pixel_raw(x as u32, y as u32));
                }
            }
        }
        assert_ne!(img.pixel_raw(20, 20), src.pixel_raw(20, 20));
    }

    #[test]
    fn mosaic_tiles_follow_the_image_grid() {
        let mut img = Image::new(10, 10, Order::Rgba);
        for y in 0..10 {
            for x in 0..10 {
                img.set_pixel(x, y, Rgba::rgb((x * 20) as u8, (y * 20) as u8, 0));
            }
        }
        let layer = mosaicked(&img, Rect::new(3, 3, 5, 5), 4);
        // Pixel (3,3) belongs to tile (0..4, 0..4): average x = 1.5 → 30, y → 30.
        assert_eq!(layer.pixel(0, 0), Rgba::rgb(30, 30, 0));
        // Pixel (4,4) belongs to tile (4..8, 4..8): average 5.5 → 110.
        assert_eq!(layer.pixel(1, 1), Rgba::rgb(110, 110, 0));
        assert_eq!(layer.pixel(0, 1), Rgba::rgb(30, 110, 0));
        // Edge tiles are clipped to the image: tile 8..12 covers 8..10.
        let full = mosaicked(&img, img.bounds(), 4);
        assert_eq!(full.pixel(9, 9), Rgba::rgb(170, 170, 0));
    }

    #[test]
    fn shadow_profile() {
        let s = box_shadow(40, 30, 9, Rgba::rgba(0, 0, 0, 200), Order::Rgba);
        assert_eq!((s.width(), s.height()), (58, 48));
        // Deep inside: full alpha; far corner: almost nothing; symmetric; ~half at the edge.
        assert_eq!(s.pixel_raw(29, 24)[3], 200);
        assert!(s.pixel_raw(0, 0)[3] <= 1);
        assert_eq!(s.pixel_raw(2, 24)[3], s.pixel_raw(55, 24)[3]);
        assert!((100..130).contains(&s.pixel_raw(9, 24)[3]), "{}", s.pixel_raw(9, 24)[3]);
        // A small box blurred by the same σ never reaches full alpha.
        assert!(box_shadow(20, 10, 9, Rgba::rgba(0, 0, 0, 200), Order::Rgba).pixel_raw(19, 14)[3] < 200);
    }
}
