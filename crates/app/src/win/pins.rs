//! Image windows (pins) on Windows: layered windows showing `sp_pin::Pin`
//! frames, paste from the clipboard, close/recover, hide/show, session
//! restore.

use std::cell::RefCell;
use std::mem::size_of;

use sp_core::{Point, Rect, Rgba};
use sp_image::{Image, Order};
use sp_pin::{Background, Pin, PinEffect, Source};
use sp_snip::{Button, Input, Key};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDC, ReleaseDC, ScreenToClient, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::win::app::{Global, with_app};
use crate::win::{keys, output};

struct PinWin {
    hwnd: HWND,
    pin: Pin,
    /// Cursor over the client area (annotation tools change it).
    cursor: sp_snip::CursorShape,
}

#[derive(Default)]
struct Pins {
    shown: Vec<PinWin>,
    /// Remaining border-flash toggles per window.
    flashing: Vec<(HWND, u32)>,
    /// Closed pins that pasting brings back (newest last).
    closed: Vec<Pin>,
    /// Windows hidden by "Hide other images for now".
    hidden_others: Vec<HWND>,
    /// The image window with focus and the one before it (Ctrl+click
    /// includes the window that had focus in a new selection).
    focus: Option<HWND>,
    prev_focus: Option<HWND>,
    /// Clipboard sequence number when the last window was closed: pasting
    /// recovers closed windows only while the clipboard is unchanged.
    closed_seq: u32,
    hidden: bool,
    class_registered: bool,
}

thread_local! {
    static PINS: RefCell<Pins> = RefCell::new(Pins::default());
}

fn with_pins<R>(f: impl FnOnce(&mut Pins) -> R) -> Option<R> {
    PINS.with(|p| p.try_borrow_mut().ok().map(|mut g| f(&mut g)))
}

/// The image rectangle (screen) of an image window, for detection.
pub fn image_rect_of(h: HWND) -> Option<Rect> {
    with_pins(|p| p.shown.iter().find(|w| w.hwnd == h).map(|w| w.pin.image_rect())).flatten()
}

pub fn is_pin(h: HWND) -> bool {
    with_pins(|p| p.shown.iter().any(|w| w.hwnd == h)).unwrap_or(false)
}

fn max_closed() -> usize {
    with_app(|a| a.cfg.settings.int("Paste2/max_hidden", 1).clamp(0, 100) as usize).unwrap_or(1)
}

fn register_class() {
    let done = with_pins(|p| std::mem::replace(&mut p.class_registered, true)).unwrap_or(true);
    if done {
        return;
    }
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(pin_proc),
            hInstance: inst.into(),
            lpszClassName: w!("SnipasteReimplPaster"),
            hCursor: LoadCursorW(None, IDC_SIZEALL).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class);
    }
}

/// Pushes a pin's frame to its layered window.
fn present(hwnd: HWND, pin: &Pin) {
    let frame = with_app(|a| pin.frame(&a.shaper)).unwrap_or_else(|| pin.frame(&sp_paint::text::BoxShaper));
    let r = pin.window_rect();
    present_frame(hwnd, &frame, Point::new(r.x, r.y), pin.window_alpha());
}

/// Shows a rendered frame (premultiplied BGRA) at a screen position.
fn present_frame(hwnd: HWND, frame: &Image, at: Point, alpha: u8) {
    let (w, h) = (frame.width(), frame.height());
    unsafe {
        let screen = GetDC(HWND::default());
        let mem = CreateCompatibleDC(screen);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            std::ptr::copy_nonoverlapping(frame.data().as_ptr(), bits as *mut u8, frame.data().len());
            let old = SelectObject(mem, bmp);
            let pos = POINT { x: at.x, y: at.y };
            let size = SIZE { cx: w as i32, cy: h as i32 };
            let src = POINT::default();
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(hwnd, screen, Some(&pos), Some(&size), mem, Some(&src), windows::Win32::Foundation::COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp);
        }
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
    }
}

fn create_window(pin: Pin, flash: bool) -> HWND {
    register_class();
    let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
    if pin.topmost {
        ex |= WS_EX_TOPMOST;
    }
    if pin.click_through {
        ex |= WS_EX_TRANSPARENT;
    }
    let hwnd = unsafe {
        CreateWindowExW(ex, w!("SnipasteReimplPaster"), w!("Paster - snipaste-reimpl"), WS_POPUP, pin.pos.x, pin.pos.y, 1, 1, None, None, GetModuleHandleW(None).unwrap_or_default(), None)
            .unwrap_or_default()
    };
    if hwnd.is_invalid() {
        return hwnd;
    }
    crate::win::app::no_ime(hwnd);
    // Files, images and web images dropped on the window replace its image
    // (Shift: new windows).
    sp_win::drop::register(hwnd, Box::new(dropped));
    present(hwnd, &pin);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    with_pins(|p| p.shown.push(PinWin { hwnd, pin, cursor: sp_snip::CursorShape::Move }));
    if flash {
        start_flash(hwnd);
    }
    arm_animation(hwnd);
    hwnd
}

const ANIM_TIMER: usize = 2;

/// (Re)starts or stops a window's frame timer.
fn arm_animation(hwnd: HWND) {
    let hidden = with_pins(|p| p.hidden).unwrap_or(false);
    let delay = with_pins(|p| p.shown.iter().find(|w| w.hwnd == hwnd).and_then(|w| w.pin.frame_delay())).flatten();
    unsafe {
        match delay {
            Some(d) if !hidden => {
                SetTimer(hwnd, ANIM_TIMER, d, None);
            }
            _ => {
                let _ = KillTimer(hwnd, ANIM_TIMER);
            }
        }
    }
}

fn animation_tick(hwnd: HWND) {
    with_pins(|p| {
        if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
            w.pin.step_frame(1);
        }
    });
    redraw(hwnd);
    arm_animation(hwnd);
}

/// Applies a change to a window's animation, then redraws and re-arms it.
fn animation(hwnd: HWND, f: impl FnOnce(&mut Pin)) {
    with_pins(|p| {
        if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
            f(&mut w.pin);
        }
    });
    redraw(hwnd);
    arm_animation(hwnd);
}

/// The reference's flash: a ring in red, yellow, then green, 250 ms each.
const FLASH_COLORS: [Rgba; 3] = [Rgba::rgb(255, 0, 0), Rgba::rgb(255, 201, 14), Rgba::rgb(85, 213, 85)];

fn start_flash(hwnd: HWND) {
    with_pins(|p| {
        p.flashing.retain(|(h, _)| *h != hwnd);
        p.flashing.push((hwnd, FLASH_COLORS.len() as u32));
        if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
            w.pin.flash = Some(FLASH_COLORS[0]);
        }
    });
    redraw(hwnd);
    unsafe {
        SetTimer(hwnd, FLASH_TIMER, 250, None);
    }
}

/// The glow of windows without focus (`Paste/shadow_color`).
fn shadow_color() -> Rgba {
    with_app(|a| a.cfg.settings.color("Paste/shadow_color", Rgba::rgb(127, 127, 127))).unwrap_or(Rgba::rgb(127, 127, 127))
}

fn flash_on_paste() -> bool {
    with_app(|a| a.cfg.settings.bool("Paste2/flash_on_pasted", true)).unwrap_or(true)
}

const FLASH_TIMER: usize = 1;

/// One flash step: toggles the highlighted border until the count runs out.
fn flash_tick(hwnd: HWND) {
    let left = with_pins(|p| {
        let i = p.flashing.iter().position(|(h, _)| *h == hwnd)?;
        p.flashing[i].1 -= 1;
        let left = p.flashing[i].1;
        if left == 0 {
            p.flashing.remove(i);
        }
        if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
            w.pin.flash = (left > 0).then(|| FLASH_COLORS[FLASH_COLORS.len() - left as usize]);
        }
        Some(left)
    })
    .flatten()
    .unwrap_or(0);
    if left == 0 {
        unsafe {
            let _ = KillTimer(hwnd, FLASH_TIMER);
        }
    }
    redraw(hwnd);
}

