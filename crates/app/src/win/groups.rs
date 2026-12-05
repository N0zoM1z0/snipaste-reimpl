//! Image groups on Windows. The current group's windows are on screen; the
//! other groups are records on disk (`history/groups/<id>.sprec`, see
//! `sp_pin::session`) listed in an index (`history/groups.sprec`,
//! `sp_pin::groups`). Switching saves the current group, closes its windows
//! and opens the target's, so idle groups cost no memory.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use sp_pin::groups::{Group, Groups};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::win::app::with_app;
use crate::win::{dialogs, pins};

thread_local! {
    static GROUPS: RefCell<Option<Groups>> = const { RefCell::new(None) };
    /// Self-tests keep their records here instead of the history folder.
    static TEST_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static MANAGER: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

fn with_groups<R>(f: impl FnOnce(&mut Groups) -> R) -> Option<R> {
    GROUPS.with(|g| g.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn seed() -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    t.as_nanos() as u64 ^ u64::from(std::process::id()) << 32
}

/// Where the index and the records live.
fn storage() -> Option<PathBuf> {
    if let Some(d) = TEST_DIR.with(|d| d.borrow().clone()) {
        return Some(d);
    }
    with_app(|a| if a.test_mode { None } else { Some(a.cfg.history_dir()) }).flatten()
}

fn index_path() -> Option<PathBuf> {
    storage().map(|d| d.join("groups.sprec"))
}

fn record_path(id: &str) -> Option<PathBuf> {
    storage().map(|d| d.join("groups").join(format!("{id}.sprec")))
}

/// The current group's record (pins are saved there as they change).
pub fn current_record_path() -> Option<PathBuf> {
    let id = with_groups(|g| g.current().id.clone())?;
    record_path(&id)
}

// ---- ordered record writes ----

static SEQ: AtomicU64 = AtomicU64::new(1);
static WRITTEN: Mutex<Vec<(PathBuf, u64)>> = Mutex::new(Vec::new());

/// A ticket for [`write_record`]; take it when the content is captured.
pub fn next_seq() -> u64 {
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Writes a record atomically unless a newer capture was already written
/// (background saves may finish out of order).
pub fn write_record(path: &Path, data: &[u8], seq: u64) {
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    match written.iter_mut().find(|(p, _)| p == path) {
        Some((_, s)) if *s >= seq => return,
        Some((_, s)) => *s = seq,
        None => written.push((path.to_path_buf(), seq)),
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, data).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn read_record(id: &str) -> Vec<u8> {
    let Some(path) = record_path(id) else { return Vec::new() };
    let _guard = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::read(path).unwrap_or_default()
}

fn delete_record(id: &str) {
    if let Some(path) = record_path(id) {
        // Newer than any pending background save of this group.
        write_record(&path, &[], next_seq());
        let _ = std::fs::remove_file(path);
    }
}

fn save_index() {
    let (Some(path), Some(data)) = (index_path(), with_groups(|g| g.encode())) else { return };
    write_record(&path, &data, next_seq());
}

/// Writes the current group's record now.
pub fn flush() {
    save_current_now();
}

/// Saves the current group's windows now (before they are closed).
fn save_current_now() {
    if let Some(path) = current_record_path() {
        let data = pins::encode_shown();
        write_record(&path, &data, next_seq());
    }
}

fn count_in(g: &Group, current: bool) -> usize {
    if current {
        return pins::shown_count();
    }
    let data = read_record(&g.id);
    sp_pin::session::count(&data).unwrap_or(0) as usize
}

// ---- startup ----

/// Loads the groups (moving an older single-session record into "Default")
/// and opens the current group's windows when `auto_backup` is on.
pub fn init() {
    let restore = with_app(|a| a.cfg.settings.bool("auto_backup", true)).unwrap_or(true);
    let loaded = index_path().and_then(|p| std::fs::read(p).ok()).and_then(|d| Groups::decode(&d, seed()));
    let fresh = loaded.is_none();
    GROUPS.with(|g| *g.borrow_mut() = Some(loaded.unwrap_or_else(|| Groups::new(seed()))));
    if fresh {
        if let (Some(dir), Some(cur)) = (storage(), current_record_path()) {
            let legacy = dir.join("pins.sprec");
            if legacy.exists() && !cur.exists() {
                if let Some(d) = cur.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let _ = std::fs::rename(&legacy, &cur);
            }
        }
        save_index();
    }
    remove_stray_records();
    if restore {
        let id = with_groups(|g| g.current().id.clone()).unwrap_or_default();
        pins::open_all(sp_pin::session::decode(&read_record(&id)), false);
    }
}

/// Deletes records of groups no longer in the index.
fn remove_stray_records() {
    let (Some(dir), Some(ids)) = (storage(), with_groups(|g| g.list().iter().map(|g| g.id.clone()).collect::<Vec<_>>())) else { return };
    let Ok(entries) = std::fs::read_dir(dir.join("groups")) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        if p.extension().is_some_and(|x| x == "sprec" || x == "tmp") && !ids.contains(&stem) {
            let _ = std::fs::remove_file(p);
        }
    }
}

// ---- operations ----

fn owner() -> HWND {
    with_app(|a| a.msg).unwrap_or_default()
}

pub fn list() -> Vec<(Group, bool)> {
    with_groups(|g| {
        let cur = g.current_index();
        g.list().iter().enumerate().map(|(i, x)| (x.clone(), i == cur)).collect()
    })
    .unwrap_or_default()
}

/// Shows group `i` instead of the current one.
pub fn switch_to(i: usize) {
    let changed = with_groups(|g| i < g.list().len() && i != g.current_index()).unwrap_or(false);
    if !changed {
        return;
    }
    save_current_now();
    pins::take_all();
    with_groups(|g| g.switch(i));
    save_index();
    let id = with_groups(|g| g.current().id.clone()).unwrap_or_default();
    let flash = with_app(|a| a.cfg.settings.bool("Paste2/flash_after_switch", true)).unwrap_or(true);
    pins::open_all(sp_pin::session::decode(&read_record(&id)), flash);
    refresh_manager();
}

pub fn switch_next() {
    if let Some(i) = with_groups(|g| g.next_index()) {
        switch_to(i);
    }
}

pub fn switch_prev() {
    if let Some(Some(i)) = with_groups(|g| g.previous_index()) {
        switch_to(i);
    }
}

/// `switch-group [NAME]`: the first group with that name, or the next one.
pub fn switch_named(name: Option<String>) {
    match name {
        Some(n) => {
            if let Some(Some(i)) = with_groups(|g| g.find(n.trim())) {
                switch_to(i);
            }
        }
        None => switch_next(),
    }
}

/// Creates a group; without a name, asks for one (and whether to switch).
pub fn create(name: Option<String>, activate: bool) -> Option<usize> {
    let (name, activate) = match name {
        Some(n) => (n, activate),
        None => {
            let suggestion = with_groups(|g| g.suggest_name()).unwrap_or_default();
            dialogs::prompt("Create New Group", "Group name:", &suggestion, Some(("Activate after creation", true)))?
        }
    };
    match with_groups(|g| g.create(&name))? {
        Ok(i) => {
            save_index();
            if activate {
                switch_to(i);
            }
            refresh_manager();
            Some(i)
        }
        Err(e) => {
            dialogs::message(owner(), "Image groups", &e.to_string(), true);
            None
        }
    }
}

pub fn rename(i: usize) {
    let Some(old) = with_groups(|g| g.list().get(i).map(|x| x.name.clone())).flatten() else { return };
    let Some((name, _)) = dialogs::prompt("Rename", "New group name:", &old, None) else { return };
    match with_groups(|g| g.rename(i, &name)) {
        Some(Ok(())) => {
            save_index();
            refresh_manager();
        }
        Some(Err(e)) => dialogs::message(owner(), "Image groups", &e.to_string(), true),
        None => {}
    }
}

/// Closes (deletes) group `i` and its windows, after asking.
pub fn close_group(i: usize, ask: bool) {
    let Some((g, is_current, last)) = with_groups(|x| x.list().get(i).map(|g| (g.clone(), i == x.current_index(), x.list().len() == 1))).flatten() else { return };
    if ask && !dialogs::confirm(owner(), "Image groups", &format!("Are you sure you want to close the image group \"{}\"?\nThis action cannot be undone.", g.name)) {
        return;
    }
    if last {
        // The only group stays; it is emptied instead.
        pins::take_all();
        delete_record(&g.id);
        refresh_manager();
        return;
    }
    if is_current {
        pins::take_all();
    }
    with_groups(|x| x.remove(i));
    delete_record(&g.id);
    save_index();
    if is_current {
        let id = with_groups(|x| x.current().id.clone()).unwrap_or_default();
        pins::open_all(sp_pin::session::decode(&read_record(&id)), false);
    }
    refresh_manager();
}

/// Removes every group without windows (the current one stays).
pub fn remove_empty() {
    let empty: Vec<String> = list().into_iter().filter(|(g, cur)| !cur && count_in(g, false) == 0).map(|(g, _)| g.id).collect();
    for id in &empty {
        if let Some(Some(i)) = with_groups(|x| x.list().iter().position(|g| &g.id == id)) {
            with_groups(|x| x.remove(i));
            delete_record(id);
        }
    }
    save_index();
    refresh_manager();
}

/// Closes the current group's windows (recoverable with paste).
pub fn empty_current() {
    pins::close_all();
    refresh_manager();
}

/// Moves a window to group `target`, or to a new group (asking its name).
pub fn move_pin(hwnd: HWND, target: Option<usize>) {
    let target = match target {
        Some(t) => t,
        None => {
            let Some(i) = create(None, false) else { return };
            i
        }
    };
    let Some(Some(g)) = with_groups(|x| (target != x.current_index()).then(|| x.list().get(target).cloned()).flatten()) else { return };
    let Some(pin) = pins::remove(hwnd) else { return };
    let mut pins_there = sp_pin::session::decode(&read_record(&g.id));
    pins_there.push(pin);
    if let Some(path) = record_path(&g.id) {
        write_record(&path, &sp_pin::session::encode(pins_there.iter()), next_seq());
    }
    refresh_manager();
}

// ---- export / import ----

/// Writes groups (by index) into a ZIP archive.
pub fn export(indices: &[usize], path: &Path) -> std::io::Result<()> {
    save_current_now();
    let mut sub = Groups::new(seed());
    let mut zip = sp_formats::zip::ZipWriter::new();
    let all = list();
    let mut first = true;
    for &i in indices {
        let Some((g, _)) = all.get(i) else { continue };
        let j = if first {
            first = false;
            sub.rename(0, &g.name).ok();
            0
        } else {
            match sub.create(&g.name) {
                Ok(j) => j,
                Err(_) => continue,
            }
        };
        let id = sub.list()[j].id.clone();
        zip.add(&format!("groups/{id}.sprec"), &read_record(&g.id));
    }
    zip.add("groups.sprec", &sub.encode());
    std::fs::write(path, zip.finish())
}

/// Adds the groups of an archive (names made unique). Returns the index of
/// the first imported group.
/// Adds a group with a unique name made from `name` and its windows'
/// record; returns its index.
pub fn add_group(name: &str, record: &[u8]) -> Option<usize> {
    let unique = (1..).map(|k| if k == 1 { name.to_string() } else { format!("{name} ({k})") }).find(|n| with_groups(|x| x.find(n).is_none()).unwrap_or(true))?;
    let Some(Ok(i)) = with_groups(|x| x.create(&unique)) else { return None };
    let id = with_groups(|x| x.list()[i].id.clone()).unwrap_or_default();
    if let Some(p) = record_path(&id) {
        write_record(&p, record, next_seq());
    }
    save_index();
    refresh_manager();
    Some(i)
}

pub fn import(path: &Path) -> Result<usize, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let entries = sp_formats::zip::read(&data).map_err(|e| e.to_string())?;
    let index = entries.iter().find(|(n, _)| n == "groups.sprec").ok_or("Fail to import group.")?;
    let sub = Groups::decode(&index.1, seed()).ok_or("Fail to import group.")?;
    let mut first = None;
    for g in sub.list() {
        let record = entries.iter().find(|(n, _)| *n == format!("groups/{}.sprec", g.id)).map(|(_, d)| d.clone()).unwrap_or_default();
        if let Some(i) = add_group(&g.name, &record) {
            first.get_or_insert(i);
        }
    }
    first.ok_or_else(|| "Fail to import group.".into())
}

// ---- menus ----

pub const TRAY_BASE: usize = 100;
const TRAY_CREATE: usize = 200;
const TRAY_RENAME: usize = 201;
const TRAY_CLOSE: usize = 202;
const TRAY_REMOVE_EMPTY: usize = 203;
const TRAY_MANAGE: usize = 204;
pub const TRAY_LAST: usize = 204;

/// The tray menu's "Images" submenu.
pub fn tray_submenu() -> HMENU {
    unsafe {
        let m = CreatePopupMenu().unwrap_or_default();
        for (i, (g, cur)) in list().into_iter().enumerate().take(TRAY_CREATE - TRAY_BASE) {
            let flags = if cur { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(m, flags, TRAY_BASE + i, &HSTRING::from(g.name.replace('&', "&&")));
        }
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, TRAY_CREATE, w!("Create new group"));
        let _ = AppendMenuW(m, MF_STRING, TRAY_RENAME, w!("Rename"));
        let _ = AppendMenuW(m, MF_STRING, TRAY_CLOSE, w!("Close"));
        let _ = AppendMenuW(m, MF_STRING, TRAY_REMOVE_EMPTY, w!("Remove empty groups"));
        let _ = AppendMenuW(m, MF_STRING, TRAY_MANAGE, w!("Manage groups"));
        m
    }
}

pub fn on_tray_command(id: usize) {
    let cur = with_groups(|g| g.current_index()).unwrap_or(0);
    match id {
        TRAY_CREATE => {
            create(None, true);
        }
        TRAY_RENAME => rename(cur),
        TRAY_CLOSE => close_group(cur, true),
        TRAY_REMOVE_EMPTY => remove_empty(),
        TRAY_MANAGE => manager(),
        i if (TRAY_BASE..TRAY_CREATE).contains(&i) => switch_to(i - TRAY_BASE),
        _ => {}
    }
}

pub const MOVE_BASE: usize = 300;
pub const MOVE_NEW: usize = 399;

/// The image window menu's "Move to group" submenu.
pub fn move_submenu() -> HMENU {
    unsafe {
        let m = CreatePopupMenu().unwrap_or_default();
        for (i, (g, cur)) in list().into_iter().enumerate().take(MOVE_NEW - MOVE_BASE) {
            let flags = if cur { MF_STRING | MF_CHECKED | MF_DISABLED } else { MF_STRING };
            let _ = AppendMenuW(m, flags, MOVE_BASE + i, &HSTRING::from(g.name.replace('&', "&&")));
        }
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, MOVE_NEW, w!("New group..."));
        m
    }
}

/// `switch-groups`: the group list as a menu at the cursor.
pub fn switcher() {
    let hwnd = owner();
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        for (i, (g, cur)) in list().into_iter().enumerate().take(TRAY_CREATE - TRAY_BASE) {
            let label = format!("{}\t{}", g.name.replace('&', "&&"), count_in(&g, cur));
            let _ = AppendMenuW(m, if cur { MF_STRING | MF_CHECKED } else { MF_STRING }, TRAY_BASE + i, &HSTRING::from(label));
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, None).0 as usize;
        let _ = DestroyMenu(m);
        if cmd >= TRAY_BASE {
            switch_to(cmd - TRAY_BASE);
        }
    }
}

