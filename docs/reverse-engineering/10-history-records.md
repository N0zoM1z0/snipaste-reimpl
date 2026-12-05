# Snipaste 2.11.2 history records: `.sp0`, `.sp2` and annotation scenes

Byte-level description for import into snipaste-reimpl. Derived from the
reference binary (Qt 6, x64) by reading writers and readers side by side;
every `QDataStream` overload was resolved from the call target in the
binary (`tools/dis.py` = capstone over `Snipaste.exe` + the IDA import
table), not guessed from decompiler output. Function addresses are given in
brackets. Field names are ours; "(?)" marks a name that is a guess.

Validation status (details in §9):

| Part | Real sample | Result |
|---|---|---|
| `.sp0` (v201) | `history/.sp0`, 2191 B | parsed to the last byte, internal check value matches |
| `.sp2` header | `WPP8GS/.sp2`, 49 B, v193, empty | parsed |
| window record | none on disk | synthetic sample built from this spec, round-tripped |
| scene + undo stack | 20 × `.sp1`, `004iq.sp1` has 2 commands (marker, eraser) | all 20 parsed to the last byte |

Parsers: `sp_formats::refscene` (Rust, used by the import) and its tests
(`crates/formats/tests/refscene.rs`, synthetic group file
`crates/formats/tests/data/synthetic.sp2` built from this layout).

---

## 1. Conventions

* Big-endian `QDataStream`. After the version field every record switches
  the stream to version **17** (`Qt_5_6`) [global `0x1406188d0`]; all
  types below use the Qt 5.6 encodings even though the binary is Qt 6.
* Record version written by 2.11.2: **201** [global `0x1406188d4`].
  Readers accept `100 ≤ v ≤ 201` [`0x1402d3ca0`].
* `bool` = 1 byte; `i32`/`u32` = 4; `i64` = 8; `f64` = IEEE double.
* `QString` = `u32` byte length (`0xFFFFFFFF` = null) + UTF-16BE.
* `QByteArray` = `u32` length (`0xFFFFFFFF` = null) + bytes.
* `QColor` = `i8 spec` (0 invalid, 1 RGB) + `u16 alpha, red, green, blue, pad`
  (16-bit channels, `0xEDED` = 0xED). Invalid colour: `00 FFFF 0000 0000 0000 0000`.
* `QPoint` = 2 × `i32`; `QPointF` = 2 × `f64`; `QRect` = `i32 left, top, right, bottom`
  (inclusive); `QRectF` = `f64 x, y, w, h`; `QSize` = 2 × `i32`.
* `QTransform` = 9 × `f64`: `m11 m12 m13 m21 m22 m23 dx dy m33` (row-vector
  convention: `x' = m11·x + m21·y + dx`, `y' = m12·x + m22·y + dy`).
* `QPixmap`/`QImage` = `i32 0` (null) or `i32 1` + a complete PNG file (no
  length prefix; find the end by walking PNG chunks to `IEND`).
* `QList<T>` (custom writers too) = `u32`/`i32` count + elements.
* `QFont` (v17 layout, validated on `.sp0`): `QString family`, `QString styleName`,
  `f64 pointSize`, `i32 pixelSize`, `u8 styleHint`, `u16 styleStrategy`,
  `u8 0`, `u8 weight` (Qt 5 scale: 50 normal, 75 bold), `u8 bits`
  (0x01 italic, 0x02 underline, 0x04 strike-out, 0x08 fixed pitch, 0x10 kerning,
  0x40 overline, 0x80 oblique), `u16 stretch`, `u8 extraBits`, `i32 letterSpacing`,
  `i32 wordSpacing` (26.6 fixed), `u8 hintingPreference`, `u8 capitalization` — 32 bytes + strings.
* `QVariant` (v17 written by Qt 6): `u32 type` (Qt 5 numbering: 1 bool, 2 int,
  3 uint, 4 i64, 6 double, 10 QString, 11 QStringList, 12 QByteArray, 67 QColor, …),
  `u8 isNull`, then the value; user types write `QByteArray name` (with NUL)
  before the value. Only QString/QByteArray values are expected here.

### Record file framing (all three kinds)

Written through `QSaveFile` (temp + rename) [`0x14026f1e0`]:

```
QString    magic
u32        version (201)
QByteArray payload          (stream version set to 17 before this field)
[ … ]      only .sp2 may have more data after the payload (appended blocks, §2)
```

