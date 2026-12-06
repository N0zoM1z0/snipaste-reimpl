use sp_core::{Point, Rect, Rgba};
use sp_image::{Image, Order};
use sp_paint::Pt;
use sp_paint::text::BoxShaper;
use sp_snip::*;

const W: u32 = 1200;
const H: u32 = 800;

fn screen() -> Image {
    let mut img = Image::new(W, H, Order::Bgra);
    for y in 0..H {
        for x in 0..W {
            let c = if (100..500).contains(&x) && (100..400).contains(&y) { Rgba::rgb(240, 240, 240) } else { Rgba::rgb((x / 5) as u8, (y / 4) as u8, 120) };
            img.set_pixel(x, y, c);
        }
    }
    img
}

fn snipper() -> Snipper {
    snipper_with(SnipConfig::default())
}

fn snipper_with(cfg: SnipConfig) -> Snipper {
    let regions = Regions {
        regions: vec![
            Region { rect: Rect::new(100, 100, 400, 300), depth: 0, window: 0 },
            Region { rect: Rect::new(120, 130, 120, 40), depth: 1, window: 0 },
            Region { rect: Rect::new(0, 0, 1200, 800), depth: 0, window: 1 },
        ],
    };
    let src = SnipSource { screen: screen(), monitors: vec![Monitor { rect: Rect::new(0, 0, W as i32, H as i32), scale: 1.0 }], regions, cursor: None };
    Snipper::new(src, cfg)
}

fn p(x: f32, y: f32) -> Pt {
    Pt::new(x, y)
}

fn drag(s: &mut Snipper, a: Pt, b: Pt, m: Mods) -> Vec<Effect> {
    let mut fx = s.handle(Input::Move(a));
    fx.extend(s.handle(Input::Down(a, Button::Left, m)));
    fx.extend(s.handle(Input::Move(Pt::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0))));
    fx.extend(s.handle(Input::Move(b)));
    fx.extend(s.handle(Input::Up(b, Button::Left, m)));
    fx
}

fn finishes(fx: &[Effect]) -> Vec<OutputKind> {
    fx.iter().filter_map(|e| if let Effect::Finish { kind, .. } = e { Some(*kind) } else { None }).collect()
}

#[test]
fn click_takes_the_detected_region_and_tab_switches_to_windows() {
    // Element detection is the default: the child window under the cursor.
    let mut s = snipper();
    s.handle(Input::Move(p(150.0, 150.0)));
    s.handle(Input::Down(p(150.0, 150.0), Button::Left, Mods::NONE));
    s.handle(Input::Up(p(150.0, 150.0), Button::Left, Mods::NONE));
    assert_eq!(s.selection(), Some(Rect::new(120, 130, 120, 40)));
    // Tab: whole windows.
    let mut s = snipper();
    s.handle(Input::KeyDown(Key::Tab, Mods::NONE));
    s.handle(Input::Move(p(150.0, 150.0)));
    s.handle(Input::Down(p(150.0, 150.0), Button::Left, Mods::NONE));
    s.handle(Input::Up(p(150.0, 150.0), Button::Left, Mods::NONE));
    assert_eq!(s.selection(), Some(Rect::new(100, 100, 400, 300)));
}

#[test]
fn drag_selects_and_shift_makes_a_square() {
    let mut s = snipper();
    drag(&mut s, p(600.0, 500.0), p(800.0, 560.0), Mods::NONE);
    assert_eq!(s.selection(), Some(Rect::new(600, 500, 200, 60)));
    let mut s = snipper();
    s.handle(Input::KeyDown(Key::Shift, Mods::SHIFT));
    drag(&mut s, p(600.0, 500.0), p(800.0, 560.0), Mods::SHIFT);
    assert_eq!(s.selection(), Some(Rect::new(600, 500, 200, 200)));
}

#[test]
fn resize_move_and_keyboard_adjustments() {
    let mut s = snipper();
    drag(&mut s, p(600.0, 500.0), p(800.0, 600.0), Mods::NONE);
    // Bottom-right corner handle.
    drag(&mut s, p(800.0, 600.0), p(850.0, 650.0), Mods::NONE);
    assert_eq!(s.selection(), Some(Rect::new(600, 500, 250, 150)));
    // Move from the inside.
    drag(&mut s, p(700.0, 550.0), p(710.0, 540.0), Mods::NONE);
    assert_eq!(s.selection(), Some(Rect::new(610, 490, 250, 150)));
    s.handle(Input::KeyDown(Key::Left, Mods::NONE));
    assert_eq!(s.selection(), Some(Rect::new(609, 490, 250, 150)));
    s.handle(Input::KeyDown(Key::Right, Mods::CTRL));
    assert_eq!(s.selection(), Some(Rect::new(609, 490, 251, 150)));
    s.handle(Input::KeyDown(Key::Char('a'), Mods::CTRL));
    assert_eq!(s.selection(), Some(Rect::new(0, 0, 1200, 800)));
}

