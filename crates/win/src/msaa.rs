//! UI element lookup with Microsoft Active Accessibility, the way the
//! reference does it: from the top-level window's `OBJID_WINDOW` object
//! (so title bar, menu bar and client area are levels too) the worker
//! follows `accHitTest` down to the deepest object at the point, collecting
//! each level's location (clipped to the window). Invisible objects end
//! the descent; a walk stops after 100 ms or 60 levels. Hung windows are
//! not asked (`SendMessageTimeout(WM_NULL)`, 60 ms).
//!
//! The walk runs on a worker thread (single-threaded apartment); only the
//! newest request is answered. A walk still running after 500 ms abandons
//! its worker (a fresh one takes the next request) and reports the window's
//! program as slow, so it can be handled without MSAA from then on.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sp_core::{Point, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, IDispatch};
use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
use windows::Win32::UI::WindowsAndMessaging::{IsHungAppWindow, IsWindow, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_NULL};
use windows::core::{Interface, VARIANT};

/// Receives the chain (screen coordinates, deepest first, without the window).
pub type Reply = Box<dyn FnOnce(Vec<Rect>) + Send>;

struct Request {
    hwnd: isize,
    p: Point,
    window: Rect,
    reply: Reply,
}

const OBJID_WINDOW: u32 = 0;
const CHILDID_SELF: i32 = 0;
const STATE_SYSTEM_INVISIBLE: i32 = 0x8000;
const VT_EMPTY: u16 = 0;
const VT_I4: u16 = 3;
const VT_DISPATCH: u16 = 9;
const WALK_BUDGET: Duration = Duration::from_millis(100);
const MAX_DEPTH: usize = 60;
/// A walk longer than this abandons its worker.
pub const WATCHDOG: Duration = Duration::from_millis(500);

struct Worker {
    tx: Sender<Request>,
    /// Start of the walk in progress (ms since `epoch`), 0 when idle.
    busy_since: Arc<AtomicU64>,
    /// Window of the walk in progress.
    busy_hwnd: Arc<AtomicU64>,
}

pub struct ElementFinder {
    worker: Mutex<Worker>,
    desktop: Option<isize>,
    epoch: Instant,
}

impl ElementFinder {
    pub fn new() -> Self {
        Self::start(None)
    }

    /// A worker attached to a desktop (self-tests on hidden desktops).
    pub fn on_desktop(desktop: isize) -> Self {
        Self::start(Some(desktop))
    }

    fn start(desktop: Option<isize>) -> Self {
        let epoch = Instant::now();
        Self { worker: Mutex::new(spawn(desktop, epoch)), desktop, epoch }
    }

    /// Looks up the elements at screen point `p` inside top-level window
    /// `hwnd` (whose rectangle is `window`). Returns the window of a walk
    /// that overran [`WATCHDOG`], if the worker had to be replaced.
    pub fn find(&self, hwnd: isize, p: Point, window: Rect, reply: Reply) -> Option<isize> {
        let mut w = self.worker.lock().unwrap_or_else(|e| e.into_inner());
        let since = w.busy_since.load(Ordering::Acquire);
        let now = self.epoch.elapsed().as_millis() as u64 + 1;
        let mut stuck = None;
        if since != 0 && now.saturating_sub(since) > WATCHDOG.as_millis() as u64 {
            // The worker is stuck in another program: leave it, start afresh.
            stuck = Some(w.busy_hwnd.load(Ordering::Acquire) as isize);
            *w = spawn(self.desktop, self.epoch);
        }
        let _ = w.tx.send(Request { hwnd, p, window, reply });
        stuck
    }
}

impl Default for ElementFinder {
    fn default() -> Self {
        Self::new()
    }
}

fn spawn(desktop: Option<isize>, epoch: Instant) -> Worker {
    let (tx, rx) = channel::<Request>();
    let busy_since = Arc::new(AtomicU64::new(0));
    let busy_hwnd = Arc::new(AtomicU64::new(0));
    let (since, hwnd) = (busy_since.clone(), busy_hwnd.clone());
    let _ = std::thread::Builder::new().name("sp-msaa".into()).spawn(move || {
        if let Some(d) = desktop {
            unsafe {
                let _ = windows::Win32::System::StationsAndDesktops::SetThreadDesktop(windows::Win32::System::StationsAndDesktops::HDESK(d as *mut _));
            }
        }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        worker(rx, since, hwnd, epoch)
    });
    Worker { tx, busy_since, busy_hwnd }
}

