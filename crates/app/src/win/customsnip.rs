//! The Custom Snip dialog, as the reference lays it out: "Top left" (x × y),
//! "Size" (w × h, with the Preset menu), "Delay" (0.0–60.0 s), each behind a
//! check box; OK needs one of them. The Preset menu lists
//! `Snip/preset_regions`, then "Add to presets" (with Size checked) and
//! "Edit presets..." (one preset per line). The fields are remembered in
//! `Snip/custom_snip_args`. The same dialog adjusts the selection while
//! snipping ("Adjust the snipping area": no delay, size in the label's unit).

use std::cell::RefCell;

use sp_core::Rect;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, HFONT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{ICC_UPDOWN_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::presets::{self, CustomArgs, Preset};
use crate::win::app::with_app;

const CB_TOPLEFT: usize = 101;
const ED_X: usize = 102;
const ED_Y: usize = 103;
const CB_SIZE: usize = 104;
const ED_W: usize = 105;
const ED_H: usize = 106;
const BTN_PRESET: usize = 107;
const CB_DELAY: usize = 108;
const ED_DELAY: usize = 109;
const ID_OK: usize = 1;
const ID_CANCEL: usize = 2;
const ID_HELP: usize = 3;
const ID_TEXT: usize = 10;
const MENU_ADD: usize = 900;
const MENU_EDIT: usize = 901;
const MENU_BASE: usize = 1000;
const UDM_SETRANGE32: u32 = WM_USER + 111;
const UDM_SETBUDDY: u32 = WM_USER + 105;

/// What the dialog is for.
pub enum Mode {
    /// `snip --custom`: fields restored from `Snip/custom_snip_args`.
    Custom,
    /// While snipping: the selection's top-left (screen pixels, unchecked)
    /// and size (in the label's unit, checked), largest size, and where
    /// the selection is on screen.
    Adjust { top_left: (i32, i32), size: (i32, i32), max: (i32, i32), near: Rect },
}

/// The checked fields.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Answer {
    pub top_left: Option<(i32, i32)>,
    pub size: Option<(i32, i32)>,
    pub delay: Option<f64>,
}

#[derive(Default)]
struct State {
    done: bool,
    answer: Option<Answer>,
    custom: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static TEXT: RefCell<(bool, Option<String>)> = const { RefCell::new((false, None)) };
}

fn item(hwnd: HWND, id: usize) -> HWND {
    unsafe { GetDlgItem(hwnd, id as i32).unwrap_or_default() }
}

