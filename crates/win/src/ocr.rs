//! Windows OCR (Windows.Media.Ocr) with the user's profile languages.
//! Call from an MTA thread (WinRT async `get()` blocks).

use sp_image::resample::{Filter, resize};
use sp_image::{Image, Order};
use sp_ocr::{OcrEngine, OcrResult};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine as WinOcrEngine;
use windows::Storage::Streams::DataWriter;

pub struct WindowsOcr;

fn err(e: windows::core::Error) -> String {
    e.message().to_string()
}

impl OcrEngine for WindowsOcr {
    fn recognize(&self, img: &Image) -> Result<OcrResult, String> {
        let max = WinOcrEngine::MaxImageDimension().unwrap_or(10_000);
        let mut img = img.clone().converted(Order::Bgra);
        // Small text is recognized better at a larger scale; huge images must shrink.
        let longest = img.width().max(img.height());
        let factor = if img.height() < 60 { 2.0 } else if longest > max { max as f32 / longest as f32 } else { 1.0 };
        if factor != 1.0 {
            let f = if factor > 1.0 { Filter::Bilinear } else { Filter::Area };
            img = resize(&img, (img.width() as f32 * factor) as u32, (img.height() as f32 * factor) as u32, f);
        }
        let writer = DataWriter::new().map_err(err)?;
        writer.WriteBytes(img.data()).map_err(err)?;
        let buffer = writer.DetachBuffer().map_err(err)?;
        let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, img.width() as i32, img.height() as i32, BitmapAlphaMode::Premultiplied)
            .map_err(err)?;
        let engine = WinOcrEngine::TryCreateFromUserProfileLanguages().map_err(err)?;
        let result = engine.RecognizeAsync(&bmp).map_err(err)?.get().map_err(err)?;
        let mut lines = Vec::new();
        for line in result.Lines().map_err(err)? {
            let mut words = Vec::new();
            for w in line.Words().map_err(err)? {
                words.push(w.Text().map_err(err)?.to_string());
            }
            lines.push(sp_ocr::join_words(&words));
        }
        Ok(OcrResult { lines })
    }
}
