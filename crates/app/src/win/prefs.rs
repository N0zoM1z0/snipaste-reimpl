//! The Preferences window: a compact native form over the settings that
//! are changed most; everything else stays in `config.ini` (same keys as
//! the reference). OK writes the file, re-registers hotkeys and applies
//! "run on startup".

use std::cell::RefCell;

use sp_core::KeyChord;
use sp_core::keys::modifier;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{ICC_HOTKEY_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::win::app::with_app;

#[derive(Clone, Copy)]
enum Kind {
    Check,
    Text,
    Number,
    Hotkey,
}

struct Field {
    key: &'static str,
    label: &'static str,
    kind: Kind,
    default: &'static str,
}

const FIELDS: &[(&str, &[Field])] = &[
    (
        "General",
        &[
            Field { key: "start_on_boot", label: "Run on system startup", kind: Kind::Check, default: "false" },
            Field { key: "auto_backup", label: "Restore image windows on start-up", kind: Kind::Check, default: "true" },
            Field { key: "hide_tray_icon", label: "Hide the tray icon (restart)", kind: Kind::Check, default: "false" },
        ],
    ),
    (
        "Snip",
        &[
            Field { key: "Snip/capture_cursor", label: "Capture the cursor", kind: Kind::Check, default: "false" },
            Field { key: "Snip/detect_windows", label: "Auto detect windows", kind: Kind::Check, default: "true" },
            Field { key: "Snip/detect_ui_elements", label: "Auto detect UI elements", kind: Kind::Check, default: "false" },
            Field { key: "Snip/auto_cross_lines", label: "Show fullscreen cross lines", kind: Kind::Check, default: "false" },
            Field { key: "Snip/fast_capture", label: "Fast capture (keeps a GPU copy of the screen; restart)", kind: Kind::Check, default: "false" },
            Field { key: "Snip/max_records", label: "Max number of history records", kind: Kind::Number, default: "20" },
            Field { key: "Snip/corner_radius", label: "Corner radius of screenshots", kind: Kind::Number, default: "0" },
        ],
    ),
    (
        "Output",
        &[
            Field { key: "Output/file_name_pattern", label: "File name pattern", kind: Kind::Text, default: "Snipaste_$yyyy-MM-dd_HH-mm-ss$" },
            Field { key: "Output/quick_save_path", label: "Quick Save path (folder/name.ext)", kind: Kind::Text, default: "" },
            Field { key: "Output/auto_save", label: "Auto save every screenshot", kind: Kind::Check, default: "false" },
            Field { key: "Output/auto_save_path", label: "Auto Save path (folder/name.ext)", kind: Kind::Text, default: "" },
            Field { key: "Output/image_quality", label: "Image quality (0–100, -1 = auto)", kind: Kind::Number, default: "-1" },
        ],
    ),
    (
        "Paste",
        &[
            Field { key: "Paste/default_opacity", label: "Default opacity (10–100)", kind: Kind::Number, default: "100" },
            Field { key: "Paste/show_shadow", label: "Window shadow", kind: Kind::Check, default: "true" },
            Field { key: "Paste/smooth_scaling", label: "Smooth scaling", kind: Kind::Check, default: "true" },
            Field { key: "Paste/max_hidden", label: "Max recoverable closed images", kind: Kind::Number, default: "1" },
        ],
    ),
    (
        "Hotkeys",
        &[
            Field { key: "Hotkey/snip", label: "Snip", kind: Kind::Hotkey, default: "" },
            Field { key: "Hotkey/snip_and_copy", label: "Snip and copy", kind: Kind::Hotkey, default: "" },
            Field { key: "Hotkey/paste", label: "Paste", kind: Kind::Hotkey, default: "" },
            Field { key: "Hotkey/hide", label: "Hide/Show all images", kind: Kind::Hotkey, default: "" },
            Field { key: "Hotkey/click_through", label: "Toggle mouse click-through", kind: Kind::Hotkey, default: "" },
        ],
    ),
];

/// The open window and its controls with the fields they edit.
type Open = Option<(HWND, Vec<(HWND, &'static Field)>)>;

thread_local! {
    static OPEN: RefCell<Open> = const { RefCell::new(None) };
}

const ID_OK: usize = 1;
const ID_CANCEL: usize = 2;
const HKM_SETHOTKEY: u32 = WM_USER + 1;
const HKM_GETHOTKEY: u32 = WM_USER + 2;

fn qt_to_hotkey(k: KeyChord) -> u16 {
    let vk = crate::win::keys::hotkey(k).map_or(0, |(_, vk)| vk as u16);
    let mut m = 0u16;
    if k.has(modifier::SHIFT) {
        m |= 1;
    }
    if k.has(modifier::CTRL) {
        m |= 2;
    }
    if k.has(modifier::ALT) {
        m |= 4;
    }
    vk | (m << 8)
}

fn hotkey_to_qt(v: u16) -> Option<KeyChord> {
    let (vk, m) = (u32::from(v & 0xFF), v >> 8);
    if vk == 0 {
        return None;
    }
    let key = match vk {
        0x30..=0x39 | 0x41..=0x5A | 0x20 => vk,
        0x70..=0x87 => 0x0100_0030 + (vk - 0x70),
        0x1B => 0x0100_0000,
        0x09 => 0x0100_0001,
        0x08 => 0x0100_0003,
        0x0D => 0x0100_0004,
        0x2D => 0x0100_0006,
        0x2E => 0x0100_0007,
        0x13 => 0x0100_0008,
        0x2C => 0x0100_0009,
        0x24 => 0x0100_0010,
        0x23 => 0x0100_0011,
        0x25 => 0x0100_0012,
        0x26 => 0x0100_0013,
        0x27 => 0x0100_0014,
        0x28 => 0x0100_0015,
        0x21 => 0x0100_0016,
        0x22 => 0x0100_0017,
        _ => return None,
    };
    let mut mods = 0;
    if m & 1 != 0 {
        mods |= modifier::SHIFT;
    }
    if m & 2 != 0 {
        mods |= modifier::CTRL;
    }
    if m & 4 != 0 {
        mods |= modifier::ALT;
    }
    Some(KeyChord::new(mods, key))
}

pub fn open() {
    if let Some(h) = OPEN.with(|o| o.borrow().as_ref().map(|(h, _)| *h)) {
        unsafe {
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_HOTKEY_CLASS });
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            lpszClassName: w!("SnipasteReimplPrefs"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((15 + 1) as *mut _), // COLOR_BTNFACE + 1
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::win::icon::resource_icon(),
            ..Default::default()
        };
        RegisterClassW(&class);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("SnipasteReimplPrefs"),
            w!("snipaste-reimpl Preferences"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            100,
            100,
            None,
            None,
            inst,
            None,
        ) else {
            return;
        };
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let s = |v: i32| (v as f32 * scale).round() as i32;
        let font = windows::Win32::Graphics::Gdi::CreateFontW(
            -(12.0 * scale).round() as i32,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5, // CLEARTYPE_QUALITY
            0,
            w!("Microsoft YaHei UI"),
        );
        let mk = |class: PCWSTR, text: &str, style: WINDOW_STYLE, x: i32, y: i32, cw: i32, ch: i32, id: usize| -> HWND {
            let h = CreateWindowExW(
                if class == w!("EDIT") { WS_EX_CLIENTEDGE } else { WINDOW_EX_STYLE(0) },
                class,
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                cw,
                ch,
                hwnd,
                HMENU(id as *mut _),
                inst,
                None,
            )
            .unwrap_or_default();
            SendMessageW(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            h
        };
        let mut controls = Vec::new();
        let (col_w, row_h, label_w) = (s(420), s(26), s(230));
        let mut y = s(10);
        let mut x = s(12);
        let settings = with_app(|a| a.cfg.settings.clone());
        let Some(settings) = settings else { return };
        for (i, (section, fields)) in FIELDS.iter().enumerate() {
            if i == 3 {
                // Second column.
                x += col_w;
                y = s(10);
            }
            mk(w!("STATIC"), section, WINDOW_STYLE(0), x, y, col_w - s(20), s(18), 0);
            y += s(22);
            for f in fields.iter() {
                let value = settings.string(f.key, f.default);
                let id = 1000 + controls.len();
                let h = match f.kind {
                    Kind::Check => {
                        let h = mk(w!("BUTTON"), f.label, WINDOW_STYLE(BS_AUTOCHECKBOX as u32), x + s(8), y, col_w - s(24), s(20), id);
                        let on = settings.bool(f.key, f.default == "true");
                        SendMessageW(h, BM_SETCHECK, WPARAM(usize::from(on)), LPARAM(0));
                        h
                    }
                    Kind::Text | Kind::Number => {
                        mk(w!("STATIC"), f.label, WINDOW_STYLE(0), x + s(8), y + s(3), label_w, s(18), 0);
                        let style = WINDOW_STYLE(ES_AUTOHSCROLL as u32);
                        mk(w!("EDIT"), &value, style, x + s(8) + label_w, y, col_w - label_w - s(28), s(22), id)
                    }
                    Kind::Hotkey => {
                        mk(w!("STATIC"), f.label, WINDOW_STYLE(0), x + s(8), y + s(3), label_w, s(18), 0);
                        let h = mk(w!("msctls_hotkey32"), "", WINDOW_STYLE(0), x + s(8) + label_w, y, col_w - label_w - s(28), s(22), id);
                        let name = f.key.trim_start_matches("Hotkey/");
                        let current = with_app(|a| a.cfg.hotkeys(name)).unwrap_or_default();
                        if let Some(k) = current.first() {
                            SendMessageW(h, HKM_SETHOTKEY, WPARAM(qt_to_hotkey(*k) as usize), LPARAM(0));
                        }
                        h
                    }
                };
                controls.push((h, f));
                y += row_h;
            }
            y += s(8);
        }
        let height = s(10) + FIELDS[..3].iter().map(|(_, f)| s(30) + f.len() as i32 * row_h).sum::<i32>() + s(60);
        let width = 2 * col_w + s(20);
        mk(w!("BUTTON"), "OK", WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), width - s(200), height - s(50), s(85), s(26), ID_OK);
        mk(w!("BUTTON"), "Cancel", WINDOW_STYLE(0), width - s(105), height - s(50), s(85), s(26), ID_CANCEL);
        let mut rc = windows::Win32::Foundation::RECT { left: 0, top: 0, right: width, bottom: height };
        let _ = AdjustWindowRectEx(&mut rc, WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU, false, WINDOW_EX_STYLE(0));
        let _ = SetWindowPos(hwnd, None, 0, 0, rc.right - rc.left, rc.bottom - rc.top, SWP_NOMOVE | SWP_NOZORDER);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        OPEN.with(|o| *o.borrow_mut() = Some((hwnd, controls)));
    }
}

fn apply() {
    let Some(controls) = OPEN.with(|o| o.borrow().as_ref().map(|(_, c)| c.clone())) else { return };
    with_app(|a| {
        for (h, f) in controls {
            unsafe {
                match f.kind {
                    Kind::Check => {
                        let on = SendMessageW(h, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1;
                        a.cfg.settings.set_bool(f.key, on);
                    }
                    Kind::Text | Kind::Number => {
                        let n = GetWindowTextLengthW(h);
                        let mut buf = vec![0u16; n as usize + 1];
                        let got = GetWindowTextW(h, &mut buf);
                        let text = String::from_utf16_lossy(&buf[..got.max(0) as usize]);
                        if matches!(f.kind, Kind::Number) {
                            if let Ok(v) = text.trim().parse::<i64>() {
                                a.cfg.settings.set_int(f.key, v);
                            }
                        } else if text.is_empty() {
                            a.cfg.settings.remove(f.key);
                        } else {
                            a.cfg.settings.set_string(f.key, &text);
                        }
                    }
                    Kind::Hotkey => {
                        let v = SendMessageW(h, HKM_GETHOTKEY, WPARAM(0), LPARAM(0)).0 as u16;
                        match hotkey_to_qt(v) {
                            Some(k) => a.cfg.settings.set_hotkeys(f.key, &[k]),
                            None => a.cfg.settings.set_string(f.key, ""),
                        }
                    }
                }
            }
        }
        let _ = a.cfg.settings.save();
        crate::win::app::unregister_hotkeys(a);
        let failed = crate::win::app::register_hotkeys(a);
        crate::win::commands::apply_startup(a.cfg.settings.bool("start_on_boot", false));
        if !failed.is_empty() {
            let msg = format!("These hotkeys are used by another program: {}", failed.join(", "));
            unsafe {
                MessageBoxW(None, &HSTRING::from(msg), w!("snipaste-reimpl"), MB_ICONWARNING);
            }
        }
    });
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            match wp.0 & 0xFFFF {
                ID_OK => {
                    apply();
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                ID_CANCEL => unsafe {
                    let _ = DestroyWindow(hwnd);
                },
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            OPEN.with(|o| *o.borrow_mut() = None);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

use std::mem::size_of;

/// The open Preferences window, if any (self-test).
pub fn window() -> Option<HWND> {
    OPEN.with(|o| o.borrow().as_ref().map(|(h, _)| *h))
}
