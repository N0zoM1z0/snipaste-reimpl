//! The application icon (`sp_snip::art`, drawn at runtime in the theme
//! color for the tray; the executable carries it as resource 1).

use sp_core::Rgba;
use tiny_skia as sk;
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

pub fn draw(size: u32, theme: Rgba) -> Option<sk::Pixmap> {
    sp_snip::art::app_icon(size, theme)
}

/// The executable's icon resource (ID 1), for window classes.
pub fn resource_icon() -> windows::Win32::UI::WindowsAndMessaging::HICON {
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        windows::Win32::UI::WindowsAndMessaging::LoadIconW(inst, windows::core::PCWSTR(std::ptr::without_provenance(1)) /* MAKEINTRESOURCE(1) */).unwrap_or_default()
    }
}

/// A Windows icon of the given size.
pub fn hicon(size: u32, theme: Rgba) -> Option<HICON> {
    let pm = draw(size, theme)?;
    // BGRA premultiplied → BGRA straight for the color bitmap.
    let mut bgra = Vec::with_capacity((size * size * 4) as usize);
    for p in pm.pixels() {
        let c = p.demultiply();
        bgra.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    unsafe {
        let color = CreateBitmap(size as i32, size as i32, 1, 32, Some(bgra.as_ptr().cast()));
        let mask_bits = vec![0u8; (size * size / 8) as usize];
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, Some(mask_bits.as_ptr().cast()));
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(color);
        let _ = DeleteObject(mask);
        icon
    }
}

/// The snipping crosshair: one-pixel arms in the theme color over a white
/// halo (visible on any background), an open centre so the target pixel
/// stays visible. `size` is the cursor's edge in pixels (odd keeps it centred).
pub fn draw_crosshair(size: u32, theme: Rgba) -> Option<sk::Pixmap> {
    let n = size | 1;
    let c = n / 2;
    let gap = (n / 9).max(2);
    let mut pm = sk::Pixmap::new(n, n)?;
    let mut paint = sk::Paint::default();
    let rect = |pm: &mut sk::Pixmap, x: u32, y: u32, w: u32, h: u32, color: sk::Color, paint: &mut sk::Paint| {
        paint.set_color(color);
        if let Some(r) = sk::Rect::from_xywh(x as f32, y as f32, w as f32, h as f32) {
            pm.fill_rect(r, paint, sk::Transform::identity(), None);
        }
    };
    let halo = sk::Color::from_rgba8(255, 255, 255, 230);
    let ink = sk::Color::from_rgba8(theme.r, theme.g, theme.b, 255);
    let arm = c - gap;
    // Halo (3 px wide), then the 1 px line on top.
    rect(&mut pm, 0, c - 1, arm, 3, halo, &mut paint);
    rect(&mut pm, c + gap + 1, c - 1, arm, 3, halo, &mut paint);
    rect(&mut pm, c - 1, 0, 3, arm, halo, &mut paint);
    rect(&mut pm, c - 1, c + gap + 1, 3, arm, halo, &mut paint);
    rect(&mut pm, 0, c, arm, 1, ink, &mut paint);
    rect(&mut pm, c + gap + 1, c, arm, 1, ink, &mut paint);
    rect(&mut pm, c, 0, 1, arm, ink, &mut paint);
    rect(&mut pm, c, c + gap + 1, 1, arm, ink, &mut paint);
    Some(pm)
}

pub fn crosshair_cursor(size: u32, theme: Rgba) -> Option<windows::Win32::UI::WindowsAndMessaging::HCURSOR> {
    let pm = draw_crosshair(size, theme)?;
    let n = pm.width();
    let mut bgra = Vec::with_capacity((n * n * 4) as usize);
    for p in pm.pixels() {
        let c = p.demultiply();
        bgra.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    unsafe {
        let color = CreateBitmap(n as i32, n as i32, 1, 32, Some(bgra.as_ptr().cast()));
        let row = n.div_ceil(16) * 2;
        let mask_bits = vec![0u8; (row * n) as usize];
        let mask = CreateBitmap(n as i32, n as i32, 1, 1, Some(mask_bits.as_ptr().cast()));
        let info = ICONINFO { fIcon: false.into(), xHotspot: n / 2, yHotspot: n / 2, hbmMask: mask, hbmColor: color };
        let cursor = CreateIconIndirect(&info).ok().map(|h| windows::Win32::UI::WindowsAndMessaging::HCURSOR(h.0));
        let _ = DeleteObject(color);
        let _ = DeleteObject(mask);
        cursor
    }
}
