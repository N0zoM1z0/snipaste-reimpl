//! Commands beyond snip and paste: recognition (OCR, QR/barcodes), paste
//! conversions, whiteboard, hotkey toggling, history, startup, external
//! programs, notifications. Slow work runs on worker threads and reports
//! back through [`run_on_ui`].

use std::mem::size_of;
use std::sync::atomic::{AtomicUsize, Ordering};

use sp_cli::{Command, SnipArgs, Toggle};
use sp_core::{Rect, Rgba};
use sp_image::{Image, Order};
use sp_ocr::OcrEngine;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY};
use windows::Win32::UI::Shell::{NIF_INFO, NIIF_INFO, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::win::app::{self, with_app};

pub const WM_APP_RUN: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;
static UI_HWND: AtomicUsize = AtomicUsize::new(0);

type Task = Box<dyn FnOnce() + Send>;

pub fn set_ui_window(h: HWND) {
    UI_HWND.store(h.0 as usize, Ordering::Relaxed);
}

/// Runs `f` on the UI thread (from any thread).
pub fn run_on_ui(f: impl FnOnce() + Send + 'static) {
    let task: Box<Task> = Box::new(Box::new(f));
    let ptr = Box::into_raw(task) as isize;
    let h = HWND(UI_HWND.load(Ordering::Relaxed) as *mut _);
    if unsafe { PostMessageW(h, WM_APP_RUN, WPARAM(0), LPARAM(ptr)) }.is_err() {
        drop(unsafe { Box::from_raw(ptr as *mut Task) });
    }
}

/// Called by the message window for `WM_APP_RUN`.
pub fn on_run(lp: LPARAM) {
    let task = unsafe { Box::from_raw(lp.0 as *mut Task) };
    task();
}

/// A balloon from the tray icon (no-op without one).
pub fn notify(title: &str, text: &str) {
    with_app(|a| {
        if !a.tray_added {
            return;
        }
        let mut nid = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: a.msg, uID: 1, uFlags: NIF_INFO, dwInfoFlags: NIIF_INFO, ..Default::default() };
        for (d, s) in nid.szInfoTitle.iter_mut().zip(title.encode_utf16().take(63)) {
            *d = s;
        }
        for (d, s) in nid.szInfo.iter_mut().zip(text.encode_utf16().take(255)) {
            *d = s;
        }
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    });
}

fn copy_text(text: &str) {
    let owner = with_app(|a| a.msg).unwrap_or_default();
    sp_win::clipboard::set_text(owner, text);
}

/// The built-in OCR models' folder: `OCR/model_dir`, default `ocr` next to the executable.
pub fn ocr_model_dir(settings: &sp_settings::Settings) -> std::path::PathBuf {
    let dir = settings.string("OCR/model_dir", "");
    if dir.is_empty() {
        let exe = std::env::current_exe().unwrap_or_default();
        exe.parent().map(|p| p.join("ocr")).unwrap_or_else(|| "ocr".into())
    } else {
        crate::config::expand_env(&dir).into()
    }
}