#[test]
fn outputs_from_keys_mouse_and_toolbar() {
    let mut s = snipper();
    assert!(s.handle(Input::KeyDown(Key::Esc, Mods::NONE)).contains(&Effect::Abort));
    drag(&mut s, p(600.0, 500.0), p(800.0, 600.0), Mods::NONE);
    assert_eq!(finishes(&s.handle(Input::KeyDown(Key::Enter, Mods::NONE))), [OutputKind::Copy]);
    assert_eq!(finishes(&s.handle(Input::KeyDown(Key::Char('s'), Mods::CTRL_SHIFT))), [OutputKind::QuickSave]);
    assert_eq!(finishes(&s.handle(Input::KeyDown(Key::Char('t'), Mods::CTRL))), [OutputKind::Pin]);
    assert_eq!(finishes(&s.handle(Input::DoubleClick(p(700.0, 550.0), Button::Left, Mods::NONE))), [OutputKind::Copy]);
    assert_eq!(finishes(&s.handle(Input::Down(p(700.0, 550.0), Button::Middle, Mods::NONE))), [OutputKind::Pin]);
    // Toolbar under the selection, right-aligned: the last button is Copy.
    let tb = sp_snip::toolbar::layout_toolbar(Rect::new(600, 500, 200, 100), Rect::new(0, 0, 1200, 800), 1.0);
    let (_, copy) = *tb.items.last().unwrap();
    let c = Pt::new((copy.x + copy.width / 2) as f32, (copy.y + copy.height / 2) as f32);
    assert_eq!(finishes(&s.handle(Input::Down(c, Button::Left, Mods::NONE))), [OutputKind::Copy]);
    // Color and size go to the clipboard as text.
    let mut s = snipper();
    s.handle(Input::Move(p(10.0, 8.0)));
    let fx = s.handle(Input::KeyDown(Key::Char('c'), Mods::NONE));
    assert!(fx.contains(&Effect::CopyText("2, 2, 120".into())), "{fx:?}");
}

#[test]
fn drawing_undo_and_output_image() {
    let mut s = snipper();
    drag(&mut s, p(600.0, 500.0), p(800.0, 600.0), Mods::NONE);
    s.handle(Input::KeyDown(Key::Char('1'), Mods::CTRL)); // rectangle tool
    assert_eq!(s.tool(), Some(Tool::Shape));
    drag(&mut s, p(620.0, 520.0), p(700.0, 580.0), Mods::NONE);
    assert_eq!(s.scene.len(), 1);
    let out = s.output_image(&BoxShaper).unwrap();
    assert_eq!((out.width(), out.height()), (200, 100));
    // The red outline is in the output at the rectangle's left edge.
    assert_eq!(out.pixel(20, 40), Rgba::rgb(237, 28, 36));
    s.handle(Input::KeyDown(Key::Char('z'), Mods::CTRL));
    assert_eq!(s.scene.len(), 0);
    let out = s.output_image(&BoxShaper).unwrap();
    assert_eq!(out.pixel(20, 40), screen().pixel(620, 540));
    // Text goes through the shell's editor.
    s.handle(Input::KeyDown(Key::Char('t'), Mods::NONE));
    let fx = s.handle(Input::Down(p(650.0, 550.0), Button::Left, Mods::NONE));
    assert!(fx.iter().any(|e| matches!(e, Effect::EditText(_))));
    s.handle(Input::TextCommitted("hello".into()));
    assert_eq!(s.scene.len(), 1);
}

