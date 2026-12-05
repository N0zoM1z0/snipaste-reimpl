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

/// Puts HTML ("HTML Format", the bytes as given, NUL-terminated) and its
/// plain text on the clipboard.
pub fn set_html(owner: HWND, cf_html: &str, text: &str) -> bool {
    if !open(owner) {
        return false;
    }
    let mut html = cf_html.as_bytes().to_vec();
    html.push(0);
    let mut units: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    units.extend_from_slice(&[0, 0]);
    unsafe {
        let _ = EmptyClipboard();
        let ok = global(&html).is_some_and(|h| SetClipboardData(html_format(), h).is_ok());
        let ok = ok && global(&units).is_some_and(|h| SetClipboardData(CF_UNICODETEXT, h).is_ok());
        let _ = CloseClipboard();
        ok
    }
}

/// The clipboard's change counter (increments whenever its content changes).
pub fn sequence() -> u32 {
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// Names of the formats on the clipboard (diagnostics).
pub fn formats(owner: HWND) -> Vec<String> {
    use windows::Win32::System::DataExchange::{EnumClipboardFormats, GetClipboardFormatNameW};
    let mut out = Vec::new();
    if !open(owner) {
        return out;
    }
    unsafe {
        let mut f = EnumClipboardFormats(0);
        while f != 0 && out.len() < 64 {
            let mut buf = [0u16; 128];
            let n = GetClipboardFormatNameW(f, &mut buf);
            out.push(if n > 0 { String::from_utf16_lossy(&buf[..n as usize]) } else { format!("#{f}") });
            f = EnumClipboardFormats(f);
        }
        let _ = CloseClipboard();
    }
    out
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

/// A packed DIB (CF_DIB / CF_DIBV5) as a BMP file, for decoders.
pub fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let colors_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);
    let masks = if compression == 3 && header_size == 40 { 12 } else { 0 };
    let entries = if bit_count <= 8 && colors_used == 0 { 1u32 << bit_count } else { colors_used };
    let offset = 14 + header_size + masks + entries * 4;
    let mut out = Vec::with_capacity(dib.len() + 14);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((dib.len() + 14) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// What the clipboard holds, in order of preference.
pub enum Content {
    /// Encoded image bytes (PNG or BMP).
    Image(Vec<u8>),
    Files(Vec<String>),
    Html(String),
    Text(String),
}

/// Reads the clipboard as the paste function sees it.
pub fn read(owner: HWND) -> Option<Content> {
    if let Some(png) = get_png(owner) {
        return Some(Content::Image(png));
    }
    if let Some(files) = get_files(owner) {
        return Some(Content::Files(files));
    }
    for f in [CF_DIBV5, CF_DIB] {
        if let Some(bmp) = get(owner, f).and_then(|d| dib_to_bmp(&d)) {
            return Some(Content::Image(bmp));
        }
    }
    if let Some(h) = get(owner, html_format()) {
        let s = String::from_utf8_lossy(&h).into_owned();
        if let Some(text) = get_text(owner) {
            // Keep the HTML for later rendering, but plain text is always available.
            let _ = text;
        }
        return Some(Content::Html(s));
    }
    get_text(owner).map(Content::Text)
}

/// Files copied in Explorer (CF_HDROP).
pub fn get_files(owner: HWND) -> Option<Vec<String>> {
    let data = get(owner, CF_HDROP)?;
    // DROPFILES: offset of the file list, then a wide flag; names are
    // NUL-separated, double-NUL terminated.
    let offset = u32::from_le_bytes(data.get(0..4)?.try_into().ok()?) as usize;
    let wide = u32::from_le_bytes(data.get(16..20)?.try_into().ok()?) != 0;
    if !wide {
        return None;
    }
    let units: Vec<u16> = data.get(offset..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let files: Vec<String> = units.split(|&u| u == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect();
    (!files.is_empty()).then_some(files)
}

/// Puts files on the clipboard (CF_HDROP), e.g. "copy image as file".
pub fn set_files(owner: HWND, paths: &[String]) -> bool {
    let mut data = Vec::new();
    data.extend_from_slice(&20u32.to_le_bytes()); // pFiles
    data.extend_from_slice(&[0u8; 8]); // pt
    data.extend_from_slice(&0u32.to_le_bytes()); // fNC
    data.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for p in paths {
        data.extend(p.encode_utf16().flat_map(|u| u.to_le_bytes()));
        data.extend_from_slice(&[0, 0]);
    }
    data.extend_from_slice(&[0, 0]);
    if !open(owner) {
        return false;
    }
    unsafe {
        let _ = EmptyClipboard();
        let ok = global(&data).is_some_and(|h| SetClipboardData(CF_HDROP, h).is_ok());
        let _ = CloseClipboard();
        ok
    }
}
