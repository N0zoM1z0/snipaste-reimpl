//! The application's view of `config.ini`: reference keys, our defaults.

use std::path::{Path, PathBuf};

use sp_core::keys::modifier;
use sp_core::{KeyChord, Rgba};
use sp_settings::Settings;
use sp_snip::SnipConfig;

pub struct Config {
    pub settings: Settings,
    /// Folder of the executable (portable install).
    pub app_dir: PathBuf,
}

/// Global actions with their `Hotkey/<name>` keys and defaults.
pub const HOTKEYS: &[(&str, &str, &[KeyChord])] = &[
    ("snip", "Snip", &[KeyChord::new(0, 0x0100_0030)]),
    ("snip_and_copy", "Snip and copy", &[KeyChord::new(modifier::CTRL, 0x0100_0030)]),
    ("paste", "Paste", &[KeyChord::new(0, 0x0100_0032)]),
    ("hide", "Hide/Show all images", &[KeyChord::new(modifier::SHIFT, 0x0100_0032)]),
    // Unassigned by default; the reference's key names are not confirmed.
    ("switch_group", "Switch to another image group", &[]),
    ("switch_group_prev", "Switch to the previous image group", &[]),
    ("empty_group", "Empty the current image group", &[]),
];

/// Global actions that are command lines (the reference binds any command
/// to a hotkey): name under `[Hotkey]`, label, command. Unassigned by default.
pub const COMMAND_HOTKEYS: &[(&str, &str, &str)] = &[
    ("snip_and_pin", "Snip and pin", "snip -o pin"),
    ("snip_copy_and_pin", "Snip, copy and pin", "snip -o clipboard;pin"),
    ("snip_with_shadow", "Snip with shadow", "snip --shadow"),
    ("snip_full_screen", "Snip and copy the full screen", "snip --full -o clipboard"),
    ("snip_active_window", "Snip the active window", "snip --active-window"),
    ("snip_active_screen", "Snip the active screen", "snip --active-screen"),
    ("snip_last_area", "Snip and copy the last area", "snip --last -o clipboard"),
    ("delayed_snip", "Delayed snip (3 s)", "snip --delay 3"),
    ("custom_snip", "Custom snip", "snip --custom"),
    ("ocr", "Snip and copy text (OCR)", "snip -o ocr_clipboard"),
    ("paste_as_image", "Paste as image", "paste-as-image"),
    ("paste_as_plain_text", "Paste as plain text", "paste-as-plain-text"),
    ("pick_color", "Pick color", "pick-color"),
    ("barcode_scan", "Scan QR code / barcode", "barcode-scan"),
    ("whiteboard", "Whiteboard", "whiteboard"),
    ("transparent_whiteboard", "Transparent whiteboard", "transparent-whiteboard"),
    ("toggle_hot_corners", "Disable/enable hot corners", "toggle-hot-corners"),
    ("clear_snip_history", "Clear snip history", "clear-snip-history"),
    ("show_tray_menu", "Show tray menu", "show-tray-menu"),
    ("open_notepad", "Open Notepad", "external notepad.exe"),
    // Stays registered while the global hotkeys are disabled.
    ("toggle_hotkeys", "Disable/enable global hotkeys", "toggle-hotkeys"),
];

/// Number of custom command rows (`[Commands]` `N_hotkey`, `N_command`,
/// `N_blacklist`; ours).
pub const CUSTOM_COMMANDS: usize = 6;

impl Config {
    /// `config.ini` next to the executable, or the `--config` path.
    pub fn load(app_dir: &Path, override_path: Option<&str>) -> Config {
        let path = match override_path {
            Some(p) => app_dir.join(p),
            None => app_dir.join("config.ini"),
        };
        let mut settings = Settings::load(&path).unwrap_or_else(|_| Settings::in_memory());
        if migrate(&mut settings) {
            let _ = settings.save();
        }
        Config { settings, app_dir: app_dir.to_path_buf() }
    }

    pub fn history_dir(&self) -> PathBuf {
        let custom = self.settings.string("history_dir", "");
        let custom = if custom.is_empty() { self.settings.string("General/history_dir", "") } else { custom };
        if !custom.is_empty() {
            let p = self.app_dir.join(expand_env(&custom));
            if p.is_dir() {
                return p;
            }
        }
        self.app_dir.join("history")
    }

    pub fn hotkeys(&self, name: &str) -> Vec<KeyChord> {
        let default = HOTKEYS.iter().find(|h| h.0 == name).map(|h| h.2.to_vec()).unwrap_or_default();
        self.settings.hotkeys(&format!("Hotkey/{name}")).unwrap_or(default)
    }

    pub fn hotkeys_enabled(&self) -> bool {
        self.settings.bool("Hotkey/enable", true)
    }

    pub fn file_name_pattern(&self) -> String {
        self.settings.string("Output/file_name_pattern", sp_settings::pattern::DEFAULT_FILE_NAME_PATTERN)
    }

