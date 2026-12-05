//! Rendering tests: behavioural assertions plus golden images produced by
//! this renderer (regression checks). Regenerate goldens with
//! `SP_UPDATE_GOLDEN=1 cargo test -p sp-paint --test render`.

use sp_core::{Rect, Rgba};
use sp_image::codec::{PngOptions, decode, encode_png};
use sp_image::{Image, Order};
use sp_paint::text::BoxShaper;
use sp_paint::*;

const W: u32 = 160;
const H: u32 = 120;

/// A busy background: gradient plus a dark grid, so effects are visible.
fn background(order: Order) -> Image {
    let mut img = Image::new(W, H, order);
    for y in 0..H {
        for x in 0..W {
            let grid = x % 16 == 0 || y % 16 == 0;
            let c = if grid { Rgba::rgb(30, 30, 30) } else { Rgba::rgb((x * 255 / W) as u8, (y * 255 / H) as u8, 200) };
            img.set_pixel(x, y, c);
        }
    }
    img
}

fn pen(c: Rgba, w: f32) -> Pen {
    Pen { color: c, width: w, dash: Dash::Solid }
}

fn draw(items: &[Item], order: Order) -> (Image, Image) {
    let original = background(order);
    let ctx = RenderContext { original: &original, shaper: &BoxShaper };
    let out = render_all(items.iter(), &ctx);
    (original, out)
}

