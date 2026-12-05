//! Process entry for Windows: forwarding to a running instance, start-up,
//! message loop.

use std::sync::mpsc::channel;

use sp_win::text::GdiShaper;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, PostMessageW, TranslateMessage};

use crate::config::Config;
use crate::win::app::{self, App, WM_APP_CMD};

pub fn main(args: Vec<String>) -> i32 {
    match args.first().map(String::as_str) {
        Some("--bench-capture") => return crate::win::bench::capture(&args[1..]),
        Some("--selftest-snip") => return crate::win::bench::selftest_snip(&args[1..]),
        Some("--selftest-pin") => return crate::win::bench::selftest_pin(&args[1..]),
        Some("--selftest-groups") => return crate::win::bench::selftest_groups(&args[1..]),
        Some("--selftest-elements") => return crate::win::bench::selftest_elements(&args[1..]),
        Some("--selftest-html") => return crate::win::bench::selftest_html(&args[1..]),
        Some("--selftest-clipboard") => return crate::win::bench::selftest_clipboard(&args[1..]),
        Some("--selftest-ocr") => return crate::win::bench::selftest_ocr(&args[1..]),
        Some("--selftest-download") => return crate::win::bench::selftest_download(&args[1..]),
        Some("--selftest-prefs") => return crate::win::bench::selftest_prefs(&args[1..]),
        _ => {}
    }
    let inv = match sp_cli::parse(&args) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("snipaste-reimpl: {e}");
            return 2;
        }
    };
    // A running instance takes the command (and answers when done).
    if sp_win::instance::send(&args).is_some() {
        return 0;
    }
    sp_win::screen::enable_dpi_awareness();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // Drag and drop onto image windows.
        let _ = windows::Win32::System::Ole::OleInitialize(None);
    }
    let app_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    crate::log::init(&app_dir, || crate::win::output::expand_now("$yyyy-MM-dd HH:mm:ss.zzz$", ""));
    log!("start: snipaste-reimpl {} ({})", env!("CARGO_PKG_VERSION"), std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default());
    let cfg = Config::load(&app_dir, inv.config.as_deref());
    let Ok((msg, snip_hwnd)) = app::create_windows() else { return 1 };
    let (tx, rx) = channel();
    let (fwd_tx, fwd_rx) = channel::<(Vec<String>, std::sync::mpsc::Sender<String>)>();
    let msg_raw = msg.0 as usize;
    // Bridge: pipe thread → channel → wake the UI thread.
    std::thread::spawn(move || {
        while let Ok(req) = fwd_rx.recv() {
            if tx.send(req).is_err() {
                return;
            }
            unsafe {
                let _ = PostMessageW(windows::Win32::Foundation::HWND(msg_raw as *mut _), WM_APP_CMD, WPARAM(0), LPARAM(0));
            }
        }
    });
    sp_win::instance::serve(fwd_tx);
    let mut a = App {
        cfg,
        msg,
        snip_hwnd,
        shaper: GdiShaper::default(),
        snip: None,
        hotkeys: Vec::new(),
        cmds: Some(rx),
        recent_areas: Vec::new(),
        history_pos: None,
        test_mode: false,
        tray_added: false,
        dupl: None,
        crosshair: None,
        uia: None,
    };
    if a.cfg.settings.contains("start_on_boot") {
        crate::win::commands::apply_startup(a.cfg.settings.bool("start_on_boot", false));
    }
    if a.cfg.settings.bool("Snip/fast_capture", false) {
        a.dupl = sp_win::dxgi::Duplication::new().ok();
    }
    let failed = app::register_hotkeys(&mut a);
    log!("hotkeys: {} registered, in use elsewhere: [{}]", a.hotkeys.len(), failed.join(", "));
    if !failed.is_empty() {
        eprintln!("hotkeys already in use: {}", failed.join(", "));
        let list = failed.join(", ");
        crate::win::commands::run_on_ui(move || crate::win::commands::notify("Hotkeys", &format!("Already used by another program: {list}. Change them in Preferences.")));
    }
    if !a.cfg.settings.bool("hide_tray_icon", false) {
        app::add_tray(&mut a);
    }
    app::install(a);
    crate::win::groups::init();
    crate::win::corners::apply();
    let mut m = MSG::default();
    unsafe {
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    if let Some(mut a) = app::take() {
        app::unregister_hotkeys(&mut a);
        app::remove_tray(&a);
        let _ = a.cfg.settings.save();
    }
    0
}