Magics (encrypted literals in the binary, read back from files):
`SNIPASTE-SNIP` (`.sp1`), `SNIPASTE-RESOTRE` (sic, `.sp0`), `SNIPASTE-GROUP` (`.sp2`).

---

## 2. Group file `.sp2`

### Location

`<history_dir>/<group id>/.sp2`; the group id is the folder name kept in
the group list of `.sp0` (§6). When image groups are disabled / there is
no current group, the "group folder" is `<history_dir>` itself, i.e.
`history/.sp2` [`0x1402e7600`, `0x1402e78b0`]. The window images are
**separate files in the same folder** (§3.1); the record stores only the
file name.

### Layout [reader `0x1402e0ea0`, block reader `0x1402e2080`]

```
QString  "SNIPASTE-GROUP"
u32      V                      file version
if V >= 160:
    QByteArray main             -> contains:  bool shown;  Block(appended=false)
else:
    bool shown;  Block(appended=false)          (directly in the file)
repeat until end of file:
    Block(appended=true)        (appended after the payload, outside it)

Block:
    i32  N                      number of window records
    if V >= 142:  u32 BV        version of the records in this block
    else:         BV = V for the main block, 201 for appended blocks
    N × WindowRecord(BV)        (§3)
```

* `shown`: global "pins visible" state of the group (false → all windows of
  the group are hidden after loading) [`0x1402d9600`, `byte_1406188c1`].
* Empty group (the 49-byte sample, V = 193): payload = `01 | 00000000 | 000000C1`
  = shown, N = 0, BV = 193.

### Is it append-only? No delete/modify entries exist.

* **Current group** — whole file rewritten [`0x1402dfa70`]: payload =
  `bool shown, i32 N, u32 201, N × WindowRecord` for all live windows in
  z/creation list order. Triggered by any change of the group's windows
  (added, closed, moved, edited, …; a dirty flag + debounce) and after
  loading a file whose version ≠ 201. Closing a window = the next rewrite
  omits it. This is the only place records disappear.
* **Another group** (copy/move window to a group that is not current)
  [`0x1402e7990`]: the old file bytes are copied verbatim, then a block
  `i32 1, [u32 201 if file V ≥ 142], WindowRecord` is appended, the window's
  image file is copied into the target folder (`QFile::copy`), and the
  group's window count in the group list is incremented. If the file does
  not exist yet it is created with an empty main block first.
* Appended blocks therefore only accumulate in non-current groups; they are
  merged into the main block the next time that group is current and
  saved. Windows from appended blocks are "touched" (raised to the top of
  the activation order) after loading [`0x1402bccb0`].
* Writing a group that is not current with `0x1402dfa70` writes an *empty*
  group (`shown=1, N=0`) — used to create/clear groups.

---

## 3. Window record (image window = `Paster`)

Writer [`0x1402bcd10`], reader [`0x1402bcfd0`]. `v` = the block version BV.
Offsets are `Paster` member offsets (for cross-referencing only).

