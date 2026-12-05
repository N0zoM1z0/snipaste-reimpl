//! Writes the application icon: `cargo run -p sp-snip --example app_icon -- <out.ico> [preview.png]`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let theme = sp_core::Rgba::rgb(30, 144, 255);
    let out = args.first().expect("usage: app_icon <out.ico> [preview.png]");
    std::fs::write(out, sp_snip::art::ico(&[16, 20, 24, 32, 40, 48, 64, 128, 256], theme)).expect("write");
    if let Some(preview) = args.get(1) {
        // The sizes side by side on a light and a dark strip.
        let sizes = [16u32, 24, 32, 48, 64, 128, 256];
        let w: u32 = sizes.iter().sum::<u32>() + 10 * (sizes.len() as u32 + 1);
        let mut img = sp_image::Image::filled(w, 2 * 276, sp_image::Order::Rgba, sp_core::Rgba::rgb(245, 245, 245));
        let dark = sp_image::Image::filled(w, 276, sp_image::Order::Rgba, sp_core::Rgba::rgb(32, 32, 32));
        img.paste(&dark, 0, 276);
        let mut x = 10;
        for n in sizes {
            let pm = sp_snip::art::app_icon(n, theme).unwrap();
            let icon = sp_image::Image::from_raw(n, n, sp_image::Order::Rgba, pm.data().to_vec()).unwrap();
            for y0 in [10, 286] {
                sp_image::composite::blend(&mut img, &icon, x, y0, 255);
            }
            x += n as i32 + 10;
        }
        std::fs::write(preview, sp_image::codec::encode_png(&img, &Default::default()).unwrap()).expect("write preview");
    }
}
