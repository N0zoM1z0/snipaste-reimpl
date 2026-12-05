//! The Windows application: message window (hotkeys, tray, forwarded
//! commands), the snipping window, and the glue to `sp-snip`.
//!
//! State lives in a thread-local `App`. Window procedures borrow it only
//! briefly; effects that call into Windows (dialogs, focus changes, window
//! destruction) run after the borrow is released because they can re-enter
//! the window procedures.

use std::cell::RefCell;
use std::mem::size_of;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use sp_cli::{Command, SnipArea, SnipArgs};
use sp_core::{Point, Rect};
use sp_image::{Image, Order};
use sp_snip::{CursorShape, Effect, Input, Mods, OutputKind, SnipSource, Snipper};
use sp_win::text::GdiShaper;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, HDC, InvalidateRect, PAINTSTRUCT, SetDIBitsToDevice, UpdateWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey};
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::config::Config;
use crate::win::{keys, output};

pub const WM_APP_CMD: u32 = WM_APP + 1;
pub const WM_TRAY: u32 = WM_APP + 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Global {
    Snip,
    SnipAndCopy,
    Paste,
    HideShow,
    ClickThrough,
    SwitchGroup,
    SwitchGroupPrev,
    EmptyGroup,
    /// A command line (index into the registered lines).
    Line(u16),
}

thread_local! {
    /// Command lines of the registered hotkeys and the programs where
    /// each does not fire.
    static HOTKEY_LINES: RefCell<Vec<(String, Vec<String>)>> = const { RefCell::new(Vec::new()) };
}

pub struct SnipSession {
    pub snipper: Snipper,
    pub back: Image,
    /// Virtual-screen origin (screen coordinates of desktop pixel 0,0).
    pub origin: Point,
    pub cursor: CursorShape,
    pub output: Option<sp_cli::Outputs>,
    /// Title of the window active before snipping (file-name patterns).
    pub title: String,
    pub started: Instant,
    /// The snapshot's top-level windows (by `Region::window`).
    pub windows: Vec<sp_win::screen::WindowInfo>,
}

pub struct App {
    pub cfg: Config,
    pub msg: HWND,
    pub snip_hwnd: HWND,
    pub shaper: GdiShaper,
    pub snip: Option<SnipSession>,
    pub hotkeys: Vec<(i32, Global)>,
    pub cmds: Option<Receiver<(Vec<String>, Sender<String>)>>,
    /// Selections of earlier snips, in screen coordinates (newest last).
    pub recent_areas: Vec<Rect>,
    pub history_pos: Option<usize>,
    pub test_mode: bool,
    pub tray_added: bool,
    /// Kept-alive desktop duplication (`Snip/fast_capture`, single monitor).
    pub dupl: Option<sp_win::dxgi::Duplication>,
    /// The snipping crosshair, made on first use (size, cursor).
    pub crosshair: Option<(u32, HCURSOR)>,
    /// Accessibility (MSAA) worker for element detection, started on first use.
    pub uia: Option<sp_win::msaa::ElementFinder>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the application state if it is not already borrowed.
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub fn install(app: App) {
    APP.with(|a| *a.borrow_mut() = Some(app));
}

pub fn take() -> Option<App> {
    APP.with(|a| a.borrow_mut().take())
}

/// Registers the window classes and creates the message and snipping windows.
pub fn create_windows() -> windows::core::Result<(HWND, HWND)> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let msg_class = WNDCLASSW { lpfnWndProc: Some(msg_proc), hInstance: inst.into(), lpszClassName: w!("SnipasteReimplMain"), ..Default::default() };
        RegisterClassW(&msg_class);
        let snip_class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(snip_proc),
            hInstance: inst.into(),
            lpszClassName: w!("SnipasteReimplSnipper"),
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            ..Default::default()
        };
        RegisterClassW(&snip_class);
        let msg = CreateWindowExW(WS_EX_TOOLWINDOW, w!("SnipasteReimplMain"), w!("snipaste-reimpl"), WS_POPUP, 0, 0, 0, 0, None, None, inst, None)?;
        crate::win::commands::set_ui_window(msg);
        let snip = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("SnipasteReimplSnipper"),
            w!("Snipper - snipaste-reimpl"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            inst,
            None,
        )?;
        no_ime(snip);
        Ok((msg, snip))
    }
}

/// Detaches the input method from a window whose keys are shortcuts: with
/// an IME on (Chinese input), keys such as `,` `.` or letters would arrive
/// as VK_PROCESSKEY. Text entry uses its own edit control.
pub fn no_ime(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::UI::Input::Ime::ImmAssociateContext(hwnd, windows::Win32::UI::Input::Ime::HIMC::default());
    }
}