fn worker(rx: Receiver<Request>, since: Arc<AtomicU64>, busy_hwnd: Arc<AtomicU64>, epoch: Instant) {
    while let Ok(mut req) = rx.recv() {
        // Latest wins: older questions are answered with nothing.
        while let Ok(newer) = rx.try_recv() {
            (std::mem::replace(&mut req, newer).reply)(Vec::new());
        }
        busy_hwnd.store(req.hwnd as u64, Ordering::Release);
        since.store(epoch.elapsed().as_millis() as u64 + 1, Ordering::Release);
        let chain = chain_at(HWND(req.hwnd as *mut _), req.p, req.window);
        since.store(0, Ordering::Release);
        (req.reply)(chain);
    }
}

/// Whether a window does not answer messages (60 ms).
pub fn is_hung(hwnd: HWND) -> bool {
    unsafe {
        if IsHungAppWindow(hwnd).as_bool() {
            return true;
        }
        let mut result = 0usize;
        SendMessageTimeoutW(hwnd, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 60, Some(&mut result)).0 == 0
    }
}

fn location(acc: &IAccessible, child: i32, window: Rect) -> Option<Rect> {
    let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
    unsafe { acc.accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(child)).ok()? };
    if w <= 0 || h <= 0 {
        return None;
    }
    Rect::new(x, y, w, h).intersect(window)
}

fn invisible(acc: &IAccessible) -> bool {
    unsafe { acc.get_accState(&VARIANT::from(CHILDID_SELF)) }.ok().and_then(|v| i32::try_from(&v).ok()).is_some_and(|s| s & STATE_SYSTEM_INVISIBLE != 0)
}

/// The hit-test descent: locations along the path that contain `p`, deepest first.
pub fn chain_at(hwnd: HWND, p: Point, window: Rect) -> Vec<Rect> {
    let mut path: Vec<Rect> = Vec::new();
    unsafe {
        if !IsWindow(hwnd).as_bool() || is_hung(hwnd) {
            return path;
        }
        let mut raw: *mut core::ffi::c_void = std::ptr::null_mut();
        if AccessibleObjectFromWindow(hwnd, OBJID_WINDOW, &IAccessible::IID, &mut raw).is_err() || raw.is_null() {
            return path;
        }
        let mut acc = IAccessible::from_raw(raw);
        let started = Instant::now();
        let push = |r: Option<Rect>, path: &mut Vec<Rect>| {
            if let Some(r) = r.filter(|r| r.contains(p)) {
                if path.last() != Some(&r) {
                    path.push(r);
                }
            }
        };
        for depth in 0..MAX_DEPTH {
            push(location(&acc, CHILDID_SELF, window), &mut path);
            if invisible(&acc) || started.elapsed() > WALK_BUDGET || depth + 1 == MAX_DEPTH {
                break;
            }
            let Ok(hit) = acc.accHitTest(p.x, p.y) else { break };
            let raw = hit.as_raw();
            match raw.Anonymous.Anonymous.vt {
                VT_DISPATCH => {
                    let disp = raw.Anonymous.Anonymous.Anonymous.pdispVal;
                    let Some(next) = IDispatch::from_raw_borrowed(&disp).and_then(|d| d.cast::<IAccessible>().ok()) else { break };
                    // Some servers answer with themselves: no progress.
                    if next.as_raw() == acc.as_raw() {
                        break;
                    }
                    acc = next;
                }
                VT_I4 => {
                    let child = raw.Anonymous.Anonymous.Anonymous.lVal;
                    if child != CHILDID_SELF {
                        push(location(&acc, child, window), &mut path);
                    }
                    break;
                }
                VT_EMPTY => break,
                _ => break,
            }
        }
    }
    path.reverse();
    path
}
