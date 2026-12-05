//! Image windows (pins). Filled in by P3.

use sp_image::Image;
use windows::Win32::Foundation::HWND;

use crate::win::app::Global;

pub fn is_pin(_h: HWND) -> bool {
    false
}

pub fn on_global(_g: Global) {}

pub fn paste_command(_p: sp_cli::PasteArgs) {}

pub fn pin_image(_img: Image, _at: Option<sp_core::Point>) {}