pub fn register_hotkeys(app: &mut App) -> Vec<String> {
    let mut failed = Vec::new();
    let enabled = app.cfg.hotkeys_enabled();
    // Command lines: the built-in actions, then the custom commands.
    let mut lines: Vec<(String, String, Vec<String>)> =
        crate::config::COMMAND_HOTKEYS.iter().map(|(name, _, line)| (format!("Hotkey/{name}"), line.to_string(), Vec::new())).collect();
    for i in 1..=crate::config::CUSTOM_COMMANDS {
        let cmd = app.cfg.settings.string(&format!("Commands/{i}_command"), "");
        if !cmd.trim().is_empty() {
            lines.push((format!("Commands/{i}_hotkey"), cmd, exe_list(&app.cfg.settings, &format!("Commands/{i}_blacklist"))));
        }
    }
    let mut registered = Vec::new();
    let mut id = 100;
    for (key, line, blacklist) in lines {
        // Only the hotkey toggle stays while hotkeys are off.
        if !enabled && line != "toggle-hotkeys" {
            continue;
        }
        for k in app.cfg.settings.hotkeys(&key).unwrap_or_default() {
            if let Some((m, vk)) = keys::hotkey(k) {
                if unsafe { RegisterHotKey(app.msg, id, m, vk) }.is_ok() {
                    app.hotkeys.push((id, Global::Line(registered.len() as u16)));
                } else {
                    failed.push(k.to_string());
                }
                id += 1;
            }
        }
        registered.push((line, blacklist));
    }
    HOTKEY_LINES.with(|l| *l.borrow_mut() = registered);
    if !enabled {
        return failed;
    }
    let actions = [
        ("snip", Global::Snip),
        ("snip_and_copy", Global::SnipAndCopy),
        ("paste", Global::Paste),
        ("hide", Global::HideShow),
        ("click_through", Global::ClickThrough),
        ("switch_group", Global::SwitchGroup),
        ("switch_group_prev", Global::SwitchGroupPrev),
        ("empty_group", Global::EmptyGroup),
    ];
    let mut id = 1;
    for (name, g) in actions {
        for k in app.cfg.hotkeys(name) {
            if let Some((m, vk)) = keys::hotkey(k) {
                if unsafe { RegisterHotKey(app.msg, id, m, vk) }.is_ok() {
                    app.hotkeys.push((id, g));
                } else {
                    failed.push(k.to_string());
                }
                id += 1;
            }
        }
    }
    failed
}

pub fn unregister_hotkeys(app: &mut App) {
    for (id, _) in app.hotkeys.drain(..) {
        unsafe {
            let _ = UnregisterHotKey(app.msg, id);
        }
    }
}

pub fn add_tray(app: &mut App) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: app.msg,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        ..Default::default()
    };
    if let Some(icon) = crate::win::icon::hicon(32, app.cfg.theme()) {
        nid.hIcon = icon;
    }
    for (d, s) in nid.szTip.iter_mut().zip("snipaste-reimpl".encode_utf16()) {
        *d = s;
    }
    app.tray_added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
}