#[test]
fn partial_frames_equal_full_frames() {
    let mut s = snipper();
    drag(&mut s, p(600.0, 500.0), p(800.0, 600.0), Mods::NONE);
    s.handle(Input::KeyDown(Key::Char('1'), Mods::CTRL));
    drag(&mut s, p(620.0, 520.0), p(700.0, 580.0), Mods::NONE);
    s.handle(Input::Move(p(650.0, 560.0)));
    let mut full = Image::new(W, H, Order::Bgra);
    s.render(&mut full, Rect::new(0, 0, W as i32, H as i32), &BoxShaper);
    let mut partial = full.clone();
    partial.data_mut().iter_mut().for_each(|b| *b = 0);
    for (i, clip) in [Rect::new(0, 0, 700, 400), Rect::new(700, 0, 500, 400), Rect::new(0, 400, 600, 400), Rect::new(600, 400, 600, 400)].iter().enumerate() {
        s.render(&mut partial, *clip, &BoxShaper);
        let _ = i;
    }
    assert!(full == partial, "tiled rendering differs from a full frame");
}

#[test]
fn damage_covers_what_changes() {
    let mut s = snipper();
    let fx = s.handle(Input::Move(p(150.0, 150.0)));
    let rects: Vec<Rect> = fx.iter().filter_map(|e| if let Effect::Redraw(r) = e { Some(*r) } else { None }).collect();
    // The hovered region and the magnifier near the cursor are repainted.
    assert!(rects.iter().any(|r| r.contains(Point::new(120, 130))));
    assert!(rects.iter().any(|r| r.contains(Point::new(175, 175))));
}

#[test]
fn alt_tap_toggles_auxiliary_lines() {
    let full = Rect::new(0, 0, W as i32, H as i32);
    let render = |s: &Snipper| {
        let mut f = Image::new(W, H, Order::Bgra);
        s.render(&mut f, full, &BoxShaper);
        f
    };
    // Reference: same cursor position, no lines.
    let mut plain = snipper();
    plain.handle(Input::Move(p(300.0, 600.0)));
    let reference = render(&plain);

    let mut s = snipper();
    s.handle(Input::Move(p(300.0, 600.0)));
    s.handle(Input::KeyDown(Key::Alt, Mods::ALT));
    let fx = s.handle(Input::KeyUp(Key::Alt, Mods::NONE));
    let rects: Vec<Rect> = fx.iter().filter_map(|e| if let Effect::Redraw(r) = e { Some(*r) } else { None }).collect();
    assert!(rects.iter().any(|r| r.width == W as i32 && r.contains(Point::new(5, 600))), "{fx:?}");
    let on = render(&s);
    assert_ne!(on.pixel(5, 600), reference.pixel(5, 600), "horizontal line through the cursor");
    assert_ne!(on.pixel(300, 5), reference.pixel(300, 5), "vertical line through the cursor");
    assert_eq!(on.pixel(5, 590), reference.pixel(5, 590));
    // Alt used as a modifier (with a click) does not toggle.
    s.handle(Input::KeyDown(Key::Alt, Mods::ALT));
    s.handle(Input::Wheel(p(300.0, 600.0), 1.0, Mods::ALT));
    s.handle(Input::KeyDown(Key::Char('x'), Mods::ALT));
    s.handle(Input::KeyUp(Key::Alt, Mods::NONE));
    assert_ne!(render(&s).pixel(5, 600), reference.pixel(5, 600), "still on");
    // A second tap hides them again.
    s.handle(Input::KeyDown(Key::Alt, Mods::ALT));
    s.handle(Input::KeyUp(Key::Alt, Mods::NONE));
    assert_eq!(render(&s).pixel(5, 600), reference.pixel(5, 600));
}

