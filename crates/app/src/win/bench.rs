//! Measurement and self-test modes. Neither shows anything on the user's
//! desktop: `--bench-capture` only captures into memory, `--selftest-snip`
//! runs the snipping window on a private hidden desktop.

use std::time::Instant;

use sp_core::{Point, Rect, Rgba};
use sp_image::{Image, Order};
use sp_paint::text::TextShaper;
use sp_snip::{Region, Regions, SnipConfig, SnipSource, Snipper};
use sp_win::text::GdiShaper;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, SetThreadDesktop};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT};
use windows::core::HSTRING;

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 * p) as usize).min(v.len() - 1)]
}

/// Times the steps from "hotkey" to "first frame composed" without any window.
pub fn capture(args: &[String]) -> i32 {
    sp_win::screen::enable_dpi_awareness();
    let n: usize = args.first().and_then(|s| s.parse().ok()).unwrap_or(20);
    let shaper = GdiShaper::default();
    let (mut cap, mut snap, mut prep, mut frame, mut total) = (vec![], vec![], vec![], vec![], vec![]);
    let mut size = (0, 0);
    for _ in 0..n {
        let t0 = Instant::now();
        let vs = sp_win::screen::virtual_screen();
        let origin = Point::new(vs.x, vs.y);
        let Some(screen) = sp_win::screen::capture(vs) else {
            eprintln!("capture failed");
            return 1;
        };
        let t1 = Instant::now();
        let monitors = sp_win::screen::monitors(origin);
        let opts = sp_win::screen::SnapshotOptions { exclude_pid: std::process::id(), own: &|_| None, exclude_exes: &[] };
        let (regions, _) = sp_win::screen::snapshot_regions(origin, &opts);
        let cursor = sp_win::screen::capture_cursor().map(|(i, p)| (i, Point::new(p.x - origin.x, p.y - origin.y)));
        let t2 = Instant::now();
        size = (screen.width(), screen.height());
        // SP_BENCH_NO_TIPS=1 measures without the key-binding tips panel.
        let cfg = SnipConfig { show_tips: std::env::var_os("SP_BENCH_NO_TIPS").is_none(), ..SnipConfig::default() };
        let s = Snipper::new(SnipSource { screen, monitors, regions, cursor }, cfg);
        let t3 = Instant::now();
        let mut back = Image::new(size.0, size.1, Order::Bgra);
        s.render(&mut back, s.bounds(), &shaper);
        let t4 = Instant::now();
        let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e3;
        cap.push(ms(t0, t1));
        snap.push(ms(t1, t2));
        prep.push(ms(t2, t3));
        frame.push(ms(t3, t4));
        total.push(ms(t0, t4));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // DXGI desktop duplication: cold (created per capture) and warm (kept).
    let (mut cold, mut warm) = (vec![], vec![]);
    for _ in 0..n.min(10) {
        let t = Instant::now();
        let ok = sp_win::dxgi::Duplication::new().and_then(|mut d| d.capture(200)).is_ok();
        if ok {
            cold.push(t.elapsed().as_secs_f64() * 1e3);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if let Ok(mut d) = sp_win::dxgi::Duplication::new() {
        let _ = d.capture(200);
        for _ in 0..n {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let t = Instant::now();
            // A frame is only delivered when something changed; time out quickly otherwise.
            if d.capture(100).is_ok() {
                warm.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
    }
    println!("{}x{} desktop, {n} runs (p50 / p90 ms)", size.0, size.1);
    if !cold.is_empty() {
        println!("  {:<30} {:7.2} / {:7.2}", "DXGI capture, cold", pct(&mut cold, 0.5), pct(&mut cold, 0.9));
    }
    if !warm.is_empty() {
        println!("  {:<30} {:7.2} / {:7.2}  ({} frames)", "DXGI capture, warm", pct(&mut warm.clone(), 0.5), pct(&mut warm, 0.9), warm.len());
    }
    for (label, v) in [("capture (BitBlt)", &mut cap), ("monitors + windows + cursor", &mut snap), ("prepare (mask copy)", &mut prep), ("first frame (full compose)", &mut frame), ("total", &mut total)] {
        println!("  {label:<30} {:7.2} / {:7.2}", pct(v, 0.5), pct(v, 0.9));
    }
    0
}

fn synthetic(w: u32, h: u32) -> SnipSource {
    let mut img = Image::new(w, h, Order::Bgra);
    for y in 0..h {
        for x in 0..w {
            let c = if (100..500).contains(&x) && (80..380).contains(&y) { Rgba::rgb(246, 246, 246) } else { Rgba::rgb((x / 4) as u8, 100, (y / 3) as u8) };
            img.set_pixel(x, y, c);
        }
    }
    let regions = Regions { regions: vec![Region { rect: Rect::new(100, 80, 400, 300), depth: 0, window: 0 }] };
    SnipSource { screen: img, monitors: vec![sp_snip::Monitor { rect: Rect::new(0, 0, w as i32, h as i32), scale: 1.0 }], regions, cursor: None }
}

fn lp(x: i32, y: i32) -> LPARAM {
    LPARAM(((y as u16 as isize) << 16) | (x as u16 as isize))
}

/// Opens Preferences on a hidden desktop and saves a picture of it.
/// A picture of a window (works on hidden desktops), opaque RGBA.
fn capture_window(hwnd: HWND) -> Option<Image> {
    use windows::Win32::Graphics::Gdi::{CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS};
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    unsafe {
        let mut rc = windows::Win32::Foundation::RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rc);
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let screen = GetDC(HWND::default());
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp);
        let _ = PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(2));
        let mut bmi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut data = vec![0u8; (w * h * 4) as usize];
        GetDIBits(dc, bmp, 0, h as u32, Some(data.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(dc);
        ReleaseDC(HWND::default(), screen);
        for px in data.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Some(Image::from_raw(w as u32, h as u32, Order::Bgra, data)?.converted(Order::Rgba))
    }
}

pub fn selftest_prefs(args: &[String]) -> i32 {
    let out = args.first().cloned().unwrap_or_else(|| "prefs.png".into());
    let r = std::thread::spawn(move || -> Result<String, String> {
        unsafe {
            let desk = CreateDesktopW(&HSTRING::from(format!("sp-selftest-prefs-{}", std::process::id())), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1000_0000, None).map_err(|e| e.to_string())?;
            SetThreadDesktop(desk).map_err(|e| e.to_string())?;
            sp_win::screen::enable_dpi_awareness();
            let (msg, snip_hwnd) = crate::win::app::create_windows().map_err(|e| e.to_string())?;
            crate::win::app::install(crate::win::app::App {
                cfg: crate::config::Config { settings: sp_settings::Settings::in_memory(), app_dir: std::env::temp_dir() },
                msg,
                snip_hwnd,
                shaper: GdiShaper::default(),
                snip: None,
                hotkeys: Vec::new(),
                cmds: None,
                recent_areas: Vec::new(),
                history_pos: None,
                test_mode: true,
                tray_added: false,
                dupl: None,
        crosshair: None,
        uia: None,
            });
            crate::win::prefs::open();
            let hwnd = crate::win::prefs::window().ok_or("no window")?;
            // Every tab: `out` for the first, `out` with `-N` for the others.
            let mut size = (0, 0);
            for page in 0..crate::win::prefs::page_count() {
                crate::win::prefs::test_show_page(page);
                let img = capture_window(hwnd).ok_or("capture failed")?;
                size = (img.width(), img.height());
                let path = if page == 0 { out.clone() } else { out.replace(".png", &format!("-{page}.png")) };
                std::fs::write(&path, sp_image::codec::encode_png(&img, &Default::default()).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            }
            // The Custom Snip dialog, next to it.
            if let Some(h) = crate::win::customsnip::test_open(crate::win::customsnip::Mode::Custom) {
                if let Some(img) = capture_window(h) {
                    let path = out.replace(".png", "-customsnip.png");
                    std::fs::write(&path, sp_image::codec::encode_png(&img, &Default::default()).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                }
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h);
            }
            let _ = CloseDesktop(desk);
            Ok(format!("preferences window {}x{} ({} tabs) saved to {out}", size.0, size.1, crate::win::prefs::page_count()))
        }
    })
    .join();
    match r {
        Ok(Ok(s)) => {
            println!("{s}");
            0
        }
        Ok(Err(e)) => {
            eprintln!("{e}");
            1
        }
        Err(_) => 1,
    }
}

/// `--selftest-download <url> [max bytes]`: the web-image download path.
pub fn selftest_download(args: &[String]) -> i32 {
    let Some(url) = args.first() else { return 2 };
    let max = args.get(1).and_then(|m| m.parse().ok()).unwrap_or(10 << 20);
    if args.get(2).is_some_and(|a| a == "image") {
        match sp_win::http::get_image(url, max) {
            Ok((b, t)) => println!("image {t}: {} bytes", b.len()),
            Err(e) => println!("refused: {e}"),
        }
        return 0;
    }
    match sp_win::http::get(url, max, 10_000) {
        Ok(b) => {
            let img = sp_image::codec::decode(&b).map(|i| format!("{}x{}", i.width(), i.height())).unwrap_or_else(|e| format!("not an image: {e}"));
            println!("downloaded {} bytes: {img}", b.len());
            0
        }
        Err(e) => {
            println!("download failed: {e}");
            1
        }
    }
}

/// OCR on rendered text (no window involved): Windows OCR, and the
/// built-in PP-OCR when its models are found (`--selftest-ocr [models dir]`).
pub fn selftest_ocr(args: &[String]) -> i32 {
    let img = crate::textimg::render_with(
        "Hello Snipaste 2026\n文字识别 测试",
        &sp_paint::FontSpec { size: 36.0, ..Default::default() },
        Rgba::BLACK,
        Rgba::WHITE,
        16,
        &GdiShaper::default(),
    );
    let models = args.first().map(std::path::PathBuf::from).unwrap_or_else(|| crate::win::commands::ocr_model_dir(&sp_settings::Settings::default()));
    let mut ok = true;
    for provider in ["win", "builtin"] {
        if provider == "builtin" && sp_ocr::ppocr::find_models(&models).is_none() {
            println!("builtin: no models in {}, skipped", models.display());
            continue;
        }
        let (img, models) = (img.clone(), models.clone());
        let t = std::time::Instant::now();
        let r = std::thread::spawn(move || crate::win::commands::recognize(provider, &models, ("", ""), &img)).join();
        match r {
            Ok(Ok(res)) => {
                // Windows OCR splits rarer CJK glyphs; only ours must get them.
                let pass = res.text().contains("Snipaste 2026") && (provider == "win" || res.text().contains("文字识别"));
                println!("{provider}: {:?} in {:.0?}{}", res.lines, t.elapsed(), if pass { "" } else { " MISMATCH" });
                ok &= pass;
            }
            Ok(Err(e)) => {
                eprintln!("{provider}: OCR failed: {e}");
                ok = false;
            }
            Err(_) => ok = false,
        }
    }
    if ok { 0 } else { 1 }
}

/// Pins on a hidden desktop: zoom, rotate, close/recover, destroy, text pins.
pub fn selftest_pin(_args: &[String]) -> i32 {
    on_hidden_desktop("pin", run_pin_selftest)
}

/// Image groups on a hidden desktop; records go to a temporary folder.
pub fn selftest_groups(_args: &[String]) -> i32 {
    on_hidden_desktop("groups", run_groups_selftest)
}

/// `--selftest-html <samples dir> <out dir>`: pins each HTML sample through
/// the paste path on a hidden desktop and saves the window pictures.
pub fn selftest_html(args: &[String]) -> i32 {
    HTML_ARGS.with(|a| *a.borrow_mut() = args.to_vec());
    let args = args.to_vec();
    let h = std::thread::spawn(move || -> Result<String, String> {
        unsafe {
            let desk = CreateDesktopW(&HSTRING::from(format!("sp-selftest-html-{}", std::process::id())), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1000_0000, None)
                .map_err(|e| format!("CreateDesktopW: {e}"))?;
            SetThreadDesktop(desk).map_err(|e| format!("SetThreadDesktop: {e}"))?;
            let r = run_html_selftest(&args);
            let _ = CloseDesktop(desk);
            r
        }
    });
    match h.join() {
        Ok(Ok(r)) => {
            println!("{r}");
            0
        }
        Ok(Err(e)) => {
            eprintln!("selftest failed: {e}");
            1
        }
        Err(_) => {
            eprintln!("selftest panicked");
            1
        }
    }
}

/// `--selftest-clipboard <samples dir> <out dir>`: the paste hotkey path
/// with each HTML sample on the clipboard. Runs in a private (unnamed)
/// window station, whose clipboard is not the user's.
pub fn selftest_clipboard(args: &[String]) -> i32 {
    use windows::Win32::System::StationsAndDesktops::{CreateWindowStationW, SetProcessWindowStation};
    let args = args.to_vec();
    let h = std::thread::spawn(move || -> Result<String, String> {
        unsafe {
            let winsta = CreateWindowStationW(windows::core::PCWSTR::null(), 0, 0x37F /* WINSTA_ALL_ACCESS */, None).map_err(|e| format!("CreateWindowStationW: {e}"))?;
            SetProcessWindowStation(winsta).map_err(|e| format!("SetProcessWindowStation: {e}"))?;
            let desk = CreateDesktopW(&HSTRING::from("Default"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1000_0000, None).map_err(|e| format!("CreateDesktopW: {e}"))?;
            SetThreadDesktop(desk).map_err(|e| format!("SetThreadDesktop: {e}"))?;
            run_clipboard_selftest(&args)
        }
    });
    match h.join() {
        Ok(Ok(r)) => {
            println!("{r}");
            0
        }
        Ok(Err(e)) => {
            eprintln!("selftest failed: {e}");
            1
        }
        Err(_) => {
            eprintln!("selftest panicked");
            1
        }
    }
}

fn run_clipboard_selftest(args: &[String]) -> Result<String, String> {
    use crate::win::pins;
    let (Some(dir), Some(out)) = (args.first(), args.get(1)) else { return Err("usage: --selftest-clipboard <samples dir> <out dir>".into()) };
    install_test_app()?;
    let owner = crate::win::app::with_app(|a| a.msg).ok_or("no app")?;
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    files.sort();
    let mut report = Vec::new();
    for f in files {
        let html = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
        let name = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if !sp_win::clipboard::set_html(owner, &html, &sp_text::to_plain_text(&html)) {
            report.push(format!("{name}: could not set the clipboard"));
            continue;
        }
        let kind = match sp_win::clipboard::read(owner) {
            Some(sp_win::clipboard::Content::Html(_)) => "html",
            Some(sp_win::clipboard::Content::Text(_)) => "text",
            Some(sp_win::clipboard::Content::Image(_)) => "image",
            Some(sp_win::clipboard::Content::Files(_)) => "files",
            None => "nothing",
        };
        let before = pins::test_state().len();
        let t = std::time::Instant::now();
        pins::paste_clipboard();
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let state = pins::test_state();
        if state.len() != before + 1 {
            report.push(format!("{name}: read as {kind}, NO WINDOW ({ms:.0} ms)"));
            continue;
        }
        if let Some(frame) = pins::test_frame(state.last().unwrap().0) {
            let png = sp_image::codec::encode_png(&frame, &Default::default()).map_err(|e| e.to_string())?;
            std::fs::write(std::path::Path::new(out).join(format!("clip-{name}.png")), png).map_err(|e| e.to_string())?;
            report.push(format!("{name}: read as {kind}, {}x{} in {ms:.0} ms", frame.width(), frame.height()));
        }
    }
    // The paste key after closing a window: new clipboard content wins;
    // with the clipboard unchanged the closed window comes back.
    let text_size = |h: HWND| pins::test_state().iter().find(|s| s.0 == h).map(|s| (s.1.width, s.1.height));
    sp_win::clipboard::set_text(owner, "first");
    pins::paste_clipboard();
    let first = pins::test_state().last().ok_or("no window")?.0;
    let first_size = text_size(first);
    pins::test_input(first, sp_snip::Input::KeyDown(sp_snip::Key::Esc, sp_snip::Mods::NONE));
    sp_win::clipboard::set_text(owner, "the second, longer text");
    pins::paste_clipboard();
    let second = pins::test_state().last().ok_or("no window")?.0;
    if pins::test_closed() != 1 || text_size(second) == first_size {
        return Err("the paste key brought back the closed window instead of the new clipboard".into());
    }
    pins::test_input(second, sp_snip::Input::KeyDown(sp_snip::Key::Esc, sp_snip::Mods::NONE));
    let n = pins::test_state().len();
    pins::paste_clipboard();
    if pins::test_state().len() != n + 1 || pins::test_closed() != 0 {
        return Err("with the clipboard unchanged the closed window did not come back".into());
    }
    report.push("paste key: new clipboard pasted after a close; unchanged clipboard recovers".into());
    Ok(report.join("\n"))
}

thread_local! {
    static HTML_ARGS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn run_html_selftest(args: &[String]) -> Result<String, String> {
    use crate::win::pins;
    let (Some(dir), Some(out)) = (args.first(), args.get(1)) else { return Err("usage: --selftest-html <samples dir> <out dir>".into()) };
    install_test_app()?;
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    files.sort();
    let mut report = Vec::new();
    for f in files {
        let html = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
        let before = pins::test_state().len();
        let t = std::time::Instant::now();
        pins::paste_command(sp_cli::PasteArgs { source: sp_cli::PasteSource::Html(html), pos: Some((100, 100)) });
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let state = pins::test_state();
        let name = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if state.len() != before + 1 {
            report.push(format!("{name}: NO WINDOW ({ms:.0} ms)"));
            continue;
        }
        let hwnd = state.last().unwrap().0;
        if let Some(frame) = pins::test_frame(hwnd) {
            let mut shown = Image::filled(frame.width(), frame.height(), Order::Bgra, Rgba::rgb(200, 200, 200));
            sp_image::composite::blend(&mut shown, &frame, 0, 0, 255);
            let png = sp_image::codec::encode_png(&shown, &Default::default()).map_err(|e| e.to_string())?;
            std::fs::write(std::path::Path::new(out).join(format!("{name}.png")), png).map_err(|e| e.to_string())?;
            report.push(format!("{name}: {}x{} in {ms:.0} ms", frame.width(), frame.height()));
        }
    }
    Ok(report.join("\n"))
}

/// UI Automation element lookup against standard controls on a hidden desktop.
pub fn selftest_elements(_args: &[String]) -> i32 {
    on_hidden_desktop("elements", run_elements_selftest)
}

/// Runs `f` on a thread attached to a new, invisible desktop and reports.
fn on_hidden_desktop(name: &'static str, f: fn(isize) -> Result<String, String>) -> i32 {
    let handle = std::thread::spawn(move || -> Result<String, String> {
        unsafe {
            let desk = CreateDesktopW(&HSTRING::from(format!("sp-selftest-{name}-{}", std::process::id())), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1000_0000, None)
                .map_err(|e| format!("CreateDesktopW: {e}"))?;
            SetThreadDesktop(desk).map_err(|e| format!("SetThreadDesktop: {e}"))?;
            let r = f(desk.0 as isize);
            let _ = CloseDesktop(desk);
            r
        }
    });
    match handle.join() {
        Ok(Ok(report)) => {
            println!("{report}");
            0
        }
        Ok(Err(e)) => {
            eprintln!("selftest failed: {e}");
            1
        }
        Err(_) => {
            eprintln!("selftest panicked");
            1
        }
    }
}

/// Installs an app state for self-tests (test mode: no tray, no history).
fn install_test_app() -> Result<(), String> {
    use crate::win::app::{self, App};
    let (msg, snip_hwnd) = app::create_windows().map_err(|e| e.to_string())?;
    let cfg = crate::config::Config { settings: sp_settings::Settings::in_memory(), app_dir: std::env::temp_dir() };
    app::install(App {
        cfg,
        msg,
        snip_hwnd,
        shaper: GdiShaper::default(),
        snip: None,
        hotkeys: Vec::new(),
        cmds: None,
        recent_areas: Vec::new(),
        history_pos: None,
        test_mode: true,
        tray_added: false,
        dupl: None,
        crosshair: None,
        uia: None,
    });
    Ok(())
}

fn run_pin_selftest(_desk: isize) -> Result<String, String> {
    use crate::win::pins;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindow, WM_KEYDOWN, WM_MOUSEWHEEL};
    install_test_app()?;
    let mut img = Image::new(200, 100, Order::Bgra);
    for y in 0..100 {
        for x in 0..200 {
            img.set_pixel(x, y, Rgba::rgb(x as u8, y as u8 * 2, 90));
        }
    }
    pins::pin_image(img, Some(Point::new(300, 200)));
    let state = pins::test_state();
    let (hwnd, rect, _, _) = *state.first().ok_or("no pin window")?;
    let real = |h: HWND| unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
    };
    if real(hwnd) != rect {
        return Err(format!("window {:?} != pin {:?}", real(hwnd), rect));
    }
    // Wheel up over the pin's centre (screen coordinates in lParam).
    let c = (rect.x + rect.width / 2, rect.y + rect.height / 2);
    unsafe {
        SendMessageW(hwnd, WM_MOUSEWHEEL, WPARAM((120usize) << 16), lp(c.0, c.1));
    }
    let (_, r2, zoom, _) = pins::test_state()[0];
    if zoom <= 1.0 || real(hwnd) != r2 {
        return Err(format!("zoom {zoom}, window {:?} vs {:?}", real(hwnd), r2));
    }
    unsafe {
        SendMessageW(hwnd, WM_KEYDOWN, WPARAM(0x32), LPARAM(0)); // '2' rotates right
    }
    let (_, r3, _, rot) = pins::test_state()[0];
    if rot != 1 || r3.width >= r3.height {
        return Err(format!("rotation {rot}, rect {r3:?}"));
    }
    unsafe {
        SendMessageW(hwnd, WM_KEYDOWN, WPARAM(0x1B), LPARAM(0)); // Esc closes
    }
    let gone = unsafe { !IsWindow(hwnd).as_bool() };
    if !gone || pins::test_closed() != 1 || !pins::test_state().is_empty() {
        return Err("Esc did not close the pin into the recoverable list".into());
    }
    pins::paste_clipboard(); // brings the closed pin back, without touching the clipboard
    let back = pins::test_state();
    if back.len() != 1 || back[0].3 != 1 {
        return Err("closed pin not recovered with its state".into());
    }
    pins::test_input(back[0].0, sp_snip::Input::KeyDown(sp_snip::Key::Esc, sp_snip::Mods::SHIFT));
    if !pins::test_state().is_empty() || pins::test_closed() != 0 {
        return Err("Shift+Esc did not destroy the pin".into());
    }
    pins::paste_command(sp_cli::PasteArgs { source: sp_cli::PasteSource::Plain("Hello 截图\nsecond line".into()), pos: Some((100, 100)) });
    let text = pins::test_state();
    let tr = text.first().ok_or("text pin missing")?.1;
    // Rich HTML.
    let html = r#"<h2>Release notes <small style="color:#888">v2.11</small></h2>
<p>Snipaste <b>reimplemented</b> in <i>Rust</i>: <span style="background:#fff2a8">fast</span>, <u>small</u>, <s>bloated</s>, <a href="https://example.com">link</a>, <code>code()</code>.</p>
<ul><li>截图、贴图、标注</li><li>Groups &amp; OCR<ol><li>nested one</li><li>nested two</li></ol></li></ul>
<table border="1"><tr><th>Key</th><th>Action</th></tr><tr><td>F1</td><td>Snip</td></tr><tr><td style="background:#e8f0ff">F3</td><td>Paste as image window</td></tr></table>
<pre>fn main() {
    println!("hi");
}</pre><blockquote>Quoted text, wrapped when it is long enough to need wrapping in a narrow window.</blockquote>"#;
    pins::paste_command(sp_cli::PasteArgs { source: sp_cli::PasteSource::Html(html.into()), pos: Some((150, 150)) });
    let html_hwnd = pins::test_state().last().map(|s| s.0).ok_or("HTML pin missing")?;
    if let (Some(dir), Some(frame)) = (std::env::var_os("SP_SELFTEST_DIR"), pins::test_frame(html_hwnd)) {
        let mut shown = Image::filled(frame.width(), frame.height(), Order::Bgra, Rgba::rgb(200, 200, 200));
        sp_image::composite::blend(&mut shown, &frame, 0, 0, 255);
        let png = sp_image::codec::encode_png(&shown, &Default::default()).map_err(|e| e.to_string())?;
        std::fs::write(std::path::Path::new(&dir).join("pin_html.png"), png).map_err(|e| e.to_string())?;
    }
    let annotated = pin_annotation_selftest(&real)?;
    let animated = pin_animation_selftest()?;
    let selected = pin_selection_selftest(&real)?;
    Ok(format!("pin selftest ok: window {rect:?}, zoomed to {zoom}, rotated, closed + recovered + destroyed, text pin {}x{}, {annotated}, {animated}, {selected}", tr.width, tr.height))
}

/// Ctrl+click selects two windows; a key zooms both, arrows move both;
/// crop cuts one window in place; Esc closes the selection together.
fn pin_selection_selftest(real: &dyn Fn(HWND) -> Rect) -> Result<String, String> {
    use crate::win::pins;
    use sp_snip::{Button, Input, Key, Mods};
    for h in pins::test_state().iter().map(|s| s.0) {
        pins::test_input(h, Input::KeyDown(Key::Esc, Mods::SHIFT));
    }
    crate::win::app::with_app(|a| a.cfg.settings.set_bool("Paste/ask_for_confirm_on_bulk_close", false));
    pins::pin_image(Image::filled(120, 80, Order::Bgra, Rgba::rgb(200, 40, 40)), Some(Point::new(100, 100)));
    pins::pin_image(Image::filled(60, 40, Order::Bgra, Rgba::rgb(40, 200, 40)), Some(Point::new(400, 100)));
    let st = pins::test_state();
    let (a, b) = (st[0].0, st[1].0);
    let at = sp_paint::Pt::new(20.0, 20.0);
    pins::test_input(a, Input::Down(at, Button::Left, Mods::CTRL));
    pins::test_input(b, Input::Down(at, Button::Left, Mods::CTRL));
    let (sel, _) = pins::test_selection();
    if sel != vec![a, b] {
        return Err(format!("selection {sel:?}, expected both"));
    }
    pins::test_input(a, Input::KeyDown(Key::Char('='), Mods::NONE));
    let z: Vec<f32> = pins::test_state().iter().map(|s| s.2).collect();
    if z.iter().any(|z| *z <= 1.0) {
        return Err(format!("zoom key on one selected window: zooms {z:?}"));
    }
    let before: Vec<Rect> = pins::test_state().iter().map(|s| s.1).collect();
    pins::test_input(b, Input::KeyDown(Key::Right, Mods::NONE));
    let after: Vec<Rect> = pins::test_state().iter().map(|s| s.1).collect();
    if after.iter().zip(&before).any(|(n, o)| n.x != o.x + 1) || after.iter().zip([a, b]).any(|(r, h)| real(h) != *r) {
        return Err(format!("arrow key moved {before:?} → {after:?}"));
    }
    // A plain click on another window clears the selection.
    pins::pin_image(Image::filled(50, 50, Order::Bgra, Rgba::rgb(40, 40, 200)), Some(Point::new(700, 100)));
    let c = pins::test_state()[2].0;
    unsafe {
        SendMessageW(c, windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN, WPARAM(1), lp(5, 5));
        SendMessageW(c, windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP, WPARAM(0), lp(5, 5));
    }
    if !pins::test_selection().0.is_empty() {
        return Err("a plain click did not clear the selection".into());
    }
    // Crop window c: drag its left edge 20 px right, Enter.
    let rc = pins::test_state()[2].1;
    pins::test_begin_crop(c);
    let m = {
        let img = crate::win::pins::image_rect_of(c).ok_or("no image rect")?;
        (img.x - rc.x) as f32
    };
    pins::test_input(c, Input::Down(sp_paint::Pt::new(m + 0.5, m + 20.5), Button::Left, Mods::NONE));
    pins::test_input(c, Input::Move(sp_paint::Pt::new(m + 20.5, m + 20.5)));
    pins::test_input(c, Input::Up(sp_paint::Pt::new(m + 20.5, m + 20.5), Button::Left, Mods::NONE));
    pins::test_input(c, Input::KeyDown(Key::Enter, Mods::NONE));
    let (_, sizes) = pins::test_selection();
    let rc2 = pins::test_state()[2].1;
    if sizes[2] != (30, 50) || rc2.x != rc.x + 20 || real(c) != rc2 {
        return Err(format!("crop: size {:?}, window {rc:?} → {rc2:?} (real {:?})", sizes[2], real(c)));
    }
    // Select all, Esc closes every window at once.
    pins::test_input(a, Input::KeyDown(Key::Char('a'), Mods::CTRL));
    if pins::test_selection().0.len() != 3 {
        return Err("Ctrl+A did not select every window".into());
    }
    pins::test_input(a, Input::KeyDown(Key::Esc, Mods::NONE));
    if !pins::test_state().is_empty() {
        return Err(format!("Esc left {} selected window(s) open", pins::test_state().len()));
    }
    Ok("selection: Ctrl+click, zoom + move together, crop in place, Ctrl+A + Esc".into())
}

/// An animated GIF file pasted as a window plays on its own timer and pauses.
fn pin_animation_selftest() -> Result<String, String> {
    use crate::win::pins;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage};
    let frames: Vec<(Image, u32)> = (0..5u8).map(|i| (Image::filled(64, 48, Order::Bgra, Rgba::rgb(i * 50, 80, 160)), 40)).collect();
    let gif = sp_image::codec::encode_animated_gif(&frames).map_err(|e| e.to_string())?;
    let path = std::env::temp_dir().join(format!("sp-selftest-{}.gif", std::process::id()));
    std::fs::write(&path, gif).map_err(|e| e.to_string())?;
    let before = pins::test_state().len();
    pins::paste_command(sp_cli::PasteArgs { source: sp_cli::PasteSource::Files(vec![path.to_string_lossy().into_owned()]), pos: Some((700, 500)) });
    let _ = std::fs::remove_file(&path);
    let state = pins::test_state();
    if state.len() != before + 1 {
        return Err("the GIF file was not pinned".into());
    }
    let hwnd = state.last().unwrap().0;
    let pump = |ms: u64| {
        let t = std::time::Instant::now();
        let mut m = MSG::default();
        while t.elapsed() < std::time::Duration::from_millis(ms) {
            unsafe {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    pump(300);
    let (frame, playing) = pins::test_animation(hwnd).ok_or("not animated")?;
    if !playing || frame == 0 {
        return Err(format!("frames did not advance (frame {frame}, playing {playing})"));
    }
    pins::test_pause(hwnd);
    let (paused_at, _) = pins::test_animation(hwnd).ok_or("not animated")?;
    pump(200);
    let (still, playing) = pins::test_animation(hwnd).ok_or("not animated")?;
    if playing || still != paused_at {
        return Err("pause did not stop the frames".into());
    }
    Ok(format!("animated GIF played to frame {frame} and paused"))
}

/// Annotating a pin with real window messages: Space, toolbar, a drawn
/// rectangle, text typed into the text box, Esc twice.
fn pin_annotation_selftest(real: &dyn Fn(HWND) -> Rect) -> Result<String, String> {
    use crate::win::pins;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowTextW, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE};
    let mut img = Image::new(240, 120, Order::Bgra);
    for y in 0..120 {
        for x in 0..240 {
            img.set_pixel(x, y, Rgba::rgb(230, 230, 230));
        }
    }
    pins::pin_image(img, Some(Point::new(500, 300)));
    let (hwnd, plain, _, _) = *pins::test_state().last().ok_or("no pin")?;
    let send = |msg: u32, wp: usize, x: i32, y: i32| unsafe {
        SendMessageW(hwnd, msg, WPARAM(wp), lp(x, y));
    };
    let click = |r: Rect| {
        send(WM_LBUTTONDOWN, 1, r.x + r.width / 2, r.y + r.height / 2);
        send(WM_LBUTTONUP, 0, r.x + r.width / 2, r.y + r.height / 2);
    };
    send(WM_KEYDOWN, 0x20, 0, 0); // Space
    let (on, _, img_r, buttons) = pins::test_annotation(hwnd).ok_or("pin gone")?;
    let grown = pins::test_state().iter().find(|s| s.0 == hwnd).map(|s| s.1).ok_or("pin gone")?;
    if !on || buttons.is_empty() || grown.height <= plain.height || real(hwnd) != grown {
        return Err(format!("annotation mode: on {on}, window {:?} vs {grown:?} (plain {plain:?})", real(hwnd)));
    }
    let button = |a: sp_snip::Action| buttons.iter().find(|(b, _)| *b == a).map(|(_, r)| *r).ok_or(format!("no {a:?} button"));
    click(button(sp_snip::Action::Tool(sp_snip::Tool::Shape))?);
    send(WM_LBUTTONDOWN, 1, img_r.x + 20, img_r.y + 20);
    send(WM_MOUSEMOVE, 1, img_r.x + 80, img_r.y + 50);
    send(WM_MOUSEMOVE, 1, img_r.x + 120, img_r.y + 70);
    send(WM_LBUTTONUP, 0, img_r.x + 120, img_r.y + 70);
    let items = pins::test_annotation(hwnd).ok_or("pin gone")?.1;
    if items != 1 {
        return Err(format!("{items} items after drawing a rectangle"));
    }
    click(button(sp_snip::Action::Tool(sp_snip::Tool::Text))?);
    send(WM_LBUTTONDOWN, 1, img_r.x + 30, img_r.y + 90);
    send(WM_LBUTTONUP, 0, img_r.x + 30, img_r.y + 90);
    let edit = crate::win::textbox::test_edit().ok_or("the text box did not open")?;
    unsafe {
        let _ = SetWindowTextW(edit, &windows::core::HSTRING::from("Note 注释"));
        SendMessageW(edit, WM_KEYDOWN, WPARAM(0x1B), LPARAM(0)); // Esc commits
    }
    let items = pins::test_annotation(hwnd).ok_or("pin gone")?.1;
    if items != 2 || crate::win::textbox::test_edit().is_some() {
        return Err(format!("{items} items after the text box"));
    }
    if let (Some(dir), Some(frame)) = (std::env::var_os("SP_SELFTEST_DIR"), pins::test_frame(hwnd)) {
        // Over white, to look at the layered window's pixels.
        let mut shown = Image::filled(frame.width(), frame.height(), Order::Bgra, Rgba::WHITE);
        sp_image::composite::blend(&mut shown, &frame, 0, 0, 255);
        let png = sp_image::codec::encode_png(&shown, &Default::default()).map_err(|e| e.to_string())?;
        std::fs::write(std::path::Path::new(&dir).join("pin_annotation.png"), png).map_err(|e| e.to_string())?;
    }
    send(WM_KEYDOWN, 0x1B, 0, 0); // puts the tool down
    send(WM_KEYDOWN, 0x1B, 0, 0); // leaves annotation mode
    let (on, items, _, _) = pins::test_annotation(hwnd).ok_or("Esc closed the pin instead")?;
    let back = pins::test_state().iter().find(|s| s.0 == hwnd).map(|s| s.1).ok_or("pin gone")?;
    if on || items != 2 || back != plain || real(hwnd) != plain {
        return Err(format!("after Esc: annotating {on}, {items} items, window {back:?} vs {plain:?}"));
    }
    Ok(format!("annotated: toolbar window {}x{}, rectangle + text", grown.width, grown.height))
}

/// Drives the real snipping window on a hidden desktop and checks a Quick Save.
pub fn selftest_snip(args: &[String]) -> i32 {
    let Some(out_dir) = args.first().cloned() else {
        eprintln!("usage: --selftest-snip <out_dir>");
        return 2;
    };
    let out = std::path::PathBuf::from(&out_dir);
    let _ = std::fs::create_dir_all(&out);
    let handle = std::thread::spawn(move || -> Result<String, String> {
        unsafe {
            let desk = CreateDesktopW(&HSTRING::from(format!("sp-selftest-{}", std::process::id())), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1000_0000, None)
                .map_err(|e| format!("CreateDesktopW: {e}"))?;
            SetThreadDesktop(desk).map_err(|e| format!("SetThreadDesktop: {e}"))?;
            let r = run_selftest(&out);
            let _ = CloseDesktop(desk);
            r
        }
    });
    match handle.join() {
        Ok(Ok(report)) => {
            println!("{report}");
            0
        }
        Ok(Err(e)) => {
            eprintln!("selftest failed: {e}");
            1
        }
        Err(_) => {
            eprintln!("selftest panicked");
            1
        }
    }
}

fn run_selftest(out: &std::path::Path) -> Result<String, String> {
    use crate::win::app::{self, App};
    let (msg, snip_hwnd) = app::create_windows().map_err(|e| e.to_string())?;
    let mut settings = sp_settings::Settings::in_memory();
    let qs = out.join("quick").join("selftest_$yyyy$.png");
    settings.set_string("Output/quick_save_path", &qs.to_string_lossy().replace('\\', "/"));
    let cfg = crate::config::Config { settings, app_dir: out.to_path_buf() };
    app::install(App {
        cfg,
        msg,
        snip_hwnd,
        shaper: GdiShaper::default(),
        snip: None,
        hotkeys: Vec::new(),
        cmds: None,
        recent_areas: Vec::new(),
        history_pos: None,
        test_mode: true,
        tray_added: false,
        dupl: None,
        crosshair: None,
        uia: None,
    });
    let (w, h) = (900u32, 600u32);
    let t = Instant::now();
    app::open_session(synthetic(w, h), Rect::new(0, 0, w as i32, h as i32), sp_cli::SnipArgs::default(), "Selftest".into(), t);
    let opened = t.elapsed().as_secs_f64() * 1e3;
    let send = |m: u32, wp: usize, x: i32, y: i32| unsafe {
        SendMessageW(snip_hwnd, m, WPARAM(wp), lp(x, y));
    };
    // Click inside the detected window: selection = window.
    send(WM_MOUSEMOVE, 0, 200, 200);
    send(WM_LBUTTONDOWN, 1, 200, 200);
    send(WM_LBUTTONUP, 0, 200, 200);
    let sel = app::with_app(|a| a.snip.as_ref().and_then(|s| s.snipper.selection())).flatten().ok_or("no session")?;
    if sel != Rect::new(100, 80, 400, 300) {
        return Err(format!("selection {sel:?}"));
    }
    // Rectangle tool from the toolbar, then draw.
    let tb = sp_snip::toolbar::layout_toolbar(sel, Rect::new(0, 0, w as i32, h as i32), 1.0);
    let center = |r: Rect| (r.x + r.width / 2, r.y + r.height / 2);
    let (rx, ry) = center(tb.items[0].1);
    send(WM_LBUTTONDOWN, 1, rx, ry);
    send(WM_LBUTTONUP, 0, rx, ry);
    send(WM_LBUTTONDOWN, 1, 150, 120);
    send(WM_MOUSEMOVE, 1, 250, 200);
    send(WM_LBUTTONUP, 0, 250, 200);
    let items = app::with_app(|a| a.snip.as_ref().map(|s| s.snipper.scene.len())).flatten().unwrap_or(0);
    if items != 1 {
        return Err(format!("{items} annotations after drawing"));
    }
    // Hover a toolbar button: its description shows in the frame.
    let tip_at = (0..900).step_by(3).flat_map(|x| (0..600).step_by(6).map(move |y| (x, y))).find(|&(x, y)| {
        send(WM_MOUSEMOVE, 0, x, y);
        app::with_app(|a| a.snip.as_ref().and_then(|s| s.snipper.test_tip()).is_some_and(|t| t.1.starts_with("Pin"))).unwrap_or(false)
    });
    if tip_at.is_none() {
        return Err("no description over the toolbar's Pin button".into());
    }
    // Paint through the real WM_PAINT path and keep the frame.
    send(WM_PAINT, 0, 0, 0);
    let frame = app::with_app(|a| a.snip.as_ref().map(|s| s.back.clone())).flatten().ok_or("no frame")?;
    let png = sp_image::codec::encode_png(&frame.converted(Order::Rgba), &Default::default()).map_err(|e| e.to_string())?;
    std::fs::write(out.join("frame.png"), png).map_err(|e| e.to_string())?;
    // Shift + Save button = Quick Save.
    let save = tb.items.iter().find(|(a, _)| *a == sp_snip::Action::Save).ok_or("no save button")?.1;
    let (sx, sy) = center(save);
    send(WM_LBUTTONDOWN, 1 | 4, sx, sy);
    let t_wait = Instant::now();
    let dir = out.join("quick");
    let file = loop {
        let found = std::fs::read_dir(&dir).ok().and_then(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "png")));
        if let Some(f) = found {
            break f;
        }
        if t_wait.elapsed().as_secs() > 10 {
            return Err("quick save did not write a file".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    std::thread::sleep(std::time::Duration::from_millis(200));
    let img = sp_image::codec::decode(&std::fs::read(&file).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if (img.width(), img.height()) != (400, 300) {
        return Err(format!("saved {}x{}", img.width(), img.height()));
    }
    // The rectangle's left edge (x 150 → 50 in the snip) is red.
    let edge = img.pixel(50, 80);
    if edge != Rgba::rgb(237, 28, 36) {
        return Err(format!("rectangle edge is {edge:?}"));
    }
    let session_closed = app::with_app(|a| a.snip.is_none()).unwrap_or(false);
    // History replay: a new session, then ',' shows the snip just taken.
    let hist = out.join("history").join("snip");
    let t_hist = Instant::now();
    while crate::history::list(&hist).is_empty() && t_hist.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    app::open_session(synthetic(w, h), Rect::new(0, 0, w as i32, h as i32), sp_cli::SnipArgs::default(), "Selftest".into(), Instant::now());
    unsafe {
        SendMessageW(snip_hwnd, windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN, WPARAM(0xBC), LPARAM(0));
    }
    let replayed = app::with_app(|a| a.snip.as_ref().map(|s| (s.snipper.selection(), s.snipper.scene.len()))).flatten();
    app::end_snip();
    if replayed != Some((Some(sel), 1)) {
        return Err(format!("',' replayed {replayed:?}, expected the last snip {sel:?} with its annotation"));
    }
    let _ = HWND::default();
    let text = GdiShaper::default().rasterize("Snipaste 截图 123", &sp_paint::FontSpec { size: 20.0, ..Default::default() });
    Ok(format!(
        "selftest ok: session opened in {opened:.1} ms, selection {sel:?}, 1 annotation, quick save {} ({}x{}), window closed: {session_closed}, GDI text mask {}x{} ({} covered px)",
        file.display(),
        img.width(),
        img.height(),
        text.width,
        text.height,
        text.data.iter().filter(|&&v| v > 128).count()
    ))
}

fn run_groups_selftest(_desk: isize) -> Result<String, String> {
    use crate::win::{groups, pins};
    install_test_app()?;
    let dir = std::env::temp_dir().join(format!("sp-selftest-groups-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let result = (|| -> Result<String, String> {
        groups::test_reset(Some(dir.clone()));
        groups::init();
        let names = |want: &[(&str, usize, bool)]| -> Result<(), String> {
            let got = groups::test_names();
            let got_ref: Vec<(&str, usize, bool)> = got.iter().map(|(n, c, cur)| (n.as_str(), *c, *cur)).collect();
            if got_ref != want { Err(format!("groups {got_ref:?}, expected {want:?}")) } else { Ok(()) }
        };
        names(&[("Default", 0, true)])?;
        let img = |shade: u8| Image::filled(120, 80, Order::Bgra, Rgba::rgb(shade, 100, 200));
        pins::pin_image(img(10), Some(Point::new(100, 100)));
        pins::pin_image(img(20), Some(Point::new(300, 100)));
        groups::create(Some("Work".into()), true).ok_or("create failed")?;
        names(&[("Default", 2, false), ("Work", 0, true)])?;
        pins::pin_image(img(30), Some(Point::new(500, 100)));
        groups::switch_prev();
        names(&[("Default", 2, true), ("Work", 1, false)])?;
        if pins::test_state().len() != 2 {
            return Err("Default's windows were not reopened".into());
        }
        // Move a window to Work.
        let hwnd = pins::test_state()[0].0;
        groups::move_pin(hwnd, Some(1));
        names(&[("Default", 1, true), ("Work", 2, false)])?;
        // Export both groups and import them back (names made unique).
        let zip = dir.join("groups.zip");
        groups::export(&[0, 1], &zip).map_err(|e| e.to_string())?;
        let first = groups::import(&zip)?;
        names(&[("Default", 1, true), ("Work", 2, false), ("Default (2)", 1, false), ("Work (2)", 2, false)])?;
        if first != 2 {
            return Err(format!("first imported group {first}"));
        }
        groups::close_group(3, false);
        groups::create(Some("Empty".into()), false);
        groups::remove_empty();
        names(&[("Default", 1, true), ("Work", 2, false), ("Default (2)", 1, false)])?;
        // A restart: everything comes back from disk.
        groups::switch_named(Some("Work".into()));
        groups::flush();
        pins::take_all();
        groups::test_reset(Some(dir.clone()));
        groups::init();
        names(&[("Default", 1, false), ("Work", 2, true), ("Default (2)", 1, false)])?;
        if pins::test_state().len() != 2 {
            return Err("windows not restored after a restart".into());
        }
        if let Some(out) = std::env::var_os("SP_SELFTEST_DIR") {
            groups::manager();
            let shot = groups::test_manager_window().and_then(capture_window).ok_or("no manager window")?;
            let png = sp_image::codec::encode_png(&shot, &Default::default()).map_err(|e| e.to_string())?;
            std::fs::write(std::path::Path::new(&out).join("group_manager.png"), png).map_err(|e| e.to_string())?;
        }
        groups::empty_current();
        // Closed like Esc: recoverable up to Paste/max_hidden (default 1).
        if pins::shown_count() != 0 || pins::test_closed() != 1 {
            return Err(format!("empty-group: {} windows left, {} recoverable", pins::shown_count(), pins::test_closed()));
        }
        Ok("groups selftest ok: create, switch, move, export + import, close, remove empty, restart, empty".into())
    })();
    groups::test_reset(None);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// The snipping window on a hidden desktop over a real window: the element
/// under the cursor is highlighted (via the accessibility worker), the
/// wheel grows it, a click selects it.
fn snip_elements_check(desk: isize, top: HWND, button: Rect, list: Rect, item: Rect) -> Result<String, String> {
    use crate::win::app;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL};
    install_test_app()?;
    app::with_app(|a| a.uia = Some(sp_win::msaa::ElementFinder::on_desktop(desk)));
    let vs = sp_win::screen::virtual_screen();
    let origin = Point::new(vs.x, vs.y);
    let own = |_: HWND| None;
    let opts = sp_win::screen::SnapshotOptions { exclude_pid: 0, own: &own, exclude_exes: &[] };
    let (regions, windows) = sp_win::screen::snapshot_regions(origin, &opts);
    if !windows.iter().any(|w| w.hwnd == top.0 as isize) {
        return Err("the test window is not in the snapshot".into());
    }
    let screen = Image::new(vs.width as u32, vs.height as u32, Order::Bgra);
    let monitors = sp_win::screen::monitors(origin);
    let src = sp_snip::SnipSource { screen, monitors, regions, cursor: None };
    app::open_session_with(src, vs, sp_cli::SnipArgs::default(), String::new(), std::time::Instant::now(), windows);
    let snip_hwnd = app::with_app(|a| a.snip_hwnd).ok_or("no app")?;
    let local = |r: Rect| Rect::new(r.x - origin.x, r.y - origin.y, r.width, r.height);
    let send = |m: u32, wp: usize, x: i32, y: i32| unsafe {
        SendMessageW(snip_hwnd, m, WPARAM(wp), lp(x - origin.x, y - origin.y));
    };
    let hover = || app::with_app(|a| a.snip.as_ref().and_then(|s| s.snipper.test_hover())).flatten();
    let wait_for = |want: Rect| -> Result<std::time::Duration, String> {
        let t = std::time::Instant::now();
        let mut m = MSG::default();
        loop {
            unsafe {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            if hover() == Some(local(want)) {
                return Ok(t.elapsed());
            }
            if t.elapsed() > std::time::Duration::from_secs(5) {
                return Err(format!("highlight {:?}, expected {:?}", hover(), local(want)));
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let c = |r: Rect| (r.x + r.width / 2, r.y + r.height / 2);
    send(WM_MOUSEMOVE, 0, c(button).0, c(button).1);
    let t_button = wait_for(button)?;
    send(WM_MOUSEMOVE, 0, c(item).0, c(item).1);
    let t_item = wait_for(item)?;
    // Wheel up (in screen coordinates) until the list box is highlighted.
    for _ in 0..3 {
        if hover() == Some(local(list)) {
            break;
        }
        unsafe {
            SendMessageW(snip_hwnd, WM_MOUSEWHEEL, WPARAM(120 << 16), lp(c(item).0, c(item).1));
        }
    }
    wait_for(list)?;
    send(WM_LBUTTONDOWN, 1, c(item).0, c(item).1);
    send(WM_LBUTTONUP, 0, c(item).0, c(item).1);
    let sel = app::with_app(|a| a.snip.as_ref().and_then(|s| s.snipper.selection())).flatten();
    app::end_snip();
    if sel != Some(local(list)) {
        return Err(format!("selection {sel:?}, expected the list {:?}", local(list)));
    }
    Ok(format!("snipping: button highlighted in {t_button:.0?}, list item in {t_item:.0?}, wheel to the list, click selects it"))
}

fn run_elements_selftest(desk: isize) -> Result<String, String> {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::MapWindowPoints;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("SpElementsTest"), ..Default::default() };
        RegisterClassW(&class);
        let top = CreateWindowExW(WINDOW_EX_STYLE(0), w!("SpElementsTest"), w!("Elements"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 640, 420, None, None, inst, None).map_err(|e| e.to_string())?;
        let child = |ex: WINDOW_EX_STYLE, class: windows::core::PCWSTR, text: windows::core::PCWSTR, style: u32, r: (i32, i32, i32, i32), id: usize| {
            CreateWindowExW(ex, class, text, WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style), r.0, r.1, r.2, r.3, top, HMENU(id as *mut _), inst, None).unwrap_or_default()
        };
        let button = child(WINDOW_EX_STYLE(0), w!("BUTTON"), w!("Press"), BS_PUSHBUTTON as u32, (20, 20, 120, 32), 1);
        let list = child(WS_EX_CLIENTEDGE, w!("LISTBOX"), w!(""), LBS_NOTIFY as u32, (20, 80, 220, 160), 2);
        for item in ["alpha", "beta", "gamma"] {
            let h = HSTRING::from(item);
            SendMessageW(list, LB_ADDSTRING, WPARAM(0), LPARAM(h.as_ptr() as isize));
        }
        let _edit = child(WS_EX_CLIENTEDGE, w!("EDIT"), w!("text"), 0, (280, 20, 200, 28), 3);
        let _ = windows::Win32::Graphics::Gdi::UpdateWindow(top);
        let finder = sp_win::msaa::ElementFinder::on_desktop(desk);
        let ask = |x: i32, y: i32| -> Result<(Vec<Rect>, std::time::Duration), String> {
            let (tx, rx) = std::sync::mpsc::channel();
            let t = std::time::Instant::now();
            let mut wr = windows::Win32::Foundation::RECT::default();
            let _ = GetWindowRect(top, &mut wr);
            let window = Rect::new(wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top);
            finder.find(top.0 as isize, sp_core::Point::new(x, y), window, Box::new(move |c| {
                let _ = tx.send(c);
            }));
            // UIA calls back into this thread's windows: keep pumping.
            let mut m = MSG::default();
            loop {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                if let Ok(c) = rx.try_recv() {
                    return Ok((c, t.elapsed()));
                }
                if t.elapsed() > std::time::Duration::from_secs(10) {
                    return Err("no answer from the UI Automation worker".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let screen_rect = |h: HWND| {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
        };
        let center = |r: Rect| (r.x + r.width / 2, r.y + r.height / 2);
        let br = screen_rect(button);
        let (chain, t1) = ask(center(br).0, center(br).1)?;
        if chain.first() != Some(&br) {
            return Err(format!("button {br:?}: chain {chain:?}"));
        }
        // The second list item, in screen coordinates.
        let mut ir = RECT::default();
        SendMessageW(list, LB_GETITEMRECT, WPARAM(1), LPARAM(&mut ir as *mut _ as isize));
        let mut pts = [POINT { x: ir.left, y: ir.top }, POINT { x: ir.right, y: ir.bottom }];
        MapWindowPoints(list, None, &mut pts);
        let item = Rect::new(pts[0].x, pts[0].y, pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        let lr = screen_rect(list);
        let (chain2, t2) = ask(center(item).0, center(item).1)?;
        let deepest_ok = chain2.first().is_some_and(|r| r.intersect(item) == Some(*r) || *r == item);
        if !deepest_ok || !chain2.iter().any(|r| r.contains(sp_core::Point::new(lr.x + 3, lr.y + 3))) {
            return Err(format!("list item {item:?} in {lr:?}: chain {chain2:?}"));
        }
        // Through the snipping window: snapshot, highlight, wheel, click.
        let through = snip_elements_check(desk, top, br, lr, item)?;
        let _ = DestroyWindow(top);
        Ok(format!("elements selftest ok: button in {t1:.1?}, list item {} levels in {t2:.1?}; {through}", chain2.len()))
    }
}
