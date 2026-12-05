//! Windows side of the oracle: file preparation, the private window station,
//! process control and clipboard capture.

use std::ffi::c_void;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL, HWND, WAIT_OBJECT_0};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardFormatNameW, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS,
    GetProcessWindowStation, GetUserObjectInformationW, HDESK, HWINSTA, SetProcessWindowStation, UOI_NAME,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::{json_str, quote_arg, split_line};

const WINSTA_ALL_ACCESS: u32 = 0x37F;
const GENERIC_ALL: u32 = 0x1000_0000;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;

/// Files and folders of the reference install that the copy does not need:
/// user data, logs, and leftovers of an older 1.x install (Qt 5, OpenSSL 1.1).
fn skip(rel: &str) -> bool {
    let l = rel.to_ascii_lowercase();
    l.starts_with("history")
        || l.starts_with("crashes")
        || l.starts_with("splog")
        || l == "config.ini"
        || l.starts_with("qt5")
        || l.starts_with("audio")
        || l.starts_with("printsupport")
        || l.starts_with("libcrypto-1_1")
        || l.starts_with("libssl-1_1")
        || l == "msvcr120.dll"
}

/// The copy's settings: no first-run UI, no update checks, global hotkeys
/// off, and every default output folder inside the work directory (the
/// reference's default Quick Save folder is the user's Desktop).
fn config_text(work: &Path) -> String {
    let w = work.display().to_string().replace('\\', "/");
    format!(
        "[General]\nfirst_run=false\nlanguage=en\nauto_backup=false\nlast_save_folder={w}/out\n\n\
         [Update]\ncheck_on_start=false\n\n\
         [Hotkey]\nenable=false\n\n\
         [Output]\nquick_save_path={w}/out/quick/Snipaste_$yyyy-MM-dd_HH-mm-ss$.png\n\
         auto_save_path={w}/out/auto/Snipaste_$yyyy-MM-dd_HH-mm-ss$.png\n"
    )
}

fn write_config(work: &Path) -> Result<(), String> {
    for sub in ["out", "out/quick", "out/auto"] {
        fs::create_dir_all(work.join(sub)).map_err(|e| e.to_string())?;
    }
    fs::write(work.join("config.ini"), config_text(work)).map_err(|e| format!("config.ini: {e}"))
}

pub fn prepare(reference: &str, work: &str) -> Result<(), String> {
    let src = Path::new(reference);
    let app = Path::new(work).join("app");
    if !src.join("Snipaste.exe").is_file() {
        return Err(format!("{reference}\\Snipaste.exe not found"));
    }
    let mut files = 0usize;
    let mut bytes = 0u64;
    copy_tree(src, src, &app, &mut files, &mut bytes)?;
    write_config(Path::new(work))?;
    println!("{{\"prepared\":{},\"files\":{files},\"bytes\":{bytes}}}", json_str(&app.display().to_string()));
    Ok(())
}

fn copy_tree(root: &Path, dir: &Path, dst_root: &Path, files: &mut usize, bytes: &mut u64) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        if skip(&rel) {
            continue;
        }
        let dst = dst_root.join(&rel);
        if path.is_dir() {
            fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
            copy_tree(root, &path, dst_root, files, bytes)?;
        } else {
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            *bytes += fs::copy(&path, &dst).map_err(|e| format!("{rel}: {e}"))?;
            *files += 1;
        }
    }
    Ok(())
}

/// A private window station with one desktop. Dropping it closes both
/// handles; the system destroys them once the last process inside exits.
struct Station {
    winsta: HWINSTA,
    desk: HDESK,
    desktop_path: String,
}

