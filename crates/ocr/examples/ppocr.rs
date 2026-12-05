//! `cargo run --release -p sp-ocr --example ppocr -- <models dir> <image>...`
//! Recognizes each image twice (cold, warm) and prints per-stage timings.

use std::path::Path;
use std::time::Instant;

use sp_core::Rect;
use sp_ocr::OcrEngine;
use sp_ocr::ppocr::PpOcr;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, images @ ..] = args.as_slice() else {
        eprintln!("usage: ppocr <models dir> <image>...");
        std::process::exit(2);
    };
    let t = Instant::now();
    let ocr = PpOcr::load(Path::new(dir)).expect("models");
    println!("load {:?}", t.elapsed());
    for path in images {
        let img = sp_image::codec::decode(&std::fs::read(path).expect("read")).expect("decode");
        for pass in ["cold", "warm"] {
            let t = Instant::now();
            let boxes = ocr.detect(&img).expect("detect");
            let det = t.elapsed();
            let mut rec = Vec::new();
            for b in &boxes {
                let t = Instant::now();
                let crop = img.crop(Rect::new(b[0] as i32, b[1] as i32, b[2] as i32, b[3] as i32));
                let (text, conf) = ocr.recognize_line(&crop).expect("recognize");
                rec.push(format!("{:>4}x{:<3} {:>7.1?} {conf:.2} {text}", b[2], b[3], t.elapsed()));
            }
            let t = Instant::now();
            let r = ocr.recognize(&img).expect("ocr");
            println!("{path} [{pass}] {}x{}: detection {det:?}; full pipeline {:?}", img.width(), img.height(), t.elapsed());
            if pass == "warm" {
                for l in &rec {
                    println!("  {l}");
                }
                println!("  => {:?}", r.lines);
            }
        }
    }
}