/// Pins an image. `at` is the top-left of the image (not the window) in
/// screen coordinates; without it the image is centred on the cursor.
pub fn pin_image(img: Image, at: Option<Point>) {
    pin_with_source(img, Source::Snip, at);
}

fn pin_with_source(img: Image, source: Source, at: Option<Point>) {
    pin_full(img, source, at, None);
}

/// Pins an image file; animated GIF, APNG and WebP files play. Returns
/// whether the file was an image.
fn pin_file(path: &str, at: Option<Point>) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    if let Some(a) = sp_image::codec::decode_animation(&bytes, sp_pin::session::ANIMATION_BUDGET) {
        let first = a.frames[0].0.clone();
        pin_full(first, Source::File(path.to_string()), at, Some((a.frames, bytes)));
        return true;
    }
    match sp_image::codec::decode(&bytes) {
        Ok(img) => {
            pin_with_source(img.converted(Order::Bgra), Source::File(path.to_string()), at);
            true
        }
        Err(_) => false,
    }
}

type Frames = (Vec<(Image, u32)>, Vec<u8>);

/// Settings every window follows (new and restored ones): the unfocused
/// glow colour and the thumbnail options.
fn apply_pin_settings(pin: &mut Pin) {
    pin.shadow_color = shadow_color();
    let Some((tw, th, select, modifier, reset)) = with_app(|a| {
        let s = &a.cfg.settings;
        let d = (50.0 * pin.scale - 0.01).round() as i64;
        (s.int("Paste/thumbnail_width", d), s.int("Paste/thumbnail_height", d), s.int("Hotkey2/mouse_for_selection_thumbnail", 1), s.int("Hotkey2/mod_for_selection_thumbnail", 0), s.bool("Paste/reset_on_thumbnail", true))
    }) else {
        return;
    };
    pin.thumb_size = (tw.clamp(1, 5000) as i32, th.clamp(1, 5000) as i32);
    // The modifier index of the reference: none, Ctrl, Shift, Win, Alt.
    let m = sp_snip::Mods { ctrl: modifier == 1, shift: modifier == 2, win: modifier == 3, alt: modifier == 4 };
    pin.thumb_select = (select == 1).then_some(m);
    pin.reset_on_thumbnail = reset;
}

/// What a new window inherits from the one an image was dropped on.
#[derive(Clone, Copy)]
struct Inherit {
    opacity: u8,
    background: Background,
    shadow: bool,
    smooth: bool,
}

fn pin_full(img: Image, source: Source, at: Option<Point>, anim: Option<Frames>) -> Option<HWND> {
    pin_inheriting(img, source, at, anim, None)
}

fn pin_inheriting(img: Image, source: Source, at: Option<Point>, anim: Option<Frames>, inherit: Option<Inherit>) -> Option<HWND> {
    let (theme, shadow, smooth, opacity, bg) = with_app(|a| {
        let s = &a.cfg.settings;
        let bg = Background::from_index(s.int("Paste2/default_background_mode", 1), s.color("Paste2/custom_background_color", Rgba::WHITE));
        (a.cfg.theme(), s.bool("Paste2/show_shadow", true), s.bool("Paste2/smooth_scaling", true), s.int("Paste2/default_opacity", 100).clamp(10, 100), bg)
    })
    .unwrap_or((Rgba::rgb(32, 128, 240), true, true, 100, Background::Pseudo));
    let mut pin = Pin::new(img, source, Point::new(0, 0));
    pin.background = bg;
    if let Some((frames, bytes)) = anim {
        pin.set_animation(frames, bytes);
    }
    pin.theme = theme;
    pin.shadow = shadow;
    pin.smooth = smooth;
    pin.opacity = (opacity * 255 / 100) as u8;
    if let Some(i) = inherit {
        pin.opacity = i.opacity;
        pin.background = i.background;
        pin.shadow = i.shadow;
        pin.smooth = i.smooth;
    }
    let m = pin.margin();
    let (w, h) = pin.view_size();
    pin.pos = match at {
        Some(p) => Point::new(p.x - m, p.y - m),
        None => {
            let mut c = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut c);
            }
            Point::new(c.x - w as i32 / 2 - m, c.y - h as i32 / 2 - m)
        }
    };
    (pin.screen, pin.scale) = sp_win::screen::work_area_at(Point::new(pin.pos.x + m, pin.pos.y + m));
    apply_pin_settings(&mut pin);
    if with_pins(|p| p.hidden).unwrap_or(false) {
        set_hidden(false);
    }
    let hwnd = create_window(pin, flash_on_paste());
    save_session();
    Some(hwnd)
}

/// The paste command / hotkey.
pub fn paste_clipboard() {
    // A closed pin comes back first.
    // Closed windows come back while the clipboard is unchanged since the
    // last close; anything copied since is pasted instead.
    let seq = sp_win::clipboard::sequence();
    let recovered = with_pins(|p| if p.closed_seq == seq { p.closed.pop() } else { None }).flatten();
    if let Some(pin) = recovered {
        log!("paste: recovered a closed image window ({} more closed)", with_pins(|p| p.closed.len()).unwrap_or(0));
        create_window(pin, flash_on_paste());
        save_session();
        return;
    }
    let owner = with_app(|a| a.msg).unwrap_or_default();
    let Some(content) = sp_win::clipboard::read(owner) else {
        log!("paste: nothing usable on the clipboard; formats: [{}]", sp_win::clipboard::formats(owner).join(", "));
        return;
    };
    log!(
        "paste: {}",
        match &content {
            sp_win::clipboard::Content::Image(b) => format!("image, {} bytes", b.len()),
            sp_win::clipboard::Content::Files(f) => format!("{} file(s)", f.len()),
            sp_win::clipboard::Content::Html(h) => format!("HTML, {} bytes", h.len()),
            sp_win::clipboard::Content::Text(t) => format!("text, {} chars", t.chars().count()),
        }
    );
    match content {
        sp_win::clipboard::Content::Image(bytes) => {
            if let Ok(img) = sp_image::codec::decode(&bytes) {
                pin_with_source(img.converted(Order::Bgra), Source::Image, None);
            }
        }
        sp_win::clipboard::Content::Files(files) => {
            let never_paths = with_app(|a| a.cfg.settings.bool("Paste2/do_not_paste_file_path", true)).unwrap_or(true);
            let mut any = false;
            for f in &files {
                any |= pin_file(f, None);
            }
            if !any && !never_paths {
                let text = files.join("\n");
                pin_text(&text, Source::Text(text.clone()));
            }
        }
        sp_win::clipboard::Content::Html(html) => {
            pin_html(&html, None);
        }
        sp_win::clipboard::Content::Text(text) => {
            if let Some(c) = Rgba::parse_loose(&text) {
                pin_with_source(color_card(c), Source::Color(c), None);
            } else {
                pin_text(text.trim(), Source::Text(text.clone()));
            }
        }
    }
}

/// `paste --plain/--html/--files/--clipboard [--pos X Y]`.
pub fn paste_command(p: sp_cli::PasteArgs) {
    let at = p.pos.map(|(x, y)| Point::new(x, y));
    match p.source {
        sp_cli::PasteSource::Clipboard => paste_clipboard(),
        sp_cli::PasteSource::Plain(t) => pin_text_at(&t, Source::Text(t.clone()), at),
        sp_cli::PasteSource::Html(h) => pin_html(&h, at),
        sp_cli::PasteSource::Files(files) => {
            for f in files {
                pin_file(&f, at);
            }
        }
    }
}

fn pin_text(text: &str, source: Source) {
    pin_text_at(text, source, None);
}

fn pin_text_at(text: &str, source: Source, at: Option<Point>) {
    if text.trim().is_empty() {
        return;
    }
    let scale = scale_at(at);
    let img = with_app(|a| crate::textimg::render(text, &a.cfg, scale, &a.shaper)).unwrap_or_else(|| Image::new(1, 1, Order::Bgra));
    pin_with_source(img, source, at);
}

