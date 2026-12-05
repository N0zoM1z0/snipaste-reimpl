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

/// A top-level window of a snapshot (index = `Region::window`).
#[derive(Clone, Debug)]
pub struct WindowInfo {
    pub hwnd: isize,
    /// Lower-case file name of its program.
    pub exe: String,
    /// The detected rectangle, screen coordinates.
    pub rect: Rect,
}

/// What [`snapshot_regions`] leaves out or treats specially.
pub struct SnapshotOptions<'a> {
    /// Our own process: its windows are skipped unless `own` accepts them.
    pub exclude_pid: u32,
    /// For our own windows to detect (image windows): the rectangle to use.
    pub own: &'a dyn Fn(HWND) -> Option<Rect>,
    /// Programs whose windows are not detected (`Snip/exclude_from_detection`, lower-case).
    pub exclude_exes: &'a [String],
}

/// Monitors: (bounds, work area), screen coordinates.
pub fn monitor_areas() -> Vec<(Rect, Rect)> {
    unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<(Rect, Rect)>) };
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            if GetMonitorInfoW(hm, &mut mi).as_bool() {
                let (m, w) = (mi.rcMonitor, mi.rcWork);
                out.push((Rect::new(m.left, m.top, m.right - m.left, m.bottom - m.top), Rect::new(w.left, w.top, w.right - w.left, w.bottom - w.top)));
            }
        }
        TRUE
    }
    let mut v = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// The program (lower-case file name) of the foreground window.
pub fn foreground_exe() -> String {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        if pid == 0 { String::new() } else { exe_name(pid) }
    }
}

fn exe_name(pid: u32) -> String {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase()
    }
}

/// The window's visible rectangle: DWM extended frame bounds, inset by the
/// visible border on Windows 11 (not when maximized), else `GetWindowRect`.
fn visible_rect(hwnd: HWND, maximized: bool) -> Option<Rect> {
    let mut r = frame_rect(hwnd)?;
    if !maximized {
        let mut border = 0u32;
        // DWMWA_VISIBLE_FRAME_BORDER_THICKNESS (Windows 11).
        let ok = unsafe { DwmGetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(37), &mut border as *mut _ as *mut c_void, 4).is_ok() };
        if ok && border > 0 && border < 8 {
            r = r.inflate(-(border as i32));
        }
    }
    (r.width > 0 && r.height > 0).then_some(r)
}

/// Child-window rectangles prepared as element candidates: clipped to the
/// window, without duplicates, smallest first, plus the rest of a pane
/// beside a full-width or full-height child; the window itself left out.
pub fn child_candidates(mut rects: Vec<Rect>, window: Rect) -> Vec<Rect> {
    rects = rects.into_iter().filter_map(|r| r.intersect(window)).filter(|r| r.width > 0 && r.height > 0).collect();
    let area = |r: &Rect| i64::from(r.width) * i64::from(r.height);
    rects.sort_by_key(area);
    rects.dedup();
    rects.truncate(300);
    let mut extra = Vec::new();
    for (i, s) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            if s == b || s.intersect(*b) != Some(*s) {
                continue;
            }
            if s.width == b.width && s.x == b.x {
                // Full-width child: the parts above and below it.
                if s.y > b.y {
                    extra.push(Rect::new(b.x, b.y, b.width, s.y - b.y));
                }
                if s.bottom() < b.bottom() {
                    extra.push(Rect::new(b.x, s.bottom(), b.width, b.bottom() - s.bottom()));
                }
            } else if s.height == b.height && s.y == b.y {
                if s.x > b.x {
                    extra.push(Rect::new(b.x, b.y, s.x - b.x, b.height));
                }
                if s.right() < b.right() {
                    extra.push(Rect::new(s.right(), b.y, b.right() - s.right(), b.height));
                }
            }
        }
    }
    rects.extend(extra);
    rects.sort_by_key(area);
    rects.dedup();
    rects.retain(|r| *r != window);
    rects
}

