//! Clipboard HTML from common sources renders, quickly and without panics.

use sp_paint::text::BoxShaper;

#[test]
fn clipboard_samples_render() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples");
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
    names.sort();
    for p in names {
        let html = std::fs::read_to_string(&p).unwrap();
        let t = std::time::Instant::now();
        let img = sp_text::render_html(&html, &sp_text::Options::default(), &BoxShaper);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let text = sp_text::to_plain_text(&html);
        eprintln!("{}: {}x{} in {ms:.1} ms, text {:?}", p.file_name().unwrap().to_string_lossy(), img.width(), img.height(), text.chars().take(60).collect::<String>());
        assert!(img.width() > 20 && img.height() > 10, "{p:?} rendered nothing");
        assert!(ms < 2000.0, "{p:?} took {ms} ms");
    }
}
