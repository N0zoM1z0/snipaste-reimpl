//! Renders a snipping-window frame offscreen to a PNG (visual check).
//!
//! Usage: cargo run -p sp-snip --example frame -- <out.png>

use sp_core::{Rect, Rgba};
use sp_image::codec::{PngOptions, encode_png};
use sp_image::{Image, Order};
use sp_paint::Pt;
use sp_paint::text::BoxShaper;
use sp_snip::*;

fn main() {
    let out = std::env::args().nth(1).expect("usage: frame <out.png>");
    let (w, h) = (900u32, 600u32);
    let mut screen = Image::new(w, h, Order::Bgra);
    for y in 0..h {
        for x in 0..w {
            let inside = (60..520).contains(&x) && (50..380).contains(&y);
            let c = if inside { if y < 80 { Rgba::rgb(45, 45, 48) } else { Rgba::rgb(245, 245, 245) } } else { Rgba::rgb(40 + (x / 10) as u8, 90, 140 + (y / 8) as u8) };
            screen.set_pixel(x, y, c);
        }
    }
    let regions = Regions { regions: vec![Region { rect: Rect::new(60, 50, 460, 330), depth: 0, window: 0 }] };
    let src = SnipSource { screen, monitors: vec![Monitor { rect: Rect::new(0, 0, w as i32, h as i32), scale: 1.0 }], regions, cursor: None };
    let mut s = Snipper::new(src, SnipConfig::default());
    let mut go = |i: Input| {
        s.handle(i);
    };
    go(Input::Move(Pt::new(120.0, 120.0)));
    go(Input::Down(Pt::new(120.0, 120.0), Button::Left, Mods::NONE));
    go(Input::Move(Pt::new(300.0, 250.0)));
    go(Input::Move(Pt::new(480.0, 330.0)));
    go(Input::Up(Pt::new(480.0, 330.0), Button::Left, Mods::NONE));
    go(Input::KeyDown(Key::Char('1'), Mods::CTRL));
    go(Input::Down(Pt::new(150.0, 160.0), Button::Left, Mods::NONE));
    go(Input::Move(Pt::new(260.0, 230.0)));
    go(Input::Up(Pt::new(260.0, 230.0), Button::Left, Mods::NONE));
    go(Input::KeyDown(Key::Char('2'), Mods::CTRL));
    go(Input::Down(Pt::new(300.0, 280.0), Button::Left, Mods::NONE));
    go(Input::Move(Pt::new(420.0, 200.0)));
    go(Input::Up(Pt::new(420.0, 200.0), Button::Left, Mods::NONE));
    go(Input::Move(Pt::new(200.0, 300.0)));
    go(Input::KeyDown(Key::Alt, Mods::ALT));
    let mut frame = Image::new(w, h, Order::Bgra);
    s.render(&mut frame, Rect::new(0, 0, w as i32, h as i32), &BoxShaper);
    std::fs::write(out, encode_png(&frame.converted(Order::Rgba), &PngOptions::default()).unwrap()).unwrap();
}
