//! A small ZIP archive reader and writer (image group import/export).
//! Writes stored entries (the payload is PNG, already compressed) with
//! UTF-8 names; reads stored and deflated entries. No ZIP64, encryption or
//! multi-disk archives.

use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum ZipError {
    NotZip,
    Truncated,
    Unsupported(&'static str),
    Corrupt(String),
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::NotZip => f.write_str("not a ZIP archive"),
            ZipError::Truncated => f.write_str("truncated ZIP archive"),
            ZipError::Unsupported(what) => write!(f, "unsupported ZIP feature: {what}"),
            ZipError::Corrupt(what) => write!(f, "corrupt ZIP entry: {what}"),
        }
    }
}

impl std::error::Error for ZipError {}

/// Builds an archive in memory.
#[derive(Default)]
pub struct ZipWriter {
    out: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl ZipWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a stored entry.
    pub fn add(&mut self, name: &str, data: &[u8]) {
        let crc = crc32fast::hash(data);
        let offset = self.out.len() as u32;
        let (n, len) = (name.as_bytes(), data.len() as u32);
        // Local header: version 2.0, flags bit 11 (UTF-8 names), stored, no time.
        let header = |sig: u32, central: bool| {
            let mut h = Vec::with_capacity(46 + n.len());
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes()); // made by
            }
            h.extend_from_slice(&20u16.to_le_bytes()); // needed
            h.extend_from_slice(&0x0800u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // method: stored
            h.extend_from_slice(&0u16.to_le_bytes()); // time
            h.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&len.to_le_bytes());
            h.extend_from_slice(&len.to_le_bytes());
            h.extend_from_slice(&(n.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // extra
            if central {
                h.extend_from_slice(&[0; 6]); // comment length, disk, internal attributes
                h.extend_from_slice(&0u32.to_le_bytes()); // external attributes
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(n);
            h
        };
        self.out.extend_from_slice(&header(0x0403_4b50, false));
        self.out.extend_from_slice(data);
        self.central.extend_from_slice(&header(0x0201_4b50, true));
        self.count += 1;
    }

    pub fn finish(mut self) -> Vec<u8> {
        let (cd_offset, cd_size) = (self.out.len() as u32, self.central.len() as u32);
        self.out.append(&mut self.central);
        self.out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.out.extend_from_slice(&[0; 4]); // disks
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&cd_size.to_le_bytes());
        self.out.extend_from_slice(&cd_offset.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes()); // comment
        self.out
    }
}

/// Reads every file entry of an archive (directories are skipped).
pub fn read(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, ZipError> {
    let u16_at = |i: usize| data.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(ZipError::Truncated);
    let u32_at = |i: usize| data.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(ZipError::Truncated);
    // End of central directory: the last signature within the final 64 KiB + 22 bytes.
    let floor = data.len().saturating_sub(22 + 65_535);
    let eocd = (floor..data.len().saturating_sub(21)).rev().find(|&i| data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or(ZipError::NotZip)?;
    let count = u16_at(eocd + 10)? as usize;
    let mut at = u32_at(eocd + 16)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(at)? != 0x0201_4b50 {
            return Err(ZipError::Corrupt("central directory".into()));
        }
        let flags = u16_at(at + 8)?;
        let method = u16_at(at + 10)?;
        let crc = u32_at(at + 16)?;
        let size = u32_at(at + 20)? as usize;
        let raw_len = u32_at(at + 24)? as usize;
        let (n, extra, comment) = (u16_at(at + 28)? as usize, u16_at(at + 30)? as usize, u16_at(at + 32)? as usize);
        let local = u32_at(at + 42)? as usize;
        let name_bytes = data.get(at + 46..at + 46 + n).ok_or(ZipError::Truncated)?;
        let name = if flags & 0x0800 != 0 { String::from_utf8_lossy(name_bytes).into_owned() } else { name_bytes.iter().map(|&b| b as char).collect() };
        at += 46 + n + extra + comment;
        if flags & 1 != 0 {
            return Err(ZipError::Unsupported("encryption"));
        }
        if name.ends_with('/') {
            continue;
        }
        if u32_at(local)? != 0x0403_4b50 {
            return Err(ZipError::Corrupt(name));
        }
        let start = local + 30 + u16_at(local + 26)? as usize + u16_at(local + 28)? as usize;
        let body = data.get(start..start + size).ok_or(ZipError::Truncated)?;
        let content = match method {
            0 => body.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(body, raw_len.max(1)).map_err(|_| ZipError::Corrupt(name.clone()))?,
            _ => return Err(ZipError::Unsupported("compression method")),
        };
        if content.len() != raw_len || crc32fast::hash(&content) != crc {
            return Err(ZipError::Corrupt(name));
        }
        out.push((name, content));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_entries() {
        let mut w = ZipWriter::new();
        w.add("index.spgi", b"hello");
        w.add("组/图.sprec", &[7u8; 1000]);
        w.add("empty", b"");
        let zip = w.finish();
        let entries = read(&zip).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0], ("index.spgi".to_string(), b"hello".to_vec()));
        assert_eq!(entries[1].0, "组/图.sprec");
        assert_eq!(entries[1].1, vec![7u8; 1000]);
        assert!(entries[2].1.is_empty());
        // Damage is detected.
        let mut bad = zip.clone();
        let i = bad.windows(5).position(|w| w == b"hello").unwrap();
        bad[i] = b'j';
        assert!(matches!(read(&bad), Err(ZipError::Corrupt(_))));
        assert_eq!(read(b"not a zip at all, definitely not"), Err(ZipError::NotZip));
    }

    #[test]
    fn reads_deflated_entries() {
        // A deflated entry, assembled by hand with miniz_oxide.
        let content = b"abcabcabcabcabcabcabcabc group record".repeat(20);
        let packed = miniz_oxide::deflate::compress_to_vec(&content, 6);
        let mut w = ZipWriter::new();
        w.add("x", &packed);
        let mut zip = w.finish();
        // Patch method (8), CRC and the uncompressed size in both headers.
        let crc = crc32fast::hash(&content).to_le_bytes();
        let size = (content.len() as u32).to_le_bytes();
        for (sig, off) in [([0x50, 0x4b, 0x03, 0x04], 0usize), ([0x50, 0x4b, 0x01, 0x02], 2)] {
            let i = zip.windows(4).position(|w| w == sig).unwrap() + off;
            zip[i + 8..i + 10].copy_from_slice(&8u16.to_le_bytes());
            zip[i + 14..i + 18].copy_from_slice(&crc);
            zip[i + 22..i + 26].copy_from_slice(&size);
        }
        let entries = read(&zip).unwrap();
        assert_eq!(entries[0].1, content);
    }

    /// Interop with other ZIP implementations: SP_ZIP_OUT=<file> writes an
    /// archive, SP_ZIP_IN=<file> must read; skipped otherwise.
    #[test]
    fn external_archives_when_given() {
        if let Some(out) = std::env::var_os("SP_ZIP_OUT") {
            let mut w = ZipWriter::new();
            w.add("index.spgi", b"hello");
            w.add("组/图.sprec", &[7u8; 1000]);
            std::fs::write(out, w.finish()).unwrap();
        }
        if let Some(input) = std::env::var_os("SP_ZIP_IN") {
            let entries = read(&std::fs::read(input).unwrap()).unwrap();
            let names: Vec<(&str, usize)> = entries.iter().map(|(n, d)| (n.as_str(), d.len())).collect();
            eprintln!("{names:?}");
            assert!(!entries.is_empty());
        }
    }
}
