//! Qt `QDataStream` primitives (big-endian, Qt 5.6 encodings = stream
//! version 17, which the reference uses for its records).

use std::fmt;

use sp_core::{Rect, Rgba};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamError {
    pub offset: usize,
    pub what: &'static str,
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.what, self.offset)
    }
}

impl std::error::Error for StreamError {}

pub type Result<T> = std::result::Result<T, StreamError>;

/// A rectangle with floating-point coordinates (`QRectF`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    pub fn at_end(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn fail<T>(&self, what: &'static str) -> Result<T> {
        Err(StreamError { offset: self.pos, what })
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.data.len() - self.pos < n {
            return self.fail("unexpected end of data");
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.bytes(N)?.try_into().unwrap())
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }
    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }
    pub fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }
    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    /// `QString`; `None` for a null string.
    pub fn qstring(&mut self) -> Result<Option<String>> {
        let len = self.u32()?;
        if len == u32::MAX {
            return Ok(None);
        }
        if len % 2 != 0 {
            return self.fail("odd QString byte length");
        }
        let b = self.bytes(len as usize)?;
        let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        Ok(Some(String::from_utf16_lossy(&units)))
    }

    /// `QByteArray`; `None` for a null array.
    pub fn qbytearray(&mut self) -> Result<Option<&'a [u8]>> {
        let len = self.u32()?;
        if len == u32::MAX {
            return Ok(None);
        }
        Ok(Some(self.bytes(len as usize)?))
    }

    /// `QRect` (stored as left, top, right, bottom).
    pub fn qrect(&mut self) -> Result<Rect> {
        let (l, t, r, b) = (self.i32()?, self.i32()?, self.i32()?, self.i32()?);
        Ok(Rect::new(l, t, r - l + 1, b - t + 1))
    }

    pub fn qrectf(&mut self) -> Result<RectF> {
        Ok(RectF { x: self.f64()?, y: self.f64()?, width: self.f64()?, height: self.f64()? })
    }

    /// `QColor` with RGB spec as 8-bit; other specs are reported as `None`
    /// after consuming the bytes.
    pub fn qcolor(&mut self) -> Result<Option<Rgba>> {
        let spec = self.u8()?;
        let (a, r, g, b, _pad) = (self.u16()?, self.u16()?, self.u16()?, self.u16()?, self.u16()?);
        Ok((spec == 1).then(|| Rgba::rgba((r >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8, (a >> 8) as u8)))
    }

    /// `QImage` / `QPixmap`: a marker and a complete PNG file. Returns the PNG
    /// bytes, `None` for a null image.
    pub fn qimage_png(&mut self) -> Result<Option<&'a [u8]>> {
        if self.i32()? == 0 {
            return Ok(None);
        }
        let start = self.pos;
        if self.bytes(8)? != b"\x89PNG\r\n\x1a\n" {
            return self.fail("expected a PNG image");
        }
        loop {
            let len = self.u32()? as usize;
            let kind = self.array::<4>()?;
            self.bytes(len + 4)?;
            if &kind == b"IEND" {
                break;
            }
        }
        Ok(Some(&self.data[start..self.pos]))
    }
}

#[derive(Default)]
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.buf.push(v);
        self
    }
    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.u8(u8::from(v))
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn i64(&mut self, v: i64) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn qstring(&mut self, s: Option<&str>) -> &mut Self {
        match s {
            None => self.u32(u32::MAX),
            Some(s) => {
                let units: Vec<u16> = s.encode_utf16().collect();
                self.u32((units.len() * 2) as u32);
                for u in units {
                    self.u16(u);
                }
                self
            }
        }
    }
    pub fn qbytearray(&mut self, b: Option<&[u8]>) -> &mut Self {
        match b {
            None => self.u32(u32::MAX),
            Some(b) => {
                self.u32(b.len() as u32);
                self.buf.extend_from_slice(b);
                self
            }
        }
    }
    pub fn qrect(&mut self, r: Rect) -> &mut Self {
        self.i32(r.x).i32(r.y).i32(r.right() - 1).i32(r.bottom() - 1)
    }
    pub fn qrectf(&mut self, r: RectF) -> &mut Self {
        self.f64(r.x).f64(r.y).f64(r.width).f64(r.height)
    }
    pub fn qcolor(&mut self, c: Option<Rgba>) -> &mut Self {
        match c {
            None => self.u8(0).u16(0xFFFF).u16(0).u16(0).u16(0).u16(0),
            Some(c) => {
                let w = |v: u8| u16::from(v) * 257;
                self.u8(1).u16(w(c.a)).u16(w(c.r)).u16(w(c.g)).u16(w(c.b)).u16(0)
            }
        }
    }
    pub fn qimage_png(&mut self, png: Option<&[u8]>) -> &mut Self {
        match png {
            None => self.i32(0),
            Some(p) => {
                self.i32(1);
                self.buf.extend_from_slice(p);
                self
            }
        }
    }
}