pub fn remove_tray(app: &App) {
    if app.tray_added {
        let nid = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: app.msg, uID: 1, ..Default::default() };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

unsafe extern "system" fn msg_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            let g = with_app(|a| a.hotkeys.iter().find(|(id, _)| *id == wp.0 as i32).map(|(_, g)| *g)).flatten();
            match g {
                Some(Global::Snip) => start_snip(SnipArgs::default()),
                Some(Global::SnipAndCopy) => {
                    let out = sp_cli::Outputs { clipboard: true, ..Default::default() };
                    start_snip(SnipArgs { output: Some(out), ..Default::default() })
                }
                Some(Global::Paste) | Some(Global::HideShow) => crate::win::pins::on_global(g.unwrap()),
                Some(Global::ClickThrough) => crate::win::pins::toggle_click_through_at_cursor(),
                Some(Global::SwitchGroup) => crate::win::groups::switch_next(),
                Some(Global::SwitchGroupPrev) => crate::win::groups::switch_prev(),
                Some(Global::EmptyGroup) => crate::win::groups::empty_current(),
                Some(Global::Line(i)) => {
                    let entry = HOTKEY_LINES.with(|l| l.borrow().get(i as usize).cloned());
                    if let Some((line, blacklist)) = entry {
                        if blacklist.is_empty() || !blacklist.contains(&sp_win::screen::foreground_exe()) {
                            run_line(&line);
                        }
                    }
                }
                None => {}
            }
            LRESULT(0)
        }
        WM_TRAY => {
            match (lp.0 as u32) & 0xFFFF {
                WM_LBUTTONUP => start_snip(SnipArgs::default()),
                WM_MBUTTONUP => crate::win::pins::on_global(Global::Paste),
                WM_RBUTTONUP => tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_CMD => {
            run_commands();
            LRESULT(0)
        }
        crate::win::commands::WM_APP_RUN => {
            crate::win::commands::on_run(lp);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub fn show_tray_menu() {
    if let Some(h) = with_app(|a| a.msg) {
        tray_menu(h);
    }
}

thread_local! {
    static WHITEBOARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_ESC: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Whiteboard sessions need a double Esc to quit.
pub fn set_whiteboard(on: bool) {
    WHITEBOARD.with(|w| w.set(on));
}

fn tray_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("Snip"));
        let _ = AppendMenuW(menu, MF_STRING, 2, w!("Paste"));
        let _ = AppendMenuW(menu, MF_STRING, 3, w!("Hide/Show images"));
        let images = crate::win::groups::tray_submenu();
        let _ = AppendMenuW(menu, MF_POPUP, images.0 as usize, w!("Images"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 5, w!("Preferences..."));
        let _ = AppendMenuW(menu, MF_STRING, 4, w!("Open config file"));
        let _ = AppendMenuW(menu, MF_STRING, 6, w!("Import from Snipaste..."));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 9, w!("Quit"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, None);
        let _ = DestroyMenu(menu);
        match cmd.0 {
            1 => start_snip(SnipArgs::default()),
            2 => crate::win::pins::on_global(Global::Paste),
            3 => crate::win::pins::on_global(Global::HideShow),
            4 => crate::win::commands::open_config(),
            5 => crate::win::prefs::open(),
            6 => import_history(),
            9 => quit(),
            id if (crate::win::groups::TRAY_BASE..=crate::win::groups::TRAY_LAST).contains(&(id as usize)) => crate::win::groups::on_tray_command(id as usize),
            _ => {}
        }
    }
}

pub fn quit() {
    // The last background save of the windows may still be running.
    crate::win::groups::flush();
    with_app(|a| {
        unregister_hotkeys(a);
        remove_tray(a);
        let _ = a.cfg.settings.save();
    });
    unsafe { PostQuitMessage(0) };
}

/// "Import from Snipaste…": the reference's snip records (with their
/// annotations) become ours, and each of its image groups a new group of
/// ours — in the background; a notification tells the result.
fn import_history() {
    let Some(src) = sp_win::dialog::pick_folder(HWND::default(), "") else { return };
    let Some((dst, keep)) = with_app(|a| (a.cfg.history_dir().join("snip"), a.cfg.max_history().max(1))) else { return };
    let vs = sp_win::screen::virtual_screen();
    let (_, scale) = sp_win::screen::work_area_at(Point::new(vs.x + vs.width / 2, vs.y + vs.height / 2));
    std::thread::spawn(move || {
        let dir = std::path::Path::new(&src);
        let (done, skipped) = crate::history::import_reference(dir, &dst, keep, (vs.x, vs.y));
        let groups: Vec<(String, usize, Vec<u8>)> =
            crate::refimport::groups(dir, scale).into_iter().map(|(name, pins)| (name, pins.len(), sp_pin::session::encode(pins.iter()))).collect();
        crate::log!("import: {done} snip record(s) from {src}, {skipped} skipped; {} group(s)", groups.len());
        crate::win::commands::run_on_ui(move || {
            let mut windows = 0;
            for (name, n, record) in &groups {
                if crate::win::groups::add_group(name, record).is_some() {
                    windows += n;
                }
            }
            let mut text = Vec::new();
            if done > 0 {
                text.push(format!("{done} snip record(s); press , and . while snipping to see them"));
            }
            if !groups.is_empty() {
                text.push(format!("{} image group(s) with {windows} window(s); switch to them from the tray menu", groups.len()));
            }
            let text = if text.is_empty() { format!("Nothing to import found in {src}.") } else { format!("Imported {}.", text.join(", ")) };
            crate::win::commands::notify("Import", &text);
        });
    });
}

/// Commands forwarded by later invocations.
fn run_commands() {
    loop {
        let next = with_app(|a| a.cmds.as_ref().and_then(|rx| rx.try_recv().ok())).flatten();
        let Some((args, reply)) = next else { break };
        let answer = match sp_cli::parse(&args) {
            Ok(inv) => {
                if let Some(c) = inv.command {
                    execute(c);
                }
                "ok".to_string()
            }
            Err(e) => format!("error: {e}"),
        };
        let _ = reply.send(answer);
    }
}

/// Runs one command (forwarded, from a hotkey, a hot corner).
pub fn execute(c: Command) {
    match c {
        Command::Snip(s) => start_snip(s),
        Command::Exit => quit(),
        Command::Paste(p) => crate::win::pins::paste_command(p),
        Command::ToggleImages => crate::win::pins::on_global(Global::HideShow),
        other => crate::win::commands::run(other),
    }
}

/// Runs a command line such as `snip -o pin` (the program name optional).
pub fn run_line(line: &str) {
    let args = sp_cli::split_command(line);
    match sp_cli::parse(&args) {
        Ok(inv) => {
            if let Some(c) = inv.command {
                execute(c);
            }
        }
        Err(e) => crate::log!("command {line:?}: {e}"),
    }
}

/// Captures the screen and opens the snipping window (or outputs at once
/// for `snip --full -o …` and similar).
pub fn start_snip(args: SnipArgs) {
    if with_app(|a| a.snip.is_some()).unwrap_or(true) {
        return;
    }
    if args.area == SnipArea::Custom {
        // The Custom Snip dialog: top left + size = that area, size alone
        // centred on the cursor, then the delay.
        let Some(ans) = crate::win::customsnip::run(crate::win::customsnip::Mode::Custom) else { return };
        let area = match (ans.top_left, ans.size) {
            (Some((x, y)), Some((width, height))) => SnipArea::Area { x, y, width, height },
            (None, Some((width, height))) => SnipArea::Size { width, height },
            _ => SnipArea::Interactive,
        };
        return start_snip(SnipArgs { area, delay: ans.delay.filter(|d| *d > 0.0), ..args });
    }
    if let Some(d) = args.delay.filter(|d| *d > 0.0) {
        let msg = with_app(|a| a.msg).unwrap_or_default();
        let args = SnipArgs { delay: None, ..args };
        // A one-shot timer on the message window; the request waits in a slot.
        DELAYED.with(|s| *s.borrow_mut() = Some(args));
        unsafe {
            SetTimer(msg, 7, (d * 1000.0) as u32, Some(delayed_snip));
        }
        return;
    }
    let started = Instant::now();
    let vs = sp_win::screen::virtual_screen();
    let origin = Point::new(vs.x, vs.y);
    let fast = with_app(|a| a.dupl.as_mut().filter(|d| d.rect == vs).and_then(|d| d.capture(0).ok())).flatten();
    let Some(screen) = fast.or_else(|| sp_win::screen::capture(vs)) else { return };
    let title = foreground_title();
    let cursor = sp_win::screen::capture_cursor().map(|(img, p)| (img, Point::new(p.x - origin.x, p.y - origin.y)));
    let monitors = sp_win::screen::monitors(origin);
    let pid = std::process::id();
    let exclude = with_app(|a| exe_list(&a.cfg.settings, "Snip/exclude_from_detection")).unwrap_or_default();
    let own = |h: HWND| crate::win::pins::image_rect_of(h);
    let opts = sp_win::screen::SnapshotOptions { exclude_pid: pid, own: &own, exclude_exes: &exclude };
    let (regions, windows) = sp_win::screen::snapshot_regions(origin, &opts);
    let src = SnipSource { screen, monitors, regions, cursor };
    open_session_with(src, vs, args, title, started, windows);
}

/// Opens the snipping window over `vs` (screen coordinates) for `src`.
pub fn open_session(src: SnipSource, vs: Rect, args: SnipArgs, title: String, started: Instant) {
    open_session_with(src, vs, args, title, started, Vec::new());
}

/// Program names listed in a setting (comma separated, lower-case).
pub fn exe_list(s: &sp_settings::Settings, key: &str) -> Vec<String> {
    let mut v: Vec<String> = s.string(key, "").split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect();
    v.dedup();
    v
}

/// [`open_session`] with the snapshot's top-level windows.
pub fn open_session_with(src: SnipSource, vs: Rect, args: SnipArgs, title: String, started: Instant, windows: Vec<sp_win::screen::WindowInfo>) {
    let origin = Point::new(vs.x, vs.y);
    let Some((snip_hwnd, mut cfg)) = with_app(|a| (a.snip_hwnd, a.cfg.snip_config())) else { return };
    // `snip --size W H --keep_aspect_ratio` locks W:H for this snip.
    if let (SnipArea::Size { width, height }, true) = (&args.area, args.keep_aspect_ratio) {
        if *width > 0 && *height > 0 {
            cfg.aspect = Some(*width as f32 / *height as f32);
        }
    }
    let mut snipper = Snipper::new(src, cfg);
    let recent: Vec<Rect> = with_app(|a| a.recent_areas.clone()).unwrap_or_default();
    snipper.set_history_areas(recent.iter().map(|r| Rect::new(r.x - origin.x, r.y - origin.y, r.width, r.height)).collect());
    let fixed = match args.area {
        SnipArea::Interactive | SnipArea::Custom => None,
        SnipArea::Area { x, y, width, height } => Some(Rect::new(x - origin.x, y - origin.y, width, height)),
        SnipArea::Size { width, height } => {
            let mut p = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut p);
            }
            Some(Rect::new(p.x - origin.x - width / 2, p.y - origin.y - height / 2, width, height))
        }
        SnipArea::Full => Some(Rect::new(0, 0, vs.width, vs.height)),
        SnipArea::Last => recent.last().map(|r| Rect::new(r.x - origin.x, r.y - origin.y, r.width, r.height)),
        SnipArea::ActiveWindow => active_window_rect().map(|r| Rect::new(r.x - origin.x, r.y - origin.y, r.width, r.height)),
        SnipArea::ActiveScreen => {
            let mut p = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut p);
            }
            snipper.source().monitors.iter().find(|m| m.rect.contains(Point::new(p.x - origin.x, p.y - origin.y))).map(|m| m.rect)
        }
    };
    if let Some(r) = fixed {
        snipper.set_selection(r);
    }
    let session = SnipSession {
        back: Image::new(vs.width as u32, vs.height as u32, Order::Bgra),
        snipper,
        origin,
        cursor: CursorShape::Cross,
        output: args.output.clone(),
        title,
        started,
        windows,
    };
    with_app(|a| a.snip = Some(session));
    // The region under the cursor is highlighted in the very first frame.
    let mut cursor = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut cursor);
    }
    let first_move = sp_paint::Pt::new((cursor.x - origin.x) as f32 + 0.5, (cursor.y - origin.y) as f32 + 0.5);
    let first_fx = with_app(|a| a.snip.as_mut().map(|s| s.snipper.handle(Input::Move(first_move)))).flatten().unwrap_or_default();
    // Outputs for a fixed area run without showing the window (unless --hold).
    if fixed.is_some() && args.output.is_some() && !args.hold {
        finish(OutputKind::Copy, args.shadow == Some(true), true);
        return;
    }
    unsafe {
        let _ = SetWindowPos(snip_hwnd, HWND_TOPMOST, vs.x, vs.y, vs.width, vs.height, SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(snip_hwnd);
        let _ = SetFocus(snip_hwnd);
        let _ = InvalidateRect(snip_hwnd, None, false);
        let _ = UpdateWindow(snip_hwnd);
    }
    // Cursor shape and the element question for the first position.
    dispatch(snip_hwnd, first_fx.into_iter().filter(|e| !matches!(e, Effect::Redraw(_))).collect());
    trace("snip ready", started);
}