/// Display scale where a window will appear (`at`, else the cursor).
fn scale_at(at: Option<Point>) -> f32 {
    let mut c = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut c);
    }
    sp_win::screen::work_area_at(at.unwrap_or(Point::new(c.x, c.y))).1
}

/// The text of an HTML fragment (clipboard "HTML Format" included).
pub fn html_to_text(html: &str) -> String {
    sp_text::to_plain_text(html)
}

/// Pins HTML as rich text (`Paste/ignore_text_format`: as plain text).
fn pin_html(html: &str, at: Option<Point>) {
    let plain = with_app(|a| a.cfg.settings.bool("Paste2/ignore_text_format", false)).unwrap_or(false);
    if plain {
        pin_text_at(&html_to_text(html), Source::Html(html.to_string()), at);
        return;
    }
    let mut c = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut c);
    }
    let (area, scale) = sp_win::screen::work_area_at(at.unwrap_or(Point::new(c.x, c.y)));
    let max_width = (900.0 * scale).min(area.width as f32 * 0.8);
    let t = std::time::Instant::now();
    let Some(img) = with_app(|a| crate::textimg::render_html(html, &a.cfg, scale, max_width, &a.shaper)) else {
        log!("paste: HTML not rendered (application state busy)");
        return;
    };
    log!("paste: HTML rendered {}x{} in {:.0} ms", img.width(), img.height(), t.elapsed().as_secs_f64() * 1e3);
    if img.width() <= 1 && img.height() <= 1 {
        log!("paste: the HTML has no visible content; pasting its text");
        pin_text_at(&html_to_text(html), Source::Html(html.to_string()), at);
        return;
    }
    pin_with_source(img, Source::Html(html.to_string()), at);
}

fn color_card(c: Rgba) -> Image {
    let mut img = Image::filled(200, 120, Order::Bgra, Rgba::WHITE);
    let swatch = Image::filled(200, 80, Order::Bgra, c);
    img.paste(&swatch, 0, 0);
    let text = format!("{}  {}", c.format(sp_core::ColorFormat::Hex), c.format(sp_core::ColorFormat::Rgb));
    with_app(|a| {
        let r = Rect::new(0, 80, 200, 40);
        sp_snip::snipper::draw_label(&mut img, r, &text, 14.0, Rgba::BLACK, Rgba::WHITE, &a.shaper);
    });
    img
}

fn set_hidden(hidden: bool) {
    let hwnds: Vec<HWND> = with_pins(|p| {
        p.hidden = hidden;
        p.shown.iter().map(|w| w.hwnd).collect()
    })
    .unwrap_or_default();
    for h in hwnds {
        unsafe {
            let _ = ShowWindow(h, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }
        // Hidden animations stop drawing.
        arm_animation(h);
    }
}

pub fn hidden() -> bool {
    with_pins(|p| p.hidden).unwrap_or(false)
}

pub fn set_hidden_pub(hidden: bool) {
    set_hidden(hidden);
}

pub fn on_global(g: Global) {
    match g {
        Global::Paste => paste_clipboard(),
        Global::HideShow => {
            let h = with_pins(|p| p.hidden).unwrap_or(false);
            set_hidden(!h);
        }
        _ => {}
    }
}

/// A drop on an image window, as the reference handles it: new windows
/// appear at this window's image (each further one 20 px lower right, and
/// the first too when the original stays), inheriting its opacity,
/// background, shadow and smoothing; then this window is closed
/// (recoverable) unless Shift is held or `Paste/drag_n_drop_no_replace`.
/// Content, first kind found: local files (images, else their paths as
/// text), image data, web links (a placeholder showing the address until
/// the image is downloaded), HTML, text. Ignored while annotating.
fn dropped(hwnd: HWND, d: sp_win::drop::Dropped) {
    let Some((annotating, image_at, inherit, scale)) = with_pins(|p| {
        p.shown.iter().find(|w| w.hwnd == hwnd).map(|w| {
            let r = w.pin.image_rect();
            (w.pin.annotating(), Point::new(r.x, r.y), Inherit { opacity: w.pin.opacity, background: w.pin.background, shadow: w.pin.shadow, smooth: w.pin.smooth }, w.pin.scale)
        })
    })
    .flatten() else {
        return;
    };
    if annotating {
        return;
    }
    crate::log!("drop: {} file(s), {} url(s), html {}, image {}", d.files.len(), d.urls.len(), d.html.is_some(), d.image.is_some());
    let keep = d.shift || with_app(|a| a.cfg.settings.bool("Paste/drag_n_drop_no_replace", false)).unwrap_or(false);
    let step = (20.0 * scale - 0.01).round() as i32;
    let mut next = if keep { Point::new(image_at.x + step, image_at.y + step) } else { image_at };
    let mut advance = || {
        let p = next;
        next = Point::new(next.x + step, next.y + step);
        Some(p)
    };
    let web = |u: &String| u.starts_with("http://") || u.starts_with("https://");
    // The first image of dropped HTML is the original of dropped image data.
    let html_img = d.html.as_deref().and_then(|h| sp_win::drop::img_sources(h).into_iter().find(&web));
    let mut entries = 0usize;
    let count = if !d.files.is_empty() { d.files.len() } else if d.image.is_some() { 1 } else { d.urls.iter().filter(|u| web(u)).count().max(1) };
    if count >= 10 && !confirm(hwnd, &format!("Are you sure you want to pin all the images? (Number: {count})")) {
        return;
    }
    if !d.files.is_empty() {
        for f in &d.files {
            let Ok(bytes) = std::fs::read(f) else { continue };
            let at = advance();
            if is_image(&bytes) {
                show_image_bytes(bytes, Source::File(f.clone()), at, Some(inherit));
            } else {
                pin_text_at(f, Source::Text(f.clone()), at);
            }
            entries += 1;
        }
    } else if let Some(img) = d.image.clone().filter(|b| is_image(b)) {
        let w = show_image_bytes(img, Source::Snip, advance(), Some(inherit));
        if let (Some(w), Some(url)) = (w, html_img) {
            replace_by_url(w, url);
        }
        entries += 1;
    } else if d.urls.iter().any(web) {
        for u in d.urls.iter().filter(|u| web(u)) {
            if let Some(w) = pin_placeholder(u, advance(), inherit) {
                replace_by_url(w, u.clone());
            }
            entries += 1;
        }
    } else if let Some(h) = &d.html {
        pin_html(h, advance());
        entries += 1;
    } else if let Some(u) = d.urls.first() {
        pin_text_at(u, Source::Text(u.clone()), advance());
        entries += 1;
    }
    if entries > 0 && !keep {
        close(hwnd, false);
    }
}

fn confirm(owner: HWND, text: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO, MessageBoxW};
    unsafe { MessageBoxW(owner, &windows::core::HSTRING::from(text), w!("Snipaste"), MB_YESNO | MB_ICONQUESTION) == IDYES }
}

fn is_image(bytes: &[u8]) -> bool {
    image_format_known(bytes) && sp_image::codec::decode(bytes).is_ok()
}

/// Cheap signature check before a full decode.
fn image_format_known(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG") || b.starts_with(&[0xFF, 0xD8]) || b.starts_with(b"GIF8") || b.starts_with(b"BM") || (b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP") || b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") || b.starts_with(&[0, 0, 1, 0])
}

/// A window for encoded image bytes (animations play).
fn show_image_bytes(bytes: Vec<u8>, source: Source, at: Option<Point>, inherit: Option<Inherit>) -> Option<HWND> {
    let anim = sp_image::codec::decode_animation(&bytes, sp_pin::session::ANIMATION_BUDGET);
    let img = sp_image::codec::decode(&bytes).ok()?.converted(Order::Bgra);
    let frames = anim.map(|a| (a.frames, bytes));
    pin_inheriting(img, source, at, frames, inherit)
}

