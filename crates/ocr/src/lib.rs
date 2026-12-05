//! Text recognition. Engines implement [`OcrEngine`]; the platform layer
//! adds the system engine (Windows OCR, later macOS Vision). [`Tesseract`]
//! runs an installed `tesseract` executable, as the reference does.

#[cfg(feature = "ppocr")]
pub mod ppocr;

use std::path::PathBuf;
use std::process::Command;

use sp_image::Image;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OcrResult {
    pub lines: Vec<String>,
}

impl OcrResult {
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

pub trait OcrEngine {
    fn recognize(&self, img: &Image) -> Result<OcrResult, String>;
}

/// `tesseract <image> stdout <options>` (OCR/tesseract_executable, OCR/tesseract_options).
pub struct Tesseract {
    pub executable: PathBuf,
    /// Extra arguments, e.g. `-l eng+chi_sim --psm 6`.
    pub options: Vec<String>,
}

impl OcrEngine for Tesseract {
    fn recognize(&self, img: &Image) -> Result<OcrResult, String> {
        let dir = std::env::temp_dir().join(format!("sp-ocr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let input = dir.join("input.png");
        let png = sp_image::codec::encode_png(img, &Default::default()).map_err(|e| e.to_string())?;
        std::fs::write(&input, png).map_err(|e| e.to_string())?;
        let out = Command::new(&self.executable).arg(&input).arg("stdout").args(&self.options).output().map_err(|e| format!("{}: {e}", self.executable.display()))?;
        let _ = std::fs::remove_dir_all(&dir);
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(parse_plain(&String::from_utf8_lossy(&out.stdout)))
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x303F | 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// Joins recognized words: a space between words, none between two CJK
/// characters (engines report each CJK character as a word).
pub fn join_words<S: AsRef<str>>(words: &[S]) -> String {
    let mut out = String::new();
    for w in words {
        let w = w.as_ref();
        if let (Some(prev), Some(next)) = (out.chars().last(), w.chars().next()) {
            if !(is_cjk(prev) && is_cjk(next)) {
                out.push(' ');
            }
        }
        out.push_str(w);
    }
    out
}

/// Lines of plain OCR output, trailing blank lines and form feeds dropped.
pub fn parse_plain(text: &str) -> OcrResult {
    let mut lines: Vec<String> = text.replace('\u{c}', "").lines().map(|l| l.trim_end().to_string()).collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    OcrResult { lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_words_join_without_spaces() {
        assert_eq!(join_words(&["文", "字", "识", "别", "OCR", "test"]), "文字识别 OCR test");
        assert_eq!(join_words(&["Hello", "world"]), "Hello world");
    }

    #[test]
    fn plain_output() {
        assert_eq!(parse_plain("Hello\nworld  \n\n\u{c}").text(), "Hello\nworld");
        let missing = Tesseract { executable: "/nonexistent/tesseract".into(), options: vec![] };
        assert!(missing.recognize(&Image::new(2, 2, sp_image::Order::Rgba)).is_err());
    }
}