| # | Type | Cond. | Field (offset) | Meaning |
|---|---|---|---|---|
| 1 | QString | | image_file (+368) | file name of the window image inside the group folder. **If empty, the record ends here** (nothing else is written; reader drops the window). |
| 2 | QString | | source_path (+152) | for source type 3: path of the file the image was loaded from; else empty |
| 3 | QString | v ≥ 167 | s176 (+176) | second string from the paste options (?), usually empty |
| 4 | QVariantMap | | mime (+232) | `i32 n`, n × (`QString key`, `QVariant value`), keys in ascending order [`0x1402d0550`/`0x1402d05e0`] — the clipboard formats the window was created from (§3.2) |
| 5 | i32 | | source_type (+200) | 3 = loaded from a file (path in #2 and in the mime map); other values: clipboard/snip sources (not decoded) |
| 6 | bool | | ignore_format (+281) | render text/HTML sources as plain text [`0x1402b5c90`] |
| 7 | bool | | smooth_scaling (+282) | [`0x1402bd640`] |
| 8 | i32 | v ≥ 151 | background_mode (+96) | fill behind transparent images: 0 none, 1 fixed colour, 2 checkerboard (20 px), 3 second pattern (?), 4 custom colour #9 [`0x1402b1d90`] |
| 9 | QColor | v ≥ 169 | background_color (+104) | used by mode 4 |
| 10 | bool | | shadow (+280) | Q_PROPERTY `shadow` [`0x1402bae50`] |
| 11 | f64 | | zoom_ref (+240) | zoom treated as "original size" by the reset-zoom toggle (default 1.0) |
| 12 | f64 | | zoom (+248) | current zoom factor [`0x1402b63d0`] |
| 13 | f64 | v ≥ 163 | saved_zoom (+256) | zoom remembered by the reset toggle (default −1 = none) [`0x1402b4b20`] |
| 14 | f64 | v ≥ 174 | saved_opacity (+264) | opacity remembered by the reset toggle (default 1.0) |
| 15 | bool | v ≥ 134 | mirror_h (+272) | [`0x1402bb350`] |
| 16 | bool | v ≥ 134 | mirror_v (+273) | |
| 17 | bool | v ≥ 146 | grayscale (+274) | luma `(5R+16G+11B)/32` [`0x14027ac80`]; wins over invert |
| — | | | | **order differs by version from here:** |
| 18a | bool | v ≥ 175 | invert (+275) | 255 − channel [`0x14027adc0`] |
| 19 | i32 | | rotation (+276) | degrees, multiples of 90, 0–270 [`0x1402bb260`] |
| 20 | f64 | | opacity (+336) | window opacity; **written but discarded by the reader** (restored windows come back opaque) |
| 21 | bool | v ≥ 175, or v ≥ 147 | click_through (+284) | input transparency [`0x1402c9b20`] |
| 22 | bool | v ≥ 154 | topmost (+285) | Q_PROPERTY `topmost` (default true) |
| 23 | bool | v ≥ 161 | solo (+292) | "solo" mode (other windows hidden) |
| 24 | i32 | v ≥ 170 | desktop (+296) | virtual-desktop number, −1 = none; Q_PROPERTY `desktop` |
| 25 | i32 | v ≥ 197 | corner_radius (+300) | `setCornerRadius`, scaled with zoom |
| 26 | QPoint | | pos | top-left of the window (global logical coordinates, `QWidget::pos`) |
| 27 | i32 | | activation_serial (+288) | increasing counter; the highest one is the last active window |
| 28 | bool | v ≥ 137 | viewport_mode (+456) | window shows a scrollable viewport of the image (?) [`0x1402cbb10`] |
| 29 | QRect | v ≥ 137 | viewport_rect (+460) | window size in that mode |
| 30 | QTransform ×2 | v ≥ 150 and #28 | view transform (+480), viewport transform (+568) | for 137 ≤ v < 150 one QTransform (+480) is always present |
| 31 | bool | | animated | the window shows a `QMovie` (GIF/APNG/WebP) |
| 32a | i32, i32, [i32] | #31 true | movie speed %, movie state (0 stopped, 1 paused, 2 running), current frame — frame present if `state != 2` (v ≥ 173) / `state == 1` (v ≤ 172) [`0x1402a0200`/`0x1402a0270`] |
| 32b | bool + PaintBar | #31 false | editing (+40) | annotation toolbar open; then the window's own toolbar state (§5) |
| 33 | Scene | | (+64) | annotation scene, §4 — present for every window, animated or not |

Version-dependent order of #18–#21 (reader):

```
v >= 175:  bool invert, i32 rotation, f64 opacity, bool click_through
v <  175:  i32 rotation, f64 opacity, [bool click_through if v >= 147]
```

### 3.1 Image file

* Lives next to `.sp2`; generated name is a date-time pattern (encrypted
  literal, not decoded) + suffix; a file that already exists (e.g. an opened
  GIF) is copied with its own suffix [`0x1402be220`]. Static images are
  written with the app's image writer [`0x14026ab40`]; animated ones keep the
  original file (QMovie plays it).
* On restore, a base name ending in `@2x` (`…@2x.png`) gets device-pixel
  ratio 2.0 [`0x1402b57a0`].
* Replacing a window's image deletes the previous file [`0x1402c9920`].

### 3.2 Mime map

Built from the clipboard `QMimeData` [`0x1402602e0`]: for each format in an
allow-list (four encrypted literals, not decoded — presumably text/plain,
text/html and similar) `lower(format) → QVariant(QByteArray data)`, plus one
or two app keys with `QVariant(QString)` (one of them holds the source file
path for type 3, set in [`0x1402ba970`]). It is used to re-render text/HTML
windows (`ignore_format`) and to build the accessible description. For an
import, the window image file is authoritative; the map is optional
metadata. *Not seen in a real file.*

---

## 4. Annotation scene (`PaintScene`) and undo stack

Writer [`0x1401ff200`], reader [`0x1401ff440`]; also the `QByteArray` scene of
`.sp1` records. `v` = record/block version.

```
i64   created_ms                         ms since epoch (UTC)
if v >= 191:
    bool  cursor_visible                 draw the captured cursor
    i32   cursor_composition             QPainter::CompositionMode for the cursor image (26 = RasterOp XOR)
    if v >= 195:
        QRectF  cursor_rect              position/size in scene coordinates
        QPixmap cursor_mask              AND mask, drawn with mode 25 when present (null observed)
    else:
        QRect   cursor_rect
    QPixmap cursor_image                 colour image (48×48 PNG observed)
if v >= 165:
    i32   N;  N × Command                (shared item table, §4.1)
    i32   undo_index                     commands [0, undo_index) are applied
    i32   M;  M × i32                    selected items (item-table indexes; −1 = not selectable)
else (legacy item list):
    i32   N;  N × Item;  i32 k           all items added, undo_index = N − k
if 136 <= v <= 139:  f64, f64            legacy, ignored
```

The scene ends there — no tool state follows (corrects
`04-data-formats.md`). Real `.sp1` scenes without annotations are
`… cursor_image, 00000000, 00000000, 00000000`.

### 4.1 Item table and commands

All commands of one scene share an **item table**: every `Add` command
appends its items, in order, to the table; every other command refers to
items by table index (`i32`, out-of-range/negative = ignored).

```
Command := i32 type, payload
type 0  Add            [save 0x1401f2550 / load 0x1401f2620]
          i32 K;  K × Item;  K × f64 z_value;  if v >= 196: i32 number_group (−1 = current)
type 1  Delete         [0x1401f1d80 / 0x1401f1e00]
          i32 K;  K × i32 item_index
type 2  Modify         [0x1401f2ae0 / 0x1401f2b70]
          i32 K;  K × i32 item_index;  i32 L;  L × i32 state_index      (L == K)
type 3  Obsolete       no payload (the reader logs "Unidentified PaintCommand" and skips it)
type 4  NumberAdjust   [0x1401f3130 / 0x1401f31e0]
          i32 K;  K × i32 item_index;  i32 op;  i32 number;  if v >= 196: i32 group_new;  i32 group_old
          op 1 = number − 1, 2 = number + 1, 3 = move to number group (redo: group_new, undo: group_old)
```

Factory [`0x1401f19c0`]; command ids come from each class's `id()` (Add 0,
Delete 1, Modify 2, Obsolete 3, NumberAdjust 4).

