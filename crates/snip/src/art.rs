//! The application icon (our own design): a rounded tile in a vertical
//! gradient of the theme color, white crop marks at two corners, a dashed
//! selection frame (larger sizes) and a dot in the middle. Drawn with tiny-skia so
//! every size is crisp (tray, window icons, the executable's `.ico`).

use sp_core::Rgba;
use tiny_skia as sk;

fn shade(c: Rgba, k: f32) -> sk::Color {
    let f = |v: u8| ((f32::from(v) * k).round().clamp(0.0, 255.0)) as u8;
    sk::Color::from_rgba8(f(c.r), f(c.g), f(c.b), 255)
}

fn lighten(c: Rgba, k: f32) -> sk::Color {
    let f = |v: u8| (f32::from(v) + (255.0 - f32::from(v)) * k).round() as u8;
    sk::Color::from_rgba8(f(c.r), f(c.g), f(c.b), 255)
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<sk::Path> {
    let mut pb = sk::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

/// The icon at `size`×`size` pixels (premultiplied RGBA).
pub fn app_icon(size: u32, theme: Rgba) -> Option<sk::Pixmap> {
    let mut pm = sk::Pixmap::new(size, size)?;
    let s = size as f32;
    // Small sizes use the whole square; larger ones keep a margin like other app icons.
    let inset = if size <= 24 { 0.0 } else { s * 0.04 };
    let (x, y, w) = (inset, inset, s - 2.0 * inset);
    let tile = rounded(x, y, w, w, w * 0.22)?;
    let grad = sk::LinearGradient::new(
        sk::Point::from_xy(0.0, y),
        sk::Point::from_xy(0.0, y + w),
        vec![sk::GradientStop::new(0.0, lighten(theme, 0.28)), sk::GradientStop::new(1.0, shade(theme, 0.78))],
        sk::SpreadMode::Pad,
        sk::Transform::identity(),
    )?;
    let paint = sk::Paint { shader: grad, anti_alias: true, ..Default::default() };
    pm.fill_path(&tile, &paint, sk::FillRule::Winding, sk::Transform::identity(), None);
    let line = (w * 0.085).max(1.6);
    let mut white = sk::Paint { anti_alias: true, ..Default::default() };
    white.set_color(sk::Color::WHITE);
    // Dashed selection frame (sizes ≥ 48).
    if size >= 48 {
        let mut dash = sk::Paint { anti_alias: true, ..Default::default() };
        dash.set_color(sk::Color::from_rgba8(255, 255, 255, 150));
        let (a, b) = (x + w * 0.33, x + w * 0.67);
        if let (Some(r), Some(d)) = (sk::Rect::from_ltrb(a, a, b, b), sk::StrokeDash::new(vec![w * 0.05, w * 0.04], 0.0)) {
            let st = sk::Stroke { width: (w * 0.025).max(1.0), dash: Some(d), ..Default::default() };
            pm.stroke_path(&sk::PathBuilder::from_rect(r), &dash, &st, sk::Transform::identity(), None);
        }
    }
    // Crop marks: top-left and bottom-right corners, with a faint shadow.
    let (p, q, r) = (x + w * 0.22, x + w * 0.47, x + w * 0.78);
    let mut marks = sk::PathBuilder::new();
    marks.move_to(p, q);
    marks.line_to(p, p);
    marks.line_to(q, p);
    marks.move_to(r, x + w - (q - x));
    marks.line_to(r, r);
    marks.line_to(x + w - (q - x), r);
    let marks = marks.finish()?;
    let st = sk::Stroke { width: line, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
    if size >= 32 {
        let mut shadow = sk::Paint { anti_alias: true, ..Default::default() };
        shadow.set_color(sk::Color::from_rgba8(0, 0, 0, 45));
        pm.stroke_path(&marks, &shadow, &st, sk::Transform::from_translate(0.0, w * 0.02), None);
    }
    pm.stroke_path(&marks, &white, &st, sk::Transform::identity(), None);
    // The highlight dot in the selection's centre.
    if let Some(dot) = sk::PathBuilder::from_circle(x + w * 0.5, x + w * 0.5, (w * 0.07).max(1.2)) {
        pm.fill_path(&dot, &white, sk::FillRule::Winding, sk::Transform::identity(), None);
    }
    Some(pm)
}

/// A `.ico` file with the icon at several sizes: 32-bit BMP entries up to
/// 64 px, PNG entries above (Windows Vista and later).
pub fn ico(sizes: &[u32], theme: Rgba) -> Vec<u8> {
    let entries: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .filter_map(|&n| {
            let pm = app_icon(n, theme)?;
            let rgba: Vec<u8> = pm.pixels().iter().flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            }).collect();
            let data = if n > 64 { png(n, &rgba)? } else { bmp(n, &rgba) };
            Some((n, data))
        })
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * entries.len() as u32;
    for (n, data) in &entries {
        let dim = if *n >= 256 { 0 } else { *n as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bit count
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &entries {
        out.extend_from_slice(data);
    }
    out
}

/// A DIB icon image: BITMAPINFOHEADER (double height), bottom-up BGRA, AND mask.
fn bmp(n: u32, rgba: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&(n as i32).to_le_bytes());
    v.extend_from_slice(&(2 * n as i32).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(&[0; 24]);
    for y in (0..n).rev() {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    let row = n.div_ceil(32) * 4;
    for y in (0..n).rev() {
        let mut bits = vec![0u8; row as usize];
        for x in 0..n {
            if rgba[((y * n + x) * 4 + 3) as usize] == 0 {
                bits[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        v.extend_from_slice(&bits);
    }
    v
}

fn png(n: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let img = sp_image::Image::from_straight_rgba(n, n, rgba.to_vec())?;
    sp_image::codec::encode_png(&img, &Default::default()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_has_every_size() {
        let data = ico(&[16, 32, 48, 256], Rgba::rgb(30, 144, 255));
        assert_eq!(&data[..6], &[0, 0, 1, 0, 4, 0]);
        // Entry sizes: 16, 32, 48, 0 (= 256).
        let dims: Vec<u8> = (0..4).map(|i| data[6 + 16 * i]).collect();
        assert_eq!(dims, [16, 32, 48, 0]);
        let last_offset = u32::from_le_bytes(data[6 + 16 * 3 + 12..6 + 16 * 3 + 16].try_into().unwrap()) as usize;
        assert_eq!(&data[last_offset + 1..last_offset + 4], b"PNG");
        let pm = app_icon(32, Rgba::rgb(30, 144, 255)).unwrap();
        assert_eq!(pm.pixel(0, 0).unwrap().alpha(), 0, "rounded corner");
        assert_eq!(pm.pixel(16, 16).unwrap().alpha(), 255);
    }
}
