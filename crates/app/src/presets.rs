//! Snip size / region presets (`Snip/preset_regions`) and the Custom Snip
//! dialog's remembered fields (`Snip/custom_snip_args`), as the reference
//! stores them.
//!
//! A preset line is `w h` (a size) or `x y w h` (a region), optionally
//! followed by a name; `---` is a separator. Lines are simplified (runs of
//! white space become one space), leading integers are read until the first
//! other word; only 2 or 4 integers with a positive width and height make a
//! preset. Duplicate lines are dropped (separators excepted), invalid lines
//! silently.

use sp_settings::{Settings, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum Preset {
    Size { w: i32, h: i32, name: String },
    Region { x: i32, y: i32, w: i32, h: i32, name: String },
    Separator,
}

pub const KEY: &str = "Snip/preset_regions";
const LEGACY: &str = "Snip/preset_sizes";
pub const DEFAULTS: [&str; 4] = ["100 100", "500 500", "640 480", "1024 768"];

pub fn parse_line(raw: &str) -> Option<Preset> {
    if raw == "---" {
        return Some(Preset::Separator);
    }
    let words: Vec<&str> = raw.split_whitespace().collect();
    let ints: Vec<i32> = words.iter().map_while(|w| w.parse::<i32>().ok()).collect();
    let name = words[ints.len()..].join(" ");
    match ints[..] {
        [w, h] if w > 0 && h > 0 => Some(Preset::Size { w, h, name }),
        [x, y, w, h] if w > 0 && h > 0 => Some(Preset::Region { x, y, w, h, name }),
        _ => None,
    }
}

/// Valid presets of some lines, duplicates removed.
pub fn parse_list<S: AsRef<str>>(lines: &[S]) -> Vec<Preset> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for l in lines {
        let l = l.as_ref();
        if l != "---" {
            if seen.contains(&l) {
                continue;
            }
            seen.push(l);
        }
        if let Some(p) = parse_line(l) {
            out.push(p);
        }
    }
    out
}

pub fn to_line(p: &Preset) -> String {
    let (base, name) = match p {
        Preset::Size { w, h, name } => (format!("{w} {h}"), name),
        Preset::Region { x, y, w, h, name } => (format!("{x} {y} {w} {h}"), name),
        Preset::Separator => return "---".into(),
    };
    if name.is_empty() { base } else { format!("{base} {name}") }
}

/// The menu text: the name, or the numbers.
pub fn label(p: &Preset) -> String {
    match p {
        Preset::Size { name, .. } | Preset::Region { name, .. } if !name.is_empty() => name.clone(),
        Preset::Size { w, h, .. } => format!("{w} × {h}"),
        Preset::Region { x, y, w, h, .. } => format!("({x}, {y}) {w} × {h}"),
        Preset::Separator => String::new(),
    }
}

/// The presets of the settings (the defaults when the key is absent);
/// the reference's older `Snip/preset_sizes` (`@Size(w h)` items) moves
/// into `Snip/preset_regions` first.
pub fn load(s: &mut Settings) -> Vec<Preset> {
    if s.contains(LEGACY) {
        let sizes: Vec<String> = s
            .list(LEGACY)
            .iter()
            .filter_map(|v| {
                let inner = v.trim().strip_prefix("@Size(")?.strip_suffix(')')?;
                let mut it = inner.split_whitespace().map(|n| n.parse::<i32>().ok());
                let (w, h) = (it.next()??, it.next()??);
                (w > 0 && h > 0).then(|| format!("{w} {h}"))
            })
            .collect();
        s.remove(LEGACY);
        if !sizes.is_empty() {
            s.set(KEY, Value::List(sizes));
        }
    }
    if !s.contains(KEY) {
        return parse_list(&DEFAULTS);
    }
    parse_list(&s.list(KEY))
}

pub fn save(s: &mut Settings, presets: &[Preset]) {
    let lines: Vec<String> = presets.iter().map(to_line).collect();
    let kept: Vec<String> = parse_list(&lines).iter().map(to_line).collect();
    s.set(KEY, Value::List(kept));
}

/// The Custom Snip dialog's fields, remembered between uses.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomArgs {
    pub top_left_on: bool,
    pub top_left: (i32, i32),
    pub size_on: bool,
    pub size: (i32, i32),
    pub delay_on: bool,
    /// Seconds.
    pub delay: f64,
    /// The group that had focus: 1 top left, 2 size, 3 delay.
    pub focus: i32,
}