**Modify semantics.** Items keep a list of *states* (§4.3). `Modify` redo
switches each item to `state_index`, undo to `state_index − 1`
[`0x1401f2e50`/`0x1401f2d00`, `0x1401f5b30`]. Moves, resizes, recolouring and
text edits are all Modify commands.

**Rebuilding the visible item list.** The item payload stored inside an
`Add` command is the item's *live* state at save time — i.e. already
reflecting every applied Modify (undone Modifies have restored the older
state before saving). So:

```
visible = {}
for c in commands[0 : undo_index]:
    Add    -> visible += c.items (with their z values)
    Delete -> visible -= c.items
items = sorted(visible, by z_value then table order)
```

Modify/NumberAdjust need no replay for the final picture (they are only
needed to rebuild undo/redo). Items of an `Add` at or after `undo_index` are
undone (not visible) even though their payload is present.

### 4.2 Item

```
Item := i32 type (v <= 128: type − 0x10000), payload
```

Loader [`0x1401f48e0`], factory [`0x1401f4650`], `type()` = PaintItem vtable slot 20.

| type | Class | kind | Payload after the base fields (§4.3) |
|---|---|---|---|
| 1 | RectEllipsePaintItem | rectangle / ellipse (`sub_shape` 0 rect, 1 ellipse) | 158 ≤ v < 187: `bool ellipse` |
| 2 | RectEllipsePaintItem | legacy ellipse | v ≥ 158: **no payload, item dropped**; older: as type 1, forced to ellipse |
| 3 | ArrowPaintItem (line mode) | legacy line strip | nothing (re-saved as type 4) |
| 4 | ArrowPaintItem | line / arrow / polyline | `f64 head_a, f64 head_b` (defaults 4.5, 0.5; arrow-head geometry). Legacy styles: v < 132: `bool b` → shape_styles = b ? 2 : 1; 132 ≤ v < 180: `i32 index`; 180 ≤ v < 192: no extra field but the base `shape_styles` still holds a legacy index. Indexes are mapped with the table in §4.5; from v 192 `shape_styles` is stored as flags |
| 5 | PencilPaintItem | free-hand pen | 144 ≤ v ≤ 168, not box mode, ≥1 point: `QList<i32>` segment breaks (legacy smooth strokes) |
| 6 | HightlightPaintItem (sic) | marker / highlighter | v ≤ 137: `i32` (ignored) |
| 7 | TextPaintItem | text | `QFont font`; v < 190: `bool background`; `QString plain_text`; 156 ≤ v ≤ 171 and not finished: `bool`; then unless the snapshot flag is set or (v < 172 and finished): `i32 cursor_anchor, i32 cursor_position` [`0x140226f10`/`0x140227020`] |
| 8 | MosaicPaintItem | mosaic / blur (brush or box) | v < 189: `bool blur, i32 level` (legacy); v ≥ 188: `i32 m880` (?) [`0x1401f0ee0`/`0x1401f0f10`] |
| 9 | EraserPaintItem | eraser stroke | nothing |
| 10 | NumberPaintItem | step number marker | v < 184 and not snapshot: `i32` (old number value) |
| 11 | MagnifyPaintItem | magnifier | v ≥ 190: `QPointF source_center` (older: centre of the item rect) |