impl Station {
    fn create() -> Result<Self, String> {
        unsafe {
            let original = GetProcessWindowStation().map_err(|e| format!("GetProcessWindowStation: {e}"))?;
            // A normal user may not create named window stations; an unnamed
            // one gets a generated name (as in Chromium's sandbox).
            let winsta = CreateWindowStationW(PCWSTR::null(), 0, WINSTA_ALL_ACCESS, None)
                .map_err(|e| format!("CreateWindowStationW: {e}"))?;
            let name = object_name(HANDLE(winsta.0))?;
            // CreateDesktopW creates the desktop in the caller's window station.
            SetProcessWindowStation(winsta).map_err(|e| format!("SetProcessWindowStation: {e}"))?;
            let desk = CreateDesktopW(&HSTRING::from("Default"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL, None);
            SetProcessWindowStation(original).map_err(|e| format!("SetProcessWindowStation (restore): {e}"))?;
            let desk = desk.map_err(|e| format!("CreateDesktopW: {e}"))?;
            Ok(Self { winsta, desk, desktop_path: format!("{name}\\Default") })
        }
    }
}

/// Name of a window station or desktop.
unsafe fn object_name(handle: HANDLE) -> Result<String, String> {
    let mut buf = [0u16; 256];
    let mut needed = 0u32;
    unsafe {
        GetUserObjectInformationW(handle, UOI_NAME, Some(buf.as_mut_ptr().cast()), (buf.len() * 2) as u32, Some(&mut needed))
            .map_err(|e| format!("GetUserObjectInformationW: {e}"))?;
    }
    let end = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    Ok(String::from_utf16_lossy(&buf[..end]))
}

impl Station {
    /// Runs `f` with this process attached to the private window station
    /// (for its clipboard), then switches back.
    fn with_station<T>(&self, f: impl FnOnce() -> T) -> Result<T, String> {
        unsafe {
            let original = GetProcessWindowStation().map_err(|e| e.to_string())?;
            SetProcessWindowStation(self.winsta).map_err(|e| format!("SetProcessWindowStation: {e}"))?;
            let r = f();
            SetProcessWindowStation(original).map_err(|e| format!("SetProcessWindowStation (restore): {e}"))?;
            Ok(r)
        }
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseDesktop(self.desk);
            let _ = CloseWindowStation(self.winsta);
        }
    }
}

struct Child {
    process: HANDLE,
}

impl Child {
    fn spawn(station: &Station, exe: &Path, args: &[String], cwd: &Path) -> Result<Self, String> {
        let mut cmd = quote_arg(&exe.display().to_string());
        for a in args {
            cmd.push(' ');
            cmd.push_str(&quote_arg(a));
        }
        let mut cmd_w: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
        let mut desk_w: Vec<u16> = station.desktop_path.encode_utf16().chain([0]).collect();
        let si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desk_w.as_mut_ptr()),
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                &HSTRING::from(exe.as_os_str()),
                PWSTR(cmd_w.as_mut_ptr()),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                &HSTRING::from(cwd.as_os_str()),
                &si,
                &mut pi,
            )
            .map_err(|e| format!("CreateProcessW {cmd}: {e}"))?;
            let _ = CloseHandle(pi.hThread);
        }
        Ok(Self { process: pi.hProcess })
    }

    /// Waits up to `timeout`; returns the exit code, or `None` if still running.
    fn wait(&self, timeout: Duration) -> Option<u32> {
        unsafe {
            if WaitForSingleObject(self.process, timeout.as_millis() as u32) != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0u32;
            GetExitCodeProcess(self.process, &mut code).ok()?;
            Some(code)
        }
    }

    fn kill(&self) {
        unsafe {
            let _ = TerminateProcess(self.process, 1);
            WaitForSingleObject(self.process, 5000);
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.process);
        }
    }
}

