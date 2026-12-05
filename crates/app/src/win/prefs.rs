//! The Preferences window: one tab per area (General, Snip, Hot corners,
//! Output, Paste, OCR, Hotkeys, Commands) over every setting the program
//! reads (same keys as the reference where it has them). OK writes the
//! file, re-registers hotkeys, applies "run on startup" and hot corners;
//! "Restore defaults" resets the tab shown; "Open config file" opens
//! `config.ini` for the options without a control.

use std::cell::RefCell;

use sp_core::keys::modifier;
use sp_core::{KeyChord, Rgba};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{ICC_HOTKEY_CLASS, ICC_TAB_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, NMHDR, TCIF_TEXT, TCITEMW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::win::app::with_app;

#[derive(Clone)]
enum Kind {
    Check,
    Text,
    Number,
    Hotkey,
    Color,
    /// A colour the reference stores as text (`#aarrggbb`).
    ColorHex,
    /// (stored value, label) pairs.
    Choice(&'static [(&'static str, &'static str)]),
}

#[derive(Clone)]
struct Field {
    key: String,
    label: String,
    kind: Kind,
    default: String,
}

fn f(key: &str, label: &str, kind: Kind, default: &str) -> Field {
    Field { key: key.into(), label: label.into(), kind, default: default.into() }
}

fn check(key: &str, label: &str, default: bool) -> Field {
    f(key, label, Kind::Check, if default { "true" } else { "false" })
}

fn num(key: &str, label: &str, default: i64) -> Field {
    f(key, label, Kind::Number, &default.to_string())
}

fn text(key: &str, label: &str, default: &str) -> Field {
    f(key, label, Kind::Text, default)
}

fn color(key: &str, label: &str, default: &str) -> Field {
    f(key, label, Kind::Color, default)
}

fn color_hex(key: &str, label: &str, default: &str) -> Field {
    f(key, label, Kind::ColorHex, default)
}

const MODIFIERS: &[(&str, &str)] = &[("none", "None"), ("ctrl", "Ctrl"), ("shift", "Shift"), ("alt", "Alt")];
const OCR_PROVIDERS: &[(&str, &str)] = &[("builtin", "Built-in (PP-OCR, offline)"), ("win", "Windows OCR"), ("tesseract", "Tesseract")];
const TOOLS: &[(&str, &str)] = &[
    ("none", "None"),
    ("shape", "Rectangle / ellipse"),
    ("line", "Line / arrow"),
    ("pencil", "Pencil"),
    ("marker", "Marker"),
    ("mosaic", "Mosaic / blur"),
    ("text", "Text"),
    ("number", "Number"),
    ("magnifier", "Magnifier"),
];
const BACKGROUNDS: &[(&str, &str)] = &[("0", "Transparent"), ("1", "Pseudo transparent"), ("2", "Dark checkerboard"), ("3", "Light checkerboard"), ("4", "Custom color")];
const THUMB_MOUSE: &[(&str, &str)] = &[("0", "None"), ("1", "Right-click drag")];
const THUMB_MODS: &[(&str, &str)] = &[("0", "None"), ("1", "Ctrl"), ("2", "Shift"), ("3", "Win"), ("4", "Alt")];
const UNITS: &[(&str, &str)] = &[("px", "Pixels (px)"), ("dip", "Device-independent pixels (dip)"), ("pt", "Points (pt)")];

/// The tabs and their fields (`scale`: defaults the reference scales).
fn pages(scale: f32) -> Vec<(&'static str, Vec<Field>)> {
    let dpi = |n: f32| ((n * scale - 0.01).round() as i64).to_string();
    let mut hotkeys: Vec<Field> = crate::config::HOTKEYS.iter().map(|(name, label, _)| f(&format!("Hotkey/{name}"), label, Kind::Hotkey, "")).collect();
    hotkeys.push(f("Hotkey/click_through", "Toggle mouse click-through", Kind::Hotkey, ""));
    hotkeys.push(f("Hotkey2/mouse_for_selection_thumbnail", "Selection thumbnail (image windows)", Kind::Choice(THUMB_MOUSE), "1"));
    hotkeys.push(f("Hotkey2/mod_for_selection_thumbnail", "    with the modifier", Kind::Choice(THUMB_MODS), "0"));
    hotkeys.extend(crate::config::COMMAND_HOTKEYS.iter().map(|(name, label, _)| f(&format!("Hotkey/{name}"), label, Kind::Hotkey, "")));
    let mut commands = vec![check("Hotkey/enable", "Enable global hotkeys", true)];
    for i in 1..=crate::config::CUSTOM_COMMANDS {
        commands.push(f(&format!("Commands/{i}_hotkey"), &format!("Command {i}: hotkey"), Kind::Hotkey, ""));
        commands.push(text(&format!("Commands/{i}_command"), "    command line (e.g. snip -o pin)", ""));
        commands.push(text(&format!("Commands/{i}_blacklist"), "    not in programs (a.exe, b.exe)", ""));
    }
    vec![
        (
            "General",
            vec![
                check("start_on_boot", "Run on system startup", false),
                check("auto_backup", "Restore image windows on start-up", true),
                check("hide_tray_icon", "Hide the tray icon (restart)", false),
                color("Interface/theme_color", "Theme color", "#2080f0"),
                check("Interface/auto_theme_color", "Follow the Windows accent color", false),
                text("history_dir", "History folder (restart)", ""),
                check("Misc/software_metadata", "Write the program name into PNG files", true),
            ],
        ),
        (
            "Snip",
            vec![
                check("Snip/capture_cursor", "Capture the cursor", false),
                check("Snip/detect_windows", "Auto detect windows", true),
                check("Snip/detect_ui_elements", "Auto detect UI elements", true),
                check("Snip/animated_region_transition", "Animate region transitions", true),
                check("Snip/auto_cross_lines", "Show fullscreen cross lines", false),
                check("Snip/disable_auxiliary_lines", "Alt does not toggle cross lines", false),
                check("Snip/show_tips", "Show key tips", true),
                check("Interface/show_magnifier_tips", "Show magnifier tips", true),
                check("Interface/show_magnifier_grid_lines", "Magnifier grid lines", false),
                check("Interface/copy_without_sharp", "Copy colors without #", false),
                color("Snip/mask_color", "Mask color", "#6e000000"),
                num("Snip/border_width", "Border width", 2),
                num("Snip/anchors_threshold", "Hide anchors above (px, 0 = never)", 0),
                f("Snip/size_unit", "Size unit", Kind::Choice(UNITS), "px"),
                f("Snip/default_tool", "Annotation tool after selecting", Kind::Choice(TOOLS), "none"),
                text("Snip/aspect_ratio", "Locked aspect ratio (e.g. 16:9)", ""),
                num("Snip/corner_radius", "Corner radius of screenshots", 0),
                num("Snip/max_records", "Max number of history records", 20),
                check("Snip/hidden_on_file_dialog", "Hide the mask while a file dialog is shown", false),
                check("Snip/clipboard_sound", "Sound on copy", false),
                check("Snip/quick_save_sound", "Sound on quick save", false),
                text("Snip/sound_file", "Sound file (.wav, empty = built-in)", ""),
                check("Snip/fast_capture", "Fast capture (keeps a GPU copy; restart)", false),
            ],
        ),
        (
            "Hot corners",
            vec![
                check("Snip/enable_hot_corner", "Super snip from a screen corner", false),
                num("Snip/hot_corner_size", "Corner size (px)", 2),
                num("Snip/hot_corner_trigger_delay", "Trigger delay (ms)", 300),
                f("Hotkey/mod_key_for_super_snip", "Modifier key to hold", Kind::Choice(MODIFIERS), "none"),
                text("Snip/super_snip_action", "Action (command line)", "snip"),
                text("Snip/hot_corner_black_list", "Not in programs (a.exe, b.exe)", ""),
            ],
        ),
        (
            "Output",
            vec![
                text("Output/file_name_pattern", "File name pattern", "Snipaste_$yyyy-MM-dd_HH-mm-ss$"),
                text("Output/quick_save_path", "Quick Save path (folder/name.ext)", ""),
                check("Output/auto_save", "Auto save every screenshot", false),
                text("Output/auto_save_path", "Auto Save path (folder/name.ext)", ""),
                num("Output/image_quality", "Image quality (0–100, -1 = auto)", -1),
                check("Output/remember_image_extension", "Remember the last file type", true),
                color("Output/shadow_color", "Shadow color (Ctrl+output)", "#6e000000"),
                num("Output/shadow_width", "Shadow width", 12),
                color("Output/border_color", "Border color", "#000000"),
                num("Output/border_width", "Border width (0 = none)", 0),
            ],
        ),
        (
            "Paste",
            vec![
                num("Paste2/default_opacity", "Default opacity (10–100)", 100),
                check("Paste2/show_shadow", "Window shadow", true),
                color_hex("Paste/shadow_color", "Shadow color without focus", "#7f7f7f"),
                check("Paste2/smooth_scaling", "Smooth scaling", true),
                f("Paste2/default_background_mode", "Default background mode", Kind::Choice(BACKGROUNDS), "1"),
                color_hex("Paste2/custom_background_color", "Custom background color", "#ffffffff"),
                check("Paste2/flash_on_pasted", "Flash new windows", true),
                check("Paste2/flash_after_switch", "Flash windows after switching groups", true),
                num("Paste2/max_hidden", "Max recoverable closed images", 1),
                f("Paste/thumbnail_width", "Fast thumbnail width (px)", Kind::Number, &dpi(50.0)),
                f("Paste/thumbnail_height", "Fast thumbnail height (px)", Kind::Number, &dpi(50.0)),
                check("Paste/reset_on_thumbnail", "Reset on thumbnail", true),
                num("Paste/magnetic_attach_threshold", "Magnetic attachment (px, 0 = off)", 20),
                check("Paste/include_active_window_for_multiselection", "Ctrl+click includes the focused window", true),
                check("Paste/ask_for_confirm_on_bulk_close", "Ask before closing several images", true),
                check("Paste/ask_for_confirm_on_bulk_destroy", "Ask before destroying several images", true),
                check("Paste/drag_n_drop_no_replace", "Preserve the original window for drag-and-drop", false),
                num("Misc/auto_download_max_image_size_mb", "Largest web image to download (MB)", 20),
                check("Paste/hidden_on_file_dialog", "Hide images while a file dialog is shown", false),
                check("Paste2/do_not_paste_file_path", "Never paste file paths", true),
                check("Paste2/ignore_text_format", "Paste HTML as plain text", false),
                text("Paste/text_font", "Text font (family, size)", ""),
                color_hex("Paste/text_color", "Text color", "#000000"),
                color_hex("Paste/text_backgroud_color", "Text background", "#ffffff"),
                num("Paste/text_margin", "Text margin", 10),
            ],
        ),
        (
            "OCR",
            vec![
                f("OCR/provider", "Engine", Kind::Choice(OCR_PROVIDERS), "builtin"),
                text("OCR/model_dir", "Model folder (built-in engine)", ""),
                text("OCR/tesseract_executable", "Tesseract program", "tesseract"),
                text("OCR/tesseract_options", "Tesseract options", ""),
                check("OCR/play_sound", "Sound after recognition", false),
                text("OCR/sound_file", "Sound file (.wav, empty = built-in)", ""),
            ],
        ),
        ("Hotkeys", hotkeys),
        ("Commands", commands),
    ]
}

/// The open window: its controls (with the fields they edit and the tab
/// they are on) and the colours chosen so far.
struct Open {
    hwnd: HWND,
    tab: HWND,
    controls: Vec<(HWND, Field, usize)>,
    /// Labels (shown with their tab).
    labels: Vec<(HWND, usize)>,
    colors: Vec<(HWND, Rgba)>,
    page: usize,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

const ID_OK: usize = 1;
const ID_CANCEL: usize = 2;
const ID_DEFAULTS: usize = 3;
const ID_CONFIG: usize = 4;
const HKM_SETHOTKEY: u32 = WM_USER + 1;
const HKM_GETHOTKEY: u32 = WM_USER + 2;
const TCM_INSERTITEMW: u32 = 0x1300 + 62;
const TCM_GETCURSEL: u32 = 0x1300 + 11;
const TCM_SETCURSEL: u32 = 0x1300 + 12;
const TCN_SELCHANGE: u32 = (-551i32) as u32;
const CB_ADDSTRING: u32 = 0x0143;
const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const CBS_DROPDOWNLIST: u32 = 3;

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

fn hex(c: Rgba) -> String {
    if c.a == 255 { format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b) } else { format!("#{:02X}{:02X}{:02X}{:02X}", c.a, c.r, c.g, c.b) }
}

/// `#RRGGBB` or `#AARRGGBB`.
fn parse_hex(s: &str) -> Option<Rgba> {
    let h = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some(Rgba::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)),
        8 => Some(Rgba::rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8)),
        _ => None,
    }
}

