//! Prints the decoded headers of reference record files (read-only).
//!
//! Usage: cargo run -p sp-formats --example sp_dump -- <file.sp0|.sp1|.sp2>...

use sp_formats::reference::{GroupRecord, RecordKind, SnipRecord, sniff};

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).expect("read");
        match sniff(&data) {
            Some((RecordKind::Snip, v)) => match SnipRecord::parse(&data) {
                Ok(r) => {
                    let s = r.scene.as_ref();
                    println!(
                        "{path}: snip v{v}, desktop png {} B, selection {:?}, param {}, mode {}, scene {} B, created {:?}, cursor {:?}, commands {:?}",
                        r.desktop_png.len(),
                        r.selection,
                        r.param,
                        r.mode,
                        r.scene_raw.len(),
                        s.map(|s| s.created_ms),
                        s.map(|s| s.cursor_rect),
                        s.map(|s| s.command_count)
                    );
                }
                Err(e) => println!("{path}: snip v{v}: {e}"),
            },
            Some((RecordKind::Group, v)) => match GroupRecord::parse(&data) {
                Ok(g) => println!("{path}: group v{v}, header ({}, {}, {}), {} B of windows", g.header_flag, g.header_value, g.header_version, g.windows_raw.len()),
                Err(e) => println!("{path}: group v{v}: {e}"),
            },
            Some((RecordKind::Restore, v)) => println!("{path}: restore v{v}, {} B", data.len()),
            None => println!("{path}: not a reference record"),
        }
    }
}
