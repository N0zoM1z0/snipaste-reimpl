//! Encoding and decoding.
//!
//! PNG is written with the `png` crate so the output matches the reference:
//! `pHYs` with the screen DPI, `tEXt` metadata (`Software`, `User Comment`),
//! alpha dropped for fully opaque images, and Qt's quality → zlib level
//! mapping (`level = (100 − q)·9/91`, −1 = default). Other formats go
//! through the `image` crate. JPEG has no alpha: like Qt, premultiplied
//! colors are written as they are (transparent becomes black).

use std::fmt;
use std::io::Cursor;

use crate::buffer::{Image, Order};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Bmp,
    Webp,
    Gif,
    Tiff,
    Ico,
    Tga,
}

impl Format {
    /// From a file extension (case-insensitive, without the dot).
    pub fn from_extension(ext: &str) -> Option<Self> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "png" => Format::Png,
            "jpg" | "jpeg" | "jpe" => Format::Jpeg,
            "bmp" | "dib" => Format::Bmp,
            "webp" => Format::Webp,
            "gif" => Format::Gif,
            "tif" | "tiff" => Format::Tiff,
            "ico" => Format::Ico,
            "tga" => Format::Tga,
            _ => return None,
        })
    }
}

#[derive(Debug)]
pub struct CodecError(pub String);

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CodecError {}

fn err<E: fmt::Display>(e: E) -> CodecError {
    CodecError(e.to_string())
}

/// PNG compression choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngCompression {
    /// fdeflate: very fast, decent ratio (history records, clipboard).
    Fast,
    /// zlib level 0–9.
    Level(u8),
}

