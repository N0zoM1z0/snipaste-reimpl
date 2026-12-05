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

#[cfg(test)]
mod tests {
    use super::*;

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
