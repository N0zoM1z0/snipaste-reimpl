//! Snip history records (our format): the captured desktop, the selection
//! and the annotations, so `,` / `.` can replay earlier snips.

use std::path::{Path, PathBuf};

use sp_core::Rect;
use sp_formats::datastream::{Reader, Writer};
use sp_image::Image;
use sp_paint::Item;

const MAGIC: &[u8; 4] = b"SPRH";
const VERSION: u32 = 1;
const EXT: &str = "sprec";

pub struct Record {
    pub created_ms: i64,
    /// Desktop origin in screen coordinates when captured.
    pub origin: (i32, i32),
    pub selection: Rect,
    pub screen: Image,
    pub items: Vec<Item>,
}

pub fn encode(rec: &Record) -> Vec<u8> {
    let png = sp_image::codec::encode_png(
        &rec.screen,
        &sp_image::codec::PngOptions { compression: sp_image::codec::PngCompression::Fast, drop_opaque_alpha: true, ..Default::default() },
    )
    .unwrap_or_default();
    let mut w = Writer::new();
    w.buf.extend_from_slice(MAGIC);
    w.u32(VERSION).i64(rec.created_ms).i32(rec.origin.0).i32(rec.origin.1);
    w.i32(rec.selection.x).i32(rec.selection.y).i32(rec.selection.width).i32(rec.selection.height);
    w.qbytearray(Some(&png)).qbytearray(Some(&sp_paint::codec::encode(rec.items.iter())));
    w.buf
}

pub fn decode(data: &[u8]) -> Option<Record> {
    if data.get(..4)? != MAGIC {
        return None;
    }
    let mut r = Reader::new(&data[4..]);
    if r.u32().ok()? > VERSION {
        return None;
    }
    let created_ms = r.i64().ok()?;
    let origin = (r.i32().ok()?, r.i32().ok()?);
    let selection = Rect::new(r.i32().ok()?, r.i32().ok()?, r.i32().ok()?, r.i32().ok()?);
    let png = r.qbytearray().ok()??;
    let items = sp_paint::codec::decode(r.qbytearray().ok()??).ok()?;
    let screen = sp_image::codec::decode(png).ok()?.converted(sp_image::Order::Bgra);
    Some(Record { created_ms, origin, selection, screen, items })
}

