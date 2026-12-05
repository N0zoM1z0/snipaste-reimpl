//! QSettings' INI format, byte-compatible with what Qt reads and writes.
//!
//! - Sections are groups; keys without a group live in `[General]`, a real
//!   group named `General` is written `[%General]`.
//! - Keys escape everything but `[A-Za-z0-9_.-]` as `%XX` / `%UXXXX`; `/`
//!   inside a key is written `\`.
//! - Values are strings or string lists (`a, b`), with C-style escapes,
//!   double quotes, `;` comments and `\`-newline continuations.
//! - Section and key order of the file is preserved; new keys are appended.

/// A value as stored: one string or a list of strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IniValue {
    Str(String),
    List(Vec<String>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Section {
    /// Group path (`""` = top level).
    name: String,
    entries: Vec<(String, IniValue)>,
}

/// An INI document keyed by QSettings key paths (`Snip/crashes`, `first_run`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IniDocument {
    sections: Vec<Section>,
}

impl IniDocument {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses INI text. Never fails: malformed lines are skipped like Qt does.
    pub fn parse(data: &[u8]) -> Self {
        let mut doc = IniDocument::default();
        let mut current = String::new();
        let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
        for line in logical_lines(data) {
            let trimmed = trim_ascii(line);
            if trimmed.is_empty() {
                continue;
            }
            if trimmed[0] == b'[' {
                let end = trimmed.iter().position(|&c| c == b']').unwrap_or(trimmed.len());
                let raw = String::from_utf8_lossy(&trimmed[1..end]);
                let name = unescape_key(raw.trim());
                current = if name.eq_ignore_ascii_case("general") {
                    String::new()
                } else if name.eq_ignore_ascii_case("%general") {
                    "General".to_string()
                } else {
                    name
                };
                doc.section_mut(&current);
                continue;
            }
            let Some(eq) = find_equals(trimmed) else { continue };
            let key = unescape_key(String::from_utf8_lossy(trim_ascii(&trimmed[..eq])).as_ref());
            if key.is_empty() {
                continue;
            }
            let value = unescape_value(&trimmed[eq + 1..]);
            let full = if current.is_empty() { key } else { format!("{current}/{key}") };
            doc.set(&full, value);
        }
        doc
    }

    fn split(key: &str) -> (&str, &str) {
        match key.find('/') {
            Some(p) => (&key[..p], &key[p + 1..]),
            None => ("", key),
        }
    }

    fn section_mut(&mut self, name: &str) -> &mut Section {
        if let Some(i) = self.sections.iter().position(|s| s.name == name) {
            return &mut self.sections[i];
        }
        self.sections.push(Section { name: name.to_string(), entries: Vec::new() });
        self.sections.last_mut().unwrap()
    }

    pub fn get(&self, key: &str) -> Option<&IniValue> {
        let (group, k) = Self::split(key);
        let section = self.sections.iter().find(|s| s.name == group)?;
        // QSettings keys are case-insensitive on Windows.
        section
            .entries
            .iter()
            .find(|(n, _)| n == k)
            .or_else(|| section.entries.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)))
            .map(|(_, v)| v)
    }

    pub fn set(&mut self, key: &str, value: IniValue) {
        let (group, k) = Self::split(key);
        let section = self.section_mut(group);
        match section.entries.iter_mut().find(|(n, _)| n == k) {
            Some(entry) => entry.1 = value,
            None => section.entries.push((k.to_string(), value)),
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<IniValue> {
        let (group, k) = Self::split(key);
        let section = self.sections.iter_mut().find(|s| s.name == group)?;
        let i = section.entries.iter().position(|(n, _)| n == k)?;
        Some(section.entries.remove(i).1)
    }

    /// Every key path in file order.
    pub fn keys(&self) -> impl Iterator<Item = String> + '_ {
        self.sections.iter().flat_map(|s| {
            s.entries.iter().map(move |(k, _)| if s.name.is_empty() { k.clone() } else { format!("{}/{k}", s.name) })
        })
    }

    /// Serializes like QSettings (CRLF line ends on Windows, LF elsewhere).
    pub fn to_bytes(&self, crlf: bool) -> Vec<u8> {
        let nl: &[u8] = if crlf { b"\r\n" } else { b"\n" };
        let mut out = Vec::new();
        let mut first = true;
        for s in self.sections.iter().filter(|s| !s.entries.is_empty()) {
            if !first {
                out.extend_from_slice(nl);
            }
            first = false;
            out.push(b'[');
            match s.name.as_str() {
                "" => out.extend_from_slice(b"General"),
                "General" => out.extend_from_slice(b"%General"),
                name => out.extend_from_slice(escape_key(name).as_bytes()),
            }
            out.push(b']');
            out.extend_from_slice(nl);
            for (k, v) in &s.entries {
                out.extend_from_slice(escape_key(k).as_bytes());
                out.push(b'=');
                match v {
                    IniValue::Str(s) => escape_string(s, &mut out),
                    IniValue::List(items) if items.is_empty() => out.extend_from_slice(b"@Invalid()"),
                    IniValue::List(items) => {
                        for (i, item) in items.iter().enumerate() {
                            if i > 0 {
                                out.extend_from_slice(b", ");
                            }
                            escape_string(item, &mut out);
                        }
                    }
                }
                out.extend_from_slice(nl);
            }
        }
        out
    }
}