/// Sets a control to a field's value (`value` = None: its default).
fn set_control(h: HWND, f: &Field, settings: Option<&sp_settings::Settings>, colors: &mut Vec<(HWND, Rgba)>) {
    unsafe {
        match &f.kind {
            Kind::Check => {
                let on = settings.map_or(f.default == "true", |s| s.bool(&f.key, f.default == "true"));
                SendMessageW(h, BM_SETCHECK, WPARAM(usize::from(on)), LPARAM(0));
            }
            Kind::Text | Kind::Number => {
                let v = settings.map_or(f.default.clone(), |s| s.string(&f.key, &f.default));
                let _ = SetWindowTextW(h, &HSTRING::from(v));
            }
            Kind::Hotkey => {
                let current = settings.and_then(|s| s.hotkeys(&f.key)).unwrap_or_else(|| {
                    let name = f.key.trim_start_matches("Hotkey/");
                    crate::config::HOTKEYS.iter().find(|h| h.0 == name).map(|h| h.2.to_vec()).unwrap_or_default()
                });
                let v = current.first().map_or(0, |k| qt_to_hotkey(*k));
                SendMessageW(h, HKM_SETHOTKEY, WPARAM(v as usize), LPARAM(0));
            }
            Kind::Color | Kind::ColorHex => {
                let default = parse_hex(&f.default).unwrap_or(Rgba::BLACK);
                let c = settings.map_or(default, |s| s.color(&f.key, default));
                colors.retain(|(x, _)| *x != h);
                colors.push((h, c));
                let _ = SetWindowTextW(h, &HSTRING::from(hex(c)));
            }
            Kind::Choice(items) => {
                let v = settings.map_or(f.default.clone(), |s| s.string(&f.key, &f.default));
                let i = items.iter().position(|(k, _)| k.eq_ignore_ascii_case(v.trim())).unwrap_or(0);
                SendMessageW(h, CB_SETCURSEL, WPARAM(i), LPARAM(0));
            }
        }
    }
}