/// Recognizes text with `OCR/provider`: `builtin` (PP-OCR, the default;
/// Windows OCR when its models are missing), `win` or `tesseract`.
/// Call off the UI thread.
pub fn recognize(provider: &str, models: &std::path::Path, tesseract: (&str, &str), img: &Image) -> Result<sp_ocr::OcrResult, String> {
    if provider.eq_ignore_ascii_case("tesseract") {
        return sp_ocr::Tesseract { executable: tesseract.0.into(), options: sp_cli::split_command(tesseract.1) }.recognize(img);
    }
    if !provider.eq_ignore_ascii_case("win") && sp_ocr::ppocr::find_models(models).is_some() {
        return sp_ocr::ppocr::shared(models)?.recognize(img);
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    sp_win::ocr::WindowsOcr.recognize(img)
}

/// OCR with the configured engine; the text is copied and pinned.
pub fn ocr_image(img: Image) {
    let (provider, models, exe, opts) = with_app(|a| {
        let s = &a.cfg.settings;
        (s.string("OCR/provider", "builtin"), ocr_model_dir(s), s.string("OCR/tesseract_executable", "tesseract"), s.string("OCR/tesseract_options", ""))
    })
    .unwrap_or_default();
    std::thread::spawn(move || {
        let result = recognize(&provider, &models, (&exe, &opts), &img);
        run_on_ui(move || match result {
            Ok(r) if !r.lines.is_empty() => {
                let text = r.text();
                copy_text(&text);
                crate::win::sound::after_ocr();
                crate::win::pins::paste_command(sp_cli::PasteArgs { source: sp_cli::PasteSource::Plain(text), pos: None });
            }
            Ok(_) => notify("Text Recognition", "No text was found."),
            Err(e) => notify("Text Recognition", &e),
        });
    });
}

/// QR/barcode decoding: copies the first result (clears the clipboard when none).
pub fn barcode_image(img: Image, clear_on_failure: bool) {
    std::thread::spawn(move || {
        let codes = sp_barcode::decode(&img);
        run_on_ui(move || match codes.first() {
            Some(c) => {
                let all: Vec<String> = codes.iter().map(|c| c.text.clone()).collect();
                copy_text(&all.join("\n"));
                notify("QR code / barcode scan result", &c.text);
            }
            None => {
                if clear_on_failure {
                    let owner = with_app(|a| a.msg).unwrap_or_default();
                    sp_win::clipboard::set_text(owner, "");
                }
                notify("QR code / barcode", "No QR code / barcode detected.");
            }
        });
    });
}

/// Prints an image: the system print dialog, then one page with the image
/// at its size (96 dpi), scaled down to fit, centred, on white.
pub fn print_image(img: Image) {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HALFTONE, HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, SetStretchBltMode, StretchDIBits,
        VERTRES,
    };
    use windows::Win32::Storage::Xps::{DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
    use windows::Win32::UI::Controls::Dialogs::{PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC, PRINTDLGW, PrintDlgW};
    if with_app(|a| a.test_mode).unwrap_or(true) || img.width() == 0 || img.height() == 0 {
        return;
    }
    let mut page = Image::filled(img.width(), img.height(), Order::Bgra, Rgba::WHITE);
    sp_image::composite::blend(&mut page, &img.converted(Order::Bgra), 0, 0, 255);
    unsafe {
        let mut pd = PRINTDLGW { lStructSize: std::mem::size_of::<PRINTDLGW>() as u32, Flags: PD_RETURNDC | PD_NOSELECTION | PD_NOPAGENUMS, nCopies: 1, ..Default::default() };
        if !PrintDlgW(&mut pd).as_bool() || pd.hDC.is_invalid() {
            return;
        }
        let hdc = pd.hDC;
        let (pw, ph) = (GetDeviceCaps(hdc, HORZRES), GetDeviceCaps(hdc, VERTRES));
        let (dx, dy) = (GetDeviceCaps(hdc, LOGPIXELSX).max(1), GetDeviceCaps(hdc, LOGPIXELSY).max(1));
        // The image at 96 dpi, shrunk to the printable area when larger.
        let (mut w, mut h) = (page.width() as f64 * f64::from(dx) / 96.0, page.height() as f64 * f64::from(dy) / 96.0);
        let k = (f64::from(pw) / w).min(f64::from(ph) / h).min(1.0);
        w *= k;
        h *= k;
        let x = ((f64::from(pw) - w) / 2.0).max(0.0) as i32;
        let name = windows::core::w!("snipaste-reimpl image");
        let di = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: name, ..Default::default() };
        if StartDocW(hdc, &di) > 0 {
            if StartPage(hdc) > 0 {
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: page.width() as i32,
                        biHeight: -(page.height() as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                SetStretchBltMode(hdc, HALFTONE);
                StretchDIBits(hdc, x, 0, w as i32, h as i32, 0, 0, page.width() as i32, page.height() as i32, Some(page.data().as_ptr() as *const _), &bmi, DIB_RGB_COLORS, SRCCOPY);
                EndPage(hdc);
            }
            EndDoc(hdc);
        }
        let _ = DeleteDC(hdc);
        for g in [pd.hDevMode, pd.hDevNames] {
            if !g.is_invalid() {
                let _ = windows::Win32::Foundation::GlobalFree(g);
            }
        }
    }
    crate::log!("print: {}x{}", page.width(), page.height());
}

fn send_ctrl_v() {
    let key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
    };
    let inputs = [key(0x11, false), key(0x56, false), key(0x56, true), key(0x11, true)];
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

fn paste_as_image() {
    let owner = with_app(|a| a.msg).unwrap_or_default();
    let img = match sp_win::clipboard::read(owner) {
        Some(sp_win::clipboard::Content::Text(t)) => with_app(|a| crate::textimg::render(&t, &a.cfg, 1.0, &a.shaper)),
        Some(sp_win::clipboard::Content::Html(h)) => with_app(|a| crate::textimg::render_html(&h, &a.cfg, 1.0, 900.0, &a.shaper)),
        _ => None,
    };
    if let Some(img) = img {
        crate::win::output::copy(&img);
        send_ctrl_v();
    }
}

fn paste_as_plain_text() {
    let owner = with_app(|a| a.msg).unwrap_or_default();
    let text = match sp_win::clipboard::read(owner) {
        Some(sp_win::clipboard::Content::Html(h)) => Some(crate::win::pins::html_to_text(&h)),
        Some(sp_win::clipboard::Content::Text(t)) => Some(t),
        _ => None,
    };
    if let Some(t) = text {
        copy_text(&t);
        send_ctrl_v();
    }
}

fn whiteboard(color: Option<String>, active_screen: bool) {
    let vs = sp_win::screen::virtual_screen();
    let origin = sp_core::Point::new(vs.x, vs.y);
    let screen = match color.as_deref().and_then(parse_color) {
        Some(c) => Some(Image::filled(vs.width as u32, vs.height as u32, Order::Bgra, c)),
        None => sp_win::screen::capture(vs),
    };
    let Some(screen) = screen else { return };
    let monitors = sp_win::screen::monitors(origin);
    let area = if active_screen {
        let mut p = windows::Win32::Foundation::POINT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
        }
        monitors.iter().find(|m| m.rect.contains(sp_core::Point::new(p.x - vs.x, p.y - vs.y))).map(|m| m.rect)
    } else {
        None
    }
    .unwrap_or(Rect::new(0, 0, vs.width, vs.height));
    let src = sp_snip::SnipSource { screen, monitors, regions: Default::default(), cursor: None };
    app::set_whiteboard(true);
    let args = SnipArgs { area: sp_cli::SnipArea::Area { x: area.x + vs.x, y: area.y + vs.y, width: area.width, height: area.height }, ..Default::default() };
    app::open_session(src, vs, args, String::new(), std::time::Instant::now());
}

