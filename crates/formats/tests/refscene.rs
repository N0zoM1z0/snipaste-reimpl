//! The reference's group files and scenes. `synthetic.sp2` was built from
//! the layout in 04-data-formats.md (no reference data): two windows in
//! the main block, one appended; a scene whose undo stack adds a
//! rectangle (then moves it), a text, an arrow (deleted) and a marker
//! (undone).

use sp_formats::refscene::{self, RefItem};

#[test]
fn synthetic_group_file() {
    let data = include_bytes!("data/synthetic.sp2");
    let (shown, windows) = refscene::group(data).unwrap();
    assert!(shown);
    assert_eq!(windows.len(), 3);
    let w = &windows[0];
    assert_eq!(w.image_file, "Snipaste_2026-12-05_10-00-00.png");
    assert_eq!((w.zoom, w.rotation, w.mirror_v, w.pos, w.activation), (0.5, 90, true, (100, 200), 3));
    assert!(w.smooth && w.shadow && w.topmost && !w.animated);
    assert!(windows[1].animated && windows[1].image_file.ends_with("@2x.gif"));
    let kinds: Vec<i32> = w.scene.items.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, [1, 7], "added and not deleted or undone, in z order");
    let rect: &RefItem = &w.scene.items[0];
    assert_eq!(rect.sub_shape, 1);
    assert_eq!(rect.to_scene(rect.points[0]), (30.0, 40.0));
    assert_eq!(rect.to_scene(rect.points[1]), (130.0, 90.0));
    let text = &w.scene.items[1];
    assert_eq!(text.text, "hello");
    assert_eq!(text.font.as_ref().unwrap().family, "Arial");
    assert_eq!(text.to_scene(text.points[0]), (5.0, 60.0));
}

#[test]
fn transforms_compose_like_qt() {
    let it = RefItem { pos: (10.0, 20.0), origin: (5.0, 5.0), scale: 2.0, rotation: 90.0, transform: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], ..Default::default() };
    // (6, 5): 1 right of the origin → scaled to 2 → rotated down → (5, 7) → + pos.
    let (x, y) = it.to_scene((6.0, 5.0));
    assert!((x - 15.0).abs() < 1e-9 && (y - 27.0).abs() < 1e-9, "{x} {y}");
}

/// SP_REFERENCE_DIR=<Snipaste folder>: every snip record's scene parses
/// (the files are only read).
#[test]
fn reference_snip_scenes() {
    let Some(dir) = std::env::var_os("SP_REFERENCE_DIR") else { return };
    let snip = std::path::Path::new(&dir).join("history").join("snip");
    let mut n = 0;
    for e in std::fs::read_dir(snip).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_none_or(|x| x != "sp1") {
            continue;
        }
        let data = std::fs::read(&p).unwrap();
        let rec = sp_formats::reference::SnipRecord::parse(&data).unwrap();
        let scene = rec.annotations().unwrap_or_else(|e| panic!("{}: {e:?}", p.display()));
        eprintln!("{}: {} item(s) {:?}", p.display(), scene.items.len(), scene.items.iter().map(|i| i.kind).collect::<Vec<_>>());
        n += 1;
    }
    assert!(n > 0);
}
