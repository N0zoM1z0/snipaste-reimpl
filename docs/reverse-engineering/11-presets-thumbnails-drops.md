# Snipaste 2.11.2 — behavioural specs: presets / custom snip, selection thumbnail, background modes, drag-and-drop download

Source: offline IDA dump (`re-cache/ida/decomp`), `.qm` catalogs, and string decoding.
Many literals (dialog titles, setting keys, menu texts, format strings) are
ADVobfuscator-encrypted; they were decoded offline with a small emulator of the
decoder stubs (4 layers of {key byte, key-update op, byte op}; see
`tools/re/advobf/`: `adv.py`, `decstr.py`, `scan.py`).
Quoted strings below marked (dec) were decoded that way.

Notation: `dpi(n)` = `sub_1400A1C10(n)`, the display-scale rounding helper
(`round(n*s - 0.01)`, see 08-paste.md). "Pro check" = an obfuscated call that ends
in the licence-state function `sub_14006AED0` (via `sub_14004CF00` FSM); the
reimplementation treats these features as ordinary.

Confidence tags: **[certain]** read directly from code; **[likely]** strong inference;
**[uncertain]** not fully traced.

---------------------------------------------------------------------------

## 1. Snip size / region presets and the Custom Snip dialog

### 1.1 Settings keys

| Key | Type | Default | Notes |
| --- | --- | --- | --- |
| `Snip/preset_regions` | `QStringList` | `["100 100", "500 500", "640 480", "1024 768"]` | **[certain]** defaults table `sub_1400B2680` |
| `Snip/preset_sizes` | legacy `QVariantList` of `QSize` | — | read only for migration (below) |
| `Snip/custom_snip_args` | `QVariantList` of 7 | `[false, QPoint(0,0), true, QSize(100,100), false, 2.0, 2]` | **[certain]** `sub_1400B2680` |
| `Hotkey/custom_snip` | hotkey | none | global hotkey "Custom snip" |

INI form (QSettings list syntax, `, `-joined, items quoted when needed):

```ini
[Snip]
preset_regions=100 100, 500 500, ---, 1280 720 720p, 200 50 20 20 icon
custom_snip_args=false, @Point(0 0), true, @Size(100 100), false, 2, 2
```