/// The placeholder of a web image: its address rendered as text.
fn pin_placeholder(url: &str, at: Option<Point>, inherit: Inherit) -> Option<HWND> {
    let scale = scale_at(at);
    let img = with_app(|a| crate::textimg::render(url, &a.cfg, scale, &a.shaper))?;
    pin_inheriting(img, Source::Text(url.to_string()), at, None, Some(inherit))
}

/// Downloads the image at `url` (up to `Misc/auto_download_max_image_size_mb`,
/// 20 MB) and puts it in place of `hwnd` — if that window is still shown
/// and unchanged. Failures are only logged, as in the reference.
fn replace_by_url(hwnd: HWND, url: String) {
    let max_mb = with_app(|a| a.cfg.settings.int("Misc/auto_download_max_image_size_mb", 20)).unwrap_or(20).max(0) as usize;
    let h = hwnd.0 as isize;
    std::thread::spawn(move || {
        let r = sp_win::http::get_image(&url, max_mb << 20);
        crate::win::commands::run_on_ui(move || {
            let hwnd = HWND(h as *mut _);
            let bytes = match r {
                Ok((b, _)) if is_image(&b) => b,
                Ok(_) => return crate::log!("download {url}: not an image"),
                Err(e) => return crate::log!("download {url}: {e}"),
            };
            let target = with_pins(|p| {
                p.shown.iter().find(|w| w.hwnd == hwnd).filter(|w| !p.hidden && w.pin.unmodified()).map(|w| {
                    let r = w.pin.image_rect();
                    (Point::new(r.x, r.y), Inherit { opacity: w.pin.opacity, background: w.pin.background, shadow: w.pin.shadow, smooth: w.pin.smooth })
                })
            })
            .flatten();
            let Some((at, inherit)) = target else { return crate::log!("download {url}: the window changed meanwhile") };
            if show_image_bytes(bytes, Source::Text(url.clone()), Some(at), Some(inherit)).is_some() {
                close(hwnd, true);
            }
        });
    });
}

/// Magnetic attachment while a window is dragged: the image's edges snap
/// to the work area's and to other image windows' edges within
/// `Paste/magnetic_attach_threshold` (20, DPI-scaled).
fn magnetic(hwnd: HWND, r: &mut windows::Win32::Foundation::RECT) {
    let Some((offset, size, scale, others)) = with_pins(|p| {
        let w = p.shown.iter().find(|w| w.hwnd == hwnd)?;
        if w.pin.annotating() {
            return None;
        }
        let (win, img) = (w.pin.window_rect(), w.pin.image_rect());
        // Windows moving along (the rest of a dragged selection) do not attract.
        let others: Vec<Rect> =
            p.shown.iter().filter(|o| o.hwnd != hwnd && !p.hidden_others.contains(&o.hwnd) && !(w.pin.selected && o.pin.selected)).map(|o| o.pin.image_rect()).collect();
        Some(((img.x - win.x, img.y - win.y), (img.width, img.height), w.pin.scale, others))
    })
    .flatten() else {
        return;
    };
    let threshold = with_app(|a| a.cfg.settings.int("Paste/magnetic_attach_threshold", 20)).unwrap_or(20);
    let t = (threshold as f32 * scale).round() as i32;
    if t <= 0 || keys::down(0x12) {
        // Alt drags freely.
        return;
    }
    let img = Rect::new(r.left + offset.0, r.top + offset.1, size.0, size.1);
    let (work, _) = sp_win::screen::work_area_at(Point::new(img.x + img.width / 2, img.y + img.height / 2));
    let (dx, dy) = sp_pin::magnetic_offset(img, work, &others, t);
    r.left += dx;
    r.right += dx;
    r.top += dy;
    r.bottom += dy;
}

/// "Hide other images for now": every other window is hidden until
/// "Show hidden images".
fn hide_others(keep: HWND) {
    let others: Vec<HWND> = with_pins(|p| {
        let v: Vec<HWND> = p.shown.iter().map(|w| w.hwnd).filter(|h| *h != keep && !p.hidden_others.contains(h)).collect();
        p.hidden_others.extend(v.iter().copied());
        v
    })
    .unwrap_or_default();
    for h in others {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

fn show_hidden_others() {
    let hwnds = with_pins(|p| std::mem::take(&mut p.hidden_others)).unwrap_or_default();
    for h in hwnds {
        if is_pin(h) {
            unsafe {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        }
    }
}

/// Makes every pin clickable again (`no-click-through`).
pub fn clear_click_through() {
    let hwnds: Vec<HWND> = with_pins(|p| {
        p.shown.iter_mut().filter(|w| w.pin.click_through).map(|w| {
            w.pin.click_through = false;
            w.hwnd
        }).collect()
    })
    .unwrap_or_default();
    for h in hwnds {
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_TRANSPARENT.0 as isize));
        }
    }
}

/// Toggles click-through of the pin under the cursor (or clears all).
pub fn toggle_click_through_at_cursor() {
    let mut c = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut c);
    }
    let hit = with_pins(|p| p.shown.iter().rev().find(|w| w.pin.window_rect().contains(Point::new(c.x, c.y))).map(|w| w.hwnd)).flatten();
    match hit {
        Some(h) => {
            let on = with_pins(|p| {
                p.shown.iter_mut().find(|w| w.hwnd == h).map(|w| {
                    w.pin.click_through = !w.pin.click_through;
                    w.pin.click_through
                })
            })
            .flatten()
            .unwrap_or(false);
            unsafe {
                let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
                let t = WS_EX_TRANSPARENT.0 as isize;
                SetWindowLongPtrW(h, GWL_EXSTYLE, if on { ex | t } else { ex & !t });
            }
        }
        None => clear_click_through(),
    }
}

fn redraw(hwnd: HWND) {
    // Render inside the registry borrow (no copy of the pin), present outside
    // it: UpdateLayeredWindow may send messages back to the window.
    let rendered = with_pins(|p| {
        let w = p.shown.iter().find(|w| w.hwnd == hwnd)?;
        let frame = with_app(|a| w.pin.frame(&a.shaper)).unwrap_or_else(|| w.pin.frame(&sp_paint::text::BoxShaper));
        let r = w.pin.window_rect();
        Some((frame, Point::new(r.x, r.y), w.pin.window_alpha()))
    })
    .flatten();
    if let Some((frame, at, alpha)) = rendered {
        present_frame(hwnd, &frame, at, alpha);
    }
}

/// The work area and display scale follow the window to its monitor.
fn update_screen(hwnd: HWND) {
    with_pins(|p| {
        if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
            let r = w.pin.image_rect();
            let (screen, scale) = sp_win::screen::work_area_at(Point::new(r.x + r.width / 2, r.y + r.height / 2));
            w.pin.screen = screen;
            w.pin.scale = scale;
        }
    });
}

/// A cheap copy of a pin for rendering (the image is shared by cloning once).
fn snapshot(p: &Pin) -> Pin {
    let mut c = Pin::new(p.image.clone(), p.source.clone(), p.pos);
    c.scene = p.scene.clone();
    c.zoom = p.zoom;
    c.opacity = p.opacity;
    c.rotation = p.rotation;
    c.flip_h = p.flip_h;
    c.flip_v = p.flip_v;
    c.inverted = p.inverted;
    c.grayscale = p.grayscale;
    c.smooth = p.smooth;
    c.shadow = p.shadow;
    c.thumb = p.thumb;
    c.click_through = p.click_through;
    c.topmost = p.topmost;
    c.background = p.background;
    c.scale = p.scale;
    c.theme = p.theme;
    c.active = p.active;
    c.flash = p.flash;
    c.shadow_color = p.shadow_color;
    c.show_annotations = p.show_annotations;
    c.selected = p.selected;
    c.anim = p.anim.clone();
    c
}

