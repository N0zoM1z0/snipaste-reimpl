//! snipaste-reimpl: snip, annotate, pin.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// The shared modules are used by the Windows shell only so far.
#![cfg_attr(not(windows), allow(dead_code))]

mod config;
mod history;
mod presets;
mod refimport;
#[macro_use]
mod log;
mod textimg;
#[cfg(windows)]
mod win;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    std::process::exit(win::run::main(args));
    #[cfg(not(windows))]
    {
        let _ = args;
        eprintln!("snipaste-reimpl has a Windows shell so far; the core crates build and test everywhere");
        std::process::exit(2);
    }
}