fn checked(hwnd: HWND, id: usize) -> bool {
    unsafe { SendMessageW(item(hwnd, id), BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 }
}

fn set_checked(hwnd: HWND, id: usize, on: bool) {
    unsafe {
        SendMessageW(item(hwnd, id), BM_SETCHECK, WPARAM(usize::from(on)), LPARAM(0));
    }
}

fn text(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(h, &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

fn number(hwnd: HWND, id: usize) -> i32 {
    text(item(hwnd, id)).trim().replace(',', "").parse().unwrap_or(0)
}

fn set_text(hwnd: HWND, id: usize, s: &str) {
    unsafe {
        let _ = SetWindowTextW(item(hwnd, id), &HSTRING::from(s));
    }
}

/// OK is the default and enabled when a group is checked; Cancel otherwise.
fn update_ok(hwnd: HWND) {
    let any = checked(hwnd, CB_TOPLEFT) || checked(hwnd, CB_SIZE) || checked(hwnd, CB_DELAY);
    unsafe {
        let _ = EnableWindow(item(hwnd, ID_OK), any);
        SendMessageW(hwnd, DM_SETDEFID, WPARAM(if any { ID_OK } else { ID_CANCEL }), LPARAM(0));
    }
}

fn fields(hwnd: HWND) -> CustomArgs {
    let focus = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    let group = [(1, [CB_TOPLEFT, ED_X, ED_Y]), (2, [CB_SIZE, ED_W, ED_H]), (3, [CB_DELAY, ED_DELAY, ED_DELAY])]
        .iter()
        .find(|(_, ids)| ids.iter().any(|id| item(hwnd, *id) == focus))
        .map_or(2, |(g, _)| *g);
    CustomArgs {
        top_left_on: checked(hwnd, CB_TOPLEFT),
        top_left: (number(hwnd, ED_X), number(hwnd, ED_Y)),
        size_on: checked(hwnd, CB_SIZE),
        size: (number(hwnd, ED_W).max(1), number(hwnd, ED_H).max(1)),
        delay_on: checked(hwnd, CB_DELAY),
        delay: text(item(hwnd, ED_DELAY)).trim().parse::<f64>().unwrap_or(0.0).clamp(0.0, 60.0),
        focus: group,
    }
}

fn save_args(a: &CustomArgs) {
    with_app(|app| {
        presets::save_args(&mut app.cfg.settings, a);
        let _ = app.cfg.settings.save();
    });
}

/// Shows the dialog; `None` when cancelled.
pub fn run(mode: Mode) -> Option<Answer> {
    let (hwnd, font) = create(mode)?;
    modal(hwnd, || STATE.with(|s| s.borrow().done));
    unsafe {
        let _ = DeleteObject(font);
    }
    STATE.with(|s| s.borrow_mut().answer.take())
}

/// The dialog shown without waiting (self-test pictures); close it with
/// `DestroyWindow`.
pub fn test_open(mode: Mode) -> Option<HWND> {
    create(mode).map(|(h, _)| h)
}

fn create(mode: Mode) -> Option<(HWND, HFONT)> {
    static CLASS: std::sync::Once = std::sync::Once::new();
    let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    CLASS.call_once(|| unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_UPDOWN_CLASS });
        for (name, proc) in [(w!("SnipasteReimplCustomSnip"), Some(proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT)), (w!("SnipasteReimplPresetText"), Some(text_proc))] {
            let class = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: inst.into(),
                lpszClassName: name,
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((15 + 1) as *mut _),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hIcon: crate::win::icon::resource_icon(),
                ..Default::default()
            };
            RegisterClassW(&class);
        }
    });
    let custom = matches!(mode, Mode::Custom);
    STATE.with(|s| *s.borrow_mut() = State { custom, ..Default::default() });
    let title = if custom { "Custom snip" } else { "Adjust the snipping area" };
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    unsafe {
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_DLGMODALFRAME, w!("SnipasteReimplCustomSnip"), &HSTRING::from(title), style, 0, 0, 100, 100, None, None, inst, None) else {
            return None;
        };
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let s = |v: i32| (v as f32 * scale).round() as i32;
        let font = crate::win::dialogs::ui_font(scale);
        let mk = |class: PCWSTR, text: &str, st: WINDOW_STYLE, ex: WINDOW_EX_STYLE, x: i32, y: i32, cw: i32, ch: i32, id: usize| -> HWND {
            let h = CreateWindowExW(ex, class, &HSTRING::from(text), WS_CHILD | WS_VISIBLE | st, x, y, cw, ch, hwnd, HMENU(id as *mut _), inst, None).unwrap_or_default();
            SendMessageW(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            h
        };
        let spin = |edit: HWND, lo: i32, hi: i32| {
            // UDS_SETBUDDYINT | UDS_ALIGNRIGHT | UDS_ARROWKEYS | UDS_NOTHOUSANDS
            let ud = CreateWindowExW(WINDOW_EX_STYLE(0), w!("msctls_updown32"), PCWSTR::null(), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0002 | 0x0004 | 0x0020 | 0x0080), 0, 0, 0, 0, hwnd, None, inst, None).unwrap_or_default();
            SendMessageW(ud, UDM_SETBUDDY, WPARAM(edit.0 as usize), LPARAM(0));
            SendMessageW(ud, UDM_SETRANGE32, WPARAM(lo as isize as usize), LPARAM(hi as isize));
        };
        let check = WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32);
        let edit = WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        let (lx, ew, xw) = (s(12), s(84), s(16));
        let (c1, c2) = (s(108), s(108) + ew + xw);
        let row = |r: i32| s(12) + r * s(34);
        mk(w!("BUTTON"), "Top left:", check, WINDOW_EX_STYLE(0), lx, row(0), s(92), s(24), CB_TOPLEFT);
        let ex = mk(w!("EDIT"), "0", edit, WS_EX_CLIENTEDGE, c1, row(0), ew, s(24), ED_X);
        mk(w!("STATIC"), "×", WINDOW_STYLE(1 /* SS_CENTER */), WINDOW_EX_STYLE(0), c1 + ew, row(0) + s(3), xw, s(20), 0);
        let ey = mk(w!("EDIT"), "0", edit, WS_EX_CLIENTEDGE, c2, row(0), ew, s(24), ED_Y);
        mk(w!("BUTTON"), "Size:", check, WINDOW_EX_STYLE(0), lx, row(1), s(92), s(24), CB_SIZE);
        let ew_ = mk(w!("EDIT"), "100", edit, WS_EX_CLIENTEDGE, c1, row(1), ew, s(24), ED_W);
        mk(w!("STATIC"), "×", WINDOW_STYLE(1), WINDOW_EX_STYLE(0), c1 + ew, row(1) + s(3), xw, s(20), 0);
        let eh = mk(w!("EDIT"), "100", edit, WS_EX_CLIENTEDGE, c2, row(1), ew, s(24), ED_H);
        mk(w!("BUTTON"), "Preset ▾", WS_TABSTOP, WINDOW_EX_STYLE(0), c2 + ew + s(10), row(1), s(84), s(25), BTN_PRESET);
        let max = match mode {
            Mode::Adjust { max, .. } => max,
            Mode::Custom => (50_000, 50_000),
        };
        spin(ex, -50_000, 50_000);
        spin(ey, -50_000, 50_000);
        spin(ew_, 1, max.0.max(1));
        spin(eh, 1, max.1.max(1));
        let width = c2 + ew + s(10) + s(84) + s(12);
        let mut y = row(2);
        if custom {
            mk(w!("BUTTON"), "Delay:", check, WINDOW_EX_STYLE(0), lx, row(2), s(92), s(24), CB_DELAY);
            mk(w!("EDIT"), "2.0", edit, WS_EX_CLIENTEDGE, c1, row(2), ew, s(24), ED_DELAY);
            mk(w!("STATIC"), "s (0.0-60.0)", WINDOW_STYLE(0), WINDOW_EX_STYLE(0), c1 + ew + s(6), row(2) + s(3), s(120), s(20), 0);
            y = row(3);
        }
        let (bw, bh) = (s(84), s(28));
        mk(w!("BUTTON"), "OK", WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), WINDOW_EX_STYLE(0), width - s(12) - 2 * bw - s(8), y, bw, bh, ID_OK);
        mk(w!("BUTTON"), "Cancel", WS_TABSTOP, WINDOW_EX_STYLE(0), width - s(12) - bw, y, bw, bh, ID_CANCEL);
        let height = y + bh + s(12);
        // Fields: remembered (custom snip) or the selection (adjust).
        let focus_id = match mode {
            Mode::Custom => {
                let a = with_app(|app| presets::load_args(&app.cfg.settings)).unwrap_or_default();
                set_checked(hwnd, CB_TOPLEFT, a.top_left_on);
                set_text(hwnd, ED_X, &a.top_left.0.to_string());
                set_text(hwnd, ED_Y, &a.top_left.1.to_string());
                set_checked(hwnd, CB_SIZE, a.size_on);
                set_text(hwnd, ED_W, &a.size.0.to_string());
                set_text(hwnd, ED_H, &a.size.1.to_string());
                set_checked(hwnd, CB_DELAY, a.delay_on);
                set_text(hwnd, ED_DELAY, &format!("{:.1}", a.delay));
                match a.focus {
                    1 if a.top_left_on => ED_X,
                    3 if a.delay_on => ED_DELAY,
                    _ => ED_W,
                }
            }
            Mode::Adjust { top_left, size, .. } => {
                set_text(hwnd, ED_X, &top_left.0.to_string());
                set_text(hwnd, ED_Y, &top_left.1.to_string());
                set_checked(hwnd, CB_SIZE, true);
                set_text(hwnd, ED_W, &size.0.to_string());
                set_text(hwnd, ED_H, &size.1.to_string());
                ED_W
            }
        };
        update_ok(hwnd);
        let mut r = RECT { left: 0, top: 0, right: width, bottom: height };
        let _ = AdjustWindowRectEx(&mut r, style, false, WS_EX_DLGMODALFRAME);
        let (fw, fh) = (r.right - r.left, r.bottom - r.top);
        let (x, y) = match mode {
            Mode::Adjust { near, .. } => {
                // Centred under the selection, kept on its screen.
                let (area, _) = sp_win::screen::work_area_at(sp_core::Point::new(near.x + near.width / 2, near.y + near.height / 2));
                let m = s(15);
                let x = (near.x + (near.width - fw) / 2).clamp(area.x + m, (area.right() - fw - m).max(area.x + m));
                let y = (near.bottom() + s(25)).clamp(area.y + m, (area.bottom() - fh - m).max(area.y + m));
                (x, y)
            }
            Mode::Custom => {
                let mut c = POINT::default();
                let _ = GetCursorPos(&mut c);
                let (area, _) = sp_win::screen::work_area_at(sp_core::Point::new(c.x, c.y));
                (area.x + (area.width - fw) / 2, area.y + (area.height - fh) / 3)
            }
        };
        let _ = SetWindowPos(hwnd, None, x, y, fw, fh, SWP_NOZORDER);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let f = item(hwnd, focus_id);
        let _ = SetFocus(f);
        SendMessageW(f, windows::Win32::UI::Controls::EM_SETSEL, WPARAM(0), LPARAM(-1));
        Some((hwnd, font))
    }
}

