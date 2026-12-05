//! Running outputs: clipboard, Save As, Quick Save, files from `-o`,
//! `exec(…)` chains; file names from the naming pattern.

use std::path::{Path, PathBuf};

use sp_core::Rgba;
use sp_image::Image;
use sp_image::codec::{Format, PngCompression, PngOptions};
use sp_settings::pattern::{LocalTime, PatternContext, expand};
use sp_snip::OutputKind;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

use crate::win::app::{with_app, trace};

pub struct Context {
    /// Title of the window active before snipping.
    pub title: String,
    /// DPI of the screen the snip came from (PNG pHYs).
    pub dpi: f32,
    /// Where the image was on screen (pins appear there).
    pub origin: Option<sp_core::Point>,
}

fn local_time() -> (LocalTime, String) {
    unsafe {
        let st = GetLocalTime();
        let mut tz = TIME_ZONE_INFORMATION::default();
        let _ = GetTimeZoneInformation(&mut tz);
        let name = String::from_utf16_lossy(&tz.StandardName[..tz.StandardName.iter().position(|&c| c == 0).unwrap_or(32)]);
        let t = LocalTime {
            year: i32::from(st.wYear),
            month: u32::from(st.wMonth),
            day: u32::from(st.wDay),
            weekday: (u32::from(st.wDayOfWeek) + 6) % 7,
            hour: u32::from(st.wHour),
            minute: u32::from(st.wMinute),
            second: u32::from(st.wSecond),
            millisecond: u32::from(st.wMilliseconds),
        };
        (t, name)
    }
}

/// Expands a naming pattern now.
pub fn expand_now(pattern: &str, title: &str) -> String {
    let (time, tz) = local_time();
    let env = |n: &str| std::env::var(n).ok();
    expand(pattern, &PatternContext { time, time_zone: &tz, title, env: &env })
}

fn desktop() -> String {
    sp_win::dialog::desktop_folder().or_else(|| std::env::var("USERPROFILE").ok().map(|p| format!("{p}\\Desktop"))).unwrap_or_else(|| ".".into())
}

/// The image with the configured shadow around it.
pub fn with_shadow(img: &Image) -> Image {
    let (width, color) = with_app(|a| {
        (a.cfg.settings.int("Output/shadow_width", 12).clamp(1, 100) as u32, a.cfg.settings.color("Output/shadow_color", Rgba::rgba(0, 0, 0, 110)))
    })
    .unwrap_or((12, Rgba::rgba(0, 0, 0, 110)));
    let mut out = sp_image::effects::box_shadow(img.width(), img.height(), width, color, img.order());
    sp_image::composite::blend(&mut out, img, width as i32, width as i32, 255);
    out
}

fn png_opts(dpi: f32) -> PngOptions {
    let mut o = PngOptions::screenshot(f64::from(dpi));
    if !with_app(|a| a.cfg.settings.bool("Misc/software_metadata", true)).unwrap_or(true) {
        o.text.clear();
    }
    o
}