thread_local! {
    static DELAYED: RefCell<Option<SnipArgs>> = const { RefCell::new(None) };
}

unsafe extern "system" fn delayed_snip(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(hwnd, id);
    }
    if let Some(args) = DELAYED.with(|s| s.borrow_mut().take()) {
        start_snip(args);
    }
}

fn foreground_title() -> String {
    unsafe {
        let h = GetForegroundWindow();
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(h, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

fn active_window_rect() -> Option<Rect> {
    unsafe {
        let h = GetForegroundWindow();
        let mut r = RECT::default();
        if windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            h,
            windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(h, &mut r).ok()?;
        }
        Some(Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top))
    }
}

pub fn trace(what: &str, since: Instant) {
    if std::env::var_os("SP_TRACE").is_some() {
        eprintln!("[trace] {what}: {:.1} ms", since.elapsed().as_secs_f64() * 1e3);
    }
}

/// Hides the snipping window and drops the session.
pub fn end_snip() {
    let hwnd = with_app(|a| a.snip_hwnd).unwrap_or_default();
    crate::win::textbox::discard();
    unsafe {
        let _ = KillTimer(hwnd, TICK_TIMER);
        let _ = ReleaseCapture();
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    set_whiteboard(false);
    with_app(|a| a.snip = None);
}

/// Produces the snip's image, closes the window and runs the outputs.
/// `from_cli` uses the session's `-o` outputs instead of `kind`.
pub fn finish(kind: OutputKind, with_shadow: bool, from_cli: bool) {
    // Save As asks over the snipping window, which stays as it is: a
    // cancelled dialog returns to the snip (as the reference does).
    let mut save_path = None;
    if kind == OutputKind::Save && !from_cli {
        let Some((hwnd, title)) = with_app(|a| a.snip.as_ref().map(|s| (a.snip_hwnd, s.title.clone()))).flatten() else { return };
        unsafe {
            let _ = ReleaseCapture();
        }
        match crate::win::output::ask_save_path(hwnd, &title) {
            Some(p) => save_path = Some(p),
            None => {
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                    let _ = SetFocus(hwnd);
                }
                return;
            }
        }
    }
    let prepared = with_app(|a| {
        let s = a.snip.as_ref()?;
        let img = s.snipper.output_image(&a.shaper)?;
        let sel = s.snipper.selection()?;
        let screen_sel = Rect::new(sel.x + s.origin.x, sel.y + s.origin.y, sel.width, sel.height);
        let record = crate::history::Record {
            created_ms: now_ms(),
            origin: (s.origin.x, s.origin.y),
            selection: sel,
            screen: s.snipper.source().screen.clone(),
            items: s.snipper.scene.items().map(|(_, i)| i.clone()).collect(),
        };
        let dpi = s.snipper.source().monitors.iter().find(|m| m.rect.intersect(sel).is_some()).map_or(96.0, |m| m.scale * 96.0);
        Some((img, screen_sel, record, s.output.clone(), s.title.clone(), dpi, s.started))
    })
    .flatten();
    end_snip();
    let Some((img, screen_sel, record, outputs, title, dpi, started)) = prepared else { return };
    trace("snip finished", started);
    with_app(|a| {
        a.recent_areas.retain(|r| *r != screen_sel);
        a.recent_areas.push(screen_sel);
        if a.recent_areas.len() > 20 {
            a.recent_areas.remove(0);
        }
        a.history_pos = None;
    });
    let img = output::decorate(img, with_shadow);
    let ctx = output::Context { title, dpi, origin: Some(Point::new(screen_sel.x, screen_sel.y)) };
    let skip_auto = outputs.as_ref().is_some_and(|o| o.no_auto_save);
    if !skip_auto {
        output::auto_save(&img, &ctx);
    }
    match (outputs.filter(|_| from_cli), save_path) {
        (Some(outs), _) => output::run_cli_outputs(&outs, img, &ctx),
        (None, Some(path)) => output::save_file(path, img, ctx.dpi),
        (None, None) => output::perform(kind, img, &ctx),
    }
    // History in the background.
    let (dir, keep) = with_app(|a| (a.cfg.history_dir().join("snip"), a.cfg.max_history())).unwrap_or_default();
    if keep > 0 {
        std::thread::spawn(move || {
            let _ = crate::history::save(&dir, &record, keep);
        });
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn client_pt(lp: LPARAM) -> sp_paint::Pt {
    let x = (lp.0 & 0xFFFF) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    sp_paint::Pt::new(x, y)
}

fn mouse_mods(wp: WPARAM) -> Mods {
    Mods { shift: wp.0 & 0x4 != 0, ctrl: wp.0 & 0x8 != 0, alt: keys::down(0x12), win: false }
}

fn feed(hwnd: HWND, input: Input) {
    let fx = with_app(|a| a.snip.as_mut().map(|s| s.snipper.handle(input))).flatten().unwrap_or_default();
    dispatch(hwnd, fx);
}

/// Sets the snipping window's cursor.
fn apply_cursor(c: CursorShape) {
    let scale = with_app(|a| a.snip.as_ref().and_then(|s| s.snipper.source().monitors.first().map(|m| m.scale))).flatten().unwrap_or(1.0);
    set_cursor(c, scale);
}

/// Sets the cursor for a shape: our crosshair for `Cross` (sized for the
/// display `scale`), system cursors otherwise.
pub fn set_cursor(c: CursorShape, scale: f32) {
    if c == CursorShape::Cross {
        let cur = with_app(|a| {
            let size = (32.0 * scale).round() as u32 | 1;
            match a.crosshair {
                Some((s, h)) if s == size => Some(h),
                _ => {
                    let h = crate::win::icon::crosshair_cursor(size, a.cfg.theme())?;
                    a.crosshair = Some((size, h));
                    Some(h)
                }
            }
        })
        .flatten();
        if let Some(h) = cur {
            unsafe {
                SetCursor(h);
            }
            return;
        }
    }
    unsafe {
        if let Ok(h) = LoadCursorW(None, cursor_id(c)) {
            SetCursor(h);
        }
    }
}

fn cursor_id(c: CursorShape) -> PCWSTR {
    match c {
        CursorShape::Arrow => IDC_ARROW,
        CursorShape::Cross => IDC_CROSS,
        CursorShape::Move => IDC_SIZEALL,
        CursorShape::SizeNS => IDC_SIZENS,
        CursorShape::SizeWE => IDC_SIZEWE,
        CursorShape::SizeNWSE => IDC_SIZENWSE,
        CursorShape::SizeNESW => IDC_SIZENESW,
        CursorShape::Hand => IDC_HAND,
        CursorShape::IBeam => IDC_IBEAM,
    }
}

pub fn dispatch(hwnd: HWND, fx: Vec<Effect>) {
    for e in fx {
        match e {
            Effect::Redraw(r) => unsafe {
                let rc = RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() };
                let _ = InvalidateRect(hwnd, Some(&rc), false);
            },
            Effect::Cursor(c) => {
                with_app(|a| {
                    if let Some(s) = a.snip.as_mut() {
                        s.cursor = c;
                    }
                });
                apply_cursor(c);
            }
            Effect::MoveCursor(dx, dy) => unsafe {
                let mut p = POINT::default();
                if GetCursorPos(&mut p).is_ok() {
                    let _ = SetCursorPos(p.x + dx, p.y + dy);
                }
            },
            Effect::Finish { kind, with_shadow } => {
                finish(kind, with_shadow, false);
                return;
            }
            Effect::Abort => {
                end_snip();
                return;
            }
            Effect::CopyText(t) => {
                let owner = with_app(|a| a.msg).unwrap_or_default();
                sp_win::clipboard::set_text(owner, &t);
            }
            Effect::EditText(req) => begin_edit(hwnd, req),
            Effect::History(d) => replay(hwnd, d),
            Effect::Refresh => refresh(hwnd),
            Effect::FindElements(p) => find_elements(hwnd, p),
            Effect::Wake(ms) => unsafe {
                SetTimer(hwnd, TICK_TIMER, ms.max(1), None);
            },
            Effect::Remember(key, value) => {
                with_app(|a| {
                    a.cfg.settings.set_string(key, &value);
                    let _ = a.cfg.settings.save();
                });
            }
            Effect::PickColor(c) => {
                if let Some(c) = crate::win::dialogs::pick_color(hwnd, c) {
                    feed(hwnd, Input::ColorPicked(c));
                }
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                    let _ = SetFocus(hwnd);
                }
            }
            Effect::EditArea { selection, unit, scale } => {
                // "Adjust the snipping area": top-left on screen, size in the label's unit.
                let Some((origin, bounds)) = with_app(|a| a.snip.as_ref().map(|s| (s.origin, s.snipper.bounds()))).flatten() else { continue };
                let to_unit = |px: i32| unit.of(px, scale).round() as i32;
                let from_unit = |v: i32| (v as f32 / unit.of(1, scale)).round().max(1.0) as u32;
                let near = Rect::new(selection.x + origin.x, selection.y + origin.y, selection.width, selection.height);
                let mode = crate::win::customsnip::Mode::Adjust {
                    top_left: (near.x, near.y),
                    size: (to_unit(selection.width), to_unit(selection.height)),
                    max: (to_unit(bounds.width), to_unit(bounds.height)),
                    near,
                };
                if let Some(ans) = crate::win::customsnip::run(mode) {
                    let at = ans.top_left.map(|(x, y)| Point::new(x - origin.x, y - origin.y));
                    let size = ans.size.map(|(w, h)| (from_unit(w), from_unit(h)));
                    feed(hwnd, Input::SetArea(at, size));
                }
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                    let _ = SetFocus(hwnd);
                }
            }
        }
    }
}

