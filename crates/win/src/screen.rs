//! Monitors, screen capture, cursor capture and the window snapshot used for
//! detection. Everything is in physical pixels (the process is
//! per-monitor-v2 DPI aware); "desktop" coordinates are relative to the
//! virtual screen's top-left.

use std::ffi::c_void;
use std::mem::size_of;

use sp_core::{Point, Rect};
use sp_image::{Image, Order};
use sp_snip::{Monitor, Region, Regions};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSORINFO, CURSOR_SHOWING, DI_NORMAL, DrawIconEx, EnumChildWindows, EnumWindows, GWL_EXSTYLE, GetClassNameW, GetCursorInfo,
    GetIconInfo, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, ICONINFO, IsIconic, IsWindowVisible,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WS_EX_TRANSPARENT,
};

/// Makes the process per-monitor-v2 DPI aware (call before creating windows).
pub fn enable_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// The virtual screen in screen coordinates.
pub fn virtual_screen() -> Rect {
    unsafe {
        Rect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// Monitors in desktop coordinates (relative to `origin`).
pub fn monitors(origin: Point) -> Vec<Monitor> {
    unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<(Rect, f32)>) };
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            if GetMonitorInfoW(hm, &mut mi).as_bool() {
                let r = mi.rcMonitor;
                let (mut dx, mut dy) = (96u32, 96u32);
                let _ = GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                out.push((Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top), dx as f32 / 96.0));
            }
        }
        TRUE
    }
    let mut v: Vec<(Rect, f32)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.into_iter().map(|(r, scale)| Monitor { rect: Rect::new(r.x - origin.x, r.y - origin.y, r.width, r.height), scale }).collect()
}

/// Work area (screen coordinates, without the taskbar) and display scale
/// of the monitor nearest to a screen point.
pub fn work_area_at(p: Point) -> (Rect, f32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
    unsafe {
        let hm = MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(hm, &mut mi).as_bool() {
            return (virtual_screen(), 1.0);
        }
        let r = mi.rcWork;
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top), dx as f32 / 96.0)
    }
}

/// A top-down 32-bit DIB section selected into a memory DC.
struct Dib {
    dc: HDC,
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    old: windows::Win32::Graphics::Gdi::HGDIOBJ,
    bits: *mut u8,
    width: u32,
    height: u32,
}

impl Dib {
    fn new(screen_dc: HDC, width: u32, height: u32) -> Option<Self> {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(screen_dc);
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, bitmap);
            Some(Self { dc, bitmap, old, bits: bits as *mut u8, width, height })
        }
    }

    fn pixels(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, self.width as usize * self.height as usize * 4) }
    }

    fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.width as usize * self.height as usize * 4) }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Captures a rectangle of the screen (screen coordinates) as an opaque BGRA image.
pub fn capture(r: Rect) -> Option<Image> {
    unsafe {
        let screen = GetDC(HWND::default());
        let dib = Dib::new(screen, r.width as u32, r.height as u32);
        let ok = dib.as_ref().is_some_and(|d| BitBlt(d.dc, 0, 0, r.width, r.height, screen, r.x, r.y, SRCCOPY).is_ok());
        ReleaseDC(HWND::default(), screen);
        let dib = dib.filter(|_| ok)?;
        let mut data = dib.pixels().to_vec();
        for px in data.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Image::from_raw(r.width as u32, r.height as u32, Order::Bgra, data)
    }
}

/// The cursor image (premultiplied BGRA) and its top-left in screen coordinates.
pub fn capture_cursor() -> Option<(Image, Point)> {
    unsafe {
        let mut ci = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        GetCursorInfo(&mut ci).ok()?;
        if ci.flags != CURSOR_SHOWING || ci.hCursor.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        GetIconInfo(ci.hCursor, &mut ii).ok()?;
        let (hx, hy) = (ii.xHotspot as i32, ii.yHotspot as i32);
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask);
        }
        let size = 64u32;
        let screen = GetDC(HWND::default());
        // Draw on black and on white: alpha = 255 - (white - black).
        let black = Dib::new(screen, size, size)?;
        let mut white = Dib::new(screen, size, size)?;
        ReleaseDC(HWND::default(), screen);
        white.pixels_mut().fill(255);
        DrawIconEx(black.dc, 0, 0, ci.hCursor, 0, 0, 0, None, DI_NORMAL).ok()?;
        DrawIconEx(white.dc, 0, 0, ci.hCursor, 0, 0, 0, None, DI_NORMAL).ok()?;
        let mut data = vec![0u8; (size * size * 4) as usize];
        for ((o, b), w) in data.chunks_exact_mut(4).zip(black.pixels().chunks_exact(4)).zip(white.pixels().chunks_exact(4)) {
            let a = 255 - (i32::from(w[1]) - i32::from(b[1])).clamp(0, 255);
            o[0] = b[0].min(a as u8);
            o[1] = b[1].min(a as u8);
            o[2] = b[2].min(a as u8);
            o[3] = a as u8;
        }
        let img = Image::from_raw(size, size, Order::Bgra, data)?;
        Some((img, Point::new(ci.ptScreenPos.x - hx, ci.ptScreenPos.y - hy)))
    }
}

