//! Single-threaded timings of the image operations on a screen-sized image.
//!
//! Usage: cargo run --release -p sp-image --example bench [-- WIDTH HEIGHT]

use std::time::Instant;

use sp_core::{Rect, Rgba};
use sp_image::codec::{PngCompression, PngOptions, encode_png};
use sp_image::effects::{blurred, box_shadow, mosaicked, sigma_for_radius};
use sp_image::resample::{Filter, resize};
use sp_image::{Image, Order};

fn screen_like(w: u32, h: u32) -> Image {
    // Flat panels, text-like high-frequency stripes and a gradient.
    let mut img = Image::new(w, h, Order::Bgra);
    let mut seed = 12345u32;
    for y in 0..h {
        for x in 0..w {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let c = if (y / 40) % 3 == 0 && (x / 3) % 2 == 0 && (seed >> 16) % 4 == 0 {
                Rgba::rgb(20, 20, 20)
            } else if x < w / 4 {
                Rgba::rgb(240, 240, 240)
            } else {
                Rgba::rgb((x * 255 / w) as u8, (y * 255 / h) as u8, 180)
            };
            img.set_pixel(x, y, c);
        }
    }
    img
}

fn time<T>(label: &str, runs: u32, mut f: impl FnMut() -> T) -> T {
    let mut best = f64::MAX;
    let mut out = None;
    for _ in 0..runs {
        let t = Instant::now();
        out = Some(f());
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!("{label:<44} {best:8.2} ms");
    out.unwrap()
}

fn main() {
    let args: Vec<u32> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let (w, h) = (args.first().copied().unwrap_or(2560), args.get(1).copied().unwrap_or(1440));
    let img = screen_like(w, h);
    let all = img.bounds();
    println!("{w}x{h}, best of 5, one thread");
    for radius in [10.0f32, 30.0, 100.0] {
        time(&format!("blur full image, radius {radius}"), 5, || blurred(&img, all, sigma_for_radius(radius)));
    }
    time("blur 400x300 region, radius 30", 5, || blurred(&img, Rect::new(500, 400, 400, 300), sigma_for_radius(30.0)));
    for tile in [8u32, 20] {
        time(&format!("mosaic full image, tile {tile}"), 5, || mosaicked(&img, all, tile));
    }
    time("shadow 1280x720, spread 20", 5, || box_shadow(1280, 720, 20, Rgba::rgba(0, 0, 0, 160), Order::Bgra));
    time("resize to 50% (area)", 5, || resize(&img, w / 2, h / 2, Filter::Area));
    time("resize to 150% (bilinear)", 3, || resize(&img, w * 3 / 2, h * 3 / 2, Filter::Bilinear));
    let fast = time("png encode (fast, history)", 3, || {
        encode_png(&img, &PngOptions { compression: PngCompression::Fast, ..Default::default() }).unwrap()
    });
    let level6 = time("png encode (zlib 6, default save)", 3, || encode_png(&img, &PngOptions::default()).unwrap());
    println!("png sizes: fast {} KiB, zlib-6 {} KiB", fast.len() / 1024, level6.len() / 1024);
}