/// Asks the accessibility worker about the elements at a desktop point; the
/// answer comes back as `Input::Elements`. Our own windows and programs in
/// `Snip/crashes` get an empty answer (their child windows are used).
fn find_elements(hwnd: HWND, p: Point) {
    let snip = hwnd.0 as isize;
    let none = move || crate::win::commands::run_on_ui(move || feed(HWND(snip as *mut _), Input::Elements(p, Vec::new())));
    let target = with_app(|a| {
        let s = a.snip.as_ref()?;
        let w = s.snipper.source().regions.window_at(p)?.window as usize;
        let info = s.windows.get(w)?.clone();
        let crashes = exe_list(&a.cfg.settings, "Snip/crashes");
        Some((info, s.origin, crashes))
    })
    .flatten();
    let Some((info, origin, crashes)) = target else { return none() };
    if info.exe.is_empty() || crashes.contains(&info.exe) || crate::win::pins::is_pin(HWND(info.hwnd as *mut _)) {
        return none();
    }
    let reply: sp_win::msaa::Reply = Box::new(move |chain| {
        let chain: Vec<Rect> = chain.into_iter().map(|r| Rect::new(r.x - origin.x, r.y - origin.y, r.width, r.height)).collect();
        crate::win::commands::run_on_ui(move || feed(HWND(snip as *mut _), Input::Elements(p, chain)));
    });
    let at = Point::new(origin.x + p.x, origin.y + p.y);
    let stuck = with_app(|a| a.uia.get_or_insert_with(sp_win::msaa::ElementFinder::new).find(info.hwnd, at, info.rect, reply)).flatten();
    if let Some(slow) = stuck {
        // Like the reference: a program that holds the walk too long is
        // detected by its child windows from now on.
        let exe = with_app(|a| a.snip.as_ref().and_then(|s| s.windows.iter().find(|w| w.hwnd == slow).map(|w| w.exe.clone()))).flatten().unwrap_or_default();
        if !exe.is_empty() {
            with_app(|a| {
                let mut list = exe_list(&a.cfg.settings, "Snip/crashes");
                if !list.contains(&exe) {
                    list.push(exe.clone());
                    a.cfg.settings.set_string("Snip/crashes", &list.join(", "));
                    let _ = a.cfg.settings.save();
                }
            });
            log!("detection: {exe} did not answer accessibility queries within 500 ms; added to Snip/crashes");
        }
    }
}