pub fn open() {
    if let Some(h) = window() {
        unsafe {
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    let Some(settings) = with_app(|a| a.cfg.settings.clone()) else { return };
    unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_HOTKEY_CLASS | ICC_TAB_CLASSES });
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            lpszClassName: w!("SnipasteReimplPrefs"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((5 + 1) as *mut _), // COLOR_WINDOW + 1 (the tab body is white)
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::win::icon::resource_icon(),
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("SnipasteReimplPrefs"), w!("snipaste-reimpl Preferences"), style, CW_USEDEFAULT, CW_USEDEFAULT, 100, 100, None, None, inst, None) else {
            return;
        };
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let s = |v: i32| (v as f32 * scale).round() as i32;
        let font = windows::Win32::Graphics::Gdi::CreateFontW(-(12.0 * scale).round() as i32, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, w!("Microsoft YaHei UI"));
        let mk = |class: PCWSTR, text: &str, style: WINDOW_STYLE, x: i32, y: i32, cw: i32, ch: i32, id: usize| -> HWND {
            let ex = if class == w!("EDIT") { WS_EX_CLIENTEDGE } else { WINDOW_EX_STYLE(0) };
            let h = CreateWindowExW(ex, class, &HSTRING::from(text), WS_CHILD | style, x, y, cw, ch, hwnd, HMENU(id as *mut _), inst, None).unwrap_or_default();
            SendMessageW(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            h
        };
        let pages = pages(scale);
        let (col_w, row_h, label_w) = (s(440), s(27), s(250));
        // Tabs with more than 12 fields use two columns.
        let rows_of = |n: usize| if n > 12 { n.div_ceil(2) } else { n };
        let tab_h = s(30);
        let tab = mk(w!("SysTabControl32"), "", WS_VISIBLE | WS_CLIPSIBLINGS, s(8), s(8), 2 * col_w + s(16), s(40), 0);
        for (i, (name, _)) in pages.iter().enumerate() {
            let mut name16: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            let item = TCITEMW { mask: TCIF_TEXT, pszText: PWSTR(name16.as_mut_ptr()), ..Default::default() };
            SendMessageW(tab, TCM_INSERTITEMW, WPARAM(i), LPARAM(&item as *const _ as isize));
        }
        let mut controls = Vec::new();
        let mut labels = Vec::new();
        let mut colors = Vec::new();
        let top = s(8) + tab_h + s(14);
        let mut max_rows = 0;
        for (page, (_, fields)) in pages.into_iter().enumerate() {
            let rows = rows_of(fields.len()).max(1);
            max_rows = max_rows.max(rows);
            for (i, fd) in fields.into_iter().enumerate() {
                let (col, row) = (i / rows, i % rows);
                let x = s(16) + col as i32 * col_w;
                let y = top + row as i32 * row_h;
                let id = 1000 + controls.len();
                let field_w = col_w - label_w - s(28);
                let h = match &fd.kind {
                    Kind::Check => mk(w!("BUTTON"), &fd.label, WINDOW_STYLE(BS_AUTOCHECKBOX as u32), x, y, col_w - s(24), s(22), id),
                    kind => {
                        labels.push((mk(w!("STATIC"), &fd.label, WINDOW_STYLE(0), x, y + s(3), label_w, s(18), 0), page));
                        let fx = x + label_w;
                        match kind {
                            Kind::Hotkey => mk(w!("msctls_hotkey32"), "", WINDOW_STYLE(0), fx, y, field_w, s(22), id),
                            Kind::Color | Kind::ColorHex => mk(w!("BUTTON"), "", WINDOW_STYLE(BS_PUSHBUTTON as u32), fx, y, s(110), s(23), id),
                            Kind::Choice(items) => {
                                let h = mk(w!("COMBOBOX"), "", WINDOW_STYLE(CBS_DROPDOWNLIST | WS_VSCROLL.0), fx, y, field_w, s(200), id);
                                for (_, l) in items.iter() {
                                    SendMessageW(h, CB_ADDSTRING, WPARAM(0), LPARAM(HSTRING::from(*l).as_ptr() as isize));
                                }
                                h
                            }
                            _ => mk(w!("EDIT"), "", WINDOW_STYLE(ES_AUTOHSCROLL as u32), fx, y, field_w, s(22), id),
                        }
                    }
                };
                set_control(h, &fd, Some(&settings), &mut colors);
                controls.push((h, fd, page));
            }
        }
        let width = 2 * col_w + s(32);
        let height = top + max_rows as i32 * row_h + s(60);
        let _ = SetWindowPos(tab, None, s(8), s(8), width - s(16), height - s(60), SWP_NOZORDER);
        let by = height - s(42);
        for (id, label, x, w) in [(ID_CONFIG, "Open config file", s(16), s(130)), (ID_DEFAULTS, "Restore defaults", s(154), s(130))] {
            let _ = ShowWindow(mk(w!("BUTTON"), label, WINDOW_STYLE(0), x, by, w, s(28), id), SW_SHOW);
        }
        let _ = ShowWindow(mk(w!("BUTTON"), "OK", WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), width - s(200), by, s(85), s(28), ID_OK), SW_SHOW);
        let _ = ShowWindow(mk(w!("BUTTON"), "Cancel", WINDOW_STYLE(0), width - s(105), by, s(85), s(28), ID_CANCEL), SW_SHOW);
        let mut rc = windows::Win32::Foundation::RECT { left: 0, top: 0, right: width, bottom: height };
        let _ = AdjustWindowRectEx(&mut rc, style, false, WINDOW_EX_STYLE(0));
        let _ = SetWindowPos(hwnd, None, 0, 0, rc.right - rc.left, rc.bottom - rc.top, SWP_NOMOVE | SWP_NOZORDER);
        OPEN.with(|o| *o.borrow_mut() = Some(Open { hwnd, tab, controls, labels, colors, page: 0 }));
        show_page(0);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Shows the controls of one tab.
fn show_page(page: usize) {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut() else { return };
        o.page = page;
        unsafe {
            SendMessageW(o.tab, TCM_SETCURSEL, WPARAM(page), LPARAM(0));
            for (h, _, p) in &o.controls {
                let _ = ShowWindow(*h, if *p == page { SW_SHOW } else { SW_HIDE });
            }
            for (h, p) in &o.labels {
                let _ = ShowWindow(*h, if *p == page { SW_SHOW } else { SW_HIDE });
            }
        }
    });
}

