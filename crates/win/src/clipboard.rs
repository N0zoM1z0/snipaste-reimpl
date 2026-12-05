//! Clipboard: images (PNG + CF_DIBV5 with straight alpha; Windows
//! synthesizes CF_DIB and CF_BITMAP), text, and reading what was copied.

use std::mem::size_of;

use sp_image::Image;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::core::w;

pub const CF_UNICODETEXT: u32 = 13;
pub const CF_DIBV5: u32 = 17;
pub const CF_DIB: u32 = 8;
pub const CF_HDROP: u32 = 15;

fn png_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

pub fn html_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("HTML Format")) }
}

fn global(bytes: &[u8]) -> Option<HANDLE> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(h);
        Some(HANDLE(h.0))
    }
}

/// Opens the clipboard, retrying briefly while another program holds it.
fn open(owner: HWND) -> bool {
    for _ in 0..20 {
        if unsafe { OpenClipboard(owner) }.is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

/// A packed CF_DIBV5 (bottom-up, 32 bpp, straight alpha, sRGB).
pub fn dibv5(img: &Image) -> Vec<u8> {
    let (w, h) = (img.width(), img.height());
    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: w as i32,
        bV5Height: h as i32,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: w * h * 4,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: 0x7352_4742, // 'sRGB'
        bV5Intent: 4,           // LCS_GM_IMAGES
        ..Default::default()
    };
    let mut out = Vec::with_capacity(size_of::<BITMAPV5HEADER>() + (w * h * 4) as usize);
    out.extend_from_slice(unsafe { std::slice::from_raw_parts(&header as *const _ as *const u8, size_of::<BITMAPV5HEADER>()) });
    let rgba = img.to_straight_rgba();
    for y in (0..h as usize).rev() {
        for px in rgba[y * w as usize * 4..(y + 1) * w as usize * 4].chunks_exact(4) {
            out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    out
}

/// Puts an image on the clipboard as PNG and CF_DIBV5.
pub fn set_image(owner: HWND, img: &Image, png: &[u8]) -> bool {
    if !open(owner) {
        return false;
    }
    unsafe {
        let _ = EmptyClipboard();
        let mut ok = false;
        if let Some(h) = global(&dibv5(img)) {
            ok |= SetClipboardData(CF_DIBV5, h).is_ok();
        }
        if let Some(h) = global(png) {
            ok |= SetClipboardData(png_format(), h).is_ok();
        }
        let _ = CloseClipboard();
        ok
    }
}

pub fn set_text(owner: HWND, text: &str) -> bool {
    if !open(owner) {
        return false;
    }
    let mut units: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    units.extend_from_slice(&[0, 0]);
    unsafe {
        let _ = EmptyClipboard();
        let ok = global(&units).is_some_and(|h| SetClipboardData(CF_UNICODETEXT, h).is_ok());
        let _ = CloseClipboard();
        ok
    }
}

/// Raw bytes of one clipboard format, if present.
pub fn get(owner: HWND, format: u32) -> Option<Vec<u8>> {
    unsafe {
        IsClipboardFormatAvailable(format).ok()?;
        if !open(owner) {
            return None;
        }
        let data = GetClipboardData(format).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u8;
            if p.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(p, GlobalSize(g)).to_vec();
            let _ = GlobalUnlock(g);
            Some(v)
        });
        let _ = CloseClipboard();
        data
    }
}

pub fn get_text(owner: HWND) -> Option<String> {
    let b = get(owner, CF_UNICODETEXT)?;
    let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]))
}

pub fn get_png(owner: HWND) -> Option<Vec<u8>> {
    get(owner, png_format())
}