fn refresh(hwnd: HWND) {
    let Some(vs_origin) = with_app(|a| a.snip.as_ref().map(|s| s.origin)).flatten() else { return };
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    std::thread::sleep(std::time::Duration::from_millis(60));
    let vs = sp_win::screen::virtual_screen();
    let screen = sp_win::screen::capture(vs);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    if let Some(screen) = screen {
        let fx = with_app(|a| {
            a.snip.as_mut().map(|s| {
                let src = SnipSource { screen, monitors: s.snipper.source().monitors.clone(), regions: s.snipper.source().regions.clone(), cursor: None };
                s.snipper.replace_source(src)
            })
        })
        .flatten()
        .unwrap_or_default();
        let _ = vs_origin;
        dispatch(hwnd, fx);
    }
}

/// `,` / `.`: shows an earlier snip record (screen, selection, annotations).
fn replay(hwnd: HWND, dir: i32) {
    let Some((hist, pos)) = with_app(|a| (a.cfg.history_dir().join("snip"), a.history_pos)) else { return };
    let files = crate::history::list(&hist);
    if files.is_empty() {
        log!("history: no records in {}", hist.display());
        return;
    }
    let cur = pos.unwrap_or(files.len());
    let next = (cur as i64 + i64::from(dir)).clamp(0, files.len() as i64 - 1) as usize;
    let Some(rec) = std::fs::read(&files[next]).ok().and_then(|b| crate::history::decode(&b)) else {
        log!("history: cannot read {}", files[next].display());
        return;
    };
    let fx = with_app(|a| {
        a.history_pos = Some(next);
        a.snip.as_mut().map(|s| {
            if rec.screen.width() != s.back.width() || rec.screen.height() != s.back.height() {
                log!("history: record {}x{} does not fit the desktop {}x{}", rec.screen.width(), rec.screen.height(), s.back.width(), s.back.height());
                return Vec::new();
            }
            let src = SnipSource { screen: rec.screen, monitors: s.snipper.source().monitors.clone(), regions: Default::default(), cursor: None };
            let mut fx = s.snipper.replace_source(src);
            s.snipper.scene.clear_all();
            for it in rec.items {
                s.snipper.scene.add(it);
            }
            fx.extend(s.snipper.set_selection(rec.selection));
            fx
        })
    })
    .flatten()
    .unwrap_or_default();
    dispatch(hwnd, fx);
}

