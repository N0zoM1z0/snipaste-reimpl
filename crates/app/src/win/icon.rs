//! The application icon, drawn at runtime (our own design: a rounded blue
//! tile with white crop marks).

use sp_core::Rgba;
use tiny_skia as sk;
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

pub fn draw(size: u32, theme: Rgba) -> Option<sk::Pixmap> {
    let mut pm = sk::Pixmap::new(size, size)?;
    let s = size as f32;
    let mut paint = sk::Paint { anti_alias: true, ..Default::default() };
    paint.set_color(sk::Color::from_rgba8(theme.r, theme.g, theme.b, 255));
    let r = s * 0.2;
    let mut pb = sk::PathBuilder::new();
    pb.move_to(r, 0.0);
    pb.line_to(s - r, 0.0);
    pb.quad_to(s, 0.0, s, r);
    pb.line_to(s, s - r);
    pb.quad_to(s, s, s - r, s);
    pb.line_to(r, s);
    pb.quad_to(0.0, s, 0.0, s - r);
    pb.line_to(0.0, r);
    pb.quad_to(0.0, 0.0, r, 0.0);
    pb.close();
    pm.fill_path(&pb.finish()?, &paint, sk::FillRule::Winding, sk::Transform::identity(), None);
    paint.set_color(sk::Color::WHITE);
    let st = sk::Stroke { width: (s * 0.1).max(1.5), line_cap: sk::LineCap::Square, ..Default::default() };
    let mut m = sk::PathBuilder::new();
    let (a, b, c) = (s * 0.25, s * 0.45, s * 0.75);
    m.move_to(a, b);
    m.line_to(a, a);
    m.line_to(b, a);
    m.move_to(c, s - b);
    m.line_to(c, c);
    m.line_to(s - b, c);
    pm.stroke_path(&m.finish()?, &paint, &st, sk::Transform::identity(), None);
    Some(pm)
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
