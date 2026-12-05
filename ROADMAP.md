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

## P2 — Snip (Windows shell)

- [ ] Multi-monitor capture (per-monitor DPI, HDR correction), cursor capture.
- [ ] Snipping window: mask, anchors, magnifier, color picker, auxiliary lines, size/position label, key bindings.
- [ ] Window and UI-element detection (snapshot at hotkey time; element queries off the UI thread).
- [ ] Annotation toolbar and every tool; outputs (copy, save, quick save, auto save, pin, print, file dialog, exec).
- [ ] Snip history and history areas; refresh screenshot; custom/delayed snip; presets.

**Gate:** hotkey → ready p50 < 25 ms / p99 < 50 ms at 2560×1440 (`--bench-snip`); offscreen render checks of the snipping window.

## P3 — Paste

- [ ] Image windows: zoom, rotate, flip, opacity, thumbnail, click-through, shadow, background modes, annotate, crop, GIF/APNG playback, drag and drop, magnetic attach, multi-selection.
- [ ] Clipboard → image: images, files, colors, plain text and HTML (text-to-image renderer).
- [ ] Image groups, restore on restart, recoverable closed images, import/export.

**Gate:** paste self-test over a fixture clipboard set; per-window memory budget.

## P4 — Shell and integration

- [ ] Tray icon and menus, global hotkeys (all actions + custom commands), single instance and CLI forwarding (`--block`), hot corners and super snip, whiteboard modes, virtual desktops, share, printing, run on startup, preferences window, sounds, notifications.

**Gate:** every CLI command accepted by a running instance; preferences round-trip.

## P5 — Recognition, import, other platforms

- [ ] OCR providers (Windows OCR, Tesseract, Baidu; macOS Vision later), barcode/QR scan and decode.
- [ ] Read-only import of an existing Snipaste profile (config, history, groups).
- [ ] macOS and Linux shells over the same core.