#[test]
fn element_mode_asks_the_platform_one_question_at_a_time() {
    // No magnifier or tips: the test finds the highlight by unmasked pixels.
    let mut s = snipper_with(SnipConfig { magnifier: false, show_tips: false, detect_elements: false, animate_regions: false, ..SnipConfig::default() });
    let asks = |fx: &[Effect]| fx.iter().filter_map(|e| if let Effect::FindElements(p) = e { Some(*p) } else { None }).collect::<Vec<_>>();
    // Window mode never asks.
    assert!(asks(&s.handle(Input::Move(p(300.0, 300.0)))).is_empty());
    // Tab enters element mode and asks about the pointer.
    let fx = s.handle(Input::KeyDown(Key::Tab, Mods::NONE));
    assert_eq!(asks(&fx), [Point::new(300, 300)]);
    // While the question is out, moving does not ask again.
    assert!(asks(&s.handle(Input::Move(p(310.0, 305.0)))).is_empty());
    // The answer (for the old point) asks about where the pointer is now.
    let button = Rect::new(290, 290, 40, 30);
    let panel = Rect::new(280, 280, 200, 100);
    let fx = s.handle(Input::Elements(Point::new(300, 300), vec![button, panel]));
    assert_eq!(asks(&fx), [Point::new(310, 305)]);
    // The answer drives the highlight: deepest element first, the wheel walks out.
    s.handle(Input::Elements(Point::new(310, 305), vec![button, panel]));
    let (rects, _) = render_highlight(&mut s);
    assert_eq!(rects, button);
    s.handle(Input::Wheel(p(310.0, 305.0), 1.0, Mods::NONE));
    assert_eq!(render_highlight(&mut s).0, panel);
    s.handle(Input::Wheel(p(310.0, 305.0), 1.0, Mods::NONE));
    assert_eq!(render_highlight(&mut s).0, Rect::new(100, 100, 400, 300), "then the window");
    s.handle(Input::Wheel(p(310.0, 305.0), 1.0, Mods::NONE));
    assert_eq!(render_highlight(&mut s).0, Rect::new(100, 100, 400, 300), "no further than the window");
    // Where the answer does not reach, the snapshot's child windows are used.
    s.handle(Input::Wheel(p(310.0, 305.0), -1.0, Mods::NONE));
    s.handle(Input::Wheel(p(310.0, 305.0), -1.0, Mods::NONE));
    s.handle(Input::Move(p(150.0, 150.0)));
    s.handle(Input::Elements(Point::new(150, 150), vec![]));
    assert_eq!(render_highlight(&mut s).0, Rect::new(120, 130, 120, 40));
    // A click takes the highlighted element.
    s.handle(Input::Down(p(150.0, 150.0), Button::Left, Mods::NONE));
    s.handle(Input::Up(p(150.0, 150.0), Button::Left, Mods::NONE));
    assert_eq!(s.selection(), Some(Rect::new(120, 130, 120, 40)));
    assert!(asks(&s.handle(Input::Move(p(200.0, 200.0)))).is_empty(), "no questions once selected");
}

/// The highlighted (unmasked) rectangle, found by comparing a frame with the screenshot.
fn render_highlight(s: &mut Snipper) -> (Rect, Image) {
    let mut f = Image::new(W, H, Order::Bgra);
    s.render(&mut f, Rect::new(0, 0, W as i32, H as i32), &BoxShaper);
    let shot = screen();
    let (mut x0, mut y0, mut x1, mut y1) = (W as i32, H as i32, -1, -1);
    for y in 0..H {
        for x in 0..W {
            if f.pixel(x, y) == shot.pixel(x, y) {
                x0 = x0.min(x as i32);
                y0 = y0.min(y as i32);
                x1 = x1.max(x as i32);
                y1 = y1.max(y as i32);
            }
        }
    }
    (Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1), f)
}

fn wakes(fx: &[Effect]) -> Vec<u32> {
    fx.iter().filter_map(|e| if let Effect::Wake(ms) = e { Some(*ms) } else { None }).collect()
}

#[test]
fn regions_move_with_an_out_circ_transition() {
    let mut s = snipper_with(SnipConfig { magnifier: false, show_tips: false, ..SnipConfig::default() });
    // First region: shown at once.
    s.handle(Input::Move(p(150.0, 150.0)));
    assert_eq!(render_highlight(&mut s).0, Rect::new(120, 130, 120, 40));
    // To the window: a transition starts (a wake-up is requested) …
    let fx = s.handle(Input::Move(p(300.0, 300.0)));
    assert_eq!(wakes(&fx), [0]);
    s.handle(Input::Tick(1000));
    assert_eq!(render_highlight(&mut s).0, Rect::new(120, 130, 120, 40), "starts where it was");
    // … half-way in time it is well past half-way (out-circ) …
    let fx = s.handle(Input::Tick(1044));
    assert!(!wakes(&fx).is_empty(), "keeps animating");
    let mid = render_highlight(&mut s).0;
    assert!(mid.x < 120 && mid.x > 100 && mid.width > 120 && mid.width < 400, "{mid:?}");
    assert!(mid.x < 110, "out-circ: over half the way at half the time: {mid:?}");
    // … and lands on the target; clicks use the target all along.
    let fx = s.handle(Input::Tick(1100));
    assert!(wakes(&fx).is_empty());
    assert_eq!(render_highlight(&mut s).0, Rect::new(100, 100, 400, 300));
    // Without animation the highlight jumps.
    let mut s = snipper_with(SnipConfig { magnifier: false, show_tips: false, animate_regions: false, ..SnipConfig::default() });
    s.handle(Input::Move(p(150.0, 150.0)));
    let fx = s.handle(Input::Move(p(300.0, 300.0)));
    assert!(wakes(&fx).is_empty());
    assert_eq!(render_highlight(&mut s).0, Rect::new(100, 100, 400, 300));
}