Class tree: SimplePaintItem → RectEllipse, Number, Magnify, Text;
LinePaintItem → Linestrip → Arrow, and Highlight; Pencil → Eraser → Mosaic.

### 4.3 Item base fields (all types) [save `0x1401fa8b0`, load `0x1401faaf0`]

Current (v ≥ 199) order with thresholds:

| # | Type | Cond. | Field (offset) | Meaning |
|---|---|---|---|---|
| 1 | bool | v ≥ 172 | snapshot (+437) | true only inside state blobs (§4.4); gates #26–28 and text cursor |
| 2 | QList&lt;QPointF&gt; | | points (+88) | geometry in item coordinates: 2 corners for box items, polyline/stroke otherwise |
| 3 | QColor | | color (+112) | main/pen colour (text colour for text; marker colours carry alpha, e.g. 0x80) |
| — | i32 | v < 148 | | legacy, ignored |
| 4 | QColor | v ≥ 177 | outline_color (+128) | `setOutlineColor` |
| 5 | QColor | v ≥ 177 | background_color (+144) | `setBackgroundColor` |
| 6 | i32 | v ≥ 186 | pen_slot (+272) | index of the width preset used |
| 7 | f64 | v ≥ 133 | pen_width (+280) | stroke width / text scale / marker width (14 observed) |
| 8 | i32 | v ≥ 176 | pen_radius (+288) | `setPenRadius` (mosaic/eraser brush radius ?) |
| 9 | f64 | v ≥ 179 | outline_width (+296) | clamped 0–8, default 2.4 |
| 10 | i32 | v ≥ 179 | pen_style (+312) | `Qt::PenStyle` (1 solid, 2 dash, 3 dot, …) |
| 11 | i32 | v ≥ 180 | shape_styles (+316) | arrow start/end styles, magnifier style (§4.5) |
| 12 | i32 | v ≥ 190 | shape_flags (+320) | bit 0: outline on (pre-199 meaning), 0x100: magnifier variant (?) |
| 13 | i32 | v ≥ 190 (v ≥ 149 *) | fill_mode (+164) | `setFillMode`; 149 ≤ v < 168 stored as 0/1 |
| 14 | i32 | v ≥ 199 * | outline_mode (+168) | 0 off, 1 automatic colour, 2 white, 3 black, 4 custom (`outline_color`) |
| 15 | i32 | v ≥ 187 | sub_shape (+172) | rect/ellipse etc. |
| 16 | i32 | v ≥ 189 | effect (+304) | mosaic vs blur (?) |
| 17 | i32 | v ≥ 189 | effect_level (+308) | |
| 18 | bool | v ≥ 155 * | box_mode (+160) | points[0..1] are opposite corners (default true for rect/number/magnifier/text, false for line, pencil, marker, eraser, mosaic) |
| 19 | QTransform | | t176 (+176) | stroke transform (?); √\|det\| is kept as a stroke scale |
| 20 | f64 | v ≥ 153 | rotation_ref (+264) | rotation at interaction start (?) |
| 21 | QPointF | | pos | `QGraphicsItem::pos` (scene coordinates) |
| 22 | QPointF | | origin | transform origin point |
| 23 | QTransform | | transform | `QGraphicsItem::transform` |
| 24 | f64 | | scale | `QGraphicsItem::scale` |
| 25 | f64 | | rotation | `QGraphicsItem::rotation`, degrees |
| 26 | QList&lt;QByteArray&gt; | !snapshot, v ≥ 172 | states (+32) | history states (§4.4) |
| 27 | i32 | !snapshot, v ≥ 172 | state_index (+56) | current state |
| 28 | bool | !snapshot | finished (+325) | item committed (text editing ended etc.) |

