//! Text shaping with GDI: real fonts, Windows font fallback (font linking),
//! grayscale anti-aliasing into a coverage mask. The DC, fonts and drawing
//! bitmap are created once and reused (labels are drawn on every frame).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;

use sp_paint::FontSpec;
use sp_paint::text::{TextMask, TextShaper};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CALCRECT, DT_EXPANDTABS, DT_NOPREFIX, DeleteDC, DeleteObject, DrawTextW, FW_BOLD,
    FW_NORMAL, GetDC, HBITMAP, HDC, HFONT, HGDIOBJ, OUT_TT_PRECIS, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::core::PCWSTR;

struct Cache {
    dc: HDC,
    fonts: HashMap<(String, u32, bool, bool), HFONT>,
    dib: Option<(HBITMAP, *mut u8, u32, u32)>,
    original_bitmap: Option<HGDIOBJ>,
}

/// Text, family, size bits, bold, italic, light text.
type MaskKey = (String, String, u32, bool, bool, bool);

pub struct GdiShaper {
    pub default_family: String,
    cache: RefCell<Option<Cache>>,
    /// Recently rasterized short strings (tips, labels), newest last.
    masks: RefCell<Vec<(MaskKey, TextMask)>>,
    /// Installed font families (lower-case), listed on first use.
    families: std::cell::OnceCell<std::collections::HashSet<String>>,
}

/// Strings longer than this are not kept (text windows, long labels).
const MASK_CACHE_MAX_TEXT: usize = 120;
const MASK_CACHE_ENTRIES: usize = 128;

fn new_cache() -> Cache {
    unsafe {
        let screen = GetDC(HWND::default());
        let dc = CreateCompatibleDC(screen);
        ReleaseDC(HWND::default(), screen);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        Cache { dc, fonts: HashMap::new(), dib: None, original_bitmap: None }
    }
}

impl Default for GdiShaper {
    fn default() -> Self {
        Self { default_family: "Microsoft YaHei UI".into(), cache: RefCell::new(None), masks: RefCell::new(Vec::new()), families: std::cell::OnceCell::new() }
    }
}

impl Drop for GdiShaper {
    fn drop(&mut self) {
        if let Some(c) = self.cache.borrow_mut().take() {
            unsafe {
                if let Some(old) = c.original_bitmap {
                    SelectObject(c.dc, old);
                }
                if let Some((bmp, ..)) = c.dib {
                    let _ = DeleteObject(bmp);
                }
                for f in c.fonts.into_values() {
                    let _ = DeleteObject(f);
                }
                let _ = DeleteDC(c.dc);
            }
        }
    }
}

