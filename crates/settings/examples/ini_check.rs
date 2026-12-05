//! Reads a config.ini, prints its keys with decoded values and reports
//! whether writing it back reproduces the file byte for byte.
//!
//! Usage: cargo run -p sp-settings --example ini_check -- <config.ini>

fn main() {
    let path = std::env::args().nth(1).expect("usage: ini_check <config.ini>");
    let data = std::fs::read(&path).expect("read");
    let s = sp_settings::Settings::from_bytes(&data);
    for key in s.document().keys() {
        println!("{key} = {:?}", s.value(&key).unwrap());
    }
    let crlf = data.windows(2).any(|w| w == b"\r\n");
    let out = s.document().to_bytes(crlf);
    println!("round trip: {}", if out == data { "identical" } else { "DIFFERENT" });
    if out != data {
        println!("--- written ---\n{}", String::from_utf8_lossy(&out));
    }
}