\* Fields derived instead of read in older versions: fill_mode from 0/1
(v < 168); outline_mode (v < 199) from `shape_flags & 1` and the outline
colour: flag off → 0; colour invalid → 1, white → 2, black → 3, other → 4;
box_mode (v < 155) = `fill_mode != 0`, and forced true for rect (v < 155) and
text. For magnifiers with v < 190, `shape_styles == 1` becomes
`shape_flags |= 0x100` and `shape_styles = 2`.

Reader order differs from the table only through omissions, except: for
149 ≤ v < 190 the single `i32` after `shape_styles` is fill_mode (no
shape_flags), and for v < 172 the colours #4–#6 are absent.

**Scene coordinates** of a point `p` (Qt composition):
`p − origin → × scale → rotate(rotation) → + origin → × transform (affine) → + pos`.
In snip records the scene coordinate system is the captured desktop image
(the sample marker at pos (1028, 561) lies inside the selection
(167, 313, 1906 × 759)). Text: `points` give the box, the font/QString the content.

### 4.4 Item states (undo history inside the item)

Each `states` element is a `QByteArray` = `u32 version` + the item payload
of §4.2/4.3 **without the type tag**, written with `snapshot = true`
(so no nested states, no `finished`, no text cursor) [`0x1401fa720`,
applied by `0x1401faf80`]. A new state is recorded after each completed
edit; consecutive edits within 650 ms are merged [`0x1401f57a0`]. The base
payload of the item (outside the blob) equals `states[state_index]` plus
the bookkeeping fields.

### 4.5 Enumerations seen

* `shape_styles` for arrows: one bit in the low byte (`0x1, 0x2, 0x4, 0x8, 0x10`)
  selects the end style, one bit in `0x01000000…0x10000000` the start
  style; legacy style numbers 0–12 map to
  `1, 2, 4, 8, 0x10, 0x1000000, 0x2000000, 0x4000000, 0x8000000, 0x10000000,
  0x1000001, 0x8000008, 0x10000010` [`0x14006b640`]. Default arrow tool value 1.
  Which bit draws which head shape is **not verified**.
* Number markers: the displayed number is **not stored** for v ≥ 184. A
  per-scene number manager assigns numbers in Add order within a number
  group (Add `number_group`, −1 = current group); NumberAdjust ops 1/2/3
  shift or regroup. For import: number visible markers of the same group
  consecutively in table order starting at 1, then apply NumberAdjust
  commands below `undo_index` (start values per group are kept outside the
  record — uncertain).
* `effect`, `fill_mode` values: not decoded beyond the derivations above.

---

## 5. Tool state blocks

### PaintBar state [writer `0x140194b10`, reader `0x140194df0`]

