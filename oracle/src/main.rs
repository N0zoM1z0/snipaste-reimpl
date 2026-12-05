//! sp-oracle: run an isolated copy of the reference Snipaste and drive its
//! command line, without touching an instance the user may have running.
//!
//! ```text
//! sp-oracle prepare <reference_dir> <work_dir>
//!     Copy the reference's runtime files to <work_dir>\app and write a
//!     pre-seeded <work_dir>\config.ini (no first-run UI, no update checks,
//!     global hotkeys off).
//! sp-oracle run <work_dir> <script>
//!     Create a private window station and desktop, start the copy there
//!     with `--config=<work_dir>\config.ini`, execute the script, stop the
//!     copy and tear everything down.
//! ```
//!
//! The private window station gives the copy its own clipboard and an
//! invisible desktop; the copy lives in its own folder, so its
//! single-instance channel differs from the user's instance.
//!
//! Script: one step per line, `#` starts a comment, `$WORK` expands to the
//! work directory (Windows path). Steps:
//!
//! ```text
//! <args...>                       run `app\Snipaste.exe <args...>` (forwarded to the copy) and wait for it
//! @sleep <ms>
//! @wait-file <path> [<timeout ms>]   wait until a file exists and its size is stable
//! @clipboard <path-prefix>        save the private clipboard: <prefix>.txt / .html / .png / .bmp
//! @set-html <path>                put a CF_HTML file on the private clipboard (and its text)
//! ```
//!
//! Each step prints one JSON line with its timing and result.

#[cfg(windows)]
mod win;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let code = run(&args);
    std::process::exit(code);
}

#[cfg(windows)]
fn run(args: &[String]) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("prepare") if args.len() == 4 => report(win::prepare(&args[2], &args[3])),
        Some("run") if args.len() == 4 => report(win::run_script(&args[2], &args[3])),
        _ => {
            eprintln!("usage: sp-oracle prepare <reference_dir> <work_dir> | run <work_dir> <script>");
            2
        }
    }
}

#[cfg(windows)]
fn report(r: Result<(), String>) -> i32 {
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("sp-oracle: {e}");
            1
        }
    }
}

#[cfg(not(windows))]
fn run(_args: &[String]) -> i32 {
    eprintln!("sp-oracle drives the Windows reference and runs on Windows only");
    2
}

/// Splits a script line into arguments: whitespace separated, double quotes
/// group (and are removed), no escapes.
#[cfg_attr(not(windows), allow(dead_code))]
fn split_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// Quotes one argument for a Windows command line (CommandLineToArgvW rules).
#[cfg_attr(not(windows), allow(dead_code))]
fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// Minimal JSON string escaping for the step reports.
#[cfg_attr(not(windows), allow(dead_code))]
fn json_str(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_lines() {
        assert_eq!(split_line(r#"snip -o "C:\a b\c.png" --full"#), ["snip", "-o", r"C:\a b\c.png", "--full"]);
        assert_eq!(split_line(r#"paste --plain """#), ["paste", "--plain", ""]);
        assert!(split_line("   ").is_empty());
    }

    #[test]
    fn quoting() {
        assert_eq!(quote_arg("snip"), "snip");
        assert_eq!(quote_arg(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quote_arg(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote_arg(""), r#""""#);
    }

    #[test]
    fn json() {
        assert_eq!(json_str("a\"b\\c\n"), r#""a\"b\\c\n""#);
    }
}