#[test]
fn rechecks_refine_and_wheel_levels_hold() {
    let mut s = snipper_with(SnipConfig { magnifier: false, show_tips: false, animate_regions: false, ..SnipConfig::default() });
    let asks = |fx: &[Effect]| fx.iter().filter(|e| matches!(e, Effect::FindElements(_))).count();
    let at = Point::new(310, 305);
    let (button, panel) = (Rect::new(290, 290, 40, 30), Rect::new(280, 280, 200, 100));
    assert_eq!(asks(&s.handle(Input::Move(p(310.0, 305.0)))), 1);
    // The first answer only knows the panel (a lazily built tree) …
    let fx = s.handle(Input::Elements(at, vec![panel]));
    assert_eq!(wakes(&fx), [66], "a re-check is scheduled");
    assert_eq!(render_highlight(&mut s).0, panel);
    // … the re-check finds the button inside it: refined.
    assert_eq!(asks(&s.handle(Input::Tick(100))), 1);
    let fx = s.handle(Input::Elements(at, vec![button, panel]));
    assert_eq!(render_highlight(&mut s).0, button);
    // A last re-check that comes back coarser is ignored.
    assert_eq!(wakes(&fx), [66]);
    assert_eq!(asks(&s.handle(Input::Tick(200))), 1);
    let fx = s.handle(Input::Elements(at, vec![panel]));
    assert_eq!(render_highlight(&mut s).0, button);
    assert!(wakes(&fx).is_empty(), "no re-checks left");
    // Wheel up to the panel; moving inside it keeps the panel …
    s.handle(Input::Wheel(p(310.0, 305.0), 1.0, Mods::NONE));
    assert_eq!(render_highlight(&mut s).0, panel);
    s.handle(Input::Move(p(450.0, 360.0)));
    assert_eq!(render_highlight(&mut s).0, panel);
    // … leaving it goes back to the deepest region.
    s.handle(Input::Move(p(150.0, 150.0)));
    assert_eq!(render_highlight(&mut s).0, Rect::new(120, 130, 120, 40));
    // Window mode: wheel up does nothing, wheel down enters element mode.
    let mut s = snipper_with(SnipConfig { magnifier: false, show_tips: false, animate_regions: false, detect_elements: false, ..SnipConfig::default() });
    s.handle(Input::Move(p(150.0, 150.0)));
    assert_eq!(render_highlight(&mut s).0, Rect::new(100, 100, 400, 300));
    s.handle(Input::Wheel(p(150.0, 150.0), 1.0, Mods::NONE));
    assert_eq!(render_highlight(&mut s).0, Rect::new(100, 100, 400, 300));
    s.handle(Input::Wheel(p(150.0, 150.0), -1.0, Mods::NONE));
    assert_eq!(render_highlight(&mut s).0, Rect::new(120, 130, 120, 40));
}

fn click(s: &mut Snipper, x: f32, y: f32) -> Vec<Effect> {
    let mut fx = s.handle(Input::Move(p(x, y)));
    fx.extend(s.handle(Input::Down(p(x, y), Button::Left, Mods::NONE)));
    fx.extend(s.handle(Input::Up(p(x, y), Button::Left, Mods::NONE)));
    fx
}

fn remembered(fx: &[Effect], key: &str) -> Option<String> {
    fx.iter().find_map(|e| match e {
        Effect::Remember(k, v) if *k == key => Some(v.clone()),
        _ => None,
    })
}