fn restore_defaults() {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut() else { return };
        let page = o.page;
        let mut colors = std::mem::take(&mut o.colors);
        for (h, f, p) in &o.controls {
            if *p == page {
                set_control(*h, f, None, &mut colors);
            }
        }
        o.colors = colors;
    });
}

fn pick(h: HWND) {
    let Some((owner, current)) = OPEN.with(|o| o.borrow().as_ref().map(|o| (o.hwnd, o.colors.iter().find(|(x, _)| *x == h).map(|c| c.1)))) else { return };
    let Some(current) = current else { return };
    if let Some(c) = crate::win::dialogs::pick_color(owner, current) {
        // The dialog has no alpha: the colour keeps its transparency.
        let c = Rgba::rgba(c.r, c.g, c.b, current.a);
        OPEN.with(|o| {
            if let Some(o) = o.borrow_mut().as_mut() {
                o.colors.retain(|(x, _)| *x != h);
                o.colors.push((h, c));
            }
        });
        unsafe {
            let _ = SetWindowTextW(h, &HSTRING::from(hex(c)));
        }
    }
}

fn window_text(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(h, &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

fn apply() {
    let Some((controls, colors)) = OPEN.with(|o| o.borrow().as_ref().map(|o| (o.controls.clone(), o.colors.clone()))) else { return };
    with_app(|a| {
        for (h, f, _) in controls {
            let s = &mut a.cfg.settings;
            unsafe {
                match &f.kind {
                    Kind::Check => {
                        let on = SendMessageW(h, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1;
                        s.set_bool(&f.key, on);
                    }
                    Kind::Number => {
                        let t = window_text(h);
                        if let Ok(v) = t.trim().parse::<i64>() {
                            s.set_int(&f.key, v);
                        } else if let Ok(v) = t.trim().parse::<f64>() {
                            s.set_string(&f.key, &v.to_string());
                        }
                    }
                    Kind::Text => {
                        let t = window_text(h);
                        if t.is_empty() {
                            s.remove(&f.key);
                        } else {
                            s.set_string(&f.key, &t);
                        }
                    }
                    Kind::Hotkey => {
                        let v = SendMessageW(h, HKM_GETHOTKEY, WPARAM(0), LPARAM(0)).0 as u16;
                        match hotkey_to_qt(v) {
                            Some(k) => s.set_hotkeys(&f.key, &[k]),
                            None => s.set_string(&f.key, ""),
                        }
                    }
                    Kind::Color => {
                        if let Some((_, c)) = colors.iter().find(|(x, _)| *x == h) {
                            s.set_color(&f.key, *c);
                        }
                    }
                    Kind::ColorHex => {
                        if let Some((_, c)) = colors.iter().find(|(x, _)| *x == h) {
                            s.set_string(&f.key, &format!("#{:02x}{:02x}{:02x}{:02x}", c.a, c.r, c.g, c.b));
                        }
                    }
                    Kind::Choice(items) => {
                        let i = SendMessageW(h, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                        if let Some((v, _)) = usize::try_from(i).ok().and_then(|i| items.get(i)) {
                            s.set_string(&f.key, v);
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
    crate::win::corners::apply();
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            match id {
                ID_OK => {
                    apply();
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                ID_CANCEL => unsafe {
                    let _ = DestroyWindow(hwnd);
                },
                ID_DEFAULTS => restore_defaults(),
                ID_CONFIG => crate::win::commands::open_config(),
                _ => {
                    let ctl = HWND(lp.0 as *mut _);
                    let is_color = OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.colors.iter().any(|(x, _)| *x == ctl)));
                    if is_color && (wp.0 >> 16) as u32 == BN_CLICKED {
                        pick(ctl);
                    }
                }
            }
            LRESULT(0)
        }
        // Labels and check boxes on the white tab body.
        WM_CTLCOLORSTATIC => unsafe {
            let hdc = windows::Win32::Graphics::Gdi::HDC(wp.0 as *mut _);
            windows::Win32::Graphics::Gdi::SetBkMode(hdc, windows::Win32::Graphics::Gdi::TRANSPARENT);
            LRESULT(windows::Win32::Graphics::Gdi::GetSysColorBrush(windows::Win32::Graphics::Gdi::COLOR_WINDOW).0 as isize)
        },
        WM_NOTIFY => {
            let hdr = unsafe { &*(lp.0 as *const NMHDR) };
            if hdr.code == TCN_SELCHANGE {
                let page = unsafe { SendMessageW(hdr.hwndFrom, TCM_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
                show_page(page.max(0) as usize);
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
    OPEN.with(|o| o.borrow().as_ref().map(|o| o.hwnd))
}

/// Shows a tab (self-test).
pub fn test_show_page(page: usize) {
    show_page(page);
}

pub fn page_count() -> usize {
    pages(1.0).len()
}