fn parse_color(s: &str) -> Option<Rgba> {
    let named = match s.to_ascii_lowercase().as_str() {
        "black" => Some(Rgba::BLACK),
        "white" => Some(Rgba::WHITE),
        "red" => Some(Rgba::rgb(255, 0, 0)),
        "green" => Some(Rgba::rgb(0, 128, 0)),
        "blue" => Some(Rgba::rgb(0, 0, 255)),
        "gray" | "grey" => Some(Rgba::rgb(128, 128, 128)),
        "yellow" => Some(Rgba::rgb(255, 255, 0)),
        _ => None,
    };
    named.or_else(|| Rgba::parse_loose(s))
}

/// HKCU Run entry for "Run on system startup".
pub fn apply_startup(enabled: bool) {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
    use windows::core::{HSTRING, w};
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    unsafe {
        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let v: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
                let _ = RegSetKeyValueW(HKEY_CURRENT_USER, key, &HSTRING::from("snipaste-reimpl"), REG_SZ.0, Some(v.as_ptr().cast()), (v.len() * 2) as u32);
            }
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &HSTRING::from("snipaste-reimpl"));
        }
    }
}

pub fn open_config() {
    if let Some(path) = with_app(|a| a.cfg.settings.path().map(|p| p.to_path_buf())).flatten() {
        let _ = std::process::Command::new("notepad.exe").arg(path).spawn();
    }
}