pub fn run_script(work: &str, script: &str) -> Result<(), String> {
    let work_dir = PathBuf::from(work);
    let app = work_dir.join("app");
    let exe = app.join("Snipaste.exe");
    if !exe.is_file() {
        return Err(format!("{} not found: run `prepare` first", exe.display()));
    }
    let text = fs::read_to_string(script).map_err(|e| format!("{script}: {e}"))?;
    write_config(&work_dir)?;
    let config = work_dir.join("config.ini");
    let station = Station::create()?;

    let t0 = Instant::now();
    let log = app.join("splog.txt");
    let log_start = fs::metadata(&log).map_or(0, |m| m.len());
    let primary = Child::spawn(&station, &exe, &[format!("--config={}", config.display())], &app)?;
    // Forward commands only once the copy is up: it logs "Launch time: N ms"
    // after its single-instance server listens.
    let launch_ms = loop {
        if let Some(code) = primary.wait(Duration::from_millis(100)) {
            return Err(format!("the reference copy exited during startup with code {code}"));
        }
        if let Some(ms) = log_value(&log, log_start, "Launch time: ") {
            break ms;
        }
        if t0.elapsed() > Duration::from_secs(60) {
            primary.kill();
            return Err("the reference copy did not finish starting within 60 s".to_string());
        }
    };
    println!("{{\"step\":\"start\",\"ms\":{},\"launch_ms\":{launch_ms}}}", t0.elapsed().as_millis());

    let mut result = Ok(());
    for (n, raw) in text.lines().enumerate() {
        let line = raw.split_once('#').map_or(raw, |(a, _)| a).trim().replace("$WORK", work);
        if line.is_empty() {
            continue;
        }
        let words = split_line(&line);
        let t = Instant::now();
        let outcome = match words[0].as_str() {
            "@sleep" => {
                let ms = words.get(1).and_then(|s| s.parse().ok()).unwrap_or(500);
                std::thread::sleep(Duration::from_millis(ms));
                Ok("slept".to_string())
            }
            "@wait-file" => wait_file(Path::new(&words[1]), words.get(2).and_then(|s| s.parse().ok()).unwrap_or(10_000)),
            "@clipboard" => station.with_station(|| save_clipboard(&words[1])).and_then(|r| r),
            "@set-html" => station.with_station(|| set_html(&words[1])).and_then(|r| r),
            _ => {
                let child = Child::spawn(&station, &exe, &words, &app)?;
                match child.wait(Duration::from_secs(30)) {
                    Some(code) => Ok(format!("exit {code}")),
                    None => {
                        child.kill();
                        Err("timed out after 30 s".to_string())
                    }
                }
            }
        };
        let ms = t.elapsed().as_millis();
        match &outcome {
            Ok(r) => println!("{{\"line\":{},\"step\":{},\"ms\":{ms},\"ok\":{}}}", n + 1, json_str(&line), json_str(r)),
            Err(e) => println!("{{\"line\":{},\"step\":{},\"ms\":{ms},\"error\":{}}}", n + 1, json_str(&line), json_str(e)),
        }
        let _ = std::io::stdout().flush();
        if let Err(e) = outcome {
            result = Err(format!("line {}: {e}", n + 1));
            break;
        }
    }

    // Ask the copy to quit; it may ignore the request, then end it.
    if let Ok(quit) = Child::spawn(&station, &exe, &["exit".to_string()], &app) {
        quit.wait(Duration::from_secs(10));
    }
    let stopped = primary.wait(Duration::from_secs(5)).is_some();
    if !stopped {
        primary.kill();
    }
    println!("{{\"step\":\"stop\",\"graceful\":{stopped}}}");
    result
}