    /// Full Quick Save path template (folder + name + extension).
    pub fn quick_save_template(&self, desktop: &str) -> String {
        let t = self.settings.string("Output/quick_save_path", "");
        if !t.is_empty() {
            return expand_env(&t);
        }
        format!("{}/{}.png", desktop.replace('\\', "/"), self.file_name_pattern())
    }

    pub fn auto_save_template(&self) -> Option<String> {
        let t = self.settings.string("Output/auto_save_path", "");
        (self.settings.bool("Output/auto_save", false) && !t.is_empty()).then(|| expand_env(&t))
    }

    pub fn image_quality(&self) -> i32 {
        self.settings.int("Output/image_quality", -1) as i32
    }

    pub fn max_history(&self) -> usize {
        self.settings.int("Snip/max_records", 20).clamp(0, 1000) as usize
    }

    pub fn snip_config(&self) -> SnipConfig {
        let s = &self.settings;
        let mut c = SnipConfig::default();
        c.mask = s.color("Snip/mask_color", c.mask);
        c.theme = self.theme();
        c.size_unit = sp_snip::SizeUnit::parse(&s.string("Snip/size_unit", "px"));
        c.aspect = sp_snip::parse_ratio(&s.string("Snip/aspect_ratio", ""));
        c.default_tool = sp_snip::toolbar::Tool::parse(&s.string("Snip/default_tool", ""));
        c.border_width = s.float("Snip/border_width", f64::from(c.border_width)) as f32;
        c.detect_windows = s.bool("Snip/detect_windows", true);
        c.detect_elements = s.bool("Snip/detect_ui_elements", true);
        c.animate_regions = s.bool("Snip/animated_region_transition", true);
        c.show_cursor = s.bool("Snip/capture_cursor", false) && !s.bool("Snip/never_capture_cursor", false);
        c.aux_lines = s.bool("Snip/auto_cross_lines", false);
        c.magnifier_grid = s.bool("Interface/show_magnifier_grid_lines", false);
        c.copy_without_hash = s.bool("Interface/copy_without_sharp", false);
        c.corner_radius = s.float("Snip/corner_radius", 0.0) as f32;
        c.anchors_threshold = s.int("Snip/anchors_threshold", 0) as i32;
        c.show_tips = s.bool("Snip/show_tips", true);
        c.magnifier_tips = s.bool("Interface/show_magnifier_tips", true);
        c.no_aux_toggle = s.bool("Snip/disable_auxiliary_lines", false);
        c
    }

    /// The theme colour: `Interface/theme_color` (#2080F0), or the Windows
    /// accent colour with `Interface/auto_theme_color`.
    pub fn theme(&self) -> Rgba {
        if self.settings.bool("Interface/auto_theme_color", false) {
            if let Some(c) = accent_color() {
                return c;
            }
        }
        self.settings.color("Interface/theme_color", SnipConfig::default().theme)
    }
}

/// Keys earlier builds of ours wrote under other names than the
/// reference's (its `Paste2` group, its bulk-confirmation names).
const RENAMED: &[(&str, &str)] = &[
    ("Paste/show_shadow", "Paste2/show_shadow"),
    ("Paste/smooth_scaling", "Paste2/smooth_scaling"),
    ("Paste/default_opacity", "Paste2/default_opacity"),
    ("Paste/max_hidden", "Paste2/max_hidden"),
    ("Paste/flash_on_pasted", "Paste2/flash_on_pasted"),
    ("Paste/flash_after_switch", "Paste2/flash_after_switch"),
    ("Paste/do_not_paste_file_path", "Paste2/do_not_paste_file_path"),
    ("Paste/ignore_text_format", "Paste2/ignore_text_format"),
    ("Paste/confirm_close_multiple", "Paste/ask_for_confirm_on_bulk_close"),
    ("Paste/confirm_destroy_multiple", "Paste/ask_for_confirm_on_bulk_destroy"),
];

/// Moves our old key names to the reference's; true when something moved.
pub fn migrate(s: &mut Settings) -> bool {
    let mut changed = false;
    for (old, new) in RENAMED {
        if let Some(v) = s.value(old) {
            if !s.contains(new) {
                s.set(new, v);
            }
            s.remove(old);
            changed = true;
        }
    }
    changed
}

/// `%NAME%` environment expansion (unknown names stay as written).
pub fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 => match std::env::var(&after[..j]) {
                Ok(v) => {
                    out.push_str(&v);
                    rest = &after[j + 1..];
                }
                Err(_) => {
                    out.push('%');
                    rest = after;
                }
            },
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The Windows accent colour (DWM's `AccentColor`, stored as 0xAABBGGRR).
#[cfg(windows)]
fn accent_color() -> Option<Rgba> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let mut v = 0u32;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, windows::core::w!(r"Software\Microsoft\Windows\DWM"), windows::core::w!("AccentColor"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut size)).ok().ok()?;
    }
    Some(Rgba::rgb((v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8))
}

#[cfg(not(windows))]
fn accent_color() -> Option<Rgba> {
    None
}
