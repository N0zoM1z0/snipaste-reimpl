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
use sp_core::{Point, Rect, Rgba};
use sp_image::{Image, Order};
use sp_snip::{CursorShape, Effect, Input, Mods, OutputKind, SnipSource, Snipper};
use sp_win::text::GdiShaper;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateFontW, CreateSolidBrush, DIB_RGB_COLORS, EndPaint, HDC, InvalidateRect,
    PAINTSTRUCT, SetBkColor, SetDIBitsToDevice, SetTextColor, UpdateWindow, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, FW_NORMAL, OUT_TT_PRECIS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey};
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::config::Config;
use crate::win::{keys, output};

pub const WM_APP_CMD: u32 = WM_APP + 1;
pub const WM_TRAY: u32 = WM_APP + 2;
const EDIT_ID: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Global {
    Snip,
    SnipAndCopy,
    Paste,
    HideShow,
    ClickThrough,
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
    pub edit: HWND,
    pub started: Instant,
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
        Ok((msg, snip))
    }
}

pub fn register_hotkeys(app: &mut App) -> Vec<String> {
    let mut failed = Vec::new();
    if !app.cfg.hotkeys_enabled() {
        return failed;
    }
    let actions = [
        ("snip", Global::Snip),
        ("snip_and_copy", Global::SnipAndCopy),
        ("paste", Global::Paste),
        ("hide", Global::HideShow),
        ("click_through", Global::ClickThrough),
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
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 5, w!("Preferences..."));
        let _ = AppendMenuW(menu, MF_STRING, 4, w!("Open config file"));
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
            9 => quit(),
            _ => {}
        }
    }
}

pub fn quit() {
    with_app(|a| {
        unregister_hotkeys(a);
        remove_tray(a);
        let _ = a.cfg.settings.save();
    });
    unsafe { PostQuitMessage(0) };
}

/// Commands forwarded by later invocations.
fn run_commands() {
    loop {
        let next = with_app(|a| a.cmds.as_ref().and_then(|rx| rx.try_recv().ok())).flatten();
        let Some((args, reply)) = next else { break };
        let answer = match sp_cli::parse(&args) {
            Ok(inv) => {
                match inv.command {
                    Some(Command::Snip(s)) => start_snip(s),
                    Some(Command::Exit) => quit(),
                    Some(Command::Paste(p)) => crate::win::pins::paste_command(p),
                    Some(Command::ToggleImages) => crate::win::pins::on_global(Global::HideShow),
                    Some(other) => crate::win::commands::run(other),
                    None => {}
                }
                "ok".to_string()
            }
            Err(e) => format!("error: {e}"),
        };
        let _ = reply.send(answer);
    }
}

