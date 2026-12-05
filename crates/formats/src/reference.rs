//! The reference's records (read-only): snip history (`.sp1`), session
//! restore (`.sp0`) and image groups (`.sp2`). Layouts:
//! `docs/reverse-engineering/04-data-formats.md`.

use sp_core::Rect;

use crate::datastream::{RectF, Reader, Result, StreamError};

pub const MAGIC_SNIP: &str = "SNIPASTE-SNIP";
/// Sic: the reference spells it this way.
pub const MAGIC_RESTORE: &str = "SNIPASTE-RESOTRE";
pub const MAGIC_GROUP: &str = "SNIPASTE-GROUP";
/// Oldest and newest record versions the reference accepts.
pub const MIN_VERSION: u32 = 100;
pub const MAX_VERSION: u32 = 201;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordKind {
    Snip,
    Restore,
    Group,
}

/// Identifies a record file from its first bytes: kind and version.
pub fn sniff(data: &[u8]) -> Option<(RecordKind, u32)> {
    let mut r = Reader::new(data);
    let magic = r.qstring().ok()??;
    let kind = match magic.as_str() {
        MAGIC_SNIP => RecordKind::Snip,
        MAGIC_RESTORE => RecordKind::Restore,
        MAGIC_GROUP => RecordKind::Group,
        _ => return None,
    };
    Some((kind, r.u32().ok()?))
}

fn check_version(v: u32, offset: usize) -> Result<()> {
    if (MIN_VERSION..=MAX_VERSION).contains(&v) {
        Ok(())
    } else {
        Err(StreamError { offset, what: "unsupported record version" })
    }
}

/// One snip record (`history/snip/*.sp1`).
#[derive(Clone, Debug, PartialEq)]
pub struct SnipRecord<'a> {
    pub version: u32,
    /// The whole captured desktop, PNG.
    pub desktop_png: &'a [u8],
    /// (v ≥ 171) snip parameter, 0.0 observed.
    pub param: f64,
    /// Selection in desktop coordinates.
    pub selection: Rect,
    /// (v ≥ 198) mode value, 0 observed.
    pub mode: i32,
    /// The annotation scene (v ≥ 191), if it could be decoded.
    pub scene: Option<SnipScene<'a>>,
    /// Serialized scene as stored.
    pub scene_raw: &'a [u8],
}

/// Header of the annotation scene of a snip record.
#[derive(Clone, Debug, PartialEq)]
pub struct SnipScene<'a> {
    /// Creation time, milliseconds since the Unix epoch (UTC).
    pub created_ms: i64,
    pub flag: bool,
    pub value: i32,
    /// Captured cursor position and size.
    pub cursor_rect: RectF,
    pub cursor_png: Option<&'a [u8]>,
    /// Number of undo commands that follow (annotations).
    pub command_count: i32,
    /// The undo commands, undo index and selection, as stored.
    pub commands_raw: &'a [u8],
}

impl SnipRecord<'_> {
    /// The visible annotations of the record's scene.
    pub fn annotations(&self) -> Result<crate::refscene::RefScene> {
        crate::refscene::scene(&mut Reader::new(self.scene_raw), self.version)
    }
}

impl<'a> SnipRecord<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        if r.qstring()?.as_deref() != Some(MAGIC_SNIP) {
            return Err(StreamError { offset: 0, what: "not a snip record" });
        }
        let version = r.u32()?;
        check_version(version, 0)?;
        let desktop_png = r.qimage_png()?.ok_or(StreamError { offset: r.position(), what: "null desktop image" })?;
        if version < 191 {
            return Err(StreamError { offset: r.position(), what: "snip records before version 191 are not supported" });
        }
        let param = if version >= 171 { r.f64()? } else { 0.0 };
        let selection = r.qrect()?;
        let mode = if version >= 198 { r.i32()? } else { 0 };
        let scene_raw = r.qbytearray()?.unwrap_or(&[]);
        let scene = SnipScene::parse(scene_raw, version).ok();
        Ok(Self { version, desktop_png, param, selection, mode, scene, scene_raw })
    }
}

impl<'a> SnipScene<'a> {
    pub fn parse(data: &'a [u8], version: u32) -> Result<Self> {
        let mut r = Reader::new(data);
        let created_ms = r.i64()?;
        let flag = r.bool()?;
        let (value, cursor_rect, cursor_png) = if version >= 195 {
            let value = r.i32()?;
            let rect = r.qrectf()?;
            let _second = r.qimage_png()?;
            (value, rect, r.qimage_png()?)
        } else {
            let value = r.i32()?;
            let rect = r.qrect()?;
            let png = r.qimage_png()?;
            let rf = RectF { x: rect.x.into(), y: rect.y.into(), width: rect.width.into(), height: rect.height.into() };
            (value, rf, png)
        };
        let command_count = if version >= 165 { r.i32()? } else { 0 };
        Ok(Self { created_ms, flag, value, cursor_rect, cursor_png, command_count, commands_raw: r.remaining() })
    }
}

/// An image-group file (`history/<group>/.sp2`): a header, then window
/// records appended one after another.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupRecord<'a> {
    pub version: u32,
    pub header_flag: bool,
    pub header_value: i32,
    pub header_version: u32,
    /// Appended window records (`i32 1`, `u32 version`, window data), as stored.
    pub windows_raw: &'a [u8],
}

impl<'a> GroupRecord<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        if r.qstring()?.as_deref() != Some(MAGIC_GROUP) {
            return Err(StreamError { offset: 0, what: "not a group record" });
        }
        let version = r.u32()?;
        check_version(version, 0)?;
        let header = r.qbytearray()?.unwrap_or(&[]);
        let mut h = Reader::new(header);
        let (header_flag, header_value, header_version) = (h.bool()?, h.i32()?, h.u32()?);
        Ok(Self { version, header_flag, header_value, header_version, windows_raw: r.remaining() })
    }
}
