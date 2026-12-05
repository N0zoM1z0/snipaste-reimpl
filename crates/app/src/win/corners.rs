//! Hot corners ("super snip"): resting the cursor in a corner of a screen
//! for `Snip/hot_corner_trigger_delay` ms runs the super-snip action
//! (`Snip/super_snip_action`, ours; a command line, `snip` by default).
//! Options: corner size (`Snip/hot_corner_size`), a modifier that must be
//! held (`Hotkey/mod_key_for_super_snip`: none, ctrl, shift, alt), programs
//! where corners do nothing (`Snip/hot_corner_black_list`). The cursor is
//! polled (`Snip/hot_corner_timer_interval`, 100 ms) only while corners are
//! on (`Snip/enable_hot_corner`, off by default).

use std::cell::RefCell;
use std::time::Instant;

use sp_core::{Point, Rect};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, KillTimer, SetTimer};

use crate::win::app::{exe_list, with_app};
use crate::win::keys;

const TIMER: usize = 9;

#[derive(Default)]
struct State {
    /// Monitor rectangles, refreshed every few seconds.
    monitors: Vec<Rect>,
    monitors_at: Option<Instant>,
    /// The corner the cursor is in, since when, and whether it fired.
    corner: Option<(usize, u8)>,
    since: Option<Instant>,
    fired: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Which corner of which monitor `p` is in (within `size` pixels).
pub fn corner_at(p: Point, monitors: &[Rect], size: i32) -> Option<(usize, u8)> {
    monitors.iter().enumerate().find_map(|(i, m)| {
        if !m.contains(p) {
            return None;
        }
        let left = p.x < m.x + size;
        let right = p.x >= m.right() - size;
        let top = p.y < m.y + size;
        let bottom = p.y >= m.bottom() - size;
        match (left, right, top, bottom) {
            (true, _, true, _) => Some((i, 0)),
            (_, true, true, _) => Some((i, 1)),
            (_, true, _, true) => Some((i, 2)),
            (true, _, _, true) => Some((i, 3)),
            _ => None,
        }
    })
}

/// Starts or stops polling to match the settings.
pub fn apply() {
    let Some((msg, on, interval)) = with_app(|a| {
        let s = &a.cfg.settings;
        (a.msg, s.bool("Snip/enable_hot_corner", false), s.int("Snip/hot_corner_timer_interval", 100).clamp(30, 1000) as u32)
    }) else {
        return;
    };
    unsafe {
        if on {
            SetTimer(msg, TIMER, interval, Some(tick));
        } else {
            let _ = KillTimer(msg, TIMER);
        }
    }
    STATE.with(|s| *s.borrow_mut() = State::default());
}

/// `enable-hot-corners`, `disable-hot-corners`, `toggle-hot-corners`.
pub fn set(on: Option<bool>) {
    with_app(|a| {
        let now = a.cfg.settings.bool("Snip/enable_hot_corner", false);
        a.cfg.settings.set_bool("Snip/enable_hot_corner", on.unwrap_or(!now));
        let _ = a.cfg.settings.save();
    });
    apply();
}

unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return;
    }
    let p = Point::new(p.x, p.y);
    let Some((size, delay, modifier, snipping)) = with_app(|a| {
        let s = &a.cfg.settings;
        (s.int("Snip/hot_corner_size", 2).clamp(1, 100) as i32, s.int("Snip/hot_corner_trigger_delay", 300).clamp(0, 5000) as u128, s.string("Hotkey/mod_key_for_super_snip", "none"), a.snip.is_some())
    }) else {
        return;
    };
    let fire = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.monitors_at.is_none_or(|t| t.elapsed().as_secs() >= 3) {
            s.monitors = sp_win::screen::monitor_areas().into_iter().map(|(m, _)| m).collect();
            s.monitors_at = Some(Instant::now());
        }
        let c = if snipping { None } else { corner_at(p, &s.monitors, size) };
        if c != s.corner {
            s.corner = c;
            s.since = Some(Instant::now());
            s.fired = false;
            return false;
        }
        if c.is_none() || s.fired || s.since.is_some_and(|t| t.elapsed().as_millis() < delay) {
            return false;
        }
        let held = match modifier.trim().to_ascii_lowercase().as_str() {
            "ctrl" => keys::down(0x11),
            "shift" => keys::down(0x10),
            "alt" => keys::down(0x12),
            _ => true,
        };
        if held {
            s.fired = true;
        }
        held
    });
    if !fire {
        return;
    }
    let (blacklist, action) =
        with_app(|a| (exe_list(&a.cfg.settings, "Snip/hot_corner_black_list"), a.cfg.settings.string("Snip/super_snip_action", "snip"))).unwrap_or_default();
    if !blacklist.is_empty() && blacklist.contains(&sp_win::screen::foreground_exe()) {
        return;
    }
    crate::log!("hot corner: {action}");
    crate::win::app::run_line(&action);
}