// ---- the group manager ----

const M_LIST: usize = 10;
const M_SWITCH: usize = 11;
const M_NEW: usize = 12;
const M_RENAME: usize = 13;
const M_CLOSE: usize = 14;
const M_REMOVE_EMPTY: usize = 15;
const M_IMPORT: usize = 16;
const M_EXPORT: usize = 17;
const M_UP: usize = 18;
const M_DOWN: usize = 19;

/// The Image Group Manager (one window).
pub fn manager() {
    if let Some(h) = MANAGER.with(|m| *m.borrow()) {
        unsafe {
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    static CLASS: std::sync::Once = std::sync::Once::new();
    let inst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    CLASS.call_once(|| unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(manager_proc),
            hInstance: inst.into(),
            lpszClassName: w!("SnipasteReimplGroups"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((15 + 1) as *mut _),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::win::icon::resource_icon(),
            ..Default::default()
        };
        RegisterClassW(&class);
    });
    unsafe {
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST, w!("SnipasteReimplGroups"), w!("Manage Groups"), style, CW_USEDEFAULT, CW_USEDEFAULT, 100, 100, None, None, inst, None) else {
            return;
        };
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let s = |v: i32| (v as f32 * scale).round() as i32;
        let font = dialogs::ui_font(scale);
        let mk = |class: PCWSTR, text: &str, st: WINDOW_STYLE, ex: WINDOW_EX_STYLE, x: i32, y: i32, cw: i32, ch: i32, id: usize| {
            let h = CreateWindowExW(ex, class, &HSTRING::from(text), WS_CHILD | WS_VISIBLE | st, x, y, cw, ch, hwnd, HMENU(id as *mut _), inst, None).unwrap_or_default();
            SendMessageW(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        };
        let (lw, lh, bw, bh) = (s(280), s(260), s(160), s(28));
        mk(w!("STATIC"), "Image groups:", WINDOW_STYLE(0), WINDOW_EX_STYLE(0), s(12), s(10), lw, s(18), 0);
        let list_style = WS_VSCROLL | WS_TABSTOP | WINDOW_STYLE((LBS_NOTIFY | LBS_EXTENDEDSEL | LBS_NOINTEGRALHEIGHT | LBS_USETABSTOPS) as u32);
        mk(w!("LISTBOX"), "", list_style, WS_EX_CLIENTEDGE, s(12), s(32), lw, lh, M_LIST);
        // Columns: current marker, name, window count (dialog units).
        if let Ok(lb) = GetDlgItem(hwnd, M_LIST as i32) {
            let stops = [10i32, 95];
            SendMessageW(lb, LB_SETTABSTOPS, WPARAM(stops.len()), LPARAM(stops.as_ptr() as isize));
        }
        let bx = s(12) + lw + s(12);
        let buttons = [
            (M_SWITCH, "Switch to"),
            (M_NEW, "New..."),
            (M_RENAME, "Rename..."),
            (M_CLOSE, "Close"),
            (M_UP, "Move up"),
            (M_DOWN, "Move down"),
            (M_REMOVE_EMPTY, "Remove empty groups"),
            (M_IMPORT, "Import..."),
            (M_EXPORT, "Export..."),
        ];
        for (k, (id, label)) in buttons.iter().enumerate() {
            mk(w!("BUTTON"), label, WS_TABSTOP, WINDOW_EX_STYLE(0), bx, s(32) + k as i32 * (bh + s(1)), bw, bh, *id);
        }
        let mut r = windows::Win32::Foundation::RECT { left: 0, top: 0, right: bx + bw + s(12), bottom: s(32) + lh + s(12) };
        let _ = AdjustWindowRectEx(&mut r, style, false, WS_EX_TOPMOST);
        let _ = SetWindowPos(hwnd, None, 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER);
        MANAGER.with(|m| *m.borrow_mut() = Some(hwnd));
        refresh_manager();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        // The font lives as long as the window (one per open manager).
        FONT.with(|f| f.set(font.0 as isize));
    }
}

thread_local! {
    static FONT: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

fn manager_list() -> Option<HWND> {
    let h = MANAGER.with(|m| *m.borrow())?;
    unsafe { GetDlgItem(h, M_LIST as i32).ok() }
}

fn refresh_manager() {
    let Some(lb) = manager_list() else { return };
    let selected = selection();
    unsafe {
        SendMessageW(lb, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        for (g, cur) in list() {
            let n = count_in(&g, cur);
            let text = format!("{}\t{}\t{n} image{}", if cur { "●" } else { "" }, g.name, if n == 1 { "" } else { "s" });
            let h = HSTRING::from(text);
            SendMessageW(lb, LB_ADDSTRING, WPARAM(0), LPARAM(h.as_ptr() as isize));
        }
        for i in selected {
            SendMessageW(lb, LB_SETSEL, WPARAM(1), LPARAM(i as isize));
        }
    }
}

fn selection() -> Vec<usize> {
    let Some(lb) = manager_list() else { return Vec::new() };
    unsafe {
        let n = SendMessageW(lb, LB_GETSELCOUNT, WPARAM(0), LPARAM(0)).0.max(0) as usize;
        let mut buf = vec![0i32; n];
        let got = SendMessageW(lb, LB_GETSELITEMS, WPARAM(n), LPARAM(buf.as_mut_ptr() as isize)).0.max(0) as usize;
        buf.truncate(got);
        buf.into_iter().map(|i| i as usize).collect()
    }
}

unsafe extern "system" fn manager_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let (id, code) = (wp.0 & 0xFFFF, (wp.0 >> 16) & 0xFFFF);
            let sel = selection();
            let first = sel.first().copied();
            match (id, code as u32) {
                (M_LIST, LBN_DBLCLK) | (M_SWITCH, _) => {
                    if let Some(i) = first {
                        switch_to(i);
                    }
                }
                (M_NEW, _) => {
                    create(None, true);
                }
                (M_RENAME, _) => {
                    if let Some(i) = first {
                        rename(i);
                    }
                }
                (M_CLOSE, _) if !sel.is_empty() => {
                    if dialogs::confirm(hwnd, "Manage Groups", "Are you sure you want to close selected group(s)?\nThis action cannot be undone.") {
                        let ids: Vec<String> = sel.iter().filter_map(|&i| list().get(i).map(|(g, _)| g.id.clone())).collect();
                        for id in ids {
                            if let Some(Some(i)) = with_groups(|x| x.list().iter().position(|g| g.id == id)) {
                                close_group(i, false);
                            }
                        }
                    }
                }
                (M_UP | M_DOWN, _) => {
                    if let Some(i) = first {
                        let n = list().len();
                        let to = if id == M_UP { i.checked_sub(1) } else { (i + 1 < n).then_some(i + 1) };
                        if let Some(to) = to {
                            with_groups(|x| x.reorder(i, to));
                            save_index();
                            refresh_manager();
                            if let Some(lb) = manager_list() {
                                unsafe {
                                    SendMessageW(lb, LB_SETSEL, WPARAM(0), LPARAM(-1));
                                    SendMessageW(lb, LB_SETSEL, WPARAM(1), LPARAM(to as isize));
                                }
                            }
                        }
                    }
                }
                (M_REMOVE_EMPTY, _) => remove_empty(),
                (M_IMPORT, _) => {
                    if let Some(p) = sp_win::dialog::open_file(hwnd, ("Snipaste image groups", "zip")) {
                        match import(Path::new(&p)) {
                            Ok(i) => {
                                if dialogs::confirm(hwnd, "Import successful", "Switch to the imported group?") {
                                    switch_to(i);
                                }
                            }
                            Err(e) => dialogs::message(hwnd, "Import image group", &e, true),
                        }
                    }
                }
                (M_EXPORT, _) => {
                    let chosen = if sel.is_empty() { vec![with_groups(|x| x.current_index()).unwrap_or(0)] } else { sel };
                    let name = list().get(chosen[0]).map(|(g, _)| g.name.clone()).unwrap_or_default();
                    if let Some(p) = sp_win::dialog::save_file(hwnd, &format!("{name}.zip"), ("Snipaste image groups", "zip")) {
                        if let Err(e) = export(&chosen, Path::new(&p)) {
                            dialogs::message(hwnd, "Export image group(s)", &e.to_string(), true);
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            MANAGER.with(|m| *m.borrow_mut() = None);
            let f = FONT.with(|f| f.replace(0));
            if f != 0 {
                unsafe {
                    let _ = DeleteObject(windows::Win32::Graphics::Gdi::HFONT(f as *mut _));
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

// ---- self-tests ----

/// Keeps group records in `dir` (self-tests) and starts with fresh groups.
pub fn test_reset(dir: Option<PathBuf>) {
    TEST_DIR.with(|d| *d.borrow_mut() = dir);
    GROUPS.with(|g| *g.borrow_mut() = None);
}

pub fn test_names() -> Vec<(String, usize, bool)> {
    list().into_iter().map(|(g, cur)| (g.name.clone(), count_in(&g, cur), cur)).collect()
}

pub fn test_manager_window() -> Option<HWND> {
    MANAGER.with(|m| *m.borrow())
}