fn golden(name: &str, img: &Image) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.png"));
    let rgba = img.clone().converted(Order::Rgba);
    if std::env::var_os("SP_UPDATE_GOLDEN").is_some() || !path.exists() {
        std::fs::write(&path, encode_png(&rgba, &PngOptions::default()).unwrap()).unwrap();
        return;
    }
    let expected = decode(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!((expected.width(), expected.height()), (rgba.width(), rgba.height()), "{name}: size");
    // Allow ±1 per channel for rounding differences across CPUs.
    let max = expected.data().iter().zip(rgba.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    assert!(max <= 1, "{name}: differs from golden by {max}");
}

fn all_tools() -> Vec<Item> {
    let red = Rgba::rgb(237, 28, 36);
    let blue = Rgba::rgb(0, 112, 192);
    vec![
        Item::new(ItemKind::Shape { shape: Shape::Rect, bounds: Box2::new(8.0, 8.0, 40.0, 24.0), pen: pen(red, 3.0), fill: Fill::Outline, fill_color: Rgba::WHITE, corner_radius: 0.0 }),
        Item::new(ItemKind::Shape { shape: Shape::Ellipse, bounds: Box2::new(56.0, 8.0, 40.0, 24.0), pen: pen(blue, 2.0), fill: Fill::FillWithStroke, fill_color: Rgba::rgba(255, 255, 0, 160), corner_radius: 0.0 }),
        Item { rotation: 20.0, ..Item::new(ItemKind::Shape { shape: Shape::Rect, bounds: Box2::new(104.0, 8.0, 44.0, 24.0), pen: pen(red, 2.0), fill: Fill::Outline, fill_color: Rgba::WHITE, corner_radius: 8.0 }) },
        Item::new(ItemKind::Line { points: vec![Pt::new(8.0, 44.0), Pt::new(60.0, 60.0)], pen: pen(red, 3.0), start: LineEnd::None, end: LineEnd::Arrow }),
        Item::new(ItemKind::Line { points: vec![Pt::new(70.0, 44.0), Pt::new(100.0, 60.0), Pt::new(130.0, 44.0)], pen: Pen { dash: Dash::Dashed, ..pen(blue, 2.0) }, start: LineEnd::HollowArrow, end: LineEnd::OpenArrow }),
        Item::new(ItemKind::Pencil { points: (0..30).map(|i| Pt::new(8.0 + i as f32 * 2.0, 80.0 + (i as f32 * 0.5).sin() * 8.0)).collect(), pen: pen(blue, 2.5), smooth: true }),
        Item::new(ItemKind::Marker { area: Area::Brush { points: vec![Pt::new(80.0, 76.0), Pt::new(150.0, 76.0), Pt::new(80.0, 80.0)], width: 10.0 }, color: Rgba::rgba(255, 255, 0, 110) }),
        Item::new(ItemKind::Effect { area: Area::Shape { shape: Shape::Rect, bounds: Box2::new(8.0, 94.0, 36.0, 22.0) }, effect: EffectKind::Mosaic { tile: 6 } }),
        Item::new(ItemKind::Effect { area: Area::Shape { shape: Shape::Ellipse, bounds: Box2::new(50.0, 94.0, 36.0, 22.0) }, effect: EffectKind::Blur { radius: 10.0 } }),
        Item::new(ItemKind::Text { text: "Hi\nok".into(), origin: Pt::new(96.0, 90.0), style: TextStyle { font: FontSpec { size: 10.0, ..Default::default() }, color: red, outline: Some((Rgba::WHITE, 1.0)), background: None, shadow: false } }),
        Item::new(ItemKind::Number { center: Pt::new(140.0, 104.0), radius: 9.0, value: 3, group: 0, color: red, text_color: Rgba::WHITE }),
    ]
}

#[test]
fn every_tool_matches_golden() {
    let (_, out) = draw(&all_tools(), Order::Rgba);
    golden("all_tools", &out);
}

#[test]
fn bgra_renders_the_same_colors() {
    let (_, rgba) = draw(&all_tools(), Order::Rgba);
    let (_, bgra) = draw(&all_tools(), Order::Bgra);
    let back = bgra.converted(Order::Rgba);
    let max = rgba.data().iter().zip(back.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(max <= 1, "BGRA rendering differs by {max}");
}

#[test]
fn shapes_draw_where_expected() {
    let red = Rgba::rgb(255, 0, 0);
    let rect = Item::new(ItemKind::Shape { shape: Shape::Rect, bounds: Box2::new(20.0, 20.0, 40.0, 30.0), pen: pen(red, 4.0), fill: Fill::Outline, fill_color: Rgba::WHITE, corner_radius: 0.0 });
    let (original, out) = draw(&[rect], Order::Rgba);
    assert_eq!(out.pixel(20, 35), red); // on the left edge
    assert_eq!(out.pixel(40, 35), original.pixel(40, 35)); // inside, untouched
    assert_eq!(out.pixel(5, 5), original.pixel(5, 5));
}

#[test]
fn eraser_restores_the_original_under_annotations() {
    let red = Rgba::rgb(255, 0, 0);
    let fill = Item::new(ItemKind::Shape { shape: Shape::Rect, bounds: Box2::new(10.0, 10.0, 60.0, 60.0), pen: pen(red, 1.0), fill: Fill::Filled, fill_color: red, corner_radius: 0.0 });
    let eraser = Item::new(ItemKind::Eraser { area: Area::Shape { shape: Shape::Rect, bounds: Box2::new(30.0, 30.0, 20.0, 20.0) } });
    let (original, out) = draw(&[fill, eraser], Order::Rgba);
    assert_eq!(out.pixel(40, 40), original.pixel(40, 40));
    assert_eq!(out.pixel(15, 15), red);
}

#[test]
fn marker_strokes_do_not_darken_where_they_overlap() {
    let m = Item::new(ItemKind::Marker { area: Area::Brush { points: vec![Pt::new(10.0, 50.0), Pt::new(100.0, 50.0), Pt::new(10.0, 50.0)], width: 12.0 }, color: Rgba::rgba(255, 255, 0, 100) });
    let once = Item::new(ItemKind::Marker { area: Area::Brush { points: vec![Pt::new(10.0, 50.0), Pt::new(100.0, 50.0)], width: 12.0 }, color: Rgba::rgba(255, 255, 0, 100) });
    let (_, a) = draw(&[m], Order::Rgba);
    let (_, b) = draw(&[once], Order::Rgba);
    assert_eq!(a.pixel(50, 50), b.pixel(50, 50));
}

#[test]
fn partial_renders_match_full_renders() {
    // Dirty-rectangle rendering must equal a full render inside the clip,
    // including effects that read pixels outside the clip.
    let items = all_tools();
    let (original, full) = draw(&items, Order::Bgra);
    let ctx = RenderContext { original: &original, shaper: &BoxShaper };
    for clip in [Rect::new(0, 90, 70, 30), Rect::new(20, 100, 40, 10), Rect::new(60, 40, 50, 50), Rect::new(0, 0, 160, 120)] {
        let mut partial = original.clone();
        render(items.iter(), &ctx, &mut partial, clip);
        for y in clip.y..clip.bottom() {
            for x in clip.x..clip.right() {
                assert_eq!(partial.pixel_raw(x as u32, y as u32), full.pixel_raw(x as u32, y as u32), "{clip:?} at {x},{y}");
            }
        }
    }
}

#[test]
fn scene_undo_redo_and_numbers() {
    let mut scene = Scene::new();
    let red = Rgba::rgb(255, 0, 0);
    let num = |v: i32, g: u32| Item::new(ItemKind::Number { center: Pt::new(10.0, 10.0), radius: 8.0, value: v, group: g, color: red, text_color: Rgba::WHITE });
    assert_eq!(scene.next_number(0, 1), 1);
    let a = scene.add(num(1, 0));
    let b = scene.add(num(2, 0));
    scene.add(num(5, 1));
    assert_eq!(scene.next_number(0, 1), 3);
    assert_eq!(scene.next_number(1, 1), 6);
    let mut moved = scene.get(a).unwrap().clone();
    moved.translate(5.0, 0.0);
    scene.modify(a, moved.clone());
    scene.delete(&[b]);
    assert_eq!(scene.len(), 2);
    assert!(scene.undo()); // delete
    assert_eq!(scene.len(), 3);
    assert!(scene.undo()); // modify
    assert_ne!(scene.get(a), Some(&moved));
    assert!(scene.redo());
    assert_eq!(scene.get(a), Some(&moved));
    scene.batch(|s| {
        s.add(num(7, 0));
        s.add(num(8, 0));
    });
    assert_eq!(scene.len(), 5);
    assert!(scene.undo()); // the whole batch
    assert_eq!(scene.len(), 3);
    // Order is preserved through delete/undo.
    let ids: Vec<ItemId> = scene.items().map(|(id, _)| id).collect();
    scene.delete(&ids[..1]);
    scene.undo();
    assert_eq!(scene.items().map(|(id, _)| id).collect::<Vec<_>>(), ids);
    scene.clear_all();
    assert!(scene.is_empty() && !scene.can_undo());
}

#[test]
fn hit_testing() {
    let red = Rgba::rgb(255, 0, 0);
    let mut scene = Scene::new();
    let outline = scene.add(Item::new(ItemKind::Shape { shape: Shape::Rect, bounds: Box2::new(10.0, 10.0, 50.0, 50.0), pen: pen(red, 2.0), fill: Fill::Outline, fill_color: red, corner_radius: 0.0 }));
    let line = scene.add(Item::new(ItemKind::Line { points: vec![Pt::new(0.0, 100.0), Pt::new(100.0, 100.0)], pen: pen(red, 4.0), start: LineEnd::None, end: LineEnd::Arrow }));
    assert_eq!(scene.item_at(Pt::new(11.0, 30.0), 2.0), Some(outline));
    assert_eq!(scene.item_at(Pt::new(35.0, 35.0), 2.0), None); // inside an outline
    assert_eq!(scene.item_at(Pt::new(50.0, 103.0), 2.0), Some(line));
    // Rotation is taken into account.
    let rotated = Item { rotation: 90.0, ..Item::new(ItemKind::Line { points: vec![Pt::new(0.0, 50.0), Pt::new(100.0, 50.0)], pen: pen(red, 2.0), start: LineEnd::None, end: LineEnd::None }) };
    assert!(sp_paint::hit::hit_test(&rotated, Pt::new(50.0, 10.0), 1.0));
    assert!(!sp_paint::hit::hit_test(&rotated, Pt::new(10.0, 50.0), 1.0));
}


#[test]
fn items_round_trip_through_the_codec() {
    let items = all_tools();
    let back = sp_paint::codec::decode(&sp_paint::codec::encode(items.iter())).unwrap();
    assert_eq!(back.len(), items.len());
    for (a, b) in items.iter().zip(&back) {
        // f32 → f64 → f32 is exact, so items compare equal.
        assert_eq!(a, b);
    }
}
