//! Text entry for annotations: a native multi-line edit control (IME-safe)
//! in a small top-level host window owned by the snipping window or an
//! image window. A top-level host works over layered windows, which cannot
//! show child controls. Esc or leaving the box commits; one box at a time.

use std::cell::RefCell;

use sp_core::Rgba;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DeleteObject, FW_NORMAL, HBRUSH, HDC, HFONT,
    OUT_TT_PRECIS, SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// Called once with the text (`None` when cancelled).
pub type Done = Box<dyn FnOnce(Option<String>)>;

const EDIT_ID: usize = 1;
const EN_KILLFOCUS: u32 = 0x0200;

struct State {
    owner: HWND,
    host: HWND,
    edit: HWND,
    font: HFONT,
    brush: HBRUSH,
    color: Rgba,
    done: Done,
}

/// The EDIT class's own window procedure (the same for every edit control);
/// kept outside the state so the control's last messages still reach it.
static EDIT_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The open edit control (self-tests).
pub fn test_edit() -> Option<HWND> {
    STATE.with(|s| s.borrow().as_ref().map(|st| st.edit))
}

/// The window that opened the box, if one is open.
pub fn owner() -> Option<HWND> {
    STATE.with(|s| s.borrow().as_ref().map(|st| st.owner))
}

fn register_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(host_proc),
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpszClassName: w!("SnipasteReimplTextBox"),
            hCursor: LoadCursorW(None, IDC_IBEAM).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class);
    });
}

/// Opens the box with its top-left at screen point (`x`, `y`); a box still
/// open is committed first.
pub fn open(owner: HWND, x: i32, y: i32, font_px: f32, color: Rgba, done: Done) {
    finish(true);
    register_class();
    let px = font_px.round().max(6.0) as i32;
    let (w, h) = ((font_px * 12.0) as i32 + 8, ((font_px * 1.6) as i32 + 8) * 2);
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let Ok(host) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("SnipasteReimplTextBox"), None, WS_POPUP, x - 2, y - 2, w, h, owner, None, inst, None) else {
            return;
        };
        let Ok(edit) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            None,
            WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE((ES_MULTILINE | ES_AUTOHSCROLL | ES_AUTOVSCROLL) as u32),
            0,
            0,
            w,
            h,
            host,
            HMENU(EDIT_ID as *mut _),
            inst,
            None,
        ) else {
            let _ = DestroyWindow(host);
            return;
        };
        let font = CreateFontW(
            -px,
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
        SendMessageW(edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        let prev = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as usize as isize);
        EDIT_PROC.store(prev, std::sync::atomic::Ordering::Relaxed);
        let brush = CreateSolidBrush(COLORREF(0x00FF_FFFF));
        STATE.with(|s| *s.borrow_mut() = Some(State { owner, host, edit, font, brush, color, done }));
        let _ = ShowWindow(host, SW_SHOW);
        let _ = SetForegroundWindow(host);
        let _ = SetFocus(edit);
    }
}

/// Closes the open box: commits its text or cancels, then runs its callback.
pub fn finish(commit: bool) {
    // Taken first: destroying the edit sends EN_KILLFOCUS back here.
    let Some(st) = STATE.with(|s| s.borrow_mut().take()) else { return };
    let text = unsafe {
        let n = GetWindowTextLengthW(st.edit);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(st.edit, &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize]).replace("\r\n", "\n")
    };
    unsafe {
        let focused = GetForegroundWindow() == st.host;
        let _ = DestroyWindow(st.host);
        let _ = DeleteObject(st.font);
        let _ = DeleteObject(st.brush);
        // Give the keyboard back unless the user went elsewhere.
        if focused {
            let _ = SetForegroundWindow(st.owner);
            let _ = SetFocus(st.owner);
        }
    }
    (st.done)(commit.then_some(text));
}

/// Closes the open box without running its callback (its owner is going away).
pub fn discard() {
    if let Some(st) = STATE.with(|s| s.borrow_mut().take()) {
        unsafe {
            let _ = DestroyWindow(st.host);
            let _ = DeleteObject(st.font);
            let _ = DeleteObject(st.brush);
        }
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CTLCOLOREDIT => {
            let colors = STATE.with(|s| s.borrow().as_ref().map(|st| (st.color, st.brush)));
            match colors {
                Some((c, brush)) => unsafe {
                    let hdc = HDC(wp.0 as *mut _);
                    SetTextColor(hdc, COLORREF(u32::from(c.r) | u32::from(c.g) << 8 | u32::from(c.b) << 16));
                    SetBkColor(hdc, COLORREF(0x00FF_FFFF));
                    LRESULT(brush.0 as isize)
                },
                None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
            }
        }
        WM_COMMAND => {
            if (wp.0 & 0xFFFF) == EDIT_ID && ((wp.0 >> 16) & 0xFFFF) as u32 == EN_KILLFOCUS {
                finish(true);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_KEYDOWN && wp.0 == 0x1B {
        finish(true);
        return LRESULT(0);
    }
    let prev: WNDPROC = unsafe { std::mem::transmute(EDIT_PROC.load(std::sync::atomic::Ordering::Relaxed)) };
    unsafe { CallWindowProcW(prev, hwnd, msg, wp, lp) }
}
