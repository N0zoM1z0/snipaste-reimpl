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