fn create_font(family: &str, font: &FontSpec) -> HFONT {
    let fam: Vec<u16> = family.encode_utf16().chain([0]).collect();
    unsafe {
        CreateFontW(
            -(font.size.round().max(1.0) as i32),
            0,
            0,
            0,
            if font.bold { FW_BOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
            u32::from(font.italic),
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_TT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            // ClearType: its three subpixel samples are averaged into a
            // smoother coverage than GDI's grayscale antialiasing.
            5, // CLEARTYPE_QUALITY
            DEFAULT_PITCH.0 as u32,
            PCWSTR(fam.as_ptr()),
        )
    }
}

/// Names of the installed font families, lower-case.
fn installed_families() -> std::collections::HashSet<String> {
    use windows::Win32::Graphics::Gdi::{EnumFontFamiliesExW, LOGFONTW, TEXTMETRICW};
    unsafe extern "system" fn cb(lf: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, data: LPARAM) -> i32 {
        let set = unsafe { &mut *(data.0 as *mut std::collections::HashSet<String>) };
        let face = unsafe { &(*lf).lfFaceName };
        let end = face.iter().position(|&c| c == 0).unwrap_or(face.len());
        let name = String::from_utf16_lossy(&face[..end]);
        set.insert(name.trim_start_matches('@').to_lowercase());
        1
    }
    let mut set = std::collections::HashSet::new();
    unsafe {
        let dc = GetDC(HWND::default());
        let lf = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
        EnumFontFamiliesExW(dc, &lf, Some(cb), LPARAM(&mut set as *mut _ as isize), 0);
        ReleaseDC(HWND::default(), dc);
    }
    set
}

impl TextShaper for GdiShaper {
    fn has_family(&self, family: &str) -> bool {
        self.families.get_or_init(installed_families).contains(&family.to_lowercase())
    }

    /// The text's advance box (no overhang padding), without drawing.
    fn measure(&self, text: &str, font: &FontSpec) -> (f32, f32) {
        let mut wtext: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().collect();
        if wtext.is_empty() {
            return (0.0, 0.0);
        }
        let family = if font.family.is_empty() { self.default_family.clone() } else { font.family.clone() };
        let mut guard = self.cache.borrow_mut();
        let cache = guard.get_or_insert_with(new_cache);
        let key = (family.clone(), font.size.round() as u32, font.bold, font.italic);
        let hfont = *cache.fonts.entry(key).or_insert_with(|| create_font(&family, font));
        unsafe {
            SelectObject(cache.dc, hfont);
            let mut r = RECT::default();
            DrawTextW(cache.dc, &mut wtext, &mut r, DT_CALCRECT | DT_NOPREFIX | DT_EXPANDTABS);
            ((r.right - r.left).max(0) as f32, (r.bottom - r.top).max(0) as f32)
        }
    }

    fn rasterize(&self, text: &str, font: &FontSpec) -> TextMask {
        self.rasterize_polarity(text, font, false)
    }

    fn rasterize_colored(&self, text: &str, font: &FontSpec, color: sp_core::Rgba) -> TextMask {
        let luma = 0.299 * f32::from(color.r) + 0.587 * f32::from(color.g) + 0.114 * f32::from(color.b);
        self.rasterize_polarity(text, font, luma > 140.0)
    }
}

impl GdiShaper {
    /// Coverage for dark text on a light background, or (`light`) light
    /// text on a dark one: GDI tunes its glyph rendering to the polarity.
    fn rasterize_polarity(&self, text: &str, font: &FontSpec, light: bool) -> TextMask {
        if text.len() > MASK_CACHE_MAX_TEXT {
            return self.rasterize_uncached(text, font, light);
        }
        let key = (text.to_string(), font.family.clone(), font.size.to_bits(), font.bold, font.italic, light);
        {
            let mut masks = self.masks.borrow_mut();
            if let Some(i) = masks.iter().position(|(k, _)| *k == key) {
                let hit = masks.remove(i);
                let mask = hit.1.clone();
                masks.push(hit);
                return mask;
            }
        }
        let mask = self.rasterize_uncached(text, font, light);
        let mut masks = self.masks.borrow_mut();
        if masks.len() >= MASK_CACHE_ENTRIES {
            masks.remove(0);
        }
        masks.push((key, mask.clone()));
        mask
    }
}

impl GdiShaper {
    fn rasterize_uncached(&self, text: &str, font: &FontSpec, light: bool) -> TextMask {
        let mut wtext: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().collect();
        if wtext.is_empty() {
            return TextMask { width: 0, height: 0, data: Vec::new() };
        }
        let family = if font.family.is_empty() { self.default_family.clone() } else { font.family.clone() };
        let mut guard = self.cache.borrow_mut();
        let cache = guard.get_or_insert_with(new_cache);
        let key = (family.clone(), font.size.round() as u32, font.bold, font.italic);
        let hfont = *cache.fonts.entry(key).or_insert_with(|| create_font(&family, font));
        unsafe {
            SelectObject(cache.dc, hfont);
            let mut r = RECT::default();
            DrawTextW(cache.dc, &mut wtext, &mut r, DT_CALCRECT | DT_NOPREFIX | DT_EXPANDTABS);
            let (w, h) = ((r.right - r.left).max(1) as u32 + 2, (r.bottom - r.top).max(1) as u32);
            // Reuse the drawing bitmap when it is large enough.
            let fits = cache.dib.is_some_and(|(_, _, dw, dh)| dw >= w && dh >= h);
            if !fits {
                let (nw, nh) = cache.dib.map_or((w, h), |(_, _, dw, dh)| (dw.max(w), dh.max(h)));
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: nw as i32,
                        biHeight: -(nh as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let Ok(bmp) = CreateDIBSection(cache.dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                    return TextMask { width: 0, height: 0, data: Vec::new() };
                };
                let old = SelectObject(cache.dc, bmp);
                if let Some((prev, ..)) = cache.dib.replace((bmp, bits as *mut u8, nw, nh)) {
                    let _ = DeleteObject(prev);
                } else {
                    cache.original_bitmap = Some(old);
                }
            }
            let (_, bits, dw, _) = cache.dib.unwrap();
            // Clear the area, draw, average the subpixel samples.
            let (paper, ink) = if light { (0u8, 0x00FF_FFFF) } else { (0xFF, 0) };
            for y in 0..h {
                std::ptr::write_bytes(bits.add((y * dw * 4) as usize), paper, (w * 4) as usize);
            }
            SetTextColor(cache.dc, COLORREF(ink));
            // Drawn at the left edge: the mask's origin is the text's origin
            // (the 2 extra columns on the right take overhangs).
            let mut rr = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
            DrawTextW(cache.dc, &mut wtext, &mut rr, DT_NOPREFIX | DT_EXPANDTABS);
            let _ = windows::Win32::Graphics::Gdi::GdiFlush();
            let mut data = vec![0u8; (w * h) as usize];
            for y in 0..h {
                let row = std::slice::from_raw_parts(bits.add((y * dw * 4) as usize), (w * 4) as usize);
                for (d, p) in data[(y * w) as usize..((y + 1) * w) as usize].iter_mut().zip(row.chunks_exact(4)) {
                    let avg = ((u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) + 1) / 3) as u8;
                    *d = if light { avg } else { 255 - avg };
                }
            }
            TextMask { width: w, height: h, data }
        }
    }
}
