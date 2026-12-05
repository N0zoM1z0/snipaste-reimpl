//! Sounds on copy and quick save (`Snip/clipboard_sound`,
//! `Snip/quick_save_sound`, `Snip/sound_file`) and after OCR
//! (`OCR/play_sound`, `OCR/sound_file`). Without a sound file a short
//! built-in click plays (synthesized; the reference's sound is not used).

use std::sync::OnceLock;

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_MEMORY, SND_NODEFAULT};
use windows::core::{HSTRING, PCWSTR};

use crate::win::app::with_app;

/// A 16-bit mono WAV: two short decaying tones (~70 ms).
fn click_wav() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        const RATE: u32 = 22050;
        let n = (RATE as f32 * 0.07) as usize;
        let mut samples = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let (f, t0) = if t < 0.03 { (1760.0, 0.0) } else { (1320.0, 0.03) };
            let env = (-(t - t0) * 90.0).exp() * (1.0 - (-(t - t0) * 4000.0).exp());
            samples.push((env * 0.35 * (std::f32::consts::TAU * f * t).sin() * f32::from(i16::MAX)) as i16);
        }
        let data_len = (samples.len() * 2) as u32;
        let mut w = Vec::with_capacity(44 + data_len as usize);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data_len).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes()); // PCM
        w.extend_from_slice(&1u16.to_le_bytes()); // mono
        w.extend_from_slice(&RATE.to_le_bytes());
        w.extend_from_slice(&(RATE * 2).to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            w.extend_from_slice(&s.to_le_bytes());
        }
        w
    })
}

/// Plays `file`, or the built-in click when it is empty or missing.
pub fn play(file: &str) {
    if with_app(|a| a.test_mode).unwrap_or(false) {
        return;
    }
    unsafe {
        if !file.trim().is_empty() && std::path::Path::new(file.trim()).is_file() {
            let _ = PlaySoundW(&HSTRING::from(file.trim()), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
        } else {
            let _ = PlaySoundW(PCWSTR(click_wav().as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
        }
    }
}

/// The sound for an output, when that is switched on.
pub fn after_output(kind: sp_snip::OutputKind) {
    let key = match kind {
        sp_snip::OutputKind::Copy | sp_snip::OutputKind::CopyAsFile => "Snip/clipboard_sound",
        sp_snip::OutputKind::QuickSave => "Snip/quick_save_sound",
        _ => return,
    };
    let file = with_app(|a| a.cfg.settings.bool(key, false).then(|| a.cfg.settings.string("Snip/sound_file", ""))).flatten();
    if let Some(f) = file {
        play(&f);
    }
}

/// After text recognition (`OCR/play_sound`).
pub fn after_ocr() {
    let file = with_app(|a| a.cfg.settings.bool("OCR/play_sound", false).then(|| a.cfg.settings.string("OCR/sound_file", ""))).flatten();
    if let Some(f) = file {
        play(&f);
    }
}