fn trim_ascii(mut s: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = s {
        if first.is_ascii_whitespace() { s = rest } else { break }
    }
    while let [rest @ .., last] = s {
        if last.is_ascii_whitespace() { s = rest } else { break }
    }
    s
}

/// Splits into logical lines: `\`-escaped line ends continue a line, line
/// ends inside quotes are kept, `;` at the start of a line is a comment
/// line and elsewhere (outside quotes) starts a trailing comment.
fn logical_lines(data: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut i = 0;
    while i < data.len() {
        // Skip blank line ends and leading spaces.
        while i < data.len() && matches!(data[i], b'\n' | b'\r' | b' ' | b'\t') {
            i += 1;
        }
        let start = i;
        if i < data.len() && data[i] == b';' {
            while i < data.len() && data[i] != b'\n' && data[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        let mut quoted = false;
        let mut end = None;
        while i < data.len() {
            match data[i] {
                b'\\' => i += 2,
                b'"' => {
                    quoted = !quoted;
                    i += 1;
                }
                b'\n' | b'\r' if !quoted => break,
                b';' if !quoted => {
                    // Trailing comment: the rest of the physical line.
                    end = Some(i);
                    while i < data.len() && data[i] != b'\n' && data[i] != b'\r' {
                        i += 1;
                    }
                    break;
                }
                _ => i += 1,
            }
        }
        let i_end = i.min(data.len());
        lines.push(&data[start..end.unwrap_or(i_end).min(i_end)]);
    }
    lines
}

fn find_equals(line: &[u8]) -> Option<usize> {
    let mut quoted = false;
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b'\\' => i += 1,
            b'"' => quoted = !quoted,
            b'=' if !quoted => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn hex_val(c: u8) -> Option<u32> {
    (c as char).to_digit(16)
}

/// `%XX`, `%UXXXX` and `\` → `/`.
pub fn unescape_key(key: &str) -> String {
    let b = key.as_bytes();
    let mut out = String::with_capacity(key.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => {
                out.push('/');
                i += 1;
            }
            b'%' if b.get(i + 1) == Some(&b'U') => {
                let v = b.get(i + 2..i + 6).and_then(|h| h.iter().try_fold(0u32, |a, &c| Some(a * 16 + hex_val(c)?)));
                match v.and_then(char::from_u32) {
                    Some(c) => {
                        out.push(c);
                        i += 6;
                    }
                    None => {
                        out.push('%');
                        i += 1;
                    }
                }
            }
            b'%' => {
                let v = b.get(i + 1..i + 3).and_then(|h| h.iter().try_fold(0u32, |a, &c| Some(a * 16 + hex_val(c)?)));
                match v {
                    Some(v) => {
                        out.push(char::from_u32(v).unwrap_or('?'));
                        i += 3;
                    }
                    None => {
                        out.push('%');
                        i += 1;
                    }
                }
            }
            _ => {
                let ch = key[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

pub fn escape_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for c in key.chars() {
        match c {
            '/' => out.push('\\'),
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' | '.' => out.push(c),
            c if (c as u32) <= 0xFF => out.push_str(&format!("%{:02X}", c as u32)),
            c => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("%U{:04X}", u));
                }
            }
        }
    }
    out
}

/// Qt's value unescaping; returns a list when an unquoted `,` occurs.
fn unescape_value(raw: &[u8]) -> IniValue {
    let mut list: Option<Vec<String>> = None;
    let mut cur: Vec<u16> = Vec::new();
    let mut in_quotes = false;
    let mut cur_quoted = false;
    let mut chop_limit = 0usize;
    let mut i = 0;
    let to = raw.len();
    let skip_spaces = |i: &mut usize| {
        while *i < to && (raw[*i] == b' ' || raw[*i] == b'\t') {
            *i += 1;
        }
    };
    let chop = |cur: &mut Vec<u16>, limit: usize| {
        while cur.len() > limit && matches!(cur.last(), Some(&c) if c == u16::from(b' ') || c == u16::from(b'\t')) {
            cur.pop();
        }
    };
    skip_spaces(&mut i);
    while i < to {
        match raw[i] {
            b'\\' => {
                i += 1;
                if i >= to {
                    break;
                }
                let ch = raw[i];
                i += 1;
                let simple = match ch {
                    b'a' => Some(7),
                    b'b' => Some(8),
                    b'f' => Some(12),
                    b'n' => Some(10),
                    b'r' => Some(13),
                    b't' => Some(9),
                    b'v' => Some(11),
                    b'"' | b'?' | b'\'' | b'\\' => Some(u16::from(ch)),
                    _ => None,
                };
                if let Some(v) = simple {
                    cur.push(v);
                } else if ch == b'x' {
                    let mut v: u16 = 0;
                    while i < to {
                        match hex_val(raw[i]) {
                            Some(d) => {
                                v = v.wrapping_shl(4).wrapping_add(d as u16);
                                i += 1;
                            }
                            None => break,
                        }
                    }
                    cur.push(v);
                } else if (b'0'..=b'7').contains(&ch) {
                    let mut v: u16 = u16::from(ch - b'0');
                    while i < to && (b'0'..=b'7').contains(&raw[i]) {
                        v = v.wrapping_shl(3).wrapping_add(u16::from(raw[i] - b'0'));
                        i += 1;
                    }
                    cur.push(v);
                } else if (ch == b'\n' || ch == b'\r')
                    && i < to && (raw[i] == b'\n' || raw[i] == b'\r') && raw[i] != ch {
                        i += 1;
                    }
                // Any other escaped character is dropped, as Qt does.
                chop_limit = cur.len();
            }
            b'"' => {
                i += 1;
                cur_quoted = true;
                in_quotes = !in_quotes;
                if !in_quotes {
                    skip_spaces(&mut i);
                    chop_limit = cur.len();
                }
            }
            b',' if !in_quotes => {
                if !cur_quoted {
                    chop(&mut cur, chop_limit);
                }
                list.get_or_insert_with(Vec::new).push(String::from_utf16_lossy(&cur));
                cur.clear();
                cur_quoted = false;
                chop_limit = 0;
                i += 1;
                skip_spaces(&mut i);
            }
            _ => {
                let mut j = i + 1;
                while j < to && !matches!(raw[j], b'\\' | b'"' | b',') {
                    j += 1;
                }
                cur.extend(String::from_utf8_lossy(&raw[i..j]).encode_utf16());
                i = j;
            }
        }
    }
    if !cur_quoted {
        chop(&mut cur, chop_limit);
    }
    let last = String::from_utf16_lossy(&cur);
    match list {
        Some(mut l) => {
            l.push(last);
            IniValue::List(l)
        }
        None => IniValue::Str(last),
    }
}

/// Qt's value escaping. Qt 6 writes non-ASCII text as UTF-8, except inside
/// `@ByteArray(…)` / `@Variant(…)` / `@DateTime(…)`, whose Latin-1 bytes
/// above 0x7E are written as `\x` escapes.
fn escape_string(s: &str, out: &mut Vec<u8>) {
    let start = out.len();
    let use_codec = !(s.starts_with("@ByteArray(") || s.starts_with("@Variant(") || s.starts_with("@DateTime("));
    let mut needs_quotes = false;
    let mut escape_next_if_digit = false;
    for c in s.chars() {
        let ch = c as u32;
        if matches!(c, ';' | ',' | '=') {
            needs_quotes = true;
        }
        if escape_next_if_digit && c.is_ascii_hexdigit() {
            out.extend_from_slice(format!("\\x{:x}", ch).as_bytes());
            continue;
        }
        escape_next_if_digit = false;
        match c {
            '\0' => {
                out.extend_from_slice(b"\\0");
                escape_next_if_digit = true;
            }
            '\x07' => out.extend_from_slice(b"\\a"),
            '\x08' => out.extend_from_slice(b"\\b"),
            '\x0C' => out.extend_from_slice(b"\\f"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            '\x0B' => out.extend_from_slice(b"\\v"),
            '"' | '\\' => {
                out.push(b'\\');
                out.push(ch as u8);
            }
            _ if ch <= 0x1F || (ch >= 0x7F && !use_codec) => {
                out.extend_from_slice(format!("\\x{:x}", ch).as_bytes());
                escape_next_if_digit = true;
            }
            _ => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    let body = &out[start..];
    if needs_quotes || body.first() == Some(&b' ') || body.last() == Some(&b' ') {
        out.insert(start, b'"');
        out.push(b'"');
    }
}

/// Escapes a byte string as a Latin-1 QString (for `@ByteArray`/`@Variant`).
pub(crate) fn latin1_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// Bytes of a Latin-1 QString; characters above U+00FF are truncated like Qt.
pub(crate) fn latin1_bytes(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u32 as u8).collect()
}
