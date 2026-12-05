//! QSettings value encodings: plain strings, lists, `@ByteArray(…)`,
//! `@Variant(…)` (QDataStream, version Qt 4.0), `@Rect/@Size/@Point(…)`.

use sp_core::Rgba;

use crate::ini::{IniValue, latin1_bytes, latin1_string};

/// Qt 5 meta-type ids used inside `@Variant(…)`.
pub mod type_id {
    pub const BOOL: u32 = 1;
    pub const INT: u32 = 2;
    pub const DOUBLE: u32 = 6;
    pub const STRING: u32 = 10;
    pub const STRING_LIST: u32 = 11;
    pub const BYTE_ARRAY: u32 = 12;
    pub const FONT: u32 = 64;
    pub const COLOR: u32 = 67;
}

/// A decoded settings value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Invalid,
    String(String),
    List(Vec<String>),
    Bytes(Vec<u8>),
    Rect { x: i32, y: i32, width: i32, height: i32 },
    Size { width: i32, height: i32 },
    Point { x: i32, y: i32 },
    Variant(Variant),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Variant {
    Bool(bool),
    Int(i32),
    Double(f64),
    String(String),
    StringList(Vec<String>),
    /// QColor with spec RGB (16-bit channels reduced to 8 bits); `None` = invalid color.
    Color(Option<Rgba>),
    /// Any other type, kept verbatim (type id + payload) so it round-trips.
    Raw { type_id: u32, data: Vec<u8> },
}

impl Value {
    pub fn from_ini(v: &IniValue) -> Value {
        match v {
            IniValue::List(l) => Value::List(l.clone()),
            IniValue::Str(s) => Self::from_string(s),
        }
    }

    fn from_string(s: &str) -> Value {
        let Some(rest) = s.strip_prefix('@') else {
            return Value::String(s.to_string());
        };
        if let Some(r) = rest.strip_prefix('@') {
            return Value::String(format!("@{r}"));
        }
        let inner = |prefix: &str| rest.strip_prefix(prefix).and_then(|r| r.strip_suffix(')'));
        if rest == "Invalid()" {
            return Value::Invalid;
        }
        if let Some(b) = inner("ByteArray(") {
            return Value::Bytes(latin1_bytes(b));
        }
        if let Some(b) = inner("Variant(") {
            return Variant::decode(&latin1_bytes(b)).map_or(Value::String(s.to_string()), Value::Variant);
        }
        let ints = |t: &str| t.split_whitespace().map(|n| n.parse::<i32>().ok()).collect::<Option<Vec<_>>>();
        if let Some(v) = inner("Rect(").and_then(ints).filter(|v| v.len() == 4) {
            return Value::Rect { x: v[0], y: v[1], width: v[2], height: v[3] };
        }
        if let Some(v) = inner("Size(").and_then(ints).filter(|v| v.len() == 2) {
            return Value::Size { width: v[0], height: v[1] };
        }
        if let Some(v) = inner("Point(").and_then(ints).filter(|v| v.len() == 2) {
            return Value::Point { x: v[0], y: v[1] };
        }
        Value::String(s.to_string())
    }

    pub fn to_ini(&self) -> IniValue {
        let s = match self {
            Value::Invalid => "@Invalid()".to_string(),
            Value::String(s) if s.starts_with('@') => format!("@{s}"),
            Value::String(s) => s.clone(),
            Value::List(l) => return IniValue::List(l.clone()),
            Value::Bytes(b) => format!("@ByteArray({})", latin1_string(b)),
            Value::Rect { x, y, width, height } => format!("@Rect({x} {y} {width} {height})"),
            Value::Size { width, height } => format!("@Size({width} {height})"),
            Value::Point { x, y } => format!("@Point({x} {y})"),
            Value::Variant(v) => format!("@Variant({})", latin1_string(&v.encode())),
        };
        IniValue::Str(s)
    }

    /// QVariant::toString() semantics (lists joined with ", " for convenience).
    pub fn as_string(&self) -> Option<String> {
        match self {
            Value::String(s) | Value::Variant(Variant::String(s)) => Some(s.clone()),
            Value::List(l) | Value::Variant(Variant::StringList(l)) => Some(l.join(", ")),
            Value::Variant(Variant::Int(i)) => Some(i.to_string()),
            Value::Variant(Variant::Double(d)) => Some(d.to_string()),
            Value::Variant(Variant::Bool(b)) => Some(b.to_string()),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<Vec<String>> {
        match self {
            Value::List(l) | Value::Variant(Variant::StringList(l)) => Some(l.clone()),
            Value::String(s) if s.is_empty() => Some(Vec::new()),
            Value::String(s) => Some(vec![s.clone()]),
            Value::Invalid => Some(Vec::new()),
            _ => None,
        }
    }

    /// QVariant(QString)::toBool(): false for "", "0" and "false".
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Variant(Variant::Bool(b)) => Some(*b),
            Value::Variant(Variant::Int(i)) => Some(*i != 0),
            _ => {
                let s = self.as_string()?;
                let t = s.trim();
                Some(!(t.is_empty() || t == "0" || t.eq_ignore_ascii_case("false")))
            }
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Variant(Variant::Int(i)) => Some(i64::from(*i)),
            Value::Variant(Variant::Bool(b)) => Some(i64::from(*b)),
            _ => {
                let s = self.as_string()?;
                let t = s.trim();
                t.parse::<i64>().ok().or_else(|| t.parse::<f64>().ok().filter(|f| f.is_finite()).map(|f| f.round() as i64))
            }
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Variant(Variant::Double(d)) => Some(*d),
            Value::Variant(Variant::Int(i)) => Some(f64::from(*i)),
            _ => self.as_string()?.trim().parse::<f64>().ok(),
        }
    }