impl PngCompression {
    /// The reference's `Output/image_quality` (0–100, −1 = default).
    pub fn from_quality(quality: i32) -> Self {
        if quality < 0 {
            PngCompression::Level(6)
        } else {
            PngCompression::Level(((100 - quality.min(100)) * 9 / 91) as u8)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PngOptions {
    pub compression: PngCompression,
    /// Dots per inch written to `pHYs`.
    pub dpi: Option<f64>,
    /// `tEXt` chunks.
    pub text: Vec<(String, String)>,
    /// Write RGB when every pixel is opaque.
    pub drop_opaque_alpha: bool,
}

impl Default for PngOptions {
    fn default() -> Self {
        Self { compression: PngCompression::Level(6), dpi: None, text: Vec::new(), drop_opaque_alpha: true }
    }
}

impl PngOptions {
    /// The metadata the reference writes into screenshots.
    pub fn screenshot(dpi: f64) -> Self {
        Self {
            dpi: Some(dpi),
            text: vec![("Software".into(), "Snipaste".into()), ("User Comment".into(), "Screenshot".into())],
            ..Self::default()
        }
    }
}

pub fn encode_png(img: &Image, opts: &PngOptions) -> Result<Vec<u8>, CodecError> {
    let mut out = Vec::new();
    let opaque = opts.drop_opaque_alpha && img.is_opaque();
    let rgba = img.to_straight_rgba();
    let data: Vec<u8> = if opaque { rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect() } else { rgba };
    {
        let mut enc = png::Encoder::new(&mut out, img.width(), img.height());
        enc.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
        enc.set_depth(png::BitDepth::Eight);
        match opts.compression {
            PngCompression::Fast => enc.set_compression(png::Compression::Fast),
            PngCompression::Level(0) => enc.set_deflate_compression(png::DeflateCompression::NoCompression),
            PngCompression::Level(l) => enc.set_deflate_compression(png::DeflateCompression::Level(l.min(9))),
        }
        if let Some(dpi) = opts.dpi {
            let ppm = (dpi / 0.0254).round() as u32;
            enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
        }
        for (k, v) in &opts.text {
            enc.add_text_chunk(k.clone(), v.clone()).map_err(err)?;
        }
        let mut w = enc.write_header().map_err(err)?;
        w.write_image_data(&data).map_err(err)?;
        w.finish().map_err(err)?;
    }
    Ok(out)
}

/// Encodes for a file of `format`. `quality` is the reference's
/// `Output/image_quality` (0–100, −1 = default).
pub fn encode(img: &Image, format: Format, quality: i32, png: &PngOptions) -> Result<Vec<u8>, CodecError> {
    if format == Format::Png {
        let opts = PngOptions { compression: PngCompression::from_quality(quality), ..png.clone() };
        return encode_png(img, &opts);
    }
    let (w, h) = (img.width(), img.height());
    let mut out = Cursor::new(Vec::new());
    match format {
        Format::Jpeg => {
            let mut rgb = img.data().to_vec();
            if img.order() == Order::Bgra {
                rgb.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
            }
            let rgb: Vec<u8> = rgb.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            let q = if quality < 0 { 90 } else { quality.clamp(1, 100) } as u8;
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q);
            image::ImageEncoder::write_image(enc, &rgb, w, h, image::ExtendedColorType::Rgb8).map_err(err)?;
        }
        _ => {
            let buf = image::RgbaImage::from_raw(w, h, img.to_straight_rgba()).ok_or_else(|| CodecError("size".into()))?;
            let fmt = match format {
                Format::Bmp => image::ImageFormat::Bmp,
                Format::Webp => image::ImageFormat::WebP,
                Format::Gif => image::ImageFormat::Gif,
                Format::Tiff => image::ImageFormat::Tiff,
                Format::Ico => image::ImageFormat::Ico,
                Format::Tga => image::ImageFormat::Tga,
                Format::Png | Format::Jpeg => unreachable!(),
            };
            image::DynamicImage::ImageRgba8(buf).write_to(&mut out, fmt).map_err(err)?;
        }
    }
    Ok(out.into_inner())
}

/// Decodes the first frame of any supported format into premultiplied RGBA.
pub fn decode(bytes: &[u8]) -> Result<Image, CodecError> {
    let img = image::load_from_memory(bytes).map_err(err)?.into_rgba8();
    let (w, h) = img.dimensions();
    Image::from_straight_rgba(w, h, img.into_raw()).ok_or_else(|| CodecError("size".into()))
}

/// The frames of an animated image (each a full, composited canvas) and
/// how long each is shown.
#[derive(Clone, Debug)]
pub struct Animation {
    pub frames: Vec<(Image, u32)>,
}

impl Animation {
    pub fn memory(&self) -> usize {
        self.frames.iter().map(|(f, _)| f.data().len()).sum()
    }
}

/// Decodes an animated GIF, APNG or WebP. `None` for still images, errors,
/// or when the frames would take more than `budget` bytes of memory.
/// Delays under 20 ms become 100 ms, as browsers do.
pub fn decode_animation(bytes: &[u8], budget: usize) -> Option<Animation> {
    use image::AnimationDecoder;
    let frames: Box<dyn Iterator<Item = image::ImageResult<image::Frame>>> = if bytes.starts_with(b"GIF8") {
        Box::new(image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?.into_frames())
    } else if bytes.starts_with(b"\x89PNG") {
        let d = image::codecs::png::PngDecoder::new(Cursor::new(bytes)).ok()?;
        if !d.is_apng().ok()? {
            return None;
        }
        Box::new(d.apng().ok()?.into_frames())
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let d = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
        if !d.has_animation() {
            return None;
        }
        Box::new(d.into_frames())
    } else {
        return None;
    };
    let mut out = Vec::new();
    let mut used = 0usize;
    for f in frames {
        let f = f.ok()?;
        let (n, d) = f.delay().numer_denom_ms();
        let ms = if d == 0 { 0 } else { n / d };
        let buf = f.into_buffer();
        let (w, h) = buf.dimensions();
        used += w as usize * h as usize * 4;
        if used > budget {
            return None;
        }
        let img = Image::from_straight_rgba(w, h, buf.into_raw())?.converted(Order::Bgra);
        out.push((img, if ms < 20 { 100 } else { ms }));
    }
    (out.len() > 1).then_some(Animation { frames: out })
}

/// Encodes frames as an endlessly looping GIF (256 colors per frame).
pub fn encode_animated_gif(frames: &[(Image, u32)]) -> Result<Vec<u8>, CodecError> {
    use image::codecs::gif::{GifEncoder, Repeat};
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut out, 10);
        enc.set_repeat(Repeat::Infinite).map_err(err)?;
        for (img, ms) in frames {
            let rgba = img.to_straight_rgba();
            let buf = image::RgbaImage::from_raw(img.width(), img.height(), rgba).ok_or_else(|| CodecError("size".into()))?;
            enc.encode_frame(image::Frame::from_parts(buf, 0, 0, image::Delay::from_numer_denom_ms(*ms, 1))).map_err(err)?;
        }
    }
    Ok(out)
}