// ---- text entry ----

fn begin_edit(hwnd: HWND, req: sp_snip::TextRequest) {
    let origin = with_app(|a| a.snip.as_ref().map(|s| s.origin)).flatten().unwrap_or_default();
    let done: crate::win::textbox::Done = Box::new(move |text| feed(hwnd, match text {
        Some(t) => Input::TextCommitted(t),
        None => Input::TextCancelled,
    }));
    crate::win::textbox::open(hwnd, origin.x + req.at.x as i32, origin.y + req.at.y as i32, req.font.size, req.color, done);
}

// ---- the snipping window ----

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let r = ps.rcPaint;
        let clip = Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top);
        with_app(|a| {
            let App { snip, shaper, .. } = a;
            if let Some(s) = snip.as_mut() {
                s.snipper.render(&mut s.back, clip, shaper);
                blit(hdc, &s.back, clip);
            }
        });
        let _ = EndPaint(hwnd, &ps);
    }
}

/// Copies `clip` of a BGRA image to the device context (1:1).
pub fn blit(hdc: HDC, img: &Image, clip: Rect) {
    let Some(clip) = clip.intersect(img.bounds()) else { return };
    let stride = img.stride();
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: img.width() as i32,
            biHeight: -clip.height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let rows = img.data().as_ptr().add(clip.y as usize * stride);
        SetDIBitsToDevice(hdc, clip.x, clip.y, clip.width as u32, clip.height as u32, clip.x, 0, 0, clip.height as u32, rows.cast(), &bmi, DIB_RGB_COLORS);
    }
}

