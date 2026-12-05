//! `-o` output specifications: `pin`, `clipboard`, `FILE`, `exec(COMMAND)`,
//! … joined with `;`, always executed in a fixed order.

use crate::{CliError, err};

/// One output step, in execution order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputAction {
    /// Save to this path (file-name variables not yet expanded).
    File(String),
    FileDialog,
    Printer,
    QuickSave,
    Clipboard,
    /// Recognise text and copy it.
    OcrClipboard,
    Pin,
    /// No destination, but a successful snip (history, auto save).
    Success,
    /// Run a command line afterwards (environment variables not yet expanded).
    Exec(String),
}

/// The destinations of one snip plus its flags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outputs {
    pub files: Vec<String>,
    pub file_dialog: bool,
    pub printer: bool,
    pub quick_save: bool,
    pub clipboard: bool,
    pub ocr_clipboard: bool,
    pub pin: bool,
    pub success: bool,
    pub exec: Vec<String>,
    /// `no-auto-save`: skip Auto Save for this snip.
    pub no_auto_save: bool,
    /// `silent`: no notifications.
    pub silent: bool,
}

impl Outputs {
    pub fn parse(spec: &str) -> Result<Self, CliError> {
        let mut o = Outputs::default();
        for part in split_top_level(spec) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            match part {
                "pin" => o.pin = true,
                "clipboard" => o.clipboard = true,
                "ocr_clipboard" => o.ocr_clipboard = true,
                "quick-save" => o.quick_save = true,
                "file-dialog" => o.file_dialog = true,
                "printer" => o.printer = true,
                "success" => o.success = true,
                "no-auto-save" => o.no_auto_save = true,
                "silent" => o.silent = true,
                _ => {
                    if let Some(inner) = part.strip_prefix("exec(") {
                        let Some(cmd) = inner.strip_suffix(')') else {
                            return err(format!("-o: missing ')' in {part}"));
                        };
                        if cmd.trim().is_empty() {
                            return err("-o: empty exec()");
                        }
                        o.exec.push(cmd.to_string());
                    } else {
                        o.files.push(unquote(part).to_string());
                    }
                }
            }
        }
        if o == Outputs::default() {
            return err("-o: no output given");
        }
        Ok(o)
    }

    /// Adds the destinations of a second `-o`.
    pub fn merge(&mut self, other: Outputs) {
        self.files.extend(other.files);
        self.file_dialog |= other.file_dialog;
        self.printer |= other.printer;
        self.quick_save |= other.quick_save;
        self.clipboard |= other.clipboard;
        self.ocr_clipboard |= other.ocr_clipboard;
        self.pin |= other.pin;
        self.success |= other.success;
        self.exec.extend(other.exec);
        self.no_auto_save |= other.no_auto_save;
        self.silent |= other.silent;
    }

    /// The steps in the reference's fixed order:
    /// FILE → file-dialog → printer → quick-save → clipboard (→ OCR) → pin → success → exec.
    pub fn actions(&self) -> Vec<OutputAction> {
        let mut v: Vec<OutputAction> = self.files.iter().cloned().map(OutputAction::File).collect();
        let flags = [
            (self.file_dialog, OutputAction::FileDialog),
            (self.printer, OutputAction::Printer),
            (self.quick_save, OutputAction::QuickSave),
            (self.clipboard, OutputAction::Clipboard),
            (self.ocr_clipboard, OutputAction::OcrClipboard),
            (self.pin, OutputAction::Pin),
            (self.success, OutputAction::Success),
        ];
        v.extend(flags.into_iter().filter(|(on, _)| *on).map(|(_, a)| a));
        v.extend(self.exec.iter().cloned().map(OutputAction::Exec));
        v
    }
}

/// Depth of unclosed `(` outside double quotes.
pub(crate) fn paren_depth(s: &str) -> i32 {
    let mut depth = 0;
    let mut quoted = false;
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// Splits on `;` outside quotes and parentheses.
fn split_top_level(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quoted, mut start) = (0i32, false, 0);
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            ';' if !quoted && depth <= 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn unquote(s: &str) -> &str {
    s.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(s)
}