/// Encodes and writes a file in the background.
pub fn save_file(path: PathBuf, img: Image, dpi: f32) {
    let quality = with_app(|a| a.cfg.image_quality()).unwrap_or(-1);
    let opts = png_opts(dpi);
    std::thread::spawn(move || {
        let t = std::time::Instant::now();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png").to_string();
        let format = Format::from_extension(&ext).unwrap_or(Format::Png);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = sp_image::codec::encode(&img, format, quality, &opts) {
            let tmp = path.with_extension(format!("{ext}.part"));
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
        trace("file saved", t);
    });
}

pub fn copy(img: &Image) {
    let owner = with_app(|a| a.msg).unwrap_or_default();
    let png = sp_image::codec::encode_png(img, &PngOptions { compression: PngCompression::Fast, ..Default::default() }).unwrap_or_default();
    sp_win::clipboard::set_image(owner, img, &png);
}

fn quick_save_path(title: &str) -> PathBuf {
    let template = with_app(|a| a.cfg.quick_save_template(&desktop())).unwrap_or_else(|| format!("{}/Snipaste_$yyyy-MM-dd_HH-mm-ss$.png", desktop()));
    PathBuf::from(expand_now(&template, title))
}

/// The "Save As" dialog over `owner` (the snipping window or an image
/// window): the last folder and file type are preselected and remembered.
/// `None` when cancelled.
pub fn ask_save_path(owner: windows::Win32::Foundation::HWND, title: &str) -> Option<PathBuf> {
    let (folder, pattern, ext) = with_app(|a| {
        let folder = a.cfg.settings.string("last_save_folder", &desktop());
        // Output/remember_image_extension: otherwise PNG every time.
        let ext = if a.cfg.settings.bool("Output/remember_image_extension", true) { a.cfg.settings.string("last_save_suffix", "png") } else { "png".into() };
        (folder, a.cfg.file_name_pattern(), ext)
    })?;
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    let ext = if Format::from_extension(&ext).is_some() { ext } else { "png".into() };
    let name = expand_now(&pattern, title);
    let path = sp_win::dialog::save_as(owner, &folder.replace('/', "\\"), &name, &ext);
    crate::log!("save as: {}", path.as_deref().unwrap_or("cancelled"));
    let p = PathBuf::from(path?);
    with_app(|a| {
        if let Some(dir) = p.parent() {
            a.cfg.settings.set_string("last_save_folder", &dir.to_string_lossy().replace('\\', "/"));
        }
        if let Some(e) = p.extension() {
            a.cfg.settings.set_string("last_save_suffix", &e.to_string_lossy());
        }
        let _ = a.cfg.settings.save();
    });
    Some(p)
}

/// "Export selected images to…": one file per image in a chosen folder,
/// named by the file name pattern with a running number.
pub fn export_images(owner: windows::Win32::Foundation::HWND, imgs: Vec<Image>) {
    let Some((folder, pattern, ext)) = with_app(|a| {
        let ext = if a.cfg.settings.bool("Output/remember_image_extension", true) { a.cfg.settings.string("last_save_suffix", "png") } else { "png".into() };
        (a.cfg.settings.string("last_save_folder", &desktop()), a.cfg.file_name_pattern(), ext)
    }) else {
        return;
    };
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    let ext = if Format::from_extension(&ext).is_some() { ext } else { "png".into() };
    let Some(dir) = sp_win::dialog::pick_folder(owner, &folder.replace('/', "\\")) else { return };
    with_app(|a| {
        a.cfg.settings.set_string("last_save_folder", &dir.replace('\\', "/"));
        let _ = a.cfg.settings.save();
    });
    let stem = expand_now(&pattern, "");
    let stem = std::path::Path::new(&stem).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(stem);
    crate::log!("export: {} image(s) to {dir}", imgs.len());
    for (i, img) in imgs.into_iter().enumerate() {
        let mut path = PathBuf::from(&dir).join(format!("{stem}_{}.{ext}", i + 1));
        let mut n = 2;
        while path.exists() {
            path = PathBuf::from(&dir).join(format!("{stem}_{}({n}).{ext}", i + 1));
            n += 1;
        }
        save_file(path, img, 96.0);
    }
}

/// "Save As" for an image already out of the snipping window.
pub fn save_as_from(owner: windows::Win32::Foundation::HWND, img: Image, ctx: &Context) {
    if let Some(p) = ask_save_path(owner, &ctx.title) {
        save_file(p, img, ctx.dpi);
    }
}

fn save_as(img: Image, ctx: &Context) {
    let owner = with_app(|a| a.msg).unwrap_or_default();
    save_as_from(owner, img, ctx);
}

pub fn perform(kind: OutputKind, img: Image, ctx: &Context) {
    match kind {
        OutputKind::Copy => copy(&img),
        OutputKind::Save => save_as(img, ctx),
        OutputKind::QuickSave => save_file(quick_save_path(&ctx.title), img, ctx.dpi),
        OutputKind::Pin => crate::win::pins::pin_image(img, ctx.origin),
        OutputKind::CopyAsFile => {
            let dir = with_app(|a| a.cfg.history_dir().join("temp")).unwrap_or_else(|| PathBuf::from("."));
            let pattern = with_app(|a| a.cfg.file_name_pattern()).unwrap_or_default();
            let path = dir.join(format!("{}.png", expand_now(&pattern, &ctx.title)));
            write_now(&path, &img, ctx.dpi);
            let owner = with_app(|a| a.msg).unwrap_or_default();
            sp_win::clipboard::set_files(owner, &[path.to_string_lossy().into_owned()]);
        }
        OutputKind::Print => crate::win::commands::print_image(img),
        OutputKind::Ocr => crate::win::commands::ocr_image(img),
        OutputKind::Barcode => crate::win::commands::barcode_image(img, false),
    }
    auto_save_after(kind, ctx);
}

fn write_now(path: &Path, img: &Image, dpi: f32) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(b) = sp_image::codec::encode_png(img, &png_opts(dpi)) {
        let _ = std::fs::write(path, b);
    }
}

/// Auto Save: every successful snip also goes to the auto-save template.
fn auto_save_after(_kind: OutputKind, _ctx: &Context) {}

/// Called by the snip flow with the finished image.
pub fn auto_save(img: &Image, ctx: &Context) {
    let template = with_app(|a| if a.test_mode { None } else { a.cfg.auto_save_template() }).flatten();
    if let Some(t) = template {
        save_file(PathBuf::from(expand_now(&t, &ctx.title)), img.clone(), ctx.dpi);
    }
}

/// `-o` outputs in the reference's fixed order.
pub fn run_cli_outputs(outs: &sp_cli::Outputs, img: Image, ctx: &Context) {
    for action in outs.actions() {
        match action {
            sp_cli::OutputAction::File(name) => {
                let p = PathBuf::from(expand_now(&name, &ctx.title));
                save_file(p, img.clone(), ctx.dpi);
            }
            sp_cli::OutputAction::FileDialog => save_as(img.clone(), ctx),
            sp_cli::OutputAction::Printer => crate::win::commands::print_image(img.clone()),
            sp_cli::OutputAction::QuickSave => save_file(quick_save_path(&ctx.title), img.clone(), ctx.dpi),
            sp_cli::OutputAction::Clipboard => copy(&img),
            sp_cli::OutputAction::OcrClipboard => crate::win::commands::ocr_image(img.clone()),
            sp_cli::OutputAction::Pin => crate::win::pins::pin_image(img.clone(), ctx.origin),
            sp_cli::OutputAction::Success => {}
            sp_cli::OutputAction::Exec(cmd) => {
                let args = sp_cli::split_command(&crate::config::expand_env(&cmd));
                if let Some((prog, rest)) = args.split_first() {
                    let _ = std::process::Command::new(prog).args(rest).spawn();
                }
            }
        }
    }
}
