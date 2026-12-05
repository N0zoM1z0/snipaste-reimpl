//! The reference's command-line grammar as typed commands.
//!
//! ```text
//! snipaste [--config=PATH] [COMMAND [OPTIONS…]] [--block [SECONDS]]
//! ```
//!
//! See `docs/reverse-engineering/02-command-line.md`. The same parser reads
//! the argument vector of a process, the arguments forwarded by a second
//! instance and the command strings bound to hotkeys ([`split_command`]).

mod output;
mod split;

pub use output::{OutputAction, Outputs};
pub use split::split_command;

use std::fmt;

/// A parsed invocation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Invocation {
    /// `--config=PATH`: settings file for a new primary instance.
    pub config: Option<String>,
    /// The command; `None` starts (or focuses) the application only.
    pub command: Option<Command>,
    /// `--block [SECONDS]`: the caller waits for completion.
    pub block: Option<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Block {
    UntilDone,
    /// Wait at most this many seconds.
    Seconds(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Enable,
    Disable,
    Toggle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Snip(SnipArgs),
    Paste(PasteArgs),
    ToggleImages,
    ShowImages,
    HideImages,
    CreateGroup(Option<String>),
    SwitchGroups,
    SwitchGroup(Option<String>),
    SwitchGroupPrev,
    EmptyGroup,
    ShowGroupManager,
    NoClickThrough,
    ToggleClickThrough,
    ShowTrayMenu,
    /// Accepted for compatibility; snipaste-reimpl has no purchase dialog.
    ShowPurchaseDialog,
    Whiteboard { color: Option<String>, active_screen: bool },
    TransparentWhiteboard,
    /// Program and arguments, environment variables still unexpanded.
    External(Vec<String>),
    PickColor,
    BarcodeScan,
    BarcodeDecode(String),
    PasteAsImage,
    PasteAsPlainText,
    Hotkeys(Toggle),
    HotCorners(Toggle),
    ClearSnipHistory,
    OpenPreferences,
    Docs,
    Exit,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SnipArgs {
    pub area: SnipArea,
    /// `snip --size W H --keep_aspect_ratio`.
    pub keep_aspect_ratio: bool,
    /// `--delay SECONDS`.
    pub delay: Option<f64>,
    /// `--shadow` (Some(true)) / `--no-shadow` (Some(false)), this snip only.
    pub shadow: Option<bool>,
    /// `--hold`: annotate first, run the outputs on confirmation.
    pub hold: bool,
    /// `-o` / `--output`.
    pub output: Option<Outputs>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum SnipArea {
    /// The user selects the area.
    #[default]
    Interactive,
    Area { x: i32, y: i32, width: i32, height: i32 },
    /// Centred on the cursor.
    Size { width: i32, height: i32 },
    Full,
    Last,
    ActiveWindow,
    ActiveScreen,
    /// The Custom Snip dialog.
    Custom,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PasteArgs {
    pub source: PasteSource,
    /// `--pos X Y`: top-left corner of the image window.
    pub pos: Option<(i32, i32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum PasteSource {
    #[default]
    Clipboard,
    Plain(String),
    Html(String),
    /// Image files, relative names already joined with their folder.
    Files(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliError(pub String);

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CliError {}

fn err<T>(msg: impl Into<String>) -> Result<T, CliError> {
    Err(CliError(msg.into()))
}

/// Parses an argument vector *without* the program name.
pub fn parse<S: AsRef<str>>(args: &[S]) -> Result<Invocation, CliError> {
    let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
    let mut inv = Invocation::default();
    let mut rest = Vec::with_capacity(args.len());
    // Global options may appear anywhere.
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if let Some(path) = a.strip_prefix("--config=") {
            inv.config = Some(path.to_string());
        } else if a == "--config" {
            i += 1;
            inv.config = Some(args.get(i).ok_or_else(|| CliError("--config needs a path".into()))?.to_string());
        } else if a == "--block" {
            match args.get(i + 1).and_then(|s| s.parse::<f64>().ok()) {
                Some(s) if s >= 0.0 => {
                    inv.block = Some(Block::Seconds(s));
                    i += 1;
                }
                _ => inv.block = Some(Block::UntilDone),
            }
        } else {
            rest.push(a);
        }
        i += 1;
    }
    if rest.is_empty() {
        return Ok(inv);
    }
    let mut p = Parser { args: &rest[1..], pos: 0 };
    let command = match rest[0] {
        "snip" => Command::Snip(p.snip()?),
        "paste" => Command::Paste(p.paste()?),
        "toggle-images" => Command::ToggleImages,
        "show-images" => Command::ShowImages,
        "hide-images" => Command::HideImages,
        "create-group" => Command::CreateGroup(p.optional_rest()),
        "switch-groups" => Command::SwitchGroups,
        "switch-group" => Command::SwitchGroup(p.optional_rest()),
        "switch-group-prev" => Command::SwitchGroupPrev,
        "empty-group" => Command::EmptyGroup,
        "show-group-manager" => Command::ShowGroupManager,
        "no-click-through" => Command::NoClickThrough,
        "toggle-click-through" => Command::ToggleClickThrough,
        "show-tray-menu" => Command::ShowTrayMenu,
        "show-purchase-dialog" => Command::ShowPurchaseDialog,
        "whiteboard" => p.whiteboard()?,
        "transparent-whiteboard" => Command::TransparentWhiteboard,
        "external" => {
            let all = p.take_all();
            if all.is_empty() {
                return err("external needs a command");
            }
            Command::External(all)
        }
        "pick-color" => Command::PickColor,
        "barcode-scan" => Command::BarcodeScan,
        "barcode-decode" => Command::BarcodeDecode(p.value("barcode-decode")?.to_string()),
        "paste-as-image" => Command::PasteAsImage,
        "paste-as-plain-text" => Command::PasteAsPlainText,
        "disable-hotkeys" => Command::Hotkeys(Toggle::Disable),
        "enable-hotkeys" => Command::Hotkeys(Toggle::Enable),
        "toggle-hotkeys" => Command::Hotkeys(Toggle::Toggle),
        "disable-hot-corners" => Command::HotCorners(Toggle::Disable),
        "enable-hot-corners" => Command::HotCorners(Toggle::Enable),
        "toggle-hot-corners" => Command::HotCorners(Toggle::Toggle),
        "clear-snip-history" => Command::ClearSnipHistory,
        "open-preferences" => Command::OpenPreferences,
        "docs" => Command::Docs,
        "exit" => Command::Exit,
        other => return err(format!("unknown command: {other}")),
    };
    if let Some(extra) = p.peek() {
        return err(format!("unexpected argument: {extra}"));
    }
    inv.command = Some(command);
    Ok(inv)
}

struct Parser<'a> {
    args: &'a [&'a str],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.args.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<&'a str> {
        let a = self.peek()?;
        self.pos += 1;
        Some(a)
    }

    fn value(&mut self, opt: &str) -> Result<&'a str, CliError> {
        self.next().ok_or_else(|| CliError(format!("{opt} needs a value")))
    }

    fn int(&mut self, opt: &str) -> Result<i32, CliError> {
        let v = self.value(opt)?;
        v.parse().map_err(|_| CliError(format!("{opt}: not an integer: {v}")))
    }

    fn take_all(&mut self) -> Vec<String> {
        let all = self.args[self.pos..].iter().map(|s| s.to_string()).collect();
        self.pos = self.args.len();
        all
    }

    /// An optional name that may have been split on spaces by an unquoted caller.
    fn optional_rest(&mut self) -> Option<String> {
        let all = self.take_all();
        (!all.is_empty()).then(|| all.join(" "))
    }

    fn snip(&mut self) -> Result<SnipArgs, CliError> {
        let mut s = SnipArgs::default();
        let mut area_set = false;
        let mut set_area = |s: &mut SnipArgs, a: SnipArea| {
            if area_set {
                return err("only one of --area/--size/--full/--last/--active-window/--active-screen/--custom");
            }
            area_set = true;
            s.area = a;
            Ok(())
        };
        while let Some(a) = self.next() {
            match a {
                "--area" => {
                    let (x, y, width, height) =
                        (self.int("--area")?, self.int("--area")?, self.int("--area")?, self.int("--area")?);
                    set_area(&mut s, SnipArea::Area { x, y, width, height })?;
                }
                "--size" => {
                    let (width, height) = (self.int("--size")?, self.int("--size")?);
                    set_area(&mut s, SnipArea::Size { width, height })?;
                }
                "--keep_aspect_ratio" | "--keep-aspect-ratio" => s.keep_aspect_ratio = true,
                "--full" => set_area(&mut s, SnipArea::Full)?,
                "--last" => set_area(&mut s, SnipArea::Last)?,
                "--active-window" => set_area(&mut s, SnipArea::ActiveWindow)?,
                "--active-screen" => set_area(&mut s, SnipArea::ActiveScreen)?,
                "--custom" => set_area(&mut s, SnipArea::Custom)?,
                "--delay" => {
                    let v = self.value("--delay")?;
                    let d: f64 = v.parse().map_err(|_| CliError(format!("--delay: not a number: {v}")))?;
                    if !(0.0..=86_400.0).contains(&d) {
                        return err("--delay out of range");
                    }
                    s.delay = Some(d);
                }
                "--shadow" => s.shadow = Some(true),
                "--no-shadow" => s.shadow = Some(false),
                "--hold" => s.hold = true,
                "-o" | "--output" => {
                    let spec = self.output_spec()?;
                    let outputs = Outputs::parse(&spec)?;
                    match &mut s.output {
                        Some(existing) => existing.merge(outputs),
                        None => s.output = Some(outputs),
                    }
                }
                other => return err(format!("snip: unexpected argument: {other}")),
            }
        }
        if s.keep_aspect_ratio && !matches!(s.area, SnipArea::Size { .. }) {
            return err("--keep_aspect_ratio applies to --size");
        }
        Ok(s)
    }

    /// The value of `-o`: one argument, extended over following arguments
    /// while an `exec(` is still open (the shell split it on spaces).
    fn output_spec(&mut self) -> Result<String, CliError> {
        let mut spec = self.value("-o")?.to_string();
        while output::paren_depth(&spec) > 0 {
            match self.next() {
                Some(more) => {
                    spec.push(' ');
                    spec.push_str(more);
                }
                None => return err("-o: unbalanced parentheses in exec(...)"),
            }
        }
        Ok(spec)
    }

    fn paste(&mut self) -> Result<PasteArgs, CliError> {
        let mut p = PasteArgs::default();
        let mut source_set = false;
        while let Some(a) = self.next() {
            let source = match a {
                "--clipboard" => Some(PasteSource::Clipboard),
                "--plain" => Some(PasteSource::Plain(self.value("--plain")?.to_string())),
                "--html" => Some(PasteSource::Html(self.value("--html")?.to_string())),
                "--files" => {
                    let mut names = Vec::new();
                    while let Some(n) = self.peek() {
                        if n.starts_with("--") {
                            break;
                        }
                        names.push(n);
                        self.pos += 1;
                    }
                    let files = resolve_files(&names);
                    if files.is_empty() {
                        return err("--files needs at least one file");
                    }
                    Some(PasteSource::Files(files))
                }
                "--pos" => {
                    p.pos = Some((self.int("--pos")?, self.int("--pos")?));
                    None
                }
                other => return err(format!("paste: unexpected argument: {other}")),
            };
            if let Some(src) = source {
                if source_set {
                    return err("paste: only one of --clipboard/--plain/--html/--files");
                }
                source_set = true;
                p.source = src;
            }
        }
        Ok(p)
    }

    fn whiteboard(&mut self) -> Result<Command, CliError> {
        let (mut color, mut active_screen) = (None, false);
        while let Some(a) = self.next() {
            match a {
                "--color" => color = Some(self.value("--color")?.to_string()),
                "--active-screen" => active_screen = true,
                other => return err(format!("whiteboard: unexpected argument: {other}")),
            }
        }
        Ok(Command::Whiteboard { color, active_screen })
    }
}

/// `--files DIR1/ F1 F2 DIR2/ F3`: a name ending in `/` or `\` sets the
/// folder for the following relative names.
fn resolve_files(names: &[&str]) -> Vec<String> {
    let mut folder: Option<&str> = None;
    let mut out = Vec::new();
    for &n in names {
        if n.ends_with('/') || n.ends_with('\\') {
            folder = Some(n);
        } else if let Some(dir) = folder.filter(|_| !is_absolute(n)) {
            out.push(format!("{dir}{n}"));
        } else {
            out.push(n.to_string());
        }
    }
    out
}

fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with('/') || p.starts_with('\\') || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

#[cfg(test)]
mod tests;