fn handle(hwnd: HWND, input: Input) {
    // Keys and the wheel act on the whole selection (not while annotating or cropping).
    if matches!(input, Input::KeyDown(..) | Input::Wheel(..)) {
        let busy = with_pins(|p| p.shown.iter().find(|w| w.hwnd == hwnd).map(|w| w.pin.annotating() || w.pin.cropping())).flatten().unwrap_or(true);
        let sel = targets(hwnd);
        if !busy && sel.len() > 1 {
            return handle_selection(hwnd, input, sel);
        }
    }
    let (fx, cropped) = with_pins(|p| {
        let w = p.shown.iter_mut().find(|w| w.hwnd == hwnd)?;
        let was = w.pin.cropping();
        let fx = w.pin.handle(input);
        Some((fx, was && !w.pin.cropping()))
    })
    .flatten()
    .unwrap_or_default();
    run_effects(hwnd, fx);
    if cropped {
        update_screen(hwnd);
        save_session();
    }
}

/// The selected windows, in stacking order of creation.
fn selection() -> Vec<HWND> {
    with_pins(|p| p.shown.iter().filter(|w| w.pin.selected).map(|w| w.hwnd).collect()).unwrap_or_default()
}

/// The windows an operation on `hwnd` applies to: the whole selection when
/// `hwnd` belongs to it.
fn targets(hwnd: HWND) -> Vec<HWND> {
    let sel = selection();
    if sel.contains(&hwnd) { sel } else { vec![hwnd] }
}

/// Applies `f` to the target windows of `hwnd` and redraws them.
fn each(hwnd: HWND, f: impl Fn(&mut Pin)) {
    for h in targets(hwnd) {
        animation(h, &f);
    }
}

/// One input for every selected window: the wheel zooms each around its
/// centre; only the window that got the input copies, saves or opens menus.
fn handle_selection(hwnd: HWND, input: Input, sel: Vec<HWND>) {
    let mut closing = None;
    for &h in &sel {
        let fx = with_pins(|p| {
            let w = p.shown.iter_mut().find(|w| w.hwnd == h)?;
            let input = match &input {
                Input::Wheel(_, d, m) if h != hwnd => {
                    let (win, img) = (w.pin.window_rect(), w.pin.image_rect());
                    Input::Wheel(sp_paint::Pt::new((img.x - win.x + img.width / 2) as f32, (img.y - win.y + img.height / 2) as f32), *d, *m)
                }
                i => i.clone(),
            };
            Some(w.pin.handle(input))
        })
        .flatten()
        .unwrap_or_default();
        let mut rest = Vec::new();
        for e in fx {
            match e {
                PinEffect::Close => closing = Some(false),
                PinEffect::Destroy => closing = Some(true),
                PinEffect::Redraw | PinEffect::Moved => rest.push(e),
                e if h == hwnd => rest.push(e),
                _ => {}
            }
        }
        run_effects(h, rest);
    }
    if let Some(destroy) = closing {
        close_many(hwnd, sel, destroy);
    }
}

/// Closes (or destroys) several windows, after asking when that is on.
fn close_many(owner: HWND, hwnds: Vec<HWND>, destroy: bool) {
    if hwnds.len() > 1 {
        let (key, text) = if destroy {
            ("Paste/ask_for_confirm_on_bulk_destroy", w!("All selected images will be destroyed permanently.\nAre you sure you want to proceed?"))
        } else {
            ("Paste/ask_for_confirm_on_bulk_close", w!("Are you sure you want to close all selected images?\nThis action cannot be undone."))
        };
        if with_app(|a| a.cfg.settings.bool(key, true)).unwrap_or(true) {
            use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO, MessageBoxW};
            if unsafe { MessageBoxW(owner, text, w!("Snipaste"), MB_YESNO | MB_ICONQUESTION) } != IDYES {
                return;
            }
        }
    }
    for h in hwnds {
        close(h, destroy);
    }
}