    /// A color stored as `@Variant(QColor)` or as `#hex` text.
    pub fn as_color(&self) -> Option<Rgba> {
        match self {
            Value::Variant(Variant::Color(c)) => *c,
            _ => Rgba::parse_hex(self.as_string()?.trim()),
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.data.get(self.pos..self.pos + n)?;
        self.pos += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }
    fn string(&mut self) -> Option<String> {
        let len = self.u32()?;
        if len == u32::MAX {
            return Some(String::new());
        }
        let bytes = self.take(len as usize)?;
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

fn put_string(out: &mut Vec<u8>, s: &str) {
    let units: Vec<u16> = s.encode_utf16().collect();
    out.extend_from_slice(&((units.len() * 2) as u32).to_be_bytes());
    for u in units {
        out.extend_from_slice(&u.to_be_bytes());
    }
}

impl Variant {
    /// Decodes a QVariant written with QDataStream version Qt 4.0.
    pub fn decode(data: &[u8]) -> Option<Variant> {
        let mut r = Reader { data, pos: 0 };
        let type_id = r.u32()?;
        let v = match type_id {
            type_id::BOOL => Variant::Bool(r.u8()? != 0),
            type_id::INT => Variant::Int(r.u32()? as i32),
            type_id::DOUBLE => Variant::Double(f64::from_bits(u64::from(r.u32()?) << 32 | u64::from(r.u32()?))),
            type_id::STRING => Variant::String(r.string()?),
            type_id::STRING_LIST => {
                let n = r.u32()?;
                let mut l = Vec::with_capacity(n.min(1024) as usize);
                for _ in 0..n {
                    l.push(r.string()?);
                }
                Variant::StringList(l)
            }
            type_id::COLOR => {
                let spec = r.u8()?;
                let (a, red, g, b, _pad) = (r.u16()?, r.u16()?, r.u16()?, r.u16()?, r.u16()?);
                match spec {
                    0 => Variant::Color(None),
                    1 => Variant::Color(Some(Rgba::rgba((red >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8, (a >> 8) as u8))),
                    _ => return Some(Variant::Raw { type_id, data: data[4..].to_vec() }),
                }
            }
            _ => return Some(Variant::Raw { type_id, data: data[4..].to_vec() }),
        };
        if r.pos != data.len() {
            return Some(Variant::Raw { type_id, data: data[4..].to_vec() });
        }
        Some(v)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Variant::Bool(b) => {
                out.extend_from_slice(&type_id::BOOL.to_be_bytes());
                out.push(u8::from(*b));
            }
            Variant::Int(i) => {
                out.extend_from_slice(&type_id::INT.to_be_bytes());
                out.extend_from_slice(&i.to_be_bytes());
            }
            Variant::Double(d) => {
                out.extend_from_slice(&type_id::DOUBLE.to_be_bytes());
                out.extend_from_slice(&d.to_bits().to_be_bytes());
            }
            Variant::String(s) => {
                out.extend_from_slice(&type_id::STRING.to_be_bytes());
                put_string(&mut out, s);
            }
            Variant::StringList(l) => {
                out.extend_from_slice(&type_id::STRING_LIST.to_be_bytes());
                out.extend_from_slice(&(l.len() as u32).to_be_bytes());
                for s in l {
                    put_string(&mut out, s);
                }
            }
            Variant::Color(c) => {
                out.extend_from_slice(&type_id::COLOR.to_be_bytes());
                match c {
                    None => {
                        out.push(0);
                        out.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0]);
                    }
                    Some(c) => {
                        out.push(1);
                        for v in [c.a, c.r, c.g, c.b] {
                            out.extend_from_slice(&(u16::from(v) * 257).to_be_bytes());
                        }
                        out.extend_from_slice(&[0, 0]);
                    }
                }
            }
            Variant::Raw { type_id, data } => {
                out.extend_from_slice(&type_id.to_be_bytes());
                out.extend_from_slice(data);
            }
        }
        out
    }
}