/// The DPI stored in a PNG's `pHYs` chunk, if any.
pub fn png_dpi(bytes: &[u8]) -> Option<f64> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let reader = decoder.read_info().ok()?;
    let dims = reader.info().pixel_dims?;
    (dims.unit == png::Unit::Meter).then(|| f64::from(dims.xppu) * 0.0254)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sp_core::Rgba;

    fn sample() -> Image {
        let mut img = Image::new(16, 9, Order::Bgra);
        for y in 0..9 {
            for x in 0..16 {
                img.set_pixel(x, y, Rgba::rgba((x * 16) as u8, (y * 28) as u8, 77, if x < 8 { 255 } else { 128 }));
            }
        }
        img
    }

    #[test]
    fn png_round_trip_with_metadata() {
        let img = sample();
        let bytes = encode_png(&img, &PngOptions::screenshot(168.0)).unwrap();
        assert!((png_dpi(&bytes).unwrap() - 168.0).abs() < 0.05);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Software\0Snipaste") && text.contains("User Comment\0Screenshot"));
        let back = decode(&bytes).unwrap();
        for y in 0..9 {
            for x in 0..16 {
                assert_eq!(back.pixel(x, y), img.pixel(x, y), "{x},{y}");
            }
        }
    }

    #[test]
    fn opaque_images_lose_alpha() {
        let img = Image::filled(4, 4, Order::Rgba, Rgba::rgb(1, 2, 3));
        let bytes = encode_png(&img, &PngOptions { compression: PngCompression::Fast, ..Default::default() }).unwrap();
        // IHDR color type at byte 25: 2 = RGB.
        assert_eq!(bytes[25], 2);
        assert_eq!(decode(&bytes).unwrap().pixel(3, 3), Rgba::rgb(1, 2, 3));
    }

    #[test]
    fn quality_mapping_and_other_formats() {
        assert_eq!(PngCompression::from_quality(100), PngCompression::Level(0));
        assert_eq!(PngCompression::from_quality(0), PngCompression::Level(9));
        assert_eq!(PngCompression::from_quality(-1), PngCompression::Level(6));
        let img = sample();
        for f in [Format::Jpeg, Format::Bmp, Format::Webp, Format::Tiff, Format::Gif] {
            let bytes = encode(&img, f, 90, &PngOptions::default()).unwrap();
            let back = decode(&bytes).unwrap();
            assert_eq!((back.width(), back.height()), (16, 9), "{f:?}");
        }
        assert_eq!(Format::from_extension("JPG"), Some(Format::Jpeg));
        assert_eq!(Format::from_extension("xyz"), None);
    }

    #[test]
    fn animated_gif_frames_and_delays() {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame, RgbaImage};
        let mut gif = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for (i, ms) in [(0u8, 50u32), (1, 10), (2, 200)] {
                let mut img = RgbaImage::new(8, 6);
                for p in img.pixels_mut() {
                    *p = image::Rgba([i * 100, 50, 200 - i * 60, 255]);
                }
                enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms, 1))).unwrap();
            }
        }
        let a = decode_animation(&gif, 1 << 20).expect("animated");
        assert_eq!(a.frames.len(), 3);
        let delays: Vec<u32> = a.frames.iter().map(|(_, d)| *d).collect();
        assert_eq!(delays, [50, 100, 200], "10 ms is shown as 100 ms");
        assert_eq!((a.frames[1].0.width(), a.frames[1].0.height()), (8, 6));
        let c = a.frames[2].0.pixel(3, 3);
        assert!(c.r.abs_diff(200) <= 8 && c.b.abs_diff(80) <= 8, "{c:?}");
        assert_eq!(a.memory(), 3 * 8 * 6 * 4);
        // Over the budget: not animated (shown as a still image instead).
        assert!(decode_animation(&gif, 300).is_none());
        // A still PNG is not an animation.
        let png = encode_png(&sample(), &Default::default()).unwrap();
        assert!(decode_animation(&png, 1 << 20).is_none());
        // Our own encoder round-trips.
        let again = encode_animated_gif(&a.frames).unwrap();
        let b = decode_animation(&again, 1 << 20).unwrap();
        assert_eq!(b.frames.len(), 3);
        assert_eq!(b.frames[2].1, 200);
    }
}
