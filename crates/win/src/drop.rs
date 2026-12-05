//! OLE drag and drop onto a window: what a drop carries, in the forms the
//! shell and browsers offer — file paths (`CF_HDROP`), URLs
//! (`UniformResourceLocatorW`, plain text), HTML (`HTML Format`, for
//! `<img src>`), image data (`PNG`, `CF_DIBV5`, `CF_DIB`). The window's
//! thread must be a single-threaded apartment with OLE initialised.

use std::cell::Cell;

use sp_core::Point;
use windows::Win32::Foundation::{HGLOBAL, HWND, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop};
use windows::Win32::System::SystemServices::{MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{implement, w};

/// The content of a drop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dropped {
    pub files: Vec<String>,
    pub urls: Vec<String>,
    pub html: Option<String>,
    /// Encoded image (PNG or BMP).
    pub image: Option<Vec<u8>>,
    /// Screen point of the drop.
    pub at: Point,
    pub shift: bool,
}

impl Dropped {
    fn is_empty(&self) -> bool {
        self.files.is_empty() && self.urls.is_empty() && self.html.is_none() && self.image.is_none()
    }
}

pub type Handler = Box<dyn Fn(HWND, Dropped)>;

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    accept: Cell<bool>,
    handler: Handler,
}

fn hglobal_bytes(h: HGLOBAL) -> Vec<u8> {
    unsafe {
        let p = GlobalLock(h) as *const u8;
        if p.is_null() {
            return Vec::new();
        }
        let v = std::slice::from_raw_parts(p, GlobalSize(h)).to_vec();
        let _ = GlobalUnlock(h);
        v
    }
}

fn get(data: &IDataObject, cf: u16) -> Option<(Vec<u8>, HGLOBAL)> {
    let fmt = FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    unsafe {
        let mut medium = data.GetData(&fmt).ok()?;
        let h = medium.u.hGlobal;
        let bytes = hglobal_bytes(h);
        ReleaseStgMedium(&mut medium);
        Some((bytes, h))
    }
}

fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn files(data: &IDataObject) -> Vec<String> {
    let fmt = FORMATETC { cfFormat: 15 /* CF_HDROP */, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    let mut out = Vec::new();
    unsafe {
        let Ok(mut medium) = data.GetData(&fmt) else { return out };
        let drop = HDROP(medium.u.hGlobal.0);
        let n = DragQueryFileW(drop, u32::MAX, None);
        for i in 0..n.min(256) {
            let len = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(drop, i, Some(&mut buf));
            out.push(String::from_utf16_lossy(&buf[..len]));
        }
        ReleaseStgMedium(&mut medium);
    }
    out
}

/// Reads everything useful from a data object.
pub fn read(data: &IDataObject) -> Dropped {
    let mut d = Dropped { files: files(data), ..Default::default() };
    unsafe {
        let url_cf = RegisterClipboardFormatW(w!("UniformResourceLocatorW")) as u16;
        if let Some((b, _)) = get(data, url_cf) {
            let u = utf16(&b);
            if !u.trim().is_empty() {
                d.urls.push(u.trim().to_string());
            }
        }
        if d.urls.is_empty() {
            if let Some((b, _)) = get(data, 13 /* CF_UNICODETEXT */) {
                let t = utf16(&b);
                d.urls.extend(t.lines().map(str::trim).filter(|l| l.starts_with("http://") || l.starts_with("https://") || l.starts_with("data:image/")).map(String::from));
            }
        }
        let html_cf = RegisterClipboardFormatW(w!("HTML Format")) as u16;
        if let Some((b, _)) = get(data, html_cf) {
            let s = String::from_utf8_lossy(&b).trim_end_matches('\0').to_string();
            d.html = Some(s);
        }
        let png_cf = RegisterClipboardFormatW(w!("PNG")) as u16;
        if let Some((b, _)) = get(data, png_cf) {
            d.image = Some(b);
        } else if let Some(bmp) = get(data, 17 /* CF_DIBV5 */).or_else(|| get(data, 8 /* CF_DIB */)).and_then(|(b, _)| crate::clipboard::dib_to_bmp(&b)) {
            d.image = Some(bmp);
        }
    }
    d
}

/// The image sources named by an HTML fragment (`<img src="…">`).
pub fn img_sources(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<img") {
        let tag_start = from + i;
        let tag_end = lower[tag_start..].find('>').map_or(lower.len(), |e| tag_start + e);
        let tag = &html[tag_start..tag_end];
        let tl = &lower[tag_start..tag_end];
        if let Some(s) = tl.find("src=") {
            let rest = &tag[s + 4..];
            let src = match rest.chars().next() {
                Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
                _ => rest.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or(""),
            };
            if !src.is_empty() {
                out.push(src.replace("&amp;", "&"));
            }
        }
        from = tag_end;
    }
    out
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Option<&IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let ok = data.is_some_and(|d| !read(d).is_empty());
        self.accept.set(ok);
        unsafe {
            *effect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        Ok(())
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe {
            *effect = if self.accept.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.accept.set(false);
        Ok(())
    }

    fn Drop(&self, data: Option<&IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let Some(data) = data else { return Ok(()) };
        let mut d = read(data);
        d.at = Point::new(pt.x, pt.y);
        d.shift = keys.0 & MK_SHIFT.0 != 0;
        unsafe {
            *effect = if d.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY };
        }
        if !d.is_empty() {
            (self.handler)(self.hwnd, d);
        }
        Ok(())
    }
}

/// Makes `hwnd` a drop target; `handler` runs on the window's thread.
pub fn register(hwnd: HWND, handler: Handler) -> bool {
    let target: IDropTarget = Target { hwnd, accept: Cell::new(false), handler }.into();
    unsafe { RegisterDragDrop(hwnd, &target).is_ok() }
}

pub fn revoke(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn img_sources_from_html() {
        let html = r#"<p>x</p><IMG alt="a" SRC="https://e.com/a.png?x=1&amp;y=2"><img src='b.jpg'><img src=c.gif width=3>"#;
        assert_eq!(super::img_sources(html), vec!["https://e.com/a.png?x=1&y=2", "b.jpg", "c.gif"]);
    }
}