/// Record files, oldest first.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == EXT)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Writes a record (atomically) and drops the oldest beyond `keep`.
pub fn save(dir: &Path, rec: &Record, keep: usize) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let next = list(dir)
        .last()
        .and_then(|p| p.file_stem()?.to_str()?.parse::<u64>().ok())
        .map_or(1, |n| n + 1);
    let path = dir.join(format!("{next:08}.{EXT}"));
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, encode(rec))?;
    std::fs::rename(&tmp, &path)?;
    let all = list(dir);
    for old in all.iter().take(all.len().saturating_sub(keep)) {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// Imports the reference's snip records (`*.sp1`) from `src` (a Snipaste
/// folder, its `history` folder or `history/snip`) into our records in
/// `dst`, oldest first, so `,` / `.` reach them. The reference stores the
/// selection in desktop coordinates; `origin` is the desktop's top-left now.
/// Annotations come along (the reference keeps them as an undo stack, which
/// is converted to ours). Returns (imported, skipped).
pub fn import_reference(src: &Path, dst: &Path, keep: usize, origin: (i32, i32)) -> (usize, usize) {
    let sp1 = |d: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(d)
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sp1"))).collect())
            .unwrap_or_default()
    };
    let files = [src.join("history").join("snip"), src.join("snip"), src.to_path_buf()].iter().map(|d| sp1(d)).find(|f| !f.is_empty()).unwrap_or_default();
    let mut recs: Vec<(i64, PathBuf)> = files
        .into_iter()
        .map(|p| {
            let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
            (t, p)
        })
        .collect();
    recs.sort();
    // Only the newest `keep` matter (older ones would be dropped again).
    let skip_old = recs.len().saturating_sub(keep.max(1));
    let (mut done, mut skipped) = (0, skip_old);
    for (mtime, path) in recs.into_iter().skip(skip_old) {
        let Ok(data) = std::fs::read(&path) else {
            skipped += 1;
            continue;
        };
        let Ok(r) = sp_formats::reference::SnipRecord::parse(&data) else {
            skipped += 1;
            continue;
        };
        let Ok(screen) = sp_image::codec::decode(r.desktop_png) else {
            skipped += 1;
            continue;
        };
        let screen = screen.converted(sp_image::Order::Bgra);
        let bounds = Rect::new(0, 0, screen.width() as i32, screen.height() as i32);
        let sel = r.selection;
        let selection = if bounds.intersect(sel) == Some(sel) { sel } else { Rect::new(sel.x - origin.0, sel.y - origin.1, sel.width, sel.height) };
        let created_ms = r.scene.as_ref().map_or(mtime, |s| s.created_ms);
        let items = r.annotations().map(|s| crate::refimport::items(&s)).unwrap_or_default();
        let rec = Record { created_ms, origin, selection, screen, items };
        if save(dst, &rec, keep).is_ok() {
            done += 1;
        } else {
            skipped += 1;
        }
    }
    (done, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_records_import() {
        let base = std::env::temp_dir().join(format!("sp-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("Snipaste").join("history").join("snip");
        std::fs::create_dir_all(&src).unwrap();
        let desk = Image::filled(64, 48, sp_image::Order::Bgra, sp_core::Rgba::rgb(9, 8, 7));
        let png = sp_image::codec::encode_png(&desk, &Default::default()).unwrap();
        let mut scene = Writer::new();
        scene.i64(1_796_450_065_029).bool(false).i32(0);
        scene.qrectf(sp_formats::datastream::RectF { x: 0.0, y: 0.0, width: 0.0, height: 0.0 });
        scene.qimage_png(None).qimage_png(None);
        scene.i32(0).i32(0).i32(0);
        let mut w = Writer::new();
        w.qstring(Some("SNIPASTE-SNIP")).u32(201).qimage_png(Some(&png)).f64(0.0);
        w.qrect(Rect::new(10, 5, 30, 20)).i32(0).qbytearray(Some(&scene.buf));
        std::fs::write(src.join("004i8.sp1"), &w.buf).unwrap();
        std::fs::write(src.join("004i9.sp1"), b"not a record").unwrap();
        let dst = base.join("ours");
        assert_eq!(import_reference(&base.join("Snipaste"), &dst, 20, (0, 0)), (1, 1));
        let files = list(&dst);
        let rec = decode(&std::fs::read(&files[0]).unwrap()).unwrap();
        assert_eq!(rec.selection, Rect::new(10, 5, 30, 20));
        assert_eq!(rec.created_ms, 1_796_450_065_029);
        assert_eq!(rec.screen.pixel(63, 47), sp_core::Rgba::rgb(9, 8, 7));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn records_round_trip_and_rotate() {
        let dir = std::env::temp_dir().join(format!("sp-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let screen = Image::filled(40, 30, sp_image::Order::Bgra, sp_core::Rgba::rgb(1, 2, 3));
        let item = Item::new(sp_paint::ItemKind::Number {
            center: sp_paint::Pt::new(5.0, 5.0),
            radius: 4.0,
            value: 1,
            group: 0,
            color: sp_core::Rgba::rgb(255, 0, 0),
            text_color: sp_core::Rgba::WHITE,
        });
        for i in 0..5 {
            let rec = Record { created_ms: i, origin: (-10, 0), selection: Rect::new(1, 2, 3, 4), screen: screen.clone(), items: vec![item.clone()] };
            save(&dir, &rec, 3).unwrap();
        }
        let files = list(&dir);
        assert_eq!(files.len(), 3);
        let rec = decode(&std::fs::read(files.last().unwrap()).unwrap()).unwrap();
        assert_eq!(rec.created_ms, 4);
        assert_eq!(rec.origin, (-10, 0));
        assert_eq!(rec.selection, Rect::new(1, 2, 3, 4));
        assert_eq!(rec.screen.pixel(39, 29), sp_core::Rgba::rgb(1, 2, 3));
        assert_eq!(rec.items, vec![item]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod user_records {
    /// SP_IMPORT_DIR=<reference folder>: its newest 3 snip records import
    /// into a temporary folder (diagnostics; the source is only read).
    #[test]
    fn reference_folder_imports() {
        let Some(src) = std::env::var_os("SP_IMPORT_DIR") else { return };
        let dst = std::env::temp_dir().join(format!("sp-import-real-{}", std::process::id()));
        let (done, skipped) = super::import_reference(std::path::Path::new(&src), &dst, 3, (0, 0));
        for f in super::list(&dst) {
            let r = super::decode(&std::fs::read(&f).unwrap()).unwrap();
            eprintln!("{}: {}x{} sel {:?} at {}", f.display(), r.screen.width(), r.screen.height(), r.selection, r.created_ms);
        }
        eprintln!("imported {done}, skipped {skipped}");
        let _ = std::fs::remove_dir_all(&dst);
        assert!(done > 0);
    }

    /// SP_HISTORY_DIR=<dir>: every record there decodes (diagnostics).
    #[test]
    fn records_in_a_folder_decode() {
        let Some(dir) = std::env::var_os("SP_HISTORY_DIR") else { return };
        for f in super::list(std::path::Path::new(&dir)) {
            let data = std::fs::read(&f).unwrap();
            match super::decode(&data) {
                Some(r) => eprintln!("{}: ok {}x{} sel {:?} items {}", f.display(), r.screen.width(), r.screen.height(), r.selection, r.items.len()),
                None => eprintln!("{}: DECODE FAILED ({} bytes, head {:02x?})", f.display(), data.len(), &data[..data.len().min(24)]),
            }
        }
    }
}