#[test]
fn size_label_edits_size_locks_ratio_switches_units_and_corners() {
    let mut s = snipper();
    drag(&mut s, p(300.0, 300.0), p(700.0, 500.0), Mods::NONE);
    assert_eq!(s.selection(), Some(Rect::new(300, 300, 400, 200)));
    // The label sits above the selection: text 298..382, then unit, lock
    // and corner buttons, 22 px each, at y 276..296.
    let fx = click(&mut s, 340.5, 286.5);
    assert!(fx.iter().any(|e| matches!(e, Effect::EditArea { selection, .. } if *selection == Rect::new(300, 300, 400, 200))), "{fx:?}");
    s.handle(Input::SetArea(None, Some((300, 100))));
    assert_eq!(s.selection(), Some(Rect::new(300, 300, 300, 100)));
    // Lock the ratio (3:1): resizing and new selections keep it.
    let fx = click(&mut s, 415.5, 286.5);
    assert_eq!(remembered(&fx, "Snip/aspect_ratio").as_deref(), Some("300:100"));
    assert_eq!(s.cfg.aspect, Some(3.0));
    drag(&mut s, p(600.0, 400.0), p(690.0, 420.0), Mods::NONE);
    assert_eq!(s.selection(), Some(Rect::new(300, 300, 390, 130)));
    s.handle(Input::Down(p(50.0, 50.0), Button::Right, Mods::NONE));
    assert_eq!(s.selection(), None);
    drag(&mut s, p(100.0, 600.0), p(400.0, 650.0), Mods::NONE);
    assert_eq!(s.selection(), Some(Rect::new(100, 600, 300, 100)));
    // Corners: on (8 px), the wheel adjusts; units cycle px → dip.
    let fx = click(&mut s, 237.5, 586.5);
    assert_eq!(remembered(&fx, "Snip/corner_radius").as_deref(), Some("8"));
    let fx = s.handle(Input::Wheel(p(237.5, 586.5), 1.0, Mods::NONE));
    assert_eq!(remembered(&fx, "Snip/corner_radius").as_deref(), Some("9"));
    let fx = click(&mut s, 193.5, 586.5);
    assert_eq!(remembered(&fx, "Snip/size_unit").as_deref(), Some("dip"));
    assert_eq!(s.cfg.size_unit, SizeUnit::Dip);
    // Unlock.
    let fx = click(&mut s, 98.0 + 120.0 + 33.0, 586.5);
    assert_eq!(remembered(&fx, "Snip/aspect_ratio").as_deref(), Some(""));
    assert_eq!(s.cfg.aspect, None);
    assert_eq!(parse_ratio("16:9"), Some(16.0 / 9.0));
    assert_eq!(parse_ratio("1.5"), Some(1.5));
    assert_eq!(parse_ratio("x"), None);
}

#[test]
fn default_tool_and_custom_color() {
    let cfg = SnipConfig { default_tool: toolbar::Tool::parse("pencil"), ..Default::default() };
    let mut s = snipper_with(cfg);
    drag(&mut s, p(300.0, 300.0), p(700.0, 500.0), Mods::NONE);
    assert_eq!(s.tool(), Some(toolbar::Tool::Pencil), "picked up after selecting");
    s.handle(Input::ColorPicked(Rgba::rgb(1, 2, 3)));
    assert_eq!(s.style(toolbar::Tool::Pencil).color, Rgba::rgb(1, 2, 3));
    assert_eq!(toolbar::Tool::parse("mosaic"), Some(toolbar::Tool::Effect));
    assert_eq!(toolbar::Tool::parse("none"), None);
}

#[test]
fn hovered_controls_are_described() {
    let mut s = snipper();
    drag(&mut s, p(300.0, 200.0), p(700.0, 400.0), Mods::NONE);
    // Sweep under the selection: every toolbar button has a description.
    let mut seen = Vec::new();
    for x in (0..760).step_by(4) {
        for y in [415.0, 420.0, 425.0] {
            s.handle(Input::Move(p(x as f32, y)));
            if let Some((r, text)) = s.test_tip() {
                assert!(r.y >= 400 || s.tool().is_some(), "below the toolbar button: {r:?}");
                if !seen.contains(&text) {
                    seen.push(text);
                }
            }
        }
    }
    for want in ["Rectangle / Ellipse (Ctrl+1)", "Copy (Ctrl+C)", "Pin to screen (Ctrl+T)", "Undo (Ctrl+Z)"] {
        assert!(seen.iter().any(|t| t == want), "{want} missing in {seen:?}");
    }
    // The size label's buttons too.
    s.handle(Input::Move(p(415.5, 186.5)));
    assert_eq!(s.test_tip().map(|t| t.1).as_deref(), Some("Lock aspect ratio"));
    // Away from controls: nothing; drawing it repaints its place.
    let fx = s.handle(Input::Move(p(500.0, 300.0)));
    assert!(s.test_tip().is_none());
    assert!(fx.iter().any(|e| matches!(e, Effect::Redraw(_))));
}