/// Top-level windows in z-order (topmost first) with their child windows
/// as element candidates, in desktop coordinates, and per window its
/// handle and program. Filters and rectangles follow the reference:
/// visible, not minimized, not cloaked, not click-through or disabled;
/// maximized windows and windows on one monitor are clipped to its work
/// area; the taskbar is kept as is; the desktop counts as one region per
/// monitor work area.
pub fn snapshot_regions(origin: Point, opts: &SnapshotOptions) -> (Regions, Vec<WindowInfo>) {
    struct Ctx<'a, 'b> {
        tops: Vec<(HWND, Rect, String, u8)>,
        opts: &'a SnapshotOptions<'b>,
        exes: std::collections::HashMap<u32, String>,
    }
    const NORMAL: u8 = 0;
    const OWN: u8 = 1;
    const TASKBAR: u8 = 2;
    const DESKTOP: u8 = 3;
    unsafe extern "system" fn top(hwnd: HWND, data: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(data.0 as *mut Ctx) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || cloaked(hwnd) {
                return TRUE;
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let style = GetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWL_STYLE) as u32;
            if ex & WS_EX_TRANSPARENT.0 != 0 || style & 0x0800_0000 != 0 {
                // Click-through or disabled.
                return TRUE;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == ctx.opts.exclude_pid {
                if let Some(r) = (ctx.opts.own)(hwnd) {
                    ctx.tops.push((hwnd, r, String::new(), OWN));
                }
                return TRUE;
            }
            let exe = ctx.exes.entry(pid).or_insert_with(|| exe_name(pid)).clone();
            if !exe.is_empty() && ctx.opts.exclude_exes.contains(&exe) {
                return TRUE;
            }
            let cls = class_name(hwnd);
            let kind = match cls.as_str() {
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => TASKBAR,
                "Progman" | "WorkerW" => DESKTOP,
                _ => NORMAL,
            };
            let maximized = windows::Win32::UI::WindowsAndMessaging::IsZoomed(hwnd).as_bool();
            if let Some(r) = visible_rect(hwnd, maximized) {
                ctx.tops.push((hwnd, r, exe, kind | if maximized { 0x10 } else { 0 }));
            }
        }
        TRUE
    }
    let mut ctx = Ctx { tops: Vec::new(), opts, exes: std::collections::HashMap::new() };
    unsafe {
        let _ = EnumWindows(Some(top), LPARAM(&mut ctx as *mut _ as isize));
    }
    let monitors = monitor_areas();
    let mut regions = Vec::new();
    let mut infos = Vec::new();
    let shift = |r: Rect| Rect::new(r.x - origin.x, r.y - origin.y, r.width, r.height);
    for (hwnd, r, exe, flags) in ctx.tops {
        let (kind, maximized) = (flags & 0x0F, flags & 0x10 != 0);
        let add = |rect: Rect, children: Vec<Rect>, regions: &mut Vec<Region>, infos: &mut Vec<WindowInfo>| {
            let i = infos.len() as u32;
            regions.push(Region { rect: shift(rect), depth: 0, window: i });
            regions.extend(children.into_iter().map(|c| Region { rect: shift(c), depth: 1, window: i }));
            infos.push(WindowInfo { hwnd: hwnd.0 as isize, exe: exe.clone(), rect });
        };
        match kind {
            OWN | TASKBAR => add(r, Vec::new(), &mut regions, &mut infos),
            DESKTOP => {
                // The desktop: the work area of each monitor it covers.
                for (_, work) in &monitors {
                    if let Some(w) = work.intersect(r) {
                        add(w, Vec::new(), &mut regions, &mut infos);
                    }
                }
            }
            _ => {
                let on: Vec<&(Rect, Rect)> = monitors.iter().filter(|(m, _)| m.intersect(r).is_some()).collect();
                let r = if maximized || on.len() == 1 {
                    let c = Point::new(r.x + r.width / 2, r.y + r.height / 2);
                    let work = monitors.iter().find(|(m, _)| m.contains(c)).or(on.first().copied()).map(|(_, w)| *w);
                    match work.and_then(|w| r.intersect(w)) {
                        Some(clipped) => clipped,
                        None => continue,
                    }
                } else {
                    r
                };
                let mut kids: Vec<Rect> = Vec::new();
                if infos.len() < 96 {
                    unsafe extern "system" fn kid(h: HWND, data: LPARAM) -> BOOL {
                        let k = unsafe { &mut *(data.0 as *mut Vec<Rect>) };
                        unsafe {
                            if k.len() < 600 && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                                let mut wr = RECT::default();
                                if GetWindowRect(h, &mut wr).is_ok() && wr.right > wr.left && wr.bottom > wr.top {
                                    k.push(Rect::new(wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top));
                                }
                            }
                        }
                        TRUE
                    }
                    unsafe {
                        let _ = EnumChildWindows(hwnd, Some(kid), LPARAM(&mut kids as *mut _ as isize));
                    }
                }
                add(r, child_candidates(kids, r), &mut regions, &mut infos);
            }
        }
    }
    (Regions { regions }, infos)
}
