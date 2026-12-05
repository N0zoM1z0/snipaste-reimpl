//! Small modal dialogs: a text prompt (with an optional check box) and
//! message boxes.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateFontW, DeleteObject, HFONT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const ID_EDIT: usize = 10;
const ID_CHECK: usize = 11;
const IDOK_: usize = 1;
const IDCANCEL_: usize = 2;

#[derive(Default)]
struct Prompt {
    done: bool,
    result: Option<(String, bool)>,
}

thread_local! {
    static PROMPT: RefCell<Prompt> = RefCell::new(Prompt::default());
}

/// Asks for a line of text. `check` adds a check box (label, initial state).
/// Returns the text and the check box state, or `None` when cancelled.
pub fn prompt(title: &str, label: &str, initial: &str, check: Option<(&str, bool)>) -> Option<(String, bool)> {
    static CLASS: std::sync::Once = std::sync::Once::new();
    let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    CLASS.call_once(|| unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(prompt_proc),
            hInstance: inst.into(),
            lpszClassName: w!("SnipasteReimplPrompt"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((15 + 1) as *mut _), // COLOR_BTNFACE + 1
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::win::icon::resource_icon(),
            ..Default::default()
        };
        RegisterClassW(&class);
    });
    PROMPT.with(|p| *p.borrow_mut() = Prompt::default());
    unsafe {
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_DLGMODALFRAME, w!("SnipasteReimplPrompt"), &HSTRING::from(title), style, 0, 0, 100, 100, None, None, inst, None) else {
            return None;
        };
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let s = |v: i32| (v as f32 * scale).round() as i32;
        let font = ui_font(scale);
        let mk = |class: PCWSTR, text: &str, st: WINDOW_STYLE, ex: WINDOW_EX_STYLE, x: i32, y: i32, cw: i32, ch: i32, id: usize| -> HWND {
            let h = CreateWindowExW(ex, class, &HSTRING::from(text), WS_CHILD | WS_VISIBLE | st, x, y, cw, ch, hwnd, HMENU(id as *mut _), inst, None).unwrap_or_default();
            SendMessageW(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            h
        };
        let width = s(320);
        let mut y = s(12);
        mk(w!("STATIC"), label, WINDOW_STYLE(0), WINDOW_EX_STYLE(0), s(12), y, width - s(24), s(18), 0);
        y += s(22);
        let edit = mk(w!("EDIT"), initial, WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32), WS_EX_CLIENTEDGE, s(12), y, width - s(24), s(24), ID_EDIT);
        y += s(32);
        if let Some((text, on)) = check {
            let cb = mk(w!("BUTTON"), text, WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32), WINDOW_EX_STYLE(0), s(12), y, width - s(24), s(20), ID_CHECK);
            SendMessageW(cb, BM_SETCHECK, WPARAM(usize::from(on)), LPARAM(0));
            y += s(28);
        }
        let (bw, bh) = (s(80), s(26));
        mk(w!("BUTTON"), "OK", WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), WINDOW_EX_STYLE(0), width - s(12) - 2 * bw - s(8), y, bw, bh, IDOK_);
        mk(w!("BUTTON"), "Cancel", WS_TABSTOP, WINDOW_EX_STYLE(0), width - s(12) - bw, y, bw, bh, IDCANCEL_);
        y += bh + s(12);
        // Size the frame around the client area and centre it on the cursor's monitor.
        let mut r = windows::Win32::Foundation::RECT { left: 0, top: 0, right: width, bottom: y };
        let _ = AdjustWindowRectEx(&mut r, style, false, WS_EX_DLGMODALFRAME);
        let mut c = windows::Win32::Foundation::POINT::default();
        let _ = GetCursorPos(&mut c);
        let (area, _) = sp_win::screen::work_area_at(sp_core::Point::new(c.x, c.y));
        let (fw, fh) = (r.right - r.left, r.bottom - r.top);
        let _ = SetWindowPos(hwnd, None, area.x + (area.width - fw) / 2, area.y + (area.height - fh) / 3, fw, fh, SWP_NOZORDER);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(edit);
        SendMessageW(edit, windows::Win32::UI::Controls::EM_SETSEL, WPARAM(0), LPARAM(-1));
        // Modal loop: Tab, Enter and Esc through IsDialogMessage.
        let mut m = MSG::default();
        while !PROMPT.with(|p| p.borrow().done) {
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
        let _ = DeleteObject(font);
    }
    PROMPT.with(|p| p.borrow_mut().result.take())
}

unsafe extern "system" fn prompt_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            if id == IDOK_ || id == IDCANCEL_ {
                let result = (id == IDOK_).then(|| unsafe {
                    let edit = GetDlgItem(hwnd, ID_EDIT as i32).unwrap_or_default();
                    let n = GetWindowTextLengthW(edit);
                    let mut buf = vec![0u16; n as usize + 1];
                    let got = GetWindowTextW(edit, &mut buf);
                    let checked = GetDlgItem(hwnd, ID_CHECK as i32).map(|cb| SendMessageW(cb, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1).unwrap_or(false);
                    (String::from_utf16_lossy(&buf[..got.max(0) as usize]), checked)
                });
                PROMPT.with(|p| {
                    let mut p = p.borrow_mut();
                    p.result = result;
                    p.done = true;
                });
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            PROMPT.with(|p| p.borrow_mut().done = true);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// The UI font at a display scale.
pub fn ui_font(scale: f32) -> HFONT {
    unsafe { CreateFontW(-(12.0 * scale).round() as i32, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, w!("Microsoft YaHei UI")) }
}

/// A Yes/No question.
pub fn confirm(owner: HWND, title: &str, text: &str) -> bool {
    unsafe { MessageBoxW(owner, &HSTRING::from(text), &HSTRING::from(title), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND) == IDYES }
}

/// An information or error message.
pub fn message(owner: HWND, title: &str, text: &str, error: bool) {
    let icon = if error { MB_ICONWARNING } else { MB_ICONINFORMATION };
    unsafe {
        MessageBoxW(owner, &HSTRING::from(text), &HSTRING::from(title), MB_OK | icon | MB_TOPMOST | MB_SETFOREGROUND);
    }
}

/// The system color dialog; `None` when cancelled.
pub fn pick_color(owner: HWND, start: sp_core::Rgba) -> Option<sp_core::Rgba> {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
    thread_local! {
        static CUSTOM: std::cell::RefCell<[COLORREF; 16]> = const { std::cell::RefCell::new([COLORREF(0x00FF_FFFF); 16]) };
    }
    CUSTOM.with(|custom| {
        let mut custom = custom.borrow_mut();
        let mut cc = CHOOSECOLORW {
            lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: owner,
            rgbResult: COLORREF(u32::from(start.r) | u32::from(start.g) << 8 | u32::from(start.b) << 16),
            lpCustColors: custom.as_mut_ptr(),
            Flags: CC_RGBINIT | CC_FULLOPEN,
            ..Default::default()
        };
        unsafe { ChooseColorW(&mut cc) }.as_bool().then(|| {
            let v = cc.rgbResult.0;
            sp_core::Rgba::rgb((v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8)
        })
    })
}
