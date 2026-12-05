# 04 — Data Formats (history, restore, groups)

The byte-level layouts of windows, scenes and the restore file are in
[10-history-records.md](10-history-records.md) (writers and readers side
by side); this page keeps the overview.

All records are Qt `QDataStream` streams, big-endian, written atomically
(`QSaveFile`: temp file + rename). Field layouts below are for the current
record version; item-level layouts of annotations are pinned in P1 against
real files (`sp-formats` tests).

## Common framing

```text
QString   magic            UTF-16BE with quint32 byte length (encrypted literal in the binary)
quint32   record version   201 in 2.11.2; readers accept 100 ≤ v ≤ 201
…         body             stream version 17 (Qt 5.6 encoding) from here on
```

Readers branch on the record version (thresholds seen: 135, 142, 165, 171,
178, 191, 195, 198). A version outside the range logs "Unsupported format of
history record file" and the record is skipped.

| Magic | File | Content |
| --- | --- | --- |
| `SNIPASTE-SNIP` | `history/snip/<id>.sp1` | one snip record |
| `SNIPASTE-RESOTRE` (sic) | `history/.sp0` | image windows of the current session, restored at startup |
| `SNIPASTE-GROUP` | `history/<group-id>/.sp2` | one image group |

## Primitive encodings (stream version 17)

| Type | Bytes |
| --- | --- |
| `bool`, `qint8` | 1 |
| `qint32`, `quint32` | 4 |
| `qint64` | 8 |
| `double` | 8, IEEE-754 big-endian (double precision) |
| `QString` | `quint32` byte length (`0xFFFFFFFF` = null) + UTF-16BE |
| `QByteArray` | `quint32` length (`0xFFFFFFFF` = null) + bytes |
| `QRect` | `qint32 left, top, right, bottom` (right = left + width − 1) |
| `QRectF` | `double x, y, width, height` |
| `QPoint` / `QPointF` | `qint32 x, y` / `double x, y` |
| `QColor` | `qint8 spec` (1 = RGB), `quint16 alpha, red, green, blue, pad` |
| `QPixmap` / `QImage` | `qint32 0` (null) or `qint32 1` followed by a complete PNG file |

## Snip record (`.sp1`)

One file per successful snip (and per unsaved snip when "Include unsaved
screenshots" is on); names are short base-36 counters (`004i2.sp1`,
`004i3.sp1`, …). The newest `Max number of history records` are kept.

```text
QString    magic "SNIPASTE-SNIP"
quint32    version (201)
QPixmap    the whole captured desktop (PNG)
double     (v ≥ 171) snip parameter, 0.0 observed (applied through the corner-radius path)
QRect      selection, desktop coordinates (left, top, right, bottom)
qint32     (v ≥ 198) a mode value, 0 observed (set through the corner-radius / size-unit path)
QByteArray annotation scene (below)
```

Example: a 2240×1400 desktop PNG (≈ 0.2–1.8 MB), selection
`(352, 226, 2209, 1271)` = x 352, y 226, 1858×1046 — the same rectangle the
reference logs as "Screenshot (352, 226, 1858 x 1046)".

### Annotation scene (inside the snip record)

```text
qint64     creation time, milliseconds since the Unix epoch (UTC)
bool       (v ≥ 191) flag
qint32     (v ≥ 195) value
QRectF     captured cursor: position and size (e.g. 1996, 532, 48 × 48)
QPixmap    second cursor image (null observed)
QPixmap    cursor image (48×48 PNG)
qint32     number of undo commands N   (v ≥ 165)
N ×        undo command (type tag + payload; creates, modifies, deletes items)
qint32     undo-stack index (commands after it are redo-able)
qint32     number of selected items M, then M × qint32 item index
…          tool state (pen, colors, number counters) — P1
```

The scene is stored as the *undo stack*, not as a flat item list, so
replaying a record restores undo/redo exactly. Records of a plain snip with
no annotation end right after the three zero counts.

## Restore file (`.sp0`)

Written when image windows change (and on exit) unless disabled; read at
startup ("Failed to open history file …/.sp0 for reading" when absent).
After the framing it holds the state of the image windows (header bytes
`0863 0365 01…` follow the version); the development machine's file is ~2.2 KB, so
window images themselves live in the group folders, not here. Repeated
per-tool blocks carry pen records such as
`01 ffff eded 1c1c 2424 0000` (opaque `#ED1C24`, the default red) and
`double` pen widths (`4003 3333 3333 3333` = 2.4). Field layout pinned in P1
from the writer (`0x1402dfa70`) and reader.

## Group file (`.sp2`)

Each image group lives in a folder with a random six-character name
(`history/WPP8GS/`). Its `.sp2` is an append log:

```text
QString    magic "SNIPASTE-GROUP"
quint32    version
QByteArray group header: bool (1), qint32 (0), quint32 version     — an empty group is 49 bytes
then, per image window added to the group (appended):
  qint32   1
  quint32  version (v ≥ 142)
  …        the window record
```

Unused group folders are removed at startup. Groups can be exported and
imported as `.zip` archives ("Snipaste image groups", QuaZIP).

## Our formats

snipaste-reimpl reads all three record kinds (import of an existing
profile) and writes its own compact records: a small header, the image as
fast-compressed PNG or QOI, and the scene as a flat item list plus an
undo log. Writing reference-compatible records is not a goal.

Image windows and groups (in the history folder):

| File | Content |
|---|---|
| `groups.sprec` | group index: `"SPGI"`, u32 version 1, QString current id, QString previous id (null if none), u32 count, count × (QString id, QString name) — `sp_pin::groups` |
| `groups/<id>.sprec` | one group's windows: `"SPPN"`, u32 version 2, u32 count, count × (QByteArray PNG, i32 x, i32 y, f64 zoom, u8 opacity, u32 rotation, 8 bools: flips, invert, grayscale, smoothing, shadow, thumbnail, topmost, QByteArray annotations, QByteArray animated source file or null; version 1 has no animation field) — `sp_pin::session` |
| `pins.sprec` | the single-group record of earlier builds; moved into the "Default" group on first start |

Group ids are six characters [A-Z0-9]. Only the current group's windows
are in memory; switching writes its record and reads the target's.
Records are written atomically (temporary file + rename) and in capture
order. An exported group archive (`.zip`, stored entries) holds a
`groups.sprec` index of the exported groups and their
`groups/<id>.sprec` records.
