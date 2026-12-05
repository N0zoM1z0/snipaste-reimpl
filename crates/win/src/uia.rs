//! UI element lookup with UI Automation (MSAA providers are bridged by
//! UIA), on a worker thread: callers never block on other processes.
//!
//! For a point inside a known top-level window, the worker descends from
//! the window's root element: per level one cross-process call fetches all
//! children with their rectangles (a cache request), and the smallest
//! visible child containing the point is followed. The result is the chain
//! of element rectangles, deepest first, without the window itself.
//! Hit-testing from the point (`ElementFromPoint`) is not used: the
//! snipping window covers the screen.

use std::sync::mpsc::{Receiver, Sender, channel};

use sp_core::Rect;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement, TreeScope_Children,
    UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId,
};
use windows::core::Interface;

/// Receives the chain (screen coordinates, deepest first).
pub type Reply = Box<dyn FnOnce(Vec<Rect>) + Send>;

struct Request {
    hwnd: isize,
    x: i32,
    y: i32,
    reply: Reply,
}

/// The worker; dropping it ends the thread.
pub struct ElementFinder {
    tx: Sender<Request>,
}

const MAX_DEPTH: usize = 40;
/// Per-level child limit (huge lists: the item under the point is usually found earlier).
const MAX_CHILDREN: i32 = 2000;

impl ElementFinder {
    pub fn new() -> Self {
        Self::start(None)
    }

    /// A worker attached to a desktop (self-tests on hidden desktops).
    pub fn on_desktop(desktop: isize) -> Self {
        Self::start(Some(desktop))
    }

    fn start(desktop: Option<isize>) -> Self {
        let (tx, rx) = channel::<Request>();
        let _ = std::thread::Builder::new().name("sp-uia".into()).spawn(move || {
            if let Some(d) = desktop {
                unsafe {
                    let _ = windows::Win32::System::StationsAndDesktops::SetThreadDesktop(windows::Win32::System::StationsAndDesktops::HDESK(d as *mut _));
                }
            }
            worker(rx)
        });
        Self { tx }
    }

    /// Looks up the elements at a screen point inside top-level window
    /// `hwnd`; only the newest pending request is answered (older replies get
    /// an empty chain).
    pub fn find(&self, hwnd: isize, x: i32, y: i32, reply: Reply) {
        let _ = self.tx.send(Request { hwnd, x, y, reply });
    }
}

impl Default for ElementFinder {
    fn default() -> Self {
        Self::new()
    }
}

struct Session {
    uia: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    view: IUIAutomationCondition,
}

fn session() -> windows::core::Result<Session> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))?;
        if let Ok(u2) = uia.cast::<IUIAutomation2>() {
            // A hung application must not hold the worker for long.
            let _ = u2.SetConnectionTimeout(800);
            let _ = u2.SetTransactionTimeout(800);
        }
        let cache = uia.CreateCacheRequest()?;
        cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
        cache.AddProperty(UIA_IsOffscreenPropertyId)?;
        let view = uia.ControlViewCondition()?;
        cache.SetTreeFilter(&view)?;
        Ok(Session { uia, cache, view })
    }
}

fn worker(rx: Receiver<Request>) {
    let s = session();
    while let Ok(mut req) = rx.recv() {
        // Latest wins: older questions are answered with nothing.
        while let Ok(newer) = rx.try_recv() {
            (std::mem::replace(&mut req, newer).reply)(Vec::new());
        }
        let chain = match &s {
            Ok(s) => chain_at(s, HWND(req.hwnd as *mut _), req.x, req.y).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        (req.reply)(chain);
    }
}

fn to_rect(r: RECT) -> Option<Rect> {
    (r.right > r.left && r.bottom > r.top).then(|| Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top))
}

fn chain_at(s: &Session, hwnd: HWND, x: i32, y: i32) -> windows::core::Result<Vec<Rect>> {
    let p = sp_core::Point::new(x, y);
    let mut chain = Vec::new();
    unsafe {
        let mut cur: IUIAutomationElement = s.uia.ElementFromHandleBuildCache(hwnd, &s.cache)?;
        let mut bounds = cur.CachedBoundingRectangle().ok().and_then(to_rect);
        for _ in 0..MAX_DEPTH {
            let Ok(kids) = cur.FindAllBuildCache(TreeScope_Children, &s.view, &s.cache) else { break };
            let n = kids.Length().unwrap_or(0).min(MAX_CHILDREN);
            let mut best: Option<(i64, Rect, IUIAutomationElement)> = None;
            for i in 0..n {
                let Ok(e) = kids.GetElement(i) else { continue };
                if e.CachedIsOffscreen().map(|b| b.as_bool()).unwrap_or(false) {
                    continue;
                }
                let Some(r) = e.CachedBoundingRectangle().ok().and_then(to_rect) else { continue };
                // Children reported outside their parent are clipped to it.
                let r = match bounds {
                    Some(b) => match r.intersect(b) {
                        Some(r) => r,
                        None => continue,
                    },
                    None => r,
                };
                if !r.contains(p) {
                    continue;
                }
                let area = i64::from(r.width) * i64::from(r.height);
                if best.as_ref().is_none_or(|(a, _, _)| area < *a) {
                    best = Some((area, r, e));
                }
            }
            let Some((_, r, e)) = best else { break };
            if chain.last() != Some(&r) {
                chain.push(r);
            }
            bounds = Some(r);
            cur = e;
        }
    }
    chain.reverse();
    Ok(chain)
}