Present in `.sp0` and in every non-animated window record (#32b). v ≥ 189:

```
i32 T (= 12)                 one block per shape id 0..11 (same ids as item types)
T × {
    i32 pen_slot (+0)
    i32 fill_mode (+28)      (?) v<168 bool
    i32 i32 (+32)            (?) 1 for most tools, 4 text, 0 mosaic; v ≥ 181
    if v >= 199: i32 outline_mode (+52), i32 i56 (+56)
    QColor color (+36)       pen colour (default #ED1C24)
    QColor color76 (+76)     (default white)
    QColor color60 (+60)     (default invalid)
    i32 i4 (+4)              (?) 5 for text
    f64 outline_width (+8)   default 2.4                         v ≥ 179
    i32 pen_style (+16)      default 1                           v ≥ 179
    i32 shape_styles (+20)   arrow 1, magnifier 2                v ≥ 180
    if v >= 190: i32 shape_flags (+24)
    i32 effect (+92)                                             v ≥ 189
    QList<f64> pen widths    one value per slot (rect 5, pencil 2, marker 14, text 0.625, number 1.08, …)
    i32 i120 (+120)                                              v ≥ 189
    QList<i32> effect levels (mosaic: 0, 24, 6, 0, 0)            v ≥ 189
}
QList<QColor> palette        20 swatches                         v ≥ 152
QFont font                   text tool font
i32 i360, i32 i364           255 / 128 (defaults when v < 139)
if v >= 193: i32 i376
bool, bool                   two toggle buttons (?)              v ≥ 182
i32 i372                                                         v ≥ 183
i32 current_shape            selected tool id
```

Reader thresholds per block: `+28` int from 168 (bool before), `+32` 181,
`+52/+56` 199 (derived before, like the item outline mode), `color` 164,
`color76`/`color60` 181 (`color60` alone from 177), `+4` 176, `+8`/`+16` 179,
`+20` 180, `+24` 190, `+92`, `+120` and the effect-level list 189; the
width list is always present. Tail: palette 152, `i360/i364` 139,
`i376` 193, the two bools 182, `i372` 183. The parser only decodes v ≥ 189
(import does not need the toolbar state).

---

## 6. Restore file `.sp0` ("SNIPASTE-RESOTRE")

Writer [`0x1402df2b0`], reader [`0x1402e0a90`], blob rewriter [`0x14026fb00`],
blob reader [`0x14026f930`]. It holds **no windows** — only the snipper
toolbar state, an opaque blob and the group list. Windows are in the
`.sp2` of the current group (or `history/.sp2` without groups).

```
QString "SNIPASTE-RESOTRE"; u32 V (201); QByteArray payload:
    if V >= 200: u32 check          = (payload offset of the blob) XOR 0x5F3
    if V >= 201: bool has_tools     (V < 201: always present)
    if has_tools:
        PaintBar state (§5, version V)
        if 141 <= V <= 165: i32 (ignored)
        if V >= 145: QList<QRect> recent_snip_regions   (143–144: one QRect)
        if V >= 185: i32 (snipper setting, applied to the magnifier/cursor helper)
    if V >= 200:
        QByteArray blob             opaque, 456 bytes observed (encrypted/obfuscated,
                                    produced by an app service, vtable +224; not interpreted)
        bool has_groups             (V < 200: always present)
    if has_groups:
        if V >= 157: i32 n; n × { QString id; QString title; i32 window_count }
        else:        QStringList ids; QStringList titles; QList<i32> counts
        i32 current_group           index, −1 = none
        if V >= 162: QString previous_group_id   (target of "switch to previous group")
```

* `check` lets the app replace the blob without parsing the toolbar state:
  it seeks to `check ^ 0x5F3` and rewrites from there. In the sample
  `0x365 ^ 0x5F3 = 0x696` = the blob offset — verified.
* `has_groups` is the image-groups setting at save time; false in the
  sample (no group list, so `history/.sp2` would be the window file; it is
  absent because there were no windows, and `WPP8GS/` is a stale group).
* `recent_snip_regions` in the sample: 8 rects = the selections of the
  last 8 snip records `004ik…004ir`, **oldest first, newest last**
  (verified against the `.sp1` files); presumably the "previous region" history of the snipper (?).

The repeated `01 FFFF EDED 1C1C 2424 0000` / `4003 3333 3333 3333` in the
task description are the per-tool pen colour (#ED1C24) and outline width 2.4.

---

## 7. Snip record `.sp1` (for completeness)

Writer [`0x1402fdfc0`]:
`QString magic, u32 v, QPixmap desktop, [f64 param if v ≥ 171], QRect selection,
[i32 mode if v ≥ 198], QByteArray scene (§4)`. The scene is exactly the
§4 layout; nothing follows the selection list.

---

## 8. Version thresholds (2.11.2 readers)

| v | Introduced |
|---|---|
| ≤128 | item types stored as 0x10000 + type |
| 132 / 133 | arrow style i32 instead of bool / item pen_width |
| 134 | window mirror flags |
| 136–139 | two trailing doubles in the scene |
| 137 | window viewport flag + rect + one transform |
| 142 | per-block version in `.sp2` |
| 143 / 145 | snipper region (one / list) in `.sp0` |
| 144 | pencil segment breaks (until 168) |
| 146 / 147 | window grayscale / click-through |
| 148 | items: legacy i32 removed |
| 149 | item fill flag |
| 150 | window second transform, only in viewport mode |
| 151 | window background mode |
| 152 | PaintBar palette |
| 153 | item rotation_ref |
| 154 | window topmost |
| 155 | item box_mode |
| 156–171 | text extra bool |
| 157 | `.sp0` group list as records |
| 158 | legacy ellipse type 2 dropped, rect `ellipse` bool (until 186) |
| 160 | `.sp2` main block inside a QByteArray |
| 161 | window solo |
| 162 | `.sp0` previous group id |
| 163 | window saved_zoom |
| 165 | scene stored as undo stack |
| 167 | window second string |
| 168 | item fill_mode int |
| 169 | window background colour |
| 170 | window desktop number |
| 172 | item snapshot flag, states, state index; text cursor always |
| 173 | movie frame stored unless running |
| 174 | window saved_opacity |
| 175 | window invert (and field reorder) |
| 176 | item pen_radius |
| 177 | item outline/background colours |
| 179 | item outline_width, pen_style |
| 180 | item shape_styles (arrow legacy style dropped) |
| 184 | number marker value no longer stored |
| 186 | item pen_slot |
| 187 | item sub_shape |
| 188 / 189 | mosaic i32 / item effect, effect_level, legacy mosaic fields dropped |
| 190 | item shape_flags; text background bool dropped; magnifier source point |
| 191 | scene cursor flag, composition, rect, image |
| 195 | scene cursor rect as QRectF + mask pixmap |
| 196 | Add number_group, NumberAdjust group fields |
| 197 | window corner radius |
| 199 | item outline_mode |
| 200 | `.sp0` check value + blob + has_groups |
| 201 | `.sp0` has_tools |

---

## 9. Certainty

Certain (byte order and types from writer + reader call targets, and/or real data):
* `.sp0` full layout for v201 (parsed to the end, check value matches).
* `.sp2` framing, blocks, append semantics (writers `0x1402dfa70`, `0x1402e7990`; readers `0x1402e0ea0`, `0x1402e2080`).
* Window record field order, types and version gates (writer and reader agree field by field).
* Scene header, command types and payloads, item table indexing, base item fields, all per-type extras, state blobs (20 real scenes parse exactly; `004iq.sp1` has a marker and an eraser stroke).

Semantics that are inferred (names may be wrong, bytes are right):
* Window: `s176`, source_type values other than 3, background modes 1 and 3, viewport mode meaning, mime-map keys (encrypted allow-list).
* Item: `t176`, `rotation_ref`, `effect`/`effect_level` values, `fill_mode` values, `shape_styles` bit → head-shape mapping, `pen_radius`, mosaic `m880`, arrow `head_a/head_b` meaning.
* Number markers: value reconstruction (start numbers per group are not in the record).
* PaintBar fields marked (?).
* Not seen in real data: any window record, QVariant map values, text/arrow/rect/number/magnifier items, Modify/Delete/NumberAdjust commands, state lists longer than 1. These are covered only by the synthetic round trip, which checks internal consistency of the spec, not the reference.

Suggested oracle check (when allowed): pin an image with a rectangle, text,
arrow and number marker, close Snipaste, import that profile (tray menu, Import from Snipaste) or read
`history/.sp2` (groups off) or `history/<id>/.sp2`.

Oracle note: the isolated copy (`sp-oracle`) did not write a `.sp2` for
windows pasted with `paste --files/--plain/--html`, with `auto_backup=true`
in either config file and a fresh `.sp0`. The group writer (`0x1402dfa70`)
only runs while the backup flag of the group manager (`+196`, mirrored to
the `backup` property of `PasterOptions`, decoded name) is set and a group
is current; how that flag is set from the settings was not traced.
