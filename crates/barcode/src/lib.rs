//! QR codes and barcodes (QR, Micro QR, Aztec, Data Matrix, MaxiCode,
//! PDF417, 1-D codes) in an image. A second pass on the inverted image
//! finds light-on-dark codes.

use sp_image::{Image, Order};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub format: String,
    pub text: String,
}

fn luma(img: &Image, invert: bool) -> Vec<u8> {
    let (ri, bi) = match img.order() {
        Order::Rgba => (0, 2),
        Order::Bgra => (2, 0),
    };
    img.data()
        .chunks_exact(4)
        .map(|p| {
            // Composite over white, then Rec.601 luma.
            let a = u32::from(p[3]);
            let c = |v: u8| u32::from(v) + (255 - a);
            let y = ((c(p[ri]) * 77 + c(p[1]) * 150 + c(p[bi]) * 29) >> 8).min(255) as u8;
            if invert { 255 - y } else { y }
        })
        .collect()
}

/// Every code found in `img`, de-duplicated by content.
pub fn decode(img: &Image) -> Vec<Code> {
    let mut out: Vec<Code> = Vec::new();
    for invert in [false, true] {
        if let Ok(results) = rxing::helpers::detect_multiple_in_luma(luma(img, invert), img.width(), img.height()) {
            for r in results {
                let code = Code { format: format!("{:?}", r.getBarcodeFormat()), text: r.getText().to_string() };
                if !out.iter().any(|c| c.text == code.text) {
                    out.push(code);
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rxing::Writer;
    use sp_core::Rgba;

    /// A QR code for "snip" drawn black on white with a quiet zone.
    fn qr() -> Image {
        let m = rxing::qrcode::QRCodeWriter.encode("snip", &rxing::BarcodeFormat::QR_CODE, 84, 84).unwrap();
        let mut img = Image::filled(100, 100, Order::Bgra, Rgba::WHITE);
        for y in 0..m.getHeight() {
            for x in 0..m.getWidth() {
                if m.get(x, y) {
                    img.set_pixel(x + 8, y + 8, Rgba::BLACK);
                }
            }
        }
        img
    }

    #[test]
    fn finds_dark_and_light_codes() {
        let img = qr();
        let found = decode(&img);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "snip");
        let mut inv = img.clone();
        sp_image::transform::invert(&mut inv);
        assert_eq!(decode(&inv)[0].text, "snip");
        assert!(decode(&Image::filled(50, 50, Order::Bgra, Rgba::WHITE)).is_empty());
    }
}