fn frame_rect(hwnd: HWND) -> Option<Rect> {
    unsafe {
        let mut r = RECT::default();
        let ok = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut c_void, size_of::<RECT>() as u32).is_ok()
            || GetWindowRect(hwnd, &mut r).is_ok();
        (ok && r.right > r.left && r.bottom > r.top).then(|| Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top))
    }
}

fn cloaked(hwnd: HWND) -> bool {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut v as *mut _ as *mut c_void, 4).is_ok() && v != 0 }
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Top-level windows in z-order (topmost first) plus their visible child
/// windows as elements, in desktop coordinates, and each top-level
/// window's handle (by `Region::window`). Windows of `exclude_pid` (our
/// own process) are skipped unless `keep_own` accepts them (pins).
pub fn snapshot_regions(origin: Point, exclude_pid: u32, keep_own: &dyn Fn(HWND) -> bool) -> (Regions, Vec<isize>) {
    struct Ctx<'a> {
        tops: Vec<(HWND, Rect)>,
        exclude_pid: u32,
        keep_own: &'a dyn Fn(HWND) -> bool,
    }
    unsafe extern "system" fn top(hwnd: HWND, data: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(data.0 as *mut Ctx) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || cloaked(hwnd) {
                return TRUE;
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TRANSPARENT.0 != 0 {
                return TRUE;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == ctx.exclude_pid && !(ctx.keep_own)(hwnd) {
                return TRUE;
            }
        }
        let cls = class_name(hwnd);
        if matches!(cls.as_str(), "Progman" | "WorkerW") {
            // The desktop itself: keep, it is the fallback region.
        }
        if let Some(r) = frame_rect(hwnd) {
            ctx.tops.push((hwnd, r));
        }
        TRUE
    }
    let mut ctx = Ctx { tops: Vec::new(), exclude_pid, keep_own };
    unsafe {
        let _ = EnumWindows(Some(top), LPARAM(&mut ctx as *mut _ as isize));
    }
    let mut regions = Vec::new();
    let shift = |r: Rect| Rect::new(r.x - origin.x, r.y - origin.y, r.width, r.height);
    for (i, &(hwnd, r)) in ctx.tops.iter().enumerate() {
        regions.push(Region { rect: shift(r), depth: 0, window: i as u32 });
        // Child windows as elements (fast, no accessibility round-trips).
        struct Kids {
            out: Vec<(Rect, u32)>,
            root: Rect,
        }
        unsafe extern "system" fn kid(h: HWND, data: LPARAM) -> BOOL {
            let k = unsafe { &mut *(data.0 as *mut Kids) };
            unsafe {
                if IsWindowVisible(h).as_bool() {
                    let mut wr = RECT::default();
                    if GetWindowRect(h, &mut wr).is_ok() && wr.right - wr.left >= 4 && wr.bottom - wr.top >= 4 {
                        let r = Rect::new(wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top);
                        if let Some(r) = r.intersect(k.root) {
                            k.out.push((r, 1));
                        }
                    }
                }
            }
            TRUE
        }
        if i < 64 {
            let mut k = Kids { out: Vec::new(), root: r };
            unsafe {
                let _ = EnumChildWindows(hwnd, Some(kid), LPARAM(&mut k as *mut _ as isize));
            }
            for (cr, d) in k.out.into_iter().take(400) {
                if cr != r {
                    regions.push(Region { rect: shift(cr), depth: d, window: i as u32 });
                }
            }
        }
    }
    let handles = ctx.tops.iter().map(|(h, _)| h.0 as isize).collect();
    (Regions { regions }, handles)
}