/// Captures the screen and opens the snipping window (or outputs at once
/// for `snip --full -o …` and similar).
pub fn start_snip(args: SnipArgs) {
    if with_app(|a| a.snip.is_some()).unwrap_or(true) {
        return;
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
    let regions = sp_win::screen::snapshot_regions(origin, pid, &|h| crate::win::pins::is_pin(h));
    let src = SnipSource { screen, monitors, regions, cursor };
    open_session(src, vs, args, title, started);
}

/// Opens the snipping window over `vs` (screen coordinates) for `src`.
pub fn open_session(src: SnipSource, vs: Rect, args: SnipArgs, title: String, started: Instant) {
    let origin = Point::new(vs.x, vs.y);
    let Some((snip_hwnd, cfg)) = with_app(|a| (a.snip_hwnd, a.cfg.snip_config())) else { return };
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
        edit: HWND::default(),
        started,
    };
    with_app(|a| a.snip = Some(session));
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
    let (hwnd, edit) = with_app(|a| (a.snip_hwnd, a.snip.as_ref().map(|s| s.edit).unwrap_or_default())).unwrap_or_default();
    unsafe {
        if !edit.is_invalid() {
            let _ = DestroyWindow(edit);
        }
        let _ = ReleaseCapture();
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    set_whiteboard(false);
    with_app(|a| a.snip = None);
}

/// Produces the snip's image, closes the window and runs the outputs.
/// `from_cli` uses the session's `-o` outputs instead of `kind`.
pub fn finish(kind: OutputKind, with_shadow: bool, from_cli: bool) {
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
    let img = if with_shadow { output::with_shadow(&img) } else { img };
    let ctx = output::Context { title, dpi, origin: Some(Point::new(screen_sel.x, screen_sel.y)) };
    let skip_auto = outputs.as_ref().is_some_and(|o| o.no_auto_save);
    if !skip_auto {
        output::auto_save(&img, &ctx);
    }
    match outputs.filter(|_| from_cli) {
        Some(outs) => output::run_cli_outputs(&outs, img, &ctx),
        None => output::perform(kind, img, &ctx),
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

/// Sets the cursor for a shape: our crosshair for `Cross`, system cursors otherwise.
fn apply_cursor(c: CursorShape) {
    if c == CursorShape::Cross {
        let cur = with_app(|a| {
            let scale = a.snip.as_ref().and_then(|s| s.snipper.source().monitors.first().map(|m| m.scale)).unwrap_or(1.0);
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
        return;
    }
    let cur = pos.unwrap_or(files.len());
    let next = (cur as i64 + i64::from(dir)).clamp(0, files.len() as i64 - 1) as usize;
    let Some(rec) = std::fs::read(&files[next]).ok().and_then(|b| crate::history::decode(&b)) else { return };
    let fx = with_app(|a| {
        a.history_pos = Some(next);
        a.snip.as_mut().map(|s| {
            if rec.screen.width() != s.back.width() || rec.screen.height() != s.back.height() {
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

// ---- text editing with a native edit control (IME-safe) ----

static EDIT_PREV: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

fn begin_edit(hwnd: HWND, req: sp_snip::TextRequest) {
    unsafe {
        let font = CreateFontW(
            -(req.font.size.round() as i32),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_TT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            ANTIALIASED_QUALITY.0 as u32,
            DEFAULT_PITCH.0 as u32,
            w!("Microsoft YaHei UI"),
        );
        let h = (req.font.size * 1.6) as i32 + 8;
        let Ok(edit) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            None,
            WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE((ES_MULTILINE | ES_AUTOHSCROLL | ES_AUTOVSCROLL) as u32),
            req.at.x as i32 - 2,
            req.at.y as i32 - 2,
            (req.font.size * 12.0) as i32,
            h * 2,
            hwnd,
            HMENU(EDIT_ID as *mut _),
            windows::Win32::Foundation::HINSTANCE::from(GetModuleHandleW(None).unwrap_or_default()),
            None,
        ) else {
            return;
        };
        SendMessageW(edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        let prev = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as usize as isize);
        EDIT_PREV.store(prev, std::sync::atomic::Ordering::Relaxed);
        let _ = SetFocus(edit);
        with_app(|a| {
            if let Some(s) = a.snip.as_mut() {
                s.edit = edit;
            }
        });
        EDIT_COLOR.with(|c| c.set(req.color));
    }
}

thread_local! {
    static EDIT_COLOR: std::cell::Cell<Rgba> = const { std::cell::Cell::new(Rgba::BLACK) };
    static EDIT_BRUSH: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

fn end_edit(commit: bool) {
    let Some((hwnd, edit)) = with_app(|a| a.snip.as_ref().map(|s| (a.snip_hwnd, s.edit))).flatten() else { return };
    if edit.is_invalid() {
        return;
    }
    let text = unsafe {
        let n = GetWindowTextLengthW(edit);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(edit, &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize]).replace("\r\n", "\n")
    };
    with_app(|a| {
        if let Some(s) = a.snip.as_mut() {
            s.edit = HWND::default();
        }
    });
    unsafe {
        let _ = DestroyWindow(edit);
        let _ = SetFocus(hwnd);
    }
    feed(hwnd, if commit { Input::TextCommitted(text) } else { Input::TextCancelled });
}

unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_KEYDOWN && wp.0 == 0x1B {
        end_edit(true);
        return LRESULT(0);
    }
    let prev = EDIT_PREV.load(std::sync::atomic::Ordering::Relaxed);
    let prev: WNDPROC = unsafe { std::mem::transmute(prev) };
    unsafe { CallWindowProcW(prev, hwnd, msg, wp, lp) }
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

unsafe extern "system" fn snip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use sp_snip::Button;
    match msg {
        WM_PAINT => {
            paint(hwnd);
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
        WM_CTLCOLOREDIT => {
            let c = EDIT_COLOR.with(|c| c.get());
            unsafe {
                let hdc = HDC(wp.0 as *mut _);
                SetTextColor(hdc, COLORREF(u32::from(c.r) | u32::from(c.g) << 8 | u32::from(c.b) << 16));
                SetBkColor(hdc, COLORREF(0x00FF_FFFF));
                let brush = EDIT_BRUSH.with(|b| {
                    if b.get() == 0 {
                        b.set(CreateSolidBrush(COLORREF(0x00FF_FFFF)).0 as isize);
                    }
                    b.get()
                });
                LRESULT(brush)
            }
        }
        WM_COMMAND => {
            // EN_KILLFOCUS (0x0200) from the text editor commits the text.
            if (wp.0 & 0xFFFF) == EDIT_ID && ((wp.0 >> 16) & 0xFFFF) as u32 == 0x0200 {
                end_edit(true);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