/// Timer for `Effect::Wake` (one-shot).
const TICK_TIMER: usize = 21;

/// Milliseconds on a monotonic clock (for `Input::Tick`).
fn tick_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

unsafe extern "system" fn snip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use sp_snip::Button;
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TICK_TIMER => {
            unsafe {
                let _ = KillTimer(hwnd, TICK_TIMER);
            }
            feed(hwnd, Input::Tick(tick_ms()));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let c = with_app(|a| a.snip.as_ref().map(|s| s.cursor)).flatten().unwrap_or(CursorShape::Cross);
            apply_cursor(c);
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            feed(hwnd, Input::Move(client_pt(lp)));
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            if msg == WM_LBUTTONDOWN {
                unsafe { SetCapture(hwnd) };
            }
            let b = match msg {
                WM_LBUTTONDOWN => Button::Left,
                WM_RBUTTONDOWN => Button::Right,
                _ => Button::Middle,
            };
            feed(hwnd, Input::Down(client_pt(lp), b, mouse_mods(wp)));
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            if msg == WM_LBUTTONUP {
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            let b = match msg {
                WM_LBUTTONUP => Button::Left,
                WM_RBUTTONUP => Button::Right,
                _ => Button::Middle,
            };
            feed(hwnd, Input::Up(client_pt(lp), b, mouse_mods(wp)));
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            feed(hwnd, Input::DoubleClick(client_pt(lp), Button::Left, mouse_mods(wp)));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            let mut p = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut p);
            }
            feed(hwnd, Input::Wheel(sp_paint::Pt::new(p.x as f32, p.y as f32), delta, mouse_mods(wp)));
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if wp.0 == 0x1B && WHITEBOARD.with(|w| w.get()) {
                let now = Instant::now();
                let double = LAST_ESC.with(|l| l.replace(Some(now))).is_some_and(|t| now - t < std::time::Duration::from_millis(400));
                if !double {
                    return LRESULT(0);
                }
            }
            if let Some(k) = keys::key(wp.0 as u32) {
                feed(hwnd, Input::KeyDown(k, keys::mods()));
            }
            LRESULT(0)
        }
        WM_KEYUP | WM_SYSKEYUP => {
            if let Some(k) = keys::key(wp.0 as u32) {
                feed(hwnd, Input::KeyUp(k, keys::mods()));
            }
            LRESULT(0)
        }
        WM_SYSCHAR => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