impl Default for CustomArgs {
    fn default() -> Self {
        Self { top_left_on: false, top_left: (0, 0), size_on: true, size: (100, 100), delay_on: false, delay: 2.0, focus: 2 }
    }
}

pub const ARGS_KEY: &str = "Snip/custom_snip_args";

fn pair(v: &str, tag: &str) -> Option<(i32, i32)> {
    let inner = v.trim().strip_prefix(tag)?.strip_prefix('(')?.strip_suffix(')')?;
    let mut it = inner.split_whitespace().map(|n| n.parse::<i32>().ok());
    Some((it.next()??, it.next()??))
}

/// `false, @Point(0 0), true, @Size(100 100), false, 2, 2` (7 items, else the defaults).
pub fn load_args(s: &Settings) -> CustomArgs {
    let v = s.list(ARGS_KEY);
    let parse = || -> Option<CustomArgs> {
        if v.len() != 7 {
            return None;
        }
        let b = |i: usize| v[i].trim().eq_ignore_ascii_case("true");
        Some(CustomArgs {
            top_left_on: b(0),
            top_left: pair(&v[1], "@Point")?,
            size_on: b(2),
            size: pair(&v[3], "@Size")?,
            delay_on: b(4),
            delay: v[5].trim().parse().ok()?,
            focus: v[6].trim().parse().ok()?,
        })
    };
    parse().unwrap_or_default()
}

pub fn save_args(s: &mut Settings, a: &CustomArgs) {
    let b = |x: bool| if x { "true" } else { "false" }.to_string();
    s.set(
        ARGS_KEY,
        Value::List(vec![
            b(a.top_left_on),
            format!("@Point({} {})", a.top_left.0, a.top_left.1),
            b(a.size_on),
            format!("@Size({} {})", a.size.0, a.size.1),
            b(a.delay_on),
            format!("{}", a.delay),
            a.focus.to_string(),
        ]),
    );
}

/// The format help of the edit dialog.
pub const HELP: &str = "Format:\n• For size: width height\n• For region: left top width height\n\n\
• Name a preset by appending the name at the end of the line\n• Use \"---\" as separator\n\n\
Examples:\n1920 1080\n1280 720 720p\n---\n0 0 800 600 top left";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_like_the_reference() {
        assert_eq!(parse_line("1280  720 720p"), Some(Preset::Size { w: 1280, h: 720, name: "720p".into() }));
        assert_eq!(parse_line("-10 20 30 40 icon set"), Some(Preset::Region { x: -10, y: 20, w: 30, h: 40, name: "icon set".into() }));
        assert_eq!(parse_line("1920 1080 4 K"), None, "three integers");
        assert_eq!(parse_line("0 100"), None);
        assert_eq!(parse_line("---"), Some(Preset::Separator));
        assert_eq!(parse_line(" --- "), None);
        let l = parse_list(&["100 100", "100 100", "---", "---", "x", "1 2 3 4"]);
        assert_eq!(l.len(), 4);
        assert_eq!(l.iter().map(to_line).collect::<Vec<_>>(), ["100 100", "---", "---", "1 2 3 4"]);
        assert_eq!(label(&l[0]), "100 × 100");
        assert_eq!(label(&l[3]), "(1, 2) 3 × 4");
        assert_eq!(label(&parse_line("640 480 VGA").unwrap()), "VGA");
    }

    #[test]
    fn settings_defaults_migration_and_args() {
        let mut s = Settings::in_memory();
        assert_eq!(load(&mut s).len(), 4);
        s.set(LEGACY, Value::List(vec!["@Size(800 600)".into(), "@Size(0 0)".into()]));
        assert_eq!(load(&mut s), vec![Preset::Size { w: 800, h: 600, name: String::new() }]);
        assert!(!s.contains(LEGACY));
        save(&mut s, &[Preset::Size { w: 1, h: 2, name: "a".into() }, Preset::Separator, Preset::Size { w: 1, h: 2, name: "a".into() }]);
        assert_eq!(s.list(KEY), ["1 2 a", "---"]);
        assert_eq!(load_args(&s), CustomArgs::default());
        let a = CustomArgs { top_left_on: true, top_left: (-5, 7), size_on: false, size: (640, 480), delay_on: true, delay: 1.5, focus: 3 };
        save_args(&mut s, &a);
        assert_eq!(s.list(ARGS_KEY)[1], "@Point(-5 7)");
        assert_eq!(load_args(&s), a);
    }
}
