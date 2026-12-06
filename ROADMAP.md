# Roadmap

Strategy: survey the reference and write its behaviour down as
specifications, build OS-independent cores first and test them on Linux
(pixel-exact golden images where it matters), then wrap them in native
platform shells, Windows first. Each phase ends with a gate checked by a tool.
Feature-level status lives in [docs/feature-inventory.md](docs/feature-inventory.md).

## P0 — Harness, specifications and baseline ✔

- [x] Workspace, MIT license, clean-room `.gitignore` (no vendor files, no user data).
- [x] Pin the reference binaries and third-party components (`docs/binary-inventory.md`).
- [x] `scripts/re-dump.sh`: Qt resources (embedded docs, shaders), UI string catalogs, settings keys, RTTI classes, imports → `re-cache/`.
- [x] Headless IDA: analysis, inventory (functions, strings with referencing functions, vftables), full Hex-Rays decompilation; `tools/ida/query.py`.
- [x] Specifications (`docs/reverse-engineering/01…09`): reference architecture, command line, settings, data formats, Pro boundary, snip / annotate / paste behaviour, key bindings.
- [x] Feature inventory covering every UI string group, CLI command, setting and `[PRO]` changelog entry (`scripts/check-inventory.sh`).
- [x] Baseline numbers (`docs/performance-baseline.md`): idle 67.5 MB private / 173 modules; snip ready p50 76 ms, p99 206 ms over 2 073 snips.
- [x] Oracle (`sp-oracle`): a copy of the reference in its own unnamed window station and desktop with its own config (single-instance key differs: it hashes the resolved executable path), CLI steps from a script, private clipboard capture.

**Gate:** the oracle produces a reference screenshot file from `snip --full -o <file>` in isolation (`scripts/oracle-run.sh`) ✔, and the feature inventory has no unexplained UI string group (`scripts/check-inventory.sh`: 52/52) ✔.

Open RE items carried into later phases: item-level layouts of the annotation scene and `.sp0` (P1), per-key defaults (P1), the in-app key table and other encrypted literals (P2).

## P1 — Core crates (OS-independent) ✔

- [x] `sp-core`: geometry, colors and the picker's formats (RGB / RGB float / HSV / HSL / HSI / HEX with Qt's quantisation), key chords compatible with Qt key codes.
- [x] `sp-image`: premultiplied RGBA/BGRA buffers; blur (box cascade, downsampled for wide radii), grid-anchored mosaic, analytic box shadows, border, rounded corners, rotate/flip, grayscale/invert, nearest/bilinear/area resampling, masked compositing; PNG (reference metadata and quality mapping), JPEG, WebP, BMP, GIF, TIFF, ICO, TGA.
- [x] `sp-paint`: every annotation type as data, rotation, hit testing, exact undo/redo (snapshots, batches), number groups, CPU renderer (tiny-skia + sp-image) with dirty-rectangle rendering equal to full renders; text through a shaping trait.
- [x] `sp-formats`: QDataStream primitives; `.sp1` / `.sp2` / `.sp0` framing, snip scene header.
- [x] `sp-settings`: `config.ini` read/write exactly like QSettings (escaping, lists, `@Variant`, order kept), typed access, file-name patterns (observed through the oracle).
- [x] `sp-cli`: the reference command grammar, `-o` outputs in their fixed order, command-string splitting.

**Gate:** ✔ golden image + behavioural tests for every annotation type and effect (`crates/paint/tests/render.rs`, partial renders equal full renders, RGBA = BGRA); ✔ a real `config.ini` round-trips byte for byte and all 20 real `.sp1` records parse (`ini_check`, `sp_dump` examples); ✔ the parser accepts every documented CLI example.

Carried forward: per-key defaults are collected as each feature lands (P2–P4); item-level layouts of the reference's annotation commands and `.sp0` windows move to the profile import (P5); GIF/APNG frame decoding to image windows (P3); a pure-Rust text shaper to the first non-Windows shell (P5); multi-threaded full-screen effects to P2.

## P2 — Snip (Windows shell) — core done