/// Runs messages until `done` (Tab, Enter and Esc through IsDialogMessage).
fn modal(hwnd: HWND, done: impl Fn() -> bool) {
    unsafe {
        let mut m = MSG::default();
        while !done() {
            if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                PostQuitMessage(m.wParam.0 as i32);
                break;
            }
            if IsDialogMessageW(hwnd, &m).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

fn finish(hwnd: HWND, ok: bool) {
    let answer = ok.then(|| {
        let a = fields(hwnd);
        if STATE.with(|s| s.borrow().custom) {
            save_args(&a);
        }
        Answer { top_left: a.top_left_on.then_some(a.top_left), size: a.size_on.then_some(a.size), delay: a.delay_on.then_some(a.delay) }
    });
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.answer = answer;
        s.done = true;
    });
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn preset_menu(hwnd: HWND) {
    let list = with_app(|a| presets::load(&mut a.cfg.settings)).unwrap_or_default();
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        for (i, p) in list.iter().enumerate() {
            if *p == Preset::Separator {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            } else {
                let _ = AppendMenuW(m, MF_STRING, MENU_BASE + i, &HSTRING::from(presets::label(p)));
            }
        }
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let add = if checked(hwnd, CB_SIZE) { MF_STRING } else { MF_STRING | MF_GRAYED };
        let _ = AppendMenuW(m, add, MENU_ADD, w!("Add to presets"));
        let _ = AppendMenuW(m, MF_STRING, MENU_EDIT, w!("Edit presets..."));
        let mut r = RECT::default();
        let _ = GetWindowRect(item(hwnd, BTN_PRESET), &mut r);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_LEFTBUTTON, r.left, r.bottom, 0, hwnd, None).0 as usize;
        let _ = DestroyMenu(m);
        match cmd {
            MENU_ADD => {
                let a = fields(hwnd);
                if STATE.with(|s| s.borrow().custom) {
                    save_args(&a);
                }
                let p = if a.top_left_on {
                    Preset::Region { x: a.top_left.0, y: a.top_left.1, w: a.size.0, h: a.size.1, name: String::new() }
                } else {
                    Preset::Size { w: a.size.0, h: a.size.1, name: String::new() }
                };
                let mut list = list;
                list.push(p);
                with_app(|app| {
                    presets::save(&mut app.cfg.settings, &list);
                    let _ = app.cfg.settings.save();
                });
            }
            MENU_EDIT => {
                let current = list.iter().map(presets::to_line).collect::<Vec<_>>().join("\r\n");
                if let Some(t) = edit_presets(hwnd, &current) {
                    let lines: Vec<String> = t.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
                    let parsed = presets::parse_list(&lines);
                    with_app(|app| {
                        presets::save(&mut app.cfg.settings, &parsed);
                        let _ = app.cfg.settings.save();
                    });
                }
            }
            id if id >= MENU_BASE => {
                // A preset fills the fields; OK still starts the snip.
                match list.get(id - MENU_BASE) {
                    Some(Preset::Size { w, h, .. }) => {
                        set_checked(hwnd, CB_TOPLEFT, false);
                        set_text(hwnd, ED_W, &w.to_string());
                        set_text(hwnd, ED_H, &h.to_string());
                    }
                    Some(Preset::Region { x, y, w, h, .. }) => {
                        set_checked(hwnd, CB_TOPLEFT, true);
                        set_text(hwnd, ED_X, &x.to_string());
                        set_text(hwnd, ED_Y, &y.to_string());
                        set_text(hwnd, ED_W, &w.to_string());
                        set_text(hwnd, ED_H, &h.to_string());
                    }
                    _ => {}
                }
                update_ok(hwnd);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            match wp.0 & 0xFFFF {
                ID_OK => finish(hwnd, true),
                ID_CANCEL => finish(hwnd, false),
                CB_TOPLEFT | CB_SIZE | CB_DELAY => update_ok(hwnd),
                BTN_PRESET => preset_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            finish(hwnd, false);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// "Edit preset sizes/regions": one preset per line; `None` when cancelled.
fn edit_presets(owner: HWND, current: &str) -> Option<String> {
    TEXT.with(|t| *t.borrow_mut() = (false, None));
    let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME;
    unsafe {
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_DLGMODALFRAME, w!("SnipasteReimplPresetText"), w!("Edit preset sizes/regions"), style, 0, 0, 100, 100, owner, None, inst, None) else {
            return None;
        };
        let _ = EnableWindow(owner, false);
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let s = |v: i32| (v as f32 * scale).round() as i32;
        let font: HFONT = crate::win::dialogs::ui_font(scale);
        let mk = |class: PCWSTR, text: &str, st: WINDOW_STYLE, ex: WINDOW_EX_STYLE, x: i32, y: i32, cw: i32, ch: i32, id: usize| -> HWND {
            let h = CreateWindowExW(ex, class, &HSTRING::from(text), WS_CHILD | WS_VISIBLE | st, x, y, cw, ch, hwnd, HMENU(id as *mut _), inst, None).unwrap_or_default();
            SendMessageW(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            h
        };
        let (width, height) = (s(300), s(260));
        // ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN
        let edit = mk(w!("EDIT"), current, WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(0x0004 | 0x0040 | 0x1000), WS_EX_CLIENTEDGE, s(10), s(10), width - s(20), height - s(58), ID_TEXT);
        let by = height - s(38);
        mk(w!("BUTTON"), "?", WS_TABSTOP, WINDOW_EX_STYLE(0), s(10), by, s(28), s(28), ID_HELP);
        mk(w!("BUTTON"), "OK", WS_TABSTOP, WINDOW_EX_STYLE(0), width - s(10) - 2 * s(80) - s(8), by, s(80), s(28), ID_OK);
        mk(w!("BUTTON"), "Cancel", WS_TABSTOP, WINDOW_EX_STYLE(0), width - s(10) - s(80), by, s(80), s(28), ID_CANCEL);
        let mut r = RECT { left: 0, top: 0, right: width, bottom: height };
        let _ = AdjustWindowRectEx(&mut r, style, false, WS_EX_DLGMODALFRAME);
        let mut o = RECT::default();
        let _ = GetWindowRect(owner, &mut o);
        let _ = SetWindowPos(hwnd, None, o.left + s(20), o.top + s(20), r.right - r.left, r.bottom - r.top, SWP_NOZORDER);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(edit);
        let len = GetWindowTextLengthW(edit);
        SendMessageW(edit, windows::Win32::UI::Controls::EM_SETSEL, WPARAM(len as usize), LPARAM(len as isize));
        modal(hwnd, || TEXT.with(|t| t.borrow().0));
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
        let _ = DeleteObject(font);
    }
    TEXT.with(|t| t.borrow_mut().1.take())
}

unsafe extern "system" fn text_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let close = |result: Option<String>| {
        TEXT.with(|t| *t.borrow_mut() = (true, result));
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    };
    match msg {
        WM_COMMAND => {
            match wp.0 & 0xFFFF {
                ID_OK => close(Some(text(item(hwnd, ID_TEXT)))),
                ID_CANCEL => close(None),
                ID_HELP => crate::win::dialogs::message(hwnd, "Presets", presets::HELP, false),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            close(None);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