/// Clears the selection (a plain click on a window outside it).
fn clear_selection() {
    let was = with_pins(|p| {
        p.shown
            .iter_mut()
            .filter(|w| w.pin.selected)
            .map(|w| {
                w.pin.selected = false;
                w.hwnd
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    for h in was {
        redraw(h);
    }
}

fn toggle_select(hwnd: HWND) {
    let include_focus = with_app(|a| a.cfg.settings.bool("Paste/include_active_window_for_multiselection", true)).unwrap_or(true);
    let changed = with_pins(|p| {
        let none_selected = !p.shown.iter().any(|w| w.pin.selected);
        let mut changed = vec![hwnd];
        // The window that had focus joins a new selection.
        if none_selected && include_focus {
            if let Some(f) = p.prev_focus.filter(|f| *f != hwnd) {
                if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == f) {
                    w.pin.selected = true;
                    changed.push(f);
                }
            }
        }
        if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
            w.pin.selected = !w.pin.selected;
        }
        changed
    })
    .unwrap_or_default();
    for h in changed {
        redraw(h);
    }
}

fn select_all() {
    let all = with_pins(|p| {
        let hidden = p.hidden;
        let skip = p.hidden_others.clone();
        p.shown
            .iter_mut()
            .filter(|w| !hidden && !skip.contains(&w.hwnd))
            .map(|w| {
                w.pin.selected = true;
                w.hwnd
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    for h in all {
        redraw(h);
    }
}

/// "Export selected images to…".
fn export_selected(owner: HWND) {
    let imgs: Vec<Image> = targets(owner).into_iter().filter_map(content_of).collect();
    if !imgs.is_empty() {
        output::export_images(owner, imgs);
    }
}

/// While one selected window is dragged, the others follow it.
fn drag_selection(hwnd: HWND, to: &windows::Win32::Foundation::RECT) {
    let sel = selection();
    if sel.len() < 2 || !sel.contains(&hwnd) {
        return;
    }
    let mut now = windows::Win32::Foundation::RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut now) }.is_err() {
        return;
    }
    let (dx, dy) = (to.left - now.left, to.top - now.top);
    if (dx, dy) == (0, 0) {
        return;
    }
    let moved: Vec<(HWND, Rect)> = with_pins(|p| {
        p.shown
            .iter_mut()
            .filter(|w| w.pin.selected && w.hwnd != hwnd)
            .map(|w| {
                w.pin.pos = Point::new(w.pin.pos.x + dx, w.pin.pos.y + dy);
                (w.hwnd, w.pin.window_rect())
            })
            .collect()
    })
    .unwrap_or_default();
    for (h, r) in moved {
        unsafe {
            let _ = SetWindowPos(h, None, r.x, r.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// What copying, saving and exporting a window produce (a custom
/// background colour included).
fn content_of(hwnd: HWND) -> Option<Image> {
    let pin = with_pins(|p| p.shown.iter().find(|w| w.hwnd == hwnd).map(|w| snapshot(&w.pin))).flatten()?;
    with_app(|a| pin.output(&a.shaper))
}

fn run_effects(hwnd: HWND, fx: Vec<PinEffect>) {
    let mut drawn = false;
    for e in fx {
        match e {
            // One repaint per input (the effects come after the change).
            PinEffect::Redraw | PinEffect::Moved => {
                if !drawn {
                    redraw(hwnd);
                    drawn = true;
                }
            }
            PinEffect::ToggleSelect => toggle_select(hwnd),
            PinEffect::SelectAll => select_all(),
            PinEffect::BeginDrag => unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
                // After the modal move loop, record where the window ended up.
                let mut r = windows::Win32::Foundation::RECT::default();
                if GetWindowRect(hwnd, &mut r).is_ok() {
                    with_pins(|p| {
                        if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
                            w.pin.move_window_to(Point::new(r.left, r.top));
                        }
                    });
                }
                update_screen(hwnd);
            },
            PinEffect::Close => close(hwnd, false),
            PinEffect::Destroy => close(hwnd, true),
            PinEffect::Copy | PinEffect::CopyUnscaled => {
                if let Some(img) = content_of(hwnd) {
                    output::copy(&img);
                }
            }
            PinEffect::CopyText(t) => {
                let owner = with_app(|a| a.msg).unwrap_or_default();
                sp_win::clipboard::set_text(owner, &t);
            }
            PinEffect::Save | PinEffect::QuickSave | PinEffect::Print => {
                if let Some(img) = content_of(hwnd) {
                    let ctx = output::Context { title: String::new(), dpi: 96.0, origin: None };
                    match e {
                        // The dialog belongs to the image window.
                        PinEffect::Save => output::save_as_from(hwnd, img, &ctx),
                        PinEffect::QuickSave => output::perform(sp_snip::OutputKind::QuickSave, img, &ctx),
                        _ => output::perform(sp_snip::OutputKind::Print, img, &ctx),
                    }
                }
            }
            PinEffect::ReplaceFromClipboard => {
                let owner = with_app(|a| a.msg).unwrap_or_default();
                if let Some(sp_win::clipboard::Content::Image(b)) = sp_win::clipboard::read(owner) {
                    if let Ok(img) = sp_image::codec::decode(&b) {
                        with_pins(|p| {
                            if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
                                w.pin.image = img.converted(Order::Bgra);
                                w.pin.scene.clear_all();
                            }
                        });
                        redraw(hwnd);
                    }
                }
            }
            PinEffect::Menu(p) => menu(hwnd, p),
            PinEffect::OpenPreferences => crate::win::prefs::open(),
            PinEffect::PickColor(c) => {
                if let Some(c) = crate::win::dialogs::pick_color(hwnd, c) {
                    handle(hwnd, Input::ColorPicked(c));
                }
            }
            PinEffect::Cursor(c) => {
                let scale = with_pins(|p| {
                    let w = p.shown.iter_mut().find(|w| w.hwnd == hwnd)?;
                    w.cursor = c;
                    Some(w.pin.scale)
                })
                .flatten()
                .unwrap_or(1.0);
                crate::win::app::set_cursor(c, scale);
            }
            PinEffect::EditText { at, size, color } => {
                let origin = with_pins(|p| p.shown.iter().find(|w| w.hwnd == hwnd).map(|w| w.pin.window_rect())).flatten();
                if let Some(r) = origin {
                    let done: crate::win::textbox::Done = Box::new(move |text| {
                        handle(hwnd, match text {
                            Some(t) => Input::TextCommitted(t),
                            None => Input::TextCancelled,
                        })
                    });
                    crate::win::textbox::open(hwnd, r.x + at.x, r.y + at.y, size, color, done);
                }
            }
        }
    }
}

fn close(hwnd: HWND, destroy: bool) {
    let max = max_closed();
    let pin = with_pins(|p| {
        let i = p.shown.iter().position(|w| w.hwnd == hwnd)?;
        Some(p.shown.remove(i).pin)
    })
    .flatten();
    with_pins(|p| {
        p.flashing.retain(|(h, _)| *h != hwnd);
        p.hidden_others.retain(|h| *h != hwnd);
        if p.focus == Some(hwnd) {
            p.focus = None;
        }
        if p.prev_focus == Some(hwnd) {
            p.prev_focus = None;
        }
    });
    if crate::win::textbox::owner() == Some(hwnd) {
        crate::win::textbox::discard();
    }
    sp_win::drop::revoke(hwnd);
    unsafe {
        let _ = KillTimer(hwnd, FLASH_TIMER);
        let _ = KillTimer(hwnd, ANIM_TIMER);
        let _ = DestroyWindow(hwnd);
    }
    if let (Some(mut pin), false) = (pin, destroy) {
        pin.flash = None;
        pin.set_annotating(false);
        with_pins(|p| {
            p.closed.push(pin);
            p.closed_seq = sp_win::clipboard::sequence();
            while p.closed.len() > max {
                p.closed.remove(0);
            }
        });
    }
    save_session();
}

fn menu(hwnd: HWND, at: Point) {
    let anim = with_pins(|p| p.shown.iter().find(|w| w.hwnd == hwnd).and_then(|w| w.pin.anim.as_ref().map(|a| (a.playing, a.speed)))).flatten();
    let Some((shadow, smooth, topmost, inverted, gray, annotating)) = with_pins(|p| {
        p.shown.iter().find(|w| w.hwnd == hwnd).map(|w| (w.pin.shadow, w.pin.smooth, w.pin.topmost, w.pin.inverted, w.pin.grayscale, w.pin.annotating()))
    })
    .flatten() else {
        return;
    };
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let (file, has_items, show_items, background, others_hidden) = with_pins(|p| {
        let w = p.shown.iter().find(|w| w.hwnd == hwnd)?;
        let file = if let Source::File(f) = &w.pin.source { Some(f.clone()) } else { None };
        Some((file, !w.pin.scene.is_empty(), w.pin.show_annotations, w.pin.background, !p.hidden_others.is_empty()))
    })
    .flatten()
    .unwrap_or((None, false, true, Background::Transparent, false));
    let selected = selection().len();
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(m, MF_STRING, 1, w!("Copy\tCtrl+C"));
        let _ = AppendMenuW(m, MF_STRING, 2, w!("Save image as...\tCtrl+S"));
        let _ = AppendMenuW(m, MF_STRING, 4, w!("Extract text (OCR)"));
        let _ = AppendMenuW(m, MF_STRING, 8, w!("Crop"));
        if file.is_some() {
            let _ = AppendMenuW(m, MF_STRING, 5, w!("Copy file path"));
            let _ = AppendMenuW(m, MF_STRING, 6, w!("Show in folder"));
        }
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING | check(annotating), 3, w!("Annotate\tSpace"));
        if has_items {
            let _ = AppendMenuW(m, MF_STRING | check(show_items), 7, w!("Show annotations"));
        }
        let groups = crate::win::groups::move_submenu();
        let _ = AppendMenuW(m, MF_POPUP, groups.0 as usize, w!("Move to group"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        if let Some((playing, speed)) = anim {
            let _ = AppendMenuW(m, MF_STRING, 80, if playing { w!("Pause") } else { w!("Play") });
            let _ = AppendMenuW(m, MF_STRING, 81, w!("Previous frame"));
            let _ = AppendMenuW(m, MF_STRING, 82, w!("Next frame"));
            let speeds = CreatePopupMenu().unwrap_or_default();
            for (i, v) in sp_pin::ANIMATION_SPEEDS.iter().enumerate() {
                let _ = AppendMenuW(speeds, MF_STRING | check((v - speed).abs() < 1e-3), 90 + i, &windows::core::HSTRING::from(format!("{v}×")));
            }
            let _ = AppendMenuW(m, MF_POPUP, speeds.0 as usize, w!("Speed"));
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        }
        let zoom = CreatePopupMenu().unwrap_or_default();
        for (id, label) in [(30, w!("33.3%")), (31, w!("50%")), (32, w!("100%")), (33, w!("200%"))] {
            let _ = AppendMenuW(zoom, MF_STRING, id, label);
        }
        let _ = AppendMenuW(zoom, MF_STRING, 34, w!("Custom..."));
        let _ = AppendMenuW(m, MF_POPUP, zoom.0 as usize, w!("Zoom"));
        let opacity = CreatePopupMenu().unwrap_or_default();
        for (id, label) in [(40, w!("100%")), (41, w!("80%")), (42, w!("60%")), (43, w!("40%"))] {
            let _ = AppendMenuW(opacity, MF_STRING, id, label);
        }
        let _ = AppendMenuW(m, MF_POPUP, opacity.0 as usize, w!("Opacity"));
        let process = CreatePopupMenu().unwrap_or_default();
        let _ = AppendMenuW(process, MF_STRING, 50, w!("Rotate left\t1"));
        let _ = AppendMenuW(process, MF_STRING, 51, w!("Rotate right\t2"));
        let _ = AppendMenuW(process, MF_STRING, 52, w!("Horizontal flip\t3"));
        let _ = AppendMenuW(process, MF_STRING, 53, w!("Vertical flip\t4"));
        let _ = AppendMenuW(process, MF_STRING | check(gray), 54, w!("Grayscale\t5"));
        let _ = AppendMenuW(process, MF_STRING | check(inverted), 55, w!("Invert color\t6"));
        let _ = AppendMenuW(m, MF_POPUP, process.0 as usize, w!("Image processing"));
        let bg = CreatePopupMenu().unwrap_or_default();
        for (id, label, on) in [
            (100, w!("Transparent"), background == Background::Transparent),
            (101, w!("Pseudo transparent"), background == Background::Pseudo),
            (102, w!("Dark checkerboard"), background == Background::DarkChecker),
            (103, w!("Light checkerboard"), background == Background::LightChecker),
            (104, w!("Custom color..."), matches!(background, Background::Color(_))),
        ] {
            let _ = AppendMenuW(bg, MF_STRING | check(on), id, label);
        }
        let _ = AppendMenuW(m, MF_POPUP, bg.0 as usize, w!("Background mode"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING | check(shadow), 60, w!("Shadow"));
        let _ = AppendMenuW(m, MF_STRING | check(smooth), 61, w!("Smoothing"));
        let _ = AppendMenuW(m, MF_STRING | check(topmost), 62, w!("Stay on top"));
        let _ = AppendMenuW(m, MF_STRING, 63, w!("Mouse click-through"));
        let _ = AppendMenuW(m, MF_STRING, 66, w!("Select all images\tCtrl+A"));
        if selected > 0 {
            let _ = AppendMenuW(m, MF_STRING, 67, &windows::core::HSTRING::from(format!("Export selected images to... ({selected})")));
        }
        let _ = AppendMenuW(m, MF_STRING, 64, w!("Hide other images for now"));
        if others_hidden {
            let _ = AppendMenuW(m, MF_STRING, 65, w!("Show hidden images"));
        }
        let _ = AppendMenuW(m, MF_STRING, 72, w!("Preferences...\tCtrl+Shift+P"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, 70, w!("Close\tEsc"));
        let _ = AppendMenuW(m, MF_STRING, 71, w!("Destroy\tShift+Esc"));
        let mut pt = POINT { x: at.x, y: at.y };
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None).0;
        let _ = DestroyMenu(m);
        let key = |k: char| handle(hwnd, Input::KeyDown(Key::Char(k), sp_snip::Mods::NONE));
        match cmd {
            1 => run_effects(hwnd, vec![PinEffect::Copy]),
            2 => run_effects(hwnd, vec![PinEffect::Save]),
            4 => {
                if let Some(img) = content_of(hwnd) {
                    crate::win::commands::ocr_image(img);
                }
            }
            5 => {
                if let Some(f) = &file {
                    let owner = with_app(|a| a.msg).unwrap_or_default();
                    sp_win::clipboard::set_text(owner, f);
                }
            }
            6 => {
                if let Some(f) = &file {
                    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{f}")).spawn();
                }
            }
            7 => each(hwnd, |p| p.show_annotations = !show_items),
            8 => animation(hwnd, |p| p.begin_crop()),
            66 => select_all(),
            67 => export_selected(hwnd),
            34 => {
                let cur = with_pins(|p| p.shown.iter().find(|w| w.hwnd == hwnd).map(|w| w.pin.zoom)).flatten().unwrap_or(1.0);
                if let Some((v, _)) = crate::win::dialogs::prompt("Zoom", "Zoom (%):", &format!("{:.0}", cur * 100.0), None) {
                    if let Ok(pct) = v.trim().trim_end_matches('%').trim().parse::<f32>() {
                        each(hwnd, |p| p.zoom_centered(pct / 100.0));
                    }
                }
            }
            100..=103 => each(hwnd, |p| p.background = [Background::Transparent, Background::Pseudo, Background::DarkChecker, Background::LightChecker][(cmd - 100) as usize]),
            104 => {
                // Previewed at once; the selection takes the colour, Cancel restores.
                let previous: Vec<(HWND, Background)> =
                    targets(hwnd).into_iter().filter_map(|h| with_pins(|p| p.shown.iter().find(|w| w.hwnd == h).map(|w| (h, w.pin.background))).flatten()).collect();
                let start = if let Background::Color(c) = background { c } else { Rgba::WHITE };
                each(hwnd, |p| p.background = Background::Color(start));
                match crate::win::dialogs::pick_color(hwnd, start) {
                    Some(c) => each(hwnd, |p| p.background = Background::Color(Rgba::rgba(c.r, c.g, c.b, start.a))),
                    None => {
                        for (h, b) in previous {
                            animation(h, |p| p.background = b);
                        }
                    }
                }
                save_session();
            }
            64 => hide_others(hwnd),
            65 => show_hidden_others(),
            72 => crate::win::prefs::open(),
            id if id as usize == crate::win::groups::MOVE_NEW => crate::win::groups::move_pin(hwnd, None),
            id if (crate::win::groups::MOVE_BASE..crate::win::groups::MOVE_NEW).contains(&(id as usize)) => {
                crate::win::groups::move_pin(hwnd, Some(id as usize - crate::win::groups::MOVE_BASE))
            }
            3 => {
                with_pins(|p| {
                    if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
                        w.pin.set_annotating(!annotating);
                    }
                });
                redraw(hwnd);
            }
            30..=33 => {
                let z = [0.333, 0.5, 1.0, 2.0][(cmd - 30) as usize];
                each(hwnd, |p| p.zoom_centered(z));
            }
            40..=43 => {
                let o = [255u8, 204, 153, 102][(cmd - 40) as usize];
                each(hwnd, |p| p.opacity = o);
            }
            80 => animation(hwnd, |p| {
                let on = p.anim.as_ref().is_some_and(|a| !a.playing);
                p.set_playing(on);
            }),
            81 | 82 => animation(hwnd, |p| {
                p.set_playing(false);
                p.step_frame(if cmd == 81 { -1 } else { 1 });
            }),
            90..=95 => animation(hwnd, |p| p.set_speed(sp_pin::ANIMATION_SPEEDS[(cmd - 90) as usize])),
            50 => key('1'),
            51 => key('2'),
            52 => key('3'),
            53 => key('4'),
            54 => key('5'),
            55 => key('6'),
            60..=62 => {
                // The clicked window's state decides for the whole selection.
                let on = match cmd {
                    60 => !shadow,
                    61 => !smooth,
                    _ => !topmost,
                };
                for h in targets(hwnd) {
                    animation(h, |p| match cmd {
                        60 => p.shadow = on,
                        61 => p.smooth = on,
                        _ => p.topmost = on,
                    });
                    if cmd == 62 {
                        let _ = SetWindowPos(h, if on { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                }
            }
            63 => {
                with_pins(|p| {
                    if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
                        w.pin.click_through = true;
                    }
                });
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_TRANSPARENT.0 as isize);
            }
            70 => close_many(hwnd, targets(hwnd), false),
            71 => close_many(hwnd, targets(hwnd), true),
            _ => {}
        }
    }
}

fn local_pt(lp: LPARAM) -> sp_paint::Pt {
    sp_paint::Pt::new((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32)
}

unsafe extern "system" fn pin_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mods = |wp: WPARAM| sp_snip::Mods { shift: wp.0 & 0x4 != 0, ctrl: wp.0 & 0x8 != 0, alt: keys::down(0x12), win: false };
    match msg {
        WM_LBUTTONDOWN => {
            if wp.0 & 0x8 == 0 && !selection().contains(&hwnd) {
                clear_selection();
            }
            unsafe {
                let _ = SetFocus(hwnd);
                // Drawing keeps receiving the mouse outside the window.
                SetCapture(hwnd);
            }
            handle(hwnd, Input::Down(local_pt(lp), Button::Left, mods(wp)));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            handle(hwnd, Input::Up(local_pt(lp), Button::Left, mods(wp)));
            unsafe {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            handle(hwnd, Input::Move(local_pt(lp)));
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let shape = with_pins(|p| p.shown.iter().find(|w| w.hwnd == hwnd).map(|w| (w.cursor, w.pin.scale))).flatten();
            match shape {
                Some((c, scale)) => {
                    crate::win::app::set_cursor(c, scale);
                    LRESULT(1)
                }
                None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
            }
        }
        WM_LBUTTONDBLCLK | WM_NCLBUTTONDBLCLK => {
            handle(hwnd, Input::DoubleClick(local_pt(lp), Button::Left, keys::mods()));
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            handle(hwnd, Input::Down(local_pt(lp), Button::Middle, mods(wp)));
            LRESULT(0)
        }
        // Right button: a drag selects a thumbnail, a click opens the menu.
        WM_RBUTTONDOWN => {
            unsafe {
                SetCapture(hwnd);
            }
            handle(hwnd, Input::Down(local_pt(lp), Button::Right, mods(wp)));
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            unsafe {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            handle(hwnd, Input::Up(local_pt(lp), Button::Right, mods(wp)));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            let mut p = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
            }
            handle(hwnd, Input::Wheel(sp_paint::Pt::new(p.x as f32, p.y as f32), delta, mods(wp)));
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if let Some(k) = keys::key(wp.0 as u32) {
                handle(hwnd, Input::KeyDown(k, keys::mods()));
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wp.0 & 0xFFFF) != 0;
            let other = HWND(lp.0 as *mut _);
            with_pins(|p| {
                if let Some(w) = p.shown.iter_mut().find(|w| w.hwnd == hwnd) {
                    w.pin.active = active;
                }
                if active {
                    if p.focus != Some(hwnd) {
                        p.prev_focus = p.focus;
                        p.focus = Some(hwnd);
                    }
                } else if p.focus == Some(hwnd) && !p.shown.iter().any(|w| w.hwnd == other) {
                    // Focus left the image windows.
                    p.focus = None;
                    p.prev_focus = None;
                }
            });
            redraw(hwnd);
            LRESULT(0)
        }
        WM_MOVING => {
            let r = unsafe { &mut *(lp.0 as *mut windows::Win32::Foundation::RECT) };
            magnetic(hwnd, r);
            drag_selection(hwnd, r);
            LRESULT(1)
        }
        WM_EXITSIZEMOVE => {
            update_screen(hwnd);
            save_session();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == ANIM_TIMER => {
            animation_tick(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == FLASH_TIMER => {
            flash_tick(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

// ---- session restore ----

/// Saves the current group's windows (in the background).
pub fn save_session() {
    let Some(path) = crate::win::groups::current_record_path() else { return };
    let pins: Vec<Pin> = with_pins(|p| p.shown.iter().map(|w| snapshot(&w.pin)).collect()).unwrap_or_default();
    let seq = crate::win::groups::next_seq();
    std::thread::spawn(move || {
        let data = sp_pin::session::encode(pins.iter());
        crate::win::groups::write_record(&path, &data, seq);
    });
}

/// The current windows as a record (synchronously, for group switches).
pub fn encode_shown() -> Vec<u8> {
    with_pins(|p| sp_pin::session::encode(p.shown.iter().map(|w| &w.pin))).unwrap_or_default()
}

pub fn shown_count() -> usize {
    with_pins(|p| p.shown.len()).unwrap_or(0)
}

/// Closes every window without keeping it for recovery (group switch).
pub fn take_all() -> Vec<Pin> {
    let wins: Vec<PinWin> = with_pins(|p| {
        p.flashing.clear();
        p.closed.clear();
        std::mem::take(&mut p.shown)
    })
    .unwrap_or_default();
    let mut out = Vec::with_capacity(wins.len());
    for w in wins {
        if crate::win::textbox::owner() == Some(w.hwnd) {
            crate::win::textbox::discard();
        }
        sp_win::drop::revoke(w.hwnd);
        unsafe {
            let _ = KillTimer(w.hwnd, FLASH_TIMER);
            let _ = KillTimer(w.hwnd, ANIM_TIMER);
            let _ = DestroyWindow(w.hwnd);
        }
        let mut pin = w.pin;
        pin.set_annotating(false);
        out.push(pin);
    }
    out
}

/// Opens windows for restored or switched-to pins.
pub fn open_all(pins: Vec<Pin>, flash: bool) {
    if with_pins(|p| p.hidden).unwrap_or(false) {
        set_hidden(false);
    }
    let theme = with_app(|a| a.cfg.theme());
    for mut p in pins {
        if let Some(t) = theme {
            p.theme = t;
        }
        let r = p.image_rect();
        (p.screen, p.scale) = sp_win::screen::work_area_at(Point::new(r.x + r.width / 2, r.y + r.height / 2));
        apply_pin_settings(&mut p);
        create_window(p, flash);
    }
}

/// Takes one window out (moving it to another group).
pub fn remove(hwnd: HWND) -> Option<Pin> {
    let w = with_pins(|p| {
        let i = p.shown.iter().position(|w| w.hwnd == hwnd)?;
        p.flashing.retain(|(h, _)| *h != hwnd);
        Some(p.shown.remove(i))
    })
    .flatten()?;
    if crate::win::textbox::owner() == Some(hwnd) {
        crate::win::textbox::discard();
    }
    sp_win::drop::revoke(hwnd);
    unsafe {
        let _ = KillTimer(hwnd, FLASH_TIMER);
        let _ = KillTimer(hwnd, ANIM_TIMER);
        let _ = DestroyWindow(hwnd);
    }
    let mut pin = w.pin;
    pin.set_annotating(false);
    save_session();
    Some(pin)
}

/// Closes every window of the current group (recoverable with paste).
pub fn close_all() {
    let hwnds: Vec<HWND> = with_pins(|p| p.shown.iter().map(|w| w.hwnd).collect()).unwrap_or_default();
    for h in hwnds {
        close(h, false);
    }
}

// ---- self-test helpers ----

pub fn test_state() -> Vec<(HWND, Rect, f32, u32)> {
    with_pins(|p| p.shown.iter().map(|w| (w.hwnd, w.pin.window_rect(), w.pin.zoom, w.pin.rotation)).collect()).unwrap_or_default()
}

pub fn test_closed() -> usize {
    with_pins(|p| p.closed.len()).unwrap_or(0)
}

pub fn test_input(hwnd: HWND, input: Input) {
    handle(hwnd, input);
}

/// Selected windows and the image size of each window.
pub fn test_selection() -> (Vec<HWND>, Vec<(u32, u32)>) {
    let sizes = with_pins(|p| p.shown.iter().map(|w| (w.pin.image.width(), w.pin.image.height())).collect()).unwrap_or_default();
    (selection(), sizes)
}

/// The menu's "Crop".
pub fn test_begin_crop(hwnd: HWND) {
    animation(hwnd, |p| p.begin_crop());
}

/// Animation state of a window: (frame index, playing).
pub fn test_animation(hwnd: HWND) -> Option<(usize, bool)> {
    with_pins(|p| p.shown.iter().find(|w| w.hwnd == hwnd).and_then(|w| w.pin.anim.as_ref().map(|a| (a.index, a.playing)))).flatten()
}

pub fn test_pause(hwnd: HWND) {
    animation(hwnd, |p| p.set_playing(false));
}

/// The window bitmap of a pin (self-tests).
pub fn test_frame(hwnd: HWND) -> Option<Image> {
    with_pins(|p| {
        let w = p.shown.iter().find(|w| w.hwnd == hwnd)?;
        with_app(|a| w.pin.frame(&a.shaper))
    })
    .flatten()
}

/// Annotation state of a pin: (annotating, items, image rect and toolbar
/// buttons in window-local coordinates).
pub type AnnotationState = (bool, usize, Rect, Vec<(sp_snip::Action, Rect)>);

pub fn test_annotation(hwnd: HWND) -> Option<AnnotationState> {
    with_pins(|p| {
        let w = p.shown.iter().find(|w| w.hwnd == hwnd)?;
        let win = w.pin.window_rect();
        let loc = |r: Rect| Rect::new(r.x - win.x, r.y - win.y, r.width, r.height);
        let buttons = w.pin.bars().map(|(tb, _)| tb.items.iter().map(|(a, r)| (*a, loc(*r))).collect()).unwrap_or_default();
        Some((w.pin.annotating(), w.pin.scene.len(), loc(w.pin.image_rect()), buttons))
    })
    .flatten()
}