pub fn run(c: Command) {
    match c {
        Command::ShowImages => crate::win::pins::set_hidden_pub(false),
        Command::HideImages => crate::win::pins::set_hidden_pub(true),
        Command::NoClickThrough => crate::win::pins::clear_click_through(),
        Command::ToggleClickThrough => crate::win::pins::toggle_click_through_at_cursor(),
        Command::Whiteboard { color, active_screen } => whiteboard(color, active_screen),
        Command::TransparentWhiteboard => whiteboard(None, false),
        Command::External(args) => {
            let args: Vec<String> = args.iter().map(|a| crate::config::expand_env(a)).collect();
            if let Some((prog, rest)) = args.split_first() {
                let _ = std::process::Command::new(prog).args(rest).spawn();
            }
        }
        Command::PickColor => app::start_snip(SnipArgs::default()),
        Command::BarcodeScan => {
            let vs = sp_win::screen::virtual_screen();
            if let Some(img) = sp_win::screen::capture(vs) {
                barcode_image(img, true);
            }
        }
        Command::BarcodeDecode(file) => match std::fs::read(&file).ok().and_then(|b| sp_image::codec::decode(&b).ok()) {
            Some(img) => barcode_image(img, true),
            None => notify("QR code / barcode", &format!("File {file} not found.")),
        },
        Command::PasteAsImage => paste_as_image(),
        Command::PasteAsPlainText => paste_as_plain_text(),
        Command::Hotkeys(t) => {
            with_app(|a| {
                let on = match t {
                    Toggle::Enable => true,
                    Toggle::Disable => false,
                    Toggle::Toggle => !a.cfg.hotkeys_enabled(),
                };
                a.cfg.settings.set_bool("Hotkey/enable", on);
                let _ = a.cfg.settings.save();
                // Off keeps the toggle hotkey itself registered.
                app::unregister_hotkeys(a);
                app::register_hotkeys(a);
            });
        }
        Command::ClearSnipHistory => {
            if let Some(dir) = with_app(|a| a.cfg.history_dir().join("snip")) {
                for f in crate::history::list(&dir) {
                    let _ = std::fs::remove_file(f);
                }
            }
        }
        Command::OpenPreferences => crate::win::prefs::open(),
        Command::Docs => {
            let _ = std::process::Command::new("explorer.exe").arg("https://github.com/N0zoM1z0/snipaste-reimpl").spawn();
        }
        Command::ShowTrayMenu => app::show_tray_menu(),
        Command::CreateGroup(name) => {
            crate::win::groups::create(name, false);
        }
        Command::SwitchGroups => crate::win::groups::switcher(),
        Command::SwitchGroup(name) => crate::win::groups::switch_named(name),
        Command::SwitchGroupPrev => crate::win::groups::switch_prev(),
        Command::EmptyGroup => crate::win::groups::empty_current(),
        Command::ShowGroupManager => crate::win::groups::manager(),
        Command::HotCorners(t) => crate::win::corners::set(match t {
            Toggle::Enable => Some(true),
            Toggle::Disable => Some(false),
            Toggle::Toggle => None,
        }),
        // The purchase dialog does not exist.
        Command::ShowPurchaseDialog => {}
        Command::Snip(_) | Command::Paste(_) | Command::ToggleImages | Command::Exit => {}
    }
}