/// The number after `marker` in the log text appended since `from`.
fn log_value(log: &Path, from: u64, marker: &str) -> Option<u64> {
    let data = fs::read(log).ok()?;
    let text = String::from_utf8_lossy(data.get(from as usize..)?);
    let rest = &text[text.find(marker)? + marker.len()..];
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

fn wait_file(path: &Path, timeout_ms: u64) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut last = None;
    loop {
        let size = fs::metadata(path).ok().map(|m| m.len());
        if size.is_some() && size == last {
            return Ok(format!("{} bytes", size.unwrap()));
        }
        last = size;
        if Instant::now() > deadline {
            return Err(format!("{} did not appear", path.display()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Saves every format of interest on the current window station's clipboard.
/// Puts a file's content on the private clipboard as "HTML Format" (the
/// file holds the CF_HTML text, header included) and as plain text.
fn set_html(path: &str) -> Result<String, String> {
    use windows::Win32::System::DataExchange::{EmptyClipboard, RegisterClipboardFormatW, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};
    let html = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let text: String = String::from_utf8_lossy(&html).chars().filter(|c| *c != '<').collect();
    let put = |format: u32, bytes: &[u8]| -> Result<(), String> {
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.to_string())?;
            let p = GlobalLock(h) as *mut u8;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(h);
            SetClipboardData(format, windows::Win32::Foundation::HANDLE(h.0)).map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    unsafe {
        OpenClipboard(HWND::default()).map_err(|e| format!("OpenClipboard: {e}"))?;
        let _ = EmptyClipboard();
        let mut h = html.clone();
        h.push(0);
        let r = put(RegisterClipboardFormatW(windows::core::w!("HTML Format")), &h).and_then(|_| {
            let mut units: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            units.extend_from_slice(&[0, 0]);
            put(CF_UNICODETEXT, &units)
        });
        let _ = CloseClipboard();
        r?;
    }
    Ok(format!("html {} bytes", html.len()))
}

fn save_clipboard(prefix: &str) -> Result<String, String> {
    let mut saved = Vec::new();
    unsafe {
        OpenClipboard(HWND::default()).map_err(|e| format!("OpenClipboard: {e}"))?;
        let mut format = 0;
        loop {
            format = EnumClipboardFormats(format);
            if format == 0 {
                break;
            }
            let mut name = [0u16; 128];
            let len = GetClipboardFormatNameW(format, &mut name);
            let name = String::from_utf16_lossy(&name[..len.max(0) as usize]);
            let ext = match (format, name.as_str()) {
                (CF_UNICODETEXT, _) => "txt",
                (CF_DIB, _) => "bmp",
                (_, "HTML Format") => "html",
                (_, "PNG") => "png",
                _ => {
                    saved.push(if name.is_empty() { format!("#{format}") } else { name });
                    continue;
                }
            };
            let Ok(handle) = GetClipboardData(format) else { continue };
            let Some(data) = global_bytes(handle) else { continue };
            let bytes = match format {
                CF_UNICODETEXT => {
                    let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                    String::from_utf16_lossy(&units[..end]).into_bytes()
                }
                CF_DIB => dib_to_bmp(&data),
                _ => data,
            };
            let path = format!("{prefix}.{ext}");
            fs::write(&path, &bytes).map_err(|e| format!("{path}: {e}"))?;
            saved.push(format!("{ext} {} bytes", bytes.len()));
        }
        let _ = CloseClipboard();
    }
    Ok(if saved.is_empty() { "empty".to_string() } else { saved.join(", ") })
}

unsafe fn global_bytes(handle: HANDLE) -> Option<Vec<u8>> {
    let mem = HGLOBAL(handle.0 as *mut c_void);
    unsafe {
        let ptr = GlobalLock(mem) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(ptr, GlobalSize(mem)).to_vec();
        let _ = GlobalUnlock(mem);
        Some(data)
    }
}

/// Prepends a BITMAPFILEHEADER to a packed DIB.
fn dib_to_bmp(dib: &[u8]) -> Vec<u8> {
    let header_size = u32::from_le_bytes(dib[0..4].try_into().unwrap());
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().unwrap());
    let compression = u32::from_le_bytes(dib[16..20].try_into().unwrap());
    let colors_used = u32::from_le_bytes(dib[32..36].try_into().unwrap());
    let masks = if compression == 3 && header_size == 40 { 12 } else { 0 };
    let entries = if bit_count <= 8 && colors_used == 0 { 1u32 << bit_count } else { colors_used };
    let palette = entries * 4;
    let offset = 14 + header_size + masks + palette;
    let mut out = Vec::with_capacity(dib.len() + 14);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((dib.len() + 14) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(dib);
    out
}
