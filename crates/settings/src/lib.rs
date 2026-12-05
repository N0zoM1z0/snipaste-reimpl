//! Snipaste-compatible settings.
//!
//! [`Settings`] wraps a `config.ini` in Qt's INI format ([`ini`]), decodes
//! values ([`value`]) and writes the file back atomically, preserving keys
//! it does not know. [`pattern`] expands file-name patterns. Key names and
//! formats: `docs/reverse-engineering/03-settings.md`.

pub mod ini;
pub mod pattern;
pub mod value;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sp_core::{KeyChord, Rgba};

pub use ini::{IniDocument, IniValue};
pub use value::{Value, Variant};

/// A settings file and its contents.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    doc: IniDocument,
    path: Option<PathBuf>,
    dirty: bool,
}

impl Settings {
    /// Empty settings, not bound to a file.
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Parses INI text.
    pub fn from_bytes(data: &[u8]) -> Self {
        Self { doc: IniDocument::parse(data), path: None, dirty: false }
    }

    /// Loads `path`; a missing file gives empty settings bound to that path.
    pub fn load(path: &Path) -> io::Result<Self> {
        let doc = match fs::read(path) {
            Ok(data) => IniDocument::parse(&data),
            Err(e) if e.kind() == io::ErrorKind::NotFound => IniDocument::new(),
            Err(e) => return Err(e),
        };
        Ok(Self { doc, path: Some(path.to_path_buf()), dirty: false })
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn document(&self) -> &IniDocument {
        &self.doc
    }

    pub fn contains(&self, key: &str) -> bool {
        self.doc.get(key).is_some()
    }

    pub fn value(&self, key: &str) -> Option<Value> {
        self.doc.get(key).map(Value::from_ini)
    }

    pub fn string(&self, key: &str, default: &str) -> String {
        self.value(key).and_then(|v| v.as_string()).unwrap_or_else(|| default.to_string())
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.value(key).and_then(|v| v.as_list()).unwrap_or_default()
    }

    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.value(key).and_then(|v| v.as_bool()).unwrap_or(default)
    }

    pub fn int(&self, key: &str, default: i64) -> i64 {
        self.value(key).and_then(|v| v.as_i64()).unwrap_or(default)
    }

    pub fn float(&self, key: &str, default: f64) -> f64 {
        self.value(key).and_then(|v| v.as_f64()).unwrap_or(default)
    }

    pub fn color(&self, key: &str, default: Rgba) -> Rgba {
        self.value(key).and_then(|v| v.as_color()).unwrap_or(default)
    }

    /// Hotkeys of an action (`Hotkey/<name>`); `None` when the key is absent
    /// (use the default), empty when it is explicitly unset.
    pub fn hotkeys(&self, key: &str) -> Option<Vec<KeyChord>> {
        let v = self.value(key)?;
        let text = v.as_string()?;
        sp_core::keys::parse_hotkey_setting(&text)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        let v = value.to_ini();
        if self.doc.get(key) != Some(&v) {
            self.doc.set(key, v);
            self.dirty = true;
        }
    }

    pub fn set_string(&mut self, key: &str, s: &str) {
        self.set(key, Value::String(s.to_string()));
    }

    pub fn set_bool(&mut self, key: &str, b: bool) {
        self.set(key, Value::String(if b { "true" } else { "false" }.to_string()));
    }

    pub fn set_int(&mut self, key: &str, i: i64) {
        self.set(key, Value::String(i.to_string()));
    }

    pub fn set_float(&mut self, key: &str, f: f64) {
        self.set(key, Value::String(format_double(f)));
    }

    pub fn set_color(&mut self, key: &str, c: Rgba) {
        self.set(key, Value::Variant(Variant::Color(Some(c))));
    }

    pub fn set_hotkeys(&mut self, key: &str, keys: &[KeyChord]) {
        self.set_string(key, &sp_core::keys::format_hotkey_setting(keys));
    }

    /// Removes a key (e.g. because it equals the default, as the reference does).
    pub fn remove(&mut self, key: &str) {
        if self.doc.remove(key).is_some() {
            self.dirty = true;
        }
    }

    /// Writes the file atomically (temporary file + rename) if anything changed.
    pub fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone() else {
            return Err(io::Error::other("settings are not bound to a file"));
        };
        if !self.dirty && path.exists() {
            return Ok(());
        }
        let bytes = self.doc.to_bytes(cfg!(windows));
        let tmp = path.with_extension("ini.tmp");
        fs::write(&tmp, &bytes)?;
        fs::rename(&tmp, &path)?;
        self.dirty = false;
        Ok(())
    }
}

/// Shortest round-trip form, like Qt's `QString::number(d, 'g', QLocale::FloatingPointShortest)`.
fn format_double(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 { format!("{}", f as i64) } else { format!("{f}") }
}

#[cfg(test)]
mod tests;