- [x] Capture of the virtual desktop (BitBlt; opt-in DXGI duplication), monitors with DPI, cursor capture.
- [x] Snipping window: mask, border, anchors, size label, magnifier with color formats, cross lines, toolbar and property bar, keyboard adjustments.
- [x] Window and element detection as the reference does it (see `docs/reverse-engineering/06-snip.md`): element mode first, MSAA hit-test descent on a worker with watchdog and `Snip/crashes`, refine-only re-checks, wheel levels that hold, 88 ms out-circ transitions, reference window filters and clipping (`--selftest-elements` runs it end to end on a hidden desktop).
- [x] Every annotation tool in the toolbar; text through a native edit box (IME-safe); outputs: copy (PNG + DIBV5), Save As, Quick Save, copy as file, pin, OCR, QR/barcode, `-o` chains, auto save.
- [x] Snip history records and replay (`,` / `.`), history areas (R), refresh (F5), `--area/--size/--full/--last/--active-window/--active-screen/--delay/--hold`.
- [x] Custom Snip dialog and size/region presets (the reference's format), size label with typed size, units, aspect lock and rounded corners, printing, sounds, output border, default annotation tool, custom colours, hover descriptions of every control.
- [ ] HDR correction.

**Gate:** p50 < 25 ms not met with BitBlt (49 ms p50 to the first frame, reference 76 ms); met in fast-capture mode (≈ 23 ms). `--selftest-snip` ✔, offscreen frame rendering ✔.

## P3 — Paste — core done

- [x] Image windows (layered, per-pixel alpha): zoom anchored at the cursor, opacity, rotate, flip, invert, grayscale, reset, thumbnail, shadow (theme-tinted when active), smoothing, stay on top, click-through, context menu.
- [x] Clipboard → image: PNG, DIB/DIBV5, copied files, color values (color card), text and HTML (as text).
- [x] Close and recover on paste, destroy, hide/show all, session restore.
- [x] Annotating image windows (Space / menu): the snipping window's editor (`sp_snip::editor::Annotator`) in image pixels, toolbar inside the same layered window, input mapped through zoom, flips and rotation; text through a shared native text box.
- [x] Image groups: create (named, optionally activated), rename, switch (next, previous, by name, from a list), empty, close, remove empty groups, move a window to a group, flash after switching; Group Manager with reordering and `.zip` import/export; only the current group in memory.
- [x] Animated GIF, APNG and WebP windows: play/pause, previous/next frame, speed; frames decoded once within a memory budget, the source file saved with the session; window frames redraw without copies (shadow cached, 1080p in ~3.4 ms).
- [x] Rich HTML (`sp-text`): lenient parser, simple style sheets (tag/class rules), inline CSS and legacy attributes, display-scaled CSS units, font lists resolved to installed families with per-run CJK fallback, paragraphs, headings, lists, block quotes, rules, tables, `pre`/`code`, links, highlights, inline `data:` images, word and CJK line breaking, shrink-to-fit; plain-text extraction for "copy text".
- [x] Drag and drop (files, image data, web images with download), crop, multi-selection, magnetic attach, the reference's thumbnails (a part of the image; selection by right-drag) and background modes.
- [ ] Virtual desktops.

**Gate:** `--selftest-pin` ✔ (zoom, rotate, close/recover, destroy, text pins, annotation with real mouse/keyboard messages and the text box, an animated GIF playing and pausing); `--selftest-groups` ✔ (create, switch, move, export + import, close, remove empty, restart from disk, empty).

## P4 — Shell and integration — core done

- [x] Tray icon and menu, global hotkeys (snip, snip and copy, paste, hide/show, click-through), single instance with argument forwarding, run on startup, Preferences window, whiteboard (double Esc), paste-as-image / plain text, external commands, hotkey toggling, history clearing.
- [x] Hot corners and super snip, every action and any command line as a hotkey (custom commands with program blacklists), the full Preferences (eight tabs), theme following the Windows accent colour.
- [ ] Share panel, virtual desktops.

**Gate:** CLI commands accepted by a running instance ✔ (parser + forwarding); `--selftest-prefs` ✔.

## P5 — Recognition, import, other platforms — partly done

- [x] OCR: built-in PP-OCRv4 (detection + recognition, pure-Rust `rten` inference, models fetched by script), Windows OCR (WinRT), Tesseract; CJK lines joined correctly (`--selftest-ocr`).
- [x] QR / barcode scan and decode (rxing; light-on-dark codes).
- [x] The reference's `config.ini` is read and written in place (same keys and format).
- [x] Import of a Snipaste profile: snip history with its annotations, image groups with their windows (`docs/reverse-engineering/10-history-records.md`).
- [ ] HDR correction, macOS and Linux shells.
