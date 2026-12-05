use crate::datastream::{RectF, Reader, Writer};
use crate::reference::*;
use sp_core::{Rect, Rgba};

/// A minimal valid PNG (1×1, from sp-image would add a dependency; hand-made).
fn tiny_png() -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(&b"IHDR"[..], &[0u8, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0][..]), (b"IDAT", &[0x78, 0x9c, 0x62, 0, 0, 0, 0, 5, 0, 1][..]), (b"IEND", &[][..])] {
        p.extend_from_slice(&(data.len() as u32).to_be_bytes());
        p.extend_from_slice(kind);
        p.extend_from_slice(data);
        p.extend_from_slice(&[0, 0, 0, 0]); // CRC not checked by the reader
    }
    p
}

fn snip_record(version: u32, commands: i32) -> Vec<u8> {
    let png = tiny_png();
    let mut scene = Writer::new();
    scene.i64(1_796_450_065_029).bool(false).i32(0);
    scene.qrectf(RectF { x: 1996.0, y: 532.0, width: 48.0, height: 48.0 });
    scene.qimage_png(None).qimage_png(Some(&png));
    scene.i32(commands).i32(0).i32(0);
    let mut w = Writer::new();
    w.qstring(Some(MAGIC_SNIP)).u32(version).qimage_png(Some(&png)).f64(0.0);
    w.qrect(Rect::new(352, 226, 1858, 1046)).i32(0).qbytearray(Some(&scene.buf));
    w.buf
}

#[test]
fn primitives_round_trip() {
    let mut w = Writer::new();
    w.qstring(Some("截图 ok")).qstring(None).qbytearray(Some(b"ab")).qbytearray(None);
    w.qrect(Rect::new(-5, 10, 20, 30)).qcolor(Some(Rgba::rgb(237, 28, 36))).qcolor(None).f64(2.4).i64(-7);
    let mut r = Reader::new(&w.buf);
    assert_eq!(r.qstring().unwrap().as_deref(), Some("截图 ok"));
    assert_eq!(r.qstring().unwrap(), None);
    assert_eq!(r.qbytearray().unwrap(), Some(&b"ab"[..]));
    assert_eq!(r.qbytearray().unwrap(), None);
    assert_eq!(r.qrect().unwrap(), Rect::new(-5, 10, 20, 30));
    assert_eq!(r.qcolor().unwrap(), Some(Rgba::rgb(237, 28, 36)));
    assert_eq!(r.qcolor().unwrap(), None);
    assert_eq!(r.f64().unwrap(), 2.4);
    assert_eq!(r.i64().unwrap(), -7);
    assert!(r.at_end());
    assert!(r.u8().is_err());
    // The default pen record seen in .sp0 files.
    assert_eq!(&Writer::new().qcolor(Some(Rgba::rgb(237, 28, 36))).buf[..], &[1, 0xff, 0xff, 0xed, 0xed, 0x1c, 0x1c, 0x24, 0x24, 0, 0]);
}

#[test]
fn snip_record_layout() {
    let data = snip_record(201, 0);
    assert_eq!(sniff(&data), Some((RecordKind::Snip, 201)));
    let rec = SnipRecord::parse(&data).unwrap();
    assert_eq!(rec.selection, Rect::new(352, 226, 1858, 1046));
    assert_eq!(rec.desktop_png, &tiny_png()[..]);
    let scene = rec.scene.unwrap();
    assert_eq!(scene.created_ms, 1_796_450_065_029);
    assert_eq!(scene.cursor_rect, RectF { x: 1996.0, y: 532.0, width: 48.0, height: 48.0 });
    assert_eq!(scene.cursor_png, Some(&tiny_png()[..]));
    assert_eq!(scene.command_count, 0);
    assert_eq!(scene.commands_raw.len(), 8);
}

#[test]
fn rejects_bad_versions_and_magic() {
    assert!(SnipRecord::parse(&snip_record(202, 0)).is_err());
    assert!(SnipRecord::parse(&snip_record(99, 0)).is_err());
    assert_eq!(sniff(b"garbage"), None);
    let mut g = Writer::new();
    g.qstring(Some(MAGIC_GROUP)).u32(193);
    let mut header = Writer::new();
    header.bool(true).i32(0).u32(193);
    g.qbytearray(Some(&header.buf));
    let group = GroupRecord::parse(&g.buf).unwrap();
    assert!(group.header_flag);
    assert!(group.windows_raw.is_empty());
    assert_eq!(g.buf.len(), 49, "an empty group file is 49 bytes");
}
