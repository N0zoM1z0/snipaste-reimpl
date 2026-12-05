//! The system "Save As" dialog.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FOS_OVERWRITEPROMPT, FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
use windows::core::{HSTRING, PCWSTR};

/// Asks for a file name; `None` when cancelled.
pub fn save_as(owner: HWND, folder: &str, file_name: &str, default_ext: &str) -> Option<String> {
    let types = [
        ("PNG", "*.png"),
        ("JPEG", "*.jpg;*.jpeg"),
        ("BMP", "*.bmp"),
        ("WebP", "*.webp"),
        ("TIFF", "*.tif;*.tiff"),
        ("GIF", "*.gif"),
    ];
    let names: Vec<(HSTRING, HSTRING)> = types.iter().map(|(n, s)| (HSTRING::from(*n), HSTRING::from(*s))).collect();
    let specs: Vec<COMDLG_FILTERSPEC> =
        names.iter().map(|(n, s)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(s.as_ptr()) }).collect();
    unsafe {
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetFileTypes(&specs);
        let index = types.iter().position(|(_, s)| s.contains(&format!("*.{default_ext}"))).unwrap_or(0);
        let _ = dlg.SetFileTypeIndex(index as u32 + 1);
        let _ = dlg.SetDefaultExtension(&HSTRING::from(default_ext));
        let _ = dlg.SetFileName(&HSTRING::from(file_name));
        if let Ok(opts) = dlg.GetOptions() {
            let _ = dlg.SetOptions(opts | FOS_OVERWRITEPROMPT);
        }
        if !folder.is_empty() {
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None) {
                let _ = dlg.SetFolder(&item);
            }
        }
        dlg.Show(owner).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}
