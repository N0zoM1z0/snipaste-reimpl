//! A small diagnostic log next to the executable (`snipaste-reimpl.log`):
//! start-up, hotkey registration, pastes and their outcome, errors, and
//! panics (a panic inside a window procedure ends the process without a
//! trace otherwise). Kept under 1 MB (the previous file becomes `.old.log`).

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// The log file and the local-time formatter.
type Target = (PathBuf, fn() -> String);

static FILE: Mutex<Option<Target>> = Mutex::new(None);
const MAX: u64 = 1 << 20;

/// Starts logging into `dir` (`now` formats the local time) and installs
/// the panic hook.
pub fn init(dir: &std::path::Path, now: fn() -> String) {
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some((dir.join("snipaste-reimpl.log"), now));
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        write(&format!("PANIC at {at}: {msg}"));
        previous(info);
    }));
}

pub fn write(line: &str) {
    let Some((path, now)) = FILE.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else { return };
    let _ = writeln!(f, "[{}] {line}", now());
}

/// `log!("paste: {}", x)`
#[macro_export]
macro_rules! log {
    ($($t:tt)*) => {
        $crate::log::write(&format!($($t)*))
    };
}