(The user's reference `config.ini` contains no preset keys, i.e. defaults.)

**Migration** (`sub_1400C0E00`, config upgrade at load) **[certain]**: if the legacy
key `Snip/preset_sizes` exists, each element is read as `QSize`; non-empty ones become
`"%1 %2"` (w h) strings; the legacy key is removed; if the resulting list is non-empty
it is written to `Snip/preset_regions` (overwriting it).

### 1.2 Line format (one preset per list item / per text line)

Parser `sub_14004D3E0` **[certain]**:

1. `QString::simplified()` the line, split on single spaces.
2. Read leading tokens with `toInt()` until the first non-integer token.
3. Exactly 2 integers with `w > 0 && h > 0` → **size preset** (w, h).
   Exactly 4 integers with `w > 0 && h > 0` (x, y may be any sign, incl. negative)
   → **region preset** (x, y, w, h). Any other integer count (0, 1, 3, ≥5) → invalid.
4. If valid and there are tokens after the integers, **name** = remaining tokens joined
   with a single space (so `1280 720 720p` → name `720p`; `1920 1080 4 K` → 3 ints →
   invalid).

List builder `sub_14004D7F0` **[certain]**:

- First removes duplicate lines (exact string equality on the raw line, first
  occurrence kept); lines equal to `---` are never deduplicated (`sub_14004C640` /
  `sub_14004D950`).
- Keeps a line if it parsed valid **or** the raw (unsimplified) line is exactly `---`
  (→ separator entry). Everything else is dropped silently.

Serializer (save, `0x14004D0B0`, mis-labelled `_isctype_l` by IDA; formatter
`sub_14004C710`) **[certain]**:
- size → `"%1 %2"`, region → `"%1 %2 %3 %4"` (dec), then `" " + name` if named;
  separator → `"---"`; dedupe again; `setValue("Snip/preset_regions", QStringList)`.
- No Pro check on save: names and separators are always stored.

Menu label (`sub_14004CB30`) **[certain]**:
- If Pro and the preset has a name → the name.
- else region → `"(%1, %2) %3 × %4"` (dec), size → `"%1 × %2"` (dec; `×` = U+00D7).

Help text (tooltip of the edit dialog's help button, `.qm` context `textinputdialog`)
— matches the code, except that the "PRO only" part is enforced only at display time
(names shown and `---` rendered as menu separators only when Pro).

### 1.3 Where presets are offered **[certain]**

Only through the CustomSnipDialog's **"Preset"** push button menu. The dialog is used
in two places:

1. **Custom Snip dialog** — global hotkey `custom_snip`, `snip --custom`
   (`sub_1402FAA40`).
2. **"Adjust the snipping area"** (dec) — inside the snipping window, clicking the
   size/position info button (`PixelUnitButton`, signal `pressed()` →
   `Snipper::showSizeDialog()`, `sub_1402FA5A0`) opens the same dialog with that
   title, delay row hidden.

The `commanddialog` / `optionsdialog` "Presets" buttons are unrelated (custom command
presets / tray-click presets).

### 1.4 CustomSnipDialog layout (`customsnipdialog`, setupUi `sub_1400D9B40`)

Initial size 350×178; window icon from the theme; title "Custom snip".
Grid (row, col):

| Row | Col 0 (QCheckBox) | Col 1 | Col 2 |
| --- | --- | --- | --- |
| 0 | `cb_topleft` "Top left:" | `sb_left` `×` `sb_top` (QSpinBox, range −50000…50000) | — |
| 1 | `cb_size` "Size:" | `sb_width` `×` `sb_height` (range 1…50000) | `pb_preset` "Preset" (menu button, autoDefault off) |
| 2 | `cb_delay` "Delay:" | `dsb_delay` QDoubleSpinBox (step 0.5, 1 decimal) | `lb_delayRange` |

Both unit labels between the spin boxes are `×` (U+00D7). Bottom row: spacer, "OK",
"Cancel" (autoDefault off). Ctor `sub_1400DAEE0`.

- Delay range: set by the launcher to 0.0–60.0; label text is `"%1 (%2-%3)"` (dec)
  with `tr("s")` and both bounds formatted with 1 decimal → `s (0.0-60.0)`
  (`sub_1400DC080`). **[certain]**
- OK is enabled (and default) iff at least one of the three checkboxes is checked;
  otherwise Cancel is default (`sub_1400DB960`, on every `stateChanged`). **[certain]**
- The spin boxes are never disabled by unchecked boxes. **[certain]**
- A 50 ms repeating timer (`sub_1400DBB60`) records which group last had focus:
  1 = top-left group (checkbox, left, top), 2 = size group (checkbox, width, height,
  Preset button), 3 = delay group — only while that group's checkbox is checked.

Preset menu (`updatePresetMenu`, `sub_1400DB3D0`), rebuilt on open and after edits:
1. one action per valid preset (label above); separator entries become menu separators
   only if Pro (otherwise skipped);
2. a separator;
3. **"Add to presets"** (dec) — enabled only while `cb_size` is checked (bound to
   `toggled`); no Pro check in 2.11.2 code although the changelog calls it [PRO];
4. **"Edit presets..."** (dec).

Choosing a preset (`sub_1400DC720`) **[certain]**: sets `cb_topleft` checked iff the
preset is a region; for regions also sets left/top; always sets width/height.
It does **not** check `cb_size` and does not start anything — the user still presses OK.

"Add to presets" (`sub_1400DBC70`) **[certain]**: first stores the current dialog
values to `Snip/custom_snip_args` (same as OK), builds an entry from the checked
groups (point if Top-left checked, size if Size checked; no name), and if it has a
size appends it to the loaded list, saves, rebuilds the menu.

"Edit presets..." (`sub_1400DBCF0`) opens **SizePresetsDialog** modally, resized to
dpi(250)×dpi(175) and positioned relative to the custom snip dialog; on OK the menu is
rebuilt.

### 1.5 SizePresetsDialog (`textinputdialog` UI, ctor `sub_1401A5810`)

- Title "Edit preset sizes/regions" (dec), resizable (size grip), base size 224×191.
- Vertical layout: `QPlainTextEdit textEdit`; row: flat `pb_help` (icon only, tooltip =
  the format help text), spacer, "OK", "Cancel" (autoDefault off).
- Initial text: current list serialized one entry per line (`\n`-joined, names
  appended, separators `---`); cursor moved to end.
- OK: text split on `\n` → parse as §1.2 → save (§1.2) → accept. Invalid lines are
  dropped without any message. Cancel: no change.

### 1.6 Remembered arguments `Snip/custom_snip_args` **[certain]**

7 elements, in order: `topLeftEnabled: bool`, `topLeft: QPoint`, `sizeEnabled: bool`,
`size: QSize`, `delayEnabled: bool`, `delay: double (s)`, `focusGroup: int (1/2/3)`.
- Written on OK (`sub_1400DBA00`) and by "Add to presets".
- Read when the Custom Snip dialog opens (`sub_1400DC280`): ignored unless the list has
  exactly 7 items; restores all widgets; then focuses + selects all in the group given
  by `focusGroup` (1 → `sb_left`, 2 → `sb_width`, 3 → `dsb_delay`) if that group's
  checkbox is checked.
- Quirk: the "Adjust the snipping area" variant also writes `custom_snip_args` on OK
  (same OK handler), with whatever its hidden delay widgets contain (unchecked / 0.0)
  — it does not restore args first. **[likely]**

### 1.7 How the Custom Snip dialog starts a snip (`sub_1402FAA40`, continuation `sub_1402FAD40`)

- Single instance (`qword_14063DC28`): if already open, it is un-minimized, raised and
  activated and the new request ends immediately.
- Modal `exec()`; Cancel → nothing.
- OK → wait `round(delay*1000)` ms if Delay is checked (else 0), then:

| Checked | Snip request |
| --- | --- |
| Top left + Size | area `QRect(topLeft, size)` (same as `snip --area`, `sub_1402D3830`) |
| Size only | size centred on the cursor, clamped to the desktop (same as `snip --size W H`, `sub_1402F6140`) |
| Top left only | request kind 12 carrying the point and size (−1,−1); the snipper's preselection code (`sub_1402F5F70`) has no case for it → behaves like a plain interactive snip **[uncertain]** |
| Delay only | plain interactive snip after the delay |

Also: `snip --delay X` with X outside 0…60 falls back to opening this dialog
(`sub_1402F6AD0`) **[likely]**.

### 1.8 "Adjust the snipping area" variant (`sub_1402FA5A0`) **[certain]**

- Delay checkbox, spin box and range label hidden; dialog shrunk to fit.
- Size spin boxes prefilled with the selection size in the current size unit
  (px/dip/pt), max = desktop size in that unit; Size checked, width focused+selected.
- Top-left spin boxes prefilled with the selection's top-left, but Top left **unchecked**.
- Placed centred over the selection, pushed dpi(25) below it, kept dpi(15) inside the
  screen.
- OK: if Top left checked → move the selection's top-left there (clamped to the
  capture area); if Size checked → set the size (converted back from the unit),
  bottom-right clamped; if Top left unchecked the rect is clamped into the area.
  A locked aspect ratio is re-derived from the new rect.
- The Preset menu works the same way (picking a region preset checks Top left → moves
  the selection on OK).

---------------------------------------------------------------------------

## 2. "Selection thumbnail" vs "Fast thumbnail" (both are **image-window** features)

There is **no snipping-window selection-thumbnail feature**: the settings are
`PasterOptions` properties, grouped under `Hotkey2`, shown in Preferences →
Hotkeys → Mouse → "Image Operations". (09-key-bindings.md lists "selection
thumbnail" under snipping keys — that row should move to image windows.)

### 2.1 Settings **[certain]** (defaults table `sub_1400B9E00` / `sub_1400B49E0`)

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `Hotkey2/mouse_for_selection_thumbnail` | int | `1` | 0 = None (disabled), 1 = "Right-click drag" (dec) |
| `Hotkey2/mod_for_selection_thumbnail` | int | `0` | modifier index: 0 none, 1 Ctrl, 2 Shift, 3 Win, 4 Alt (one modifier only) |
| `Hotkey2/mouse_action_for_thumbnail` | int | `48` (= Shift + Left double-click) | "Fast thumbnail" toggle |
| `Paste/thumbnail_width` | int px | `dpi(50)` | fast-thumbnail width |
| `Paste/thumbnail_height` | int px | `dpi(50)` | fast-thumbnail height |
| `Paste/reset_on_thumbnail` | bool | `true` | "Reset on thumbnail" |

Note: the keys are in group **`Hotkey2`**, not `Paste` (03-settings.md leaves the group
open). Legacy `Hotkey2/mod_for_<x>` + `Hotkey2/mouse_for_<x>` pairs for close / reset /
thumbnail are migrated into `mouse_action_for_<x>` at load (`sub_1400C0E00`).

Mouse-action value encoding (`sub_14029D510` encode / `sub_14029D380` decode):
`value = actionIndex + 23 * modDigits`, modifier digits base 11, modifier table
`[none, Ctrl, Shift, Win, Alt]` (indices 0–4), action table `[None, Left click,
Left double-click, Middle click, Right click]` (0–4). `mouse_action_for_*` use one
action + one modifier digit (flags 17); `mod_for_selection_thumbnail` uses one modifier
digit only (flags 1), so its value is just the modifier index. Combinations of several
modifiers are not encodable (encode returns 0). Other defaults for reference: close = 2
(double-click), reset = 3 (middle), text_copy = 50 (Shift + right click).

### 2.2 Preferences UI

- Hotkeys → Mouse → "Image Operations": `Selection thumbnail:` label, then
  `mae_selectionThumbnail` (MouseActionEdit in modifier-only mode,
  `sub_14029D7F0(...,1)`) and `cbb_selectionThumbnailMouse` (QComboBox, items in value
  order: "None", "Right-click drag"); `Fast thumbnail:` with `mae_thumbnail`.
  (`OptionsDialog::initHotkey2Options`, `sub_140177F20`.)
- Paste tab: `Fast thumbnail size:` + `sp_thumbnailWidth` × `sp_thumbnailHeight`
  (range 1 … dpi(500)), `cb_resetOnThumbnail` "Reset on thumbnail" (tooltip "Let the
  'reset' operation work on thumbnail too.") (`sub_140171440`).

### 2.3 Selection thumbnail behaviour **[certain unless noted]**

Implemented in `Paster::nativeEvent` (`sub_1402B8E60`) because the image window is a
caption hit-test area (mouse arrives as `WM_NC*` messages):

1. **Start** — `WM_NCRBUTTONDOWN` (0xA4): mark right-press, `SetCapture`, then
   `sub_1402CB2D0`: requires the Pro check, current keyboard modifiers **exactly equal**
   to the configured modifier, and `mouse_for_selection_thumbnail != 0`. Creates a
   rubber-band item (the snipping `MaskItem`, simple mode, theme-coloured 2-px frame,
   no dimming mask [likely]) at max Z and records the start point. Ignored while
   annotating.
2. **Drag** — `WM_MOUSEMOVE` (captured): rect = normalized(start, cursor) ∩ image rect
   (view coords) mapped to scene; cursor becomes a cross when the selection is valid,
   arrow otherwise. Valid = area in view pixels **> 100 px²** (`sub_1401EF730`).
3. **Finish** — `WM_RBUTTONUP` / `WM_NCRBUTTONUP`: `ReleaseCapture`, then
   `sub_1402CB490`:
   - valid & window not yet a thumbnail → enter thumbnail mode with the selected region;
   - valid & already a thumbnail → re-thumbnail to the sub-region (offset by the current
     thumbnail origin, so nested selection works);
   - invalid (tiny/no drag) → behaves as a right click: unless a mouse action bound to
     "Right click" with the current modifiers matches, a context menu is posted.
   - The rubber band is removed in all cases; opening the context menu also finishes a
     pending selection.
   - Changelog: "While dragging to thumbnail, click left button to cancel dragging" —
     handler not located **[uncertain]**.

Geometry of a region thumbnail (`sub_1402CB940`): region ∩ (window rect minus the
dpi(12) frame margin), grown by margin = dpi(12) + dpi(2) (thumbnail ring); that
rectangle (translated by the window position) becomes the new window geometry, so the
selected pixels stay exactly where they were on screen; the rect is kept in the window
(`+460`) for later.

### 2.4 Fast thumbnail (mouse action, default Shift + double-click)

Toggle `sub_1402CBB10`:
- **On**: region (`sub_1402CAFF0`) = size `thumbnail_width × thumbnail_height` if the
  window has never been a thumbnail, otherwise the **previous thumbnail's size**
  [likely]; bounded to the window; centred on the cursor; clamped inside the window
  minus margin. Then as §2.3 geometry.
- **Off**: window restored to the full image, positioned so the thumbnail content stays
  put; scene rect restored.
- Reset action (middle click) on a thumbnail (`sub_1402B4B20` / `sub_1402B4BC0`, also for
  multi-selection): if `reset_on_thumbnail` → leaves thumbnail mode (no zoom/opacity
  reset); else ignored.
- Thumbnail ring colours etc.: see 08-paste.md.

---------------------------------------------------------------------------

## 3. Background modes of image windows ("Pseudo transparent")

### 3.1 Settings **[certain]** (defaults `sub_1400B5CB0`)

| Key | Type | Default |
| --- | --- | --- |
| `Paste2/default_background_mode` | int 0–4 | **1 if Pro, else 0** (stored as `QVariant(bool isPro)`) |
| `Paste2/custom_background_color` | colour string `#AARRGGBB` (`QColor::name(HexArgb)`) | `#ffffff` (Qt::white) |

`checker_board` is **not** a setting: it is the `QPixmapCache` key prefix of the tile
generator (`"checker_board" + size + dark`, `sub_140264FC0`).

### 3.2 Values and labels (same order in Preferences and the window menu)

| Value | Label | Drawing (`sub_1402B1D90`, called from `drawBackground`) |
| --- | --- | --- |
| 0 | Transparent | nothing |
| 1 | Pseudo transparent | fill with **rgba(0,0,0,1)** (alpha 1/255, `.data` 0x140618940) |
| 2 | Dark checkerboard | tiled pixmap 2s×2s, s = dpi(20): base (32,32,32), squares (48,48,48) at top-left and bottom-right |
| 3 | Light checkerboard | same, base white, squares (222,222,222) |
| 4 | Custom color | fill with the window's custom colour (alpha honoured) |

Text mapping `sub_140174E10`; unknown values display as "Transparent".

Drawing details **[certain]**: painter clipped to the **image rect** (not the dpi(12)
glow margin); drawn under the scene (image + annotations), so it shows only through
transparent pixels. Grayscale mode converts the checker tile / custom colour to grey
(`qGray`: (11r+16g+5b)/32, alpha kept); invert mode inverts them (alpha kept).
Pseudo-transparent is unaffected.

**What pseudo transparent is** **[certain about the fill, likely about intent]**:
it does *not* capture or show the screen behind the window. It paints an almost
invisible black (α=1) under the image so that, on Windows' per-pixel-alpha layered
windows, the formerly fully transparent pixels become hit-testable: the window can be
clicked/dragged/zoomed anywhere inside the image while looking transparent. The same
α=1 trick is used for the transparent whiteboard (`sub_1402F3710`). No capture, so no
refresh logic; moving the window needs nothing special. Window opacity
(`setWindowOpacity`, clamped 0.1–1.0, `sub_1402BD8C0`) applies to the whole window;
layered-window hit testing uses per-pixel alpha, so it stays hit-testable at any
opacity [likely].

### 3.3 UI

- Preferences → Paste: "Default background mode:" combobox `cbb_backgroundMode` (values
  0–4, labels above) inside container `ao_backgroundMode`, which is **hidden for
  non-Pro** (`sub_1401739F0`, `initPaste2Options`). Choosing "Custom color" opens a
  colour dialog ("Select Color", alpha channel shown) initialised from
  `custom_background_color`; accept → stored as `#AARRGGBB`; cancel → the combobox
  change is rejected (`sub_140175160`).
- Window context menu: submenu "Background mode" (mnemonic B), shown only under a Pro
  check; 5 checkable actions, the current mode checked (`sub_1402BEE90`).
  Handler `sub_1402C7960`: applies to all selected windows (multi-selection); for
  Custom color: switches to mode 4 immediately (preview), opens "Select Color" with
  alpha and live preview, initial = window's current custom colour; accept → colour
  set on all selected windows; cancel → previous mode (and colour) restored. The
  window's colour choice is **not** written to `Paste2/custom_background_color`.
- Each window keeps `mode` and `previousMode` (`+96`/`+100`); new windows start with
  the default mode and default custom colour; mode and colour are saved in the
  session stream (versions ≥ 0x97 / ≥ 0xA9, `sub_1402BCFD0`).

### 3.4 Copy / save output **[certain]** (`sub_1402BD970`)

Output image starts transparent; before rendering, modes 1, 2, 3 are temporarily
switched to 0 (Transparent) and restored afterwards; mode 4 stays, so **only a custom
colour is baked into copied/saved images** (changelog: "[PRO] … keep the background
colour for copy/save"). For animated windows the frame is composed over the custom
colour (mode 4) or transparent. A custom-colour window also counts as "modified"
(`sub_1402CA5B0`), so the original source file is not reused for output.

---------------------------------------------------------------------------

## 4. Drag-and-drop onto image windows and auto-download

### 4.1 Where drops are accepted **[certain]**

Only image windows (`Paster`, `setAcceptDrops(true)` in `sub_1402B0A00`). The only other
drop target in the program is `ColorButton` (palette colour drag between buttons).
There is no desktop/tray/snipping-window drop. Image windows never start drags.

### 4.2 Handlers

- `dragEnterEvent` (`sub_1402B22C0`): logs "Mime formats from drag: {}" (dec); accepts
  the proposed action iff the window is **not annotating** and the mime has URLs **or**
  HTML **or** text **or** image data.
- `dragMoveEvent` (`sub_1402B24F0`): accept iff not annotating.
- `dropEvent` (`sub_1402B2500`): while annotating → accepted and ignored. Otherwise
  `replace = !Paste/drag_n_drop_no_replace && !(Shift held at drop time)`
  (`queryKeyboardModifiers`), then `sub_1402B4330(mime, replace)`.

`sub_1402B4330`:
- Position = the screen top-left of this window's image; if not replacing, offset by
  (dpi(20), dpi(20)).
- Emits `requestNewPaster(mime, pinOpt{pos}, options{shadow?, ignore-format,
  smoothing?, opacity of this window, background mode of this window, custom colour =
  white [quirk, likely]}, &success)` → controller `sub_1402DBD40` (same routine as
  pasting the clipboard).
- If a window was created and `replace` → this window is closed like Esc (hidden,
  recoverable, `sub_1402BEDF0`); with action 2 (used by auto-download) it is destroyed
  (`requestDestroy`).

Setting: `Paste/drag_n_drop_no_replace` (bool, default false) — Preferences → Paste
checkbox `cb_pasteDragNDrop` "Preserve the original window for drag-and-drop",
tooltip "If not checked, the original window will be automatically hidden for
drag-and-drop."

### 4.3 What the dropped mime becomes (`sub_140262420`, shared with paste)

Categories are tried in this order; the first one that yields entries wins:

1. **Local file URLs** (`sub_1402616D0`): each `toLocalFile()` path; the window loads
   the file as an image/animation (`sub_1402B4E80`); a non-image file falls back to its
   path rendered as text.
2. **Image data** (`QMimeData::imageData`, `sub_140261D40`): the bitmap; if HTML is also
   present and its plain text is empty or only U+FFFC, the first
   `<img … src="http(s)://…">` URL (regex below) is attached as the source URL;
   otherwise the text is attached.
3. **Web URLs** (`sub_1402618F0`): for each URL with scheme `http`/`https` (when the
   mime also has HTML or text) the URL string is rendered as a text image placeholder
   and kept as the source URL. If the mime has neither HTML nor text, every URL string
   is used (rendered as text).
4. HTML rendered as an image; 5. colour (`QMimeData::colorData`) → colour card;
   6. plain text (unless only newlines).

Regex (dec, case-insensitive, `sub_140261450`):
`<img [^>]*src=\"(http[s]?:\/\/[^\"]+)\"[^>]*[\/]?>`

≥ 10 entries → confirmation "Are you sure you want to pin all the images? (Number: %1)"
(dec). Each further window is offset by (dpi(20), dpi(20)). With
`Paste/text_to_image` off, text-rendered entries (web-URL placeholders, HTML/text)
are refused (`sub_1402B5A60`).

### 4.4 Auto-download (Pro; `Paster::replaceByUrl(url, PasterAction)`)

Triggered from `sub_1402B5A60` when an entry carries a non-empty source URL and the Pro
check passes; action = 2 (destroy placeholder). Skipped when the entry is a file whose
base name equals the download temp name for that URL (prevents a re-download loop).

1. **HEAD** (`sub_1402B2D50` → `sub_14027D0E0`), request built by `sub_14027C790`:
   transfer timeout **20 000 ms**, `RedirectPolicyAttribute = 1` (NoLessSafeRedirect —
   follows redirects except HTTPS→HTTP), proxy from the updater settings
   (`Update/proxy_type`, `Update/proxy_auth`, `Update/server_username`,
   `Update/server_password`, …), Content-Type header
   `application/x-www-form-urlencoded` (harmless); extra header: host `i.pximg.net` →
   `Referer: https://www.pixiv.net/` (dec); hosts `*snipaste.com` / `127.0.0.1` get a
   Snipaste User-Agent and `Referer: Snipaste-<version>`. The reply is aborted if the
   window emits `imageHidden` (closed/hidden).
2. HEAD finished (`sub_1402B2FE0`):
   - error/unreadable → log "Failed to query image: {}" → stop;
   - `Content-Length` (0 when absent) must be ≤ `Misc/auto_download_max_image_size_mb`
     × 2²⁰ (integer MB, **default 20**) — else log "Content too large: {}" → stop;
   - `Content-Type` lower-cased, text after the last `/` must be one of
     `png jpg jpeg bmp tga apng svg ico tiff dds webp` or `gif webp png apng`
     (case-insensitive exact match; so `svg+xml`, `x-icon`, parameters like `; charset`
     fail) — else log "Unsupported content type: {}" → stop. Non-image downloads are
     therefore never fetched.
3. **GET** same options (20 s); finished (`sub_1402B36C0`):
   - error → log "Failed to download image: {}";
   - else if the window is still visible **and unmodified** (not a thumbnail, no
     flip/rotation, no grayscale/invert, background ≠ custom colour, no annotations …,
     `sub_1402CA5B0`): body written to `<Internal/temp_dir>/snipaste_<crc>.<ext>`
     (`<crc>` = `qChecksum` of the URL's local-8-bit bytes, 4 lower-case hex digits,
     zero-padded; `<ext>` = content subtype); a new mime with `text/html` =
     `<html><body><!--StartFragment--><img src="URL"/><!--EndFragment--></body></html>`
     (dec) and `text/uri-list` = the temp file URL is dropped through
     `sub_1402B4330(…, action 2)`: new window at the same image position inheriting
     opacity/flags/background, the placeholder window destroyed; temp file deleted.
   - Otherwise the download is discarded.
4. No user-visible notification for any failure (log only, levels warn/error).

`Misc/auto_download_max_image_size_mb`: int, default 20 (`sub_1400ACD20`), Advanced
config only (no UI).

---------------------------------------------------------------------------

## Side findings

- Real keys for the multi-window confirmations: `Paste/ask_for_confirm_on_bulk_close`
  and `Paste/ask_for_confirm_on_bulk_destroy` (both default true, `sub_1400B49E0`) —
  08-paste.md / 03-settings.md use invented names.
- `Paste/include_active_window_for_multiselection` is the reference's own key
  (used in `sub_1402B8E60`).
- Other `Paste/*` defaults from `sub_1400B49E0`: zoom_at_cursor 0, activate_on_pasted 1,
  translucent_when_flashing 1, mnemonics_on_context_menu 0, text_to_image 1,
  shadow_color #7f7f7f, max_text_line_width dpi(600), max_window_size 12000,
  text_color #000000, text_backgroud_color #ffffff, text_margin dpi(10),
  disable_frame_resize 0, esc_action 1, shift_esc_action 2.
- `Paste2/*` defaults (`sub_1400B5CB0`): show_shadow 1, smooth_scaling 1,
  pin_over_desktops 1, auto_hide_all 0, appear_where_snipped 1, ignore_text_format 0,
  flash_on_pasted 1, flash_after_switch 1, do_not_paste_file_path 1, max_hidden 1,
  default_opacity 100.
- The defaults-table builders (`sub_1400AFF20`, `sub_1400B1190`, `sub_1400B2680`,
  `sub_1400B49E0`, `sub_1400B5CB0`, `sub_1400B73F0`, `sub_1400B9E00`, `sub_1400BA890`,
  `sub_1400BB6A0`, `sub_1400B6830`, `sub_1400BBE80`, `sub_1400ACD20`, aggregated in
  `sub_1400BC870`) plus the decoder in `tools/re/advobf/` give every encrypted key and default.

## Function index

| Area | Functions |
| --- | --- |
| Presets | parse `sub_14004D3E0`, list `sub_14004D7F0`, dedupe `sub_14004C640`, load `sub_14004CFE0`, save `0x14004D0B0`, text `sub_14004D250`, format `sub_14004C710`, label `sub_14004CB30`, migration `sub_1400C0E00` |
| CustomSnipDialog | setupUi `sub_1400D9B40`, retranslate `sub_1400DABB0`, ctor `sub_1400DAEE0`, menu `sub_1400DB3D0`, preset pick `sub_1400DC720`, OK/args `sub_1400DBA00`, serialize `sub_1400DBD80`, restore `sub_1400DC280`, add `sub_1400DBC70`, edit `sub_1400DBCF0`, focus timer `sub_1400DBB60`, ok-state `sub_1400DB960`, delay label `sub_1400DC080`, hide delay `sub_1400DBF10`, prefill `sub_1400DBF60`, size max `sub_1400DC010` |
| SizePresetsDialog | ui `sub_1401A5100`, ctor `sub_1401A5810`, OK `sub_1401A5BD0` |
| Launch | custom snip `sub_1402FAA40` → `sub_1402FAD40`; adjust area `sub_1402FA5A0`; delayed `sub_1402F6AD0` |
| Thumbnail | nativeEvent `sub_1402B8E60`, start `sub_1402CB2D0`, finish `sub_1402CB490`, toggle `sub_1402CBB10`, fast region `sub_1402CAFF0`, apply `sub_1402CB940`, reset `sub_1402B4B20`/`sub_1402B4BC0`, PasterOptions ctor `sub_1402B0270`, metacall `sub_140316AC0`, mouse-action codec `sub_14029D510`/`sub_14029D380` |
| Background | draw `sub_1402B1D90`, checker tile `sub_140264FC0`, menu `sub_1402BEE90`, handler `sub_1402C7960`, options text `sub_140174E10`, options binding `sub_1401739F0`, options colour `sub_140175160`, output `sub_1402BD970`, unmodified test `sub_1402CA5B0` |
| Drop / download | dragEnter `sub_1402B22C0`, dragMove `sub_1402B24F0`, drop `sub_1402B2500`, drop core `sub_1402B4330`, post-action `sub_1402B4500`, controller `sub_1402DBD40`, mime split `sub_140262420`, web URL `sub_1402618F0`, img-src `sub_140261450`, setImage `sub_1402B5A60`, HEAD `sub_1402B2D50`, HEAD done `sub_1402B2FE0`, GET done `sub_1402B36C0`, request `sub_14027C790`, headers `sub_14027CA80`, temp name `sub_1402AFE60` |
