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

## P1 — Core crates (OS-independent)

- [ ] `sp-core`: geometry, colors (RGB/HSV/HSL/HSI/CMYK/hex formats), key chords compatible with Qt key codes.
- [ ] `sp-image`: premultiplied RGBA buffers; blur, mosaic, shadow, border, rounded corners, rotate/flip, grayscale/invert, scaling; PNG/JPEG/WebP/BMP/GIF/APNG I/O.
- [ ] `sp-paint`: every annotation type with its parameters, hit testing, handles, undo/redo commands, CPU rasterizer; text through a shaping trait.
- [ ] `sp-formats`: QDataStream primitives; `.sp0` / `.sp1` / `.sp2` and group archives (read; write where needed).
- [ ] `sp-settings`: settings model with the reference keys and defaults, `config.ini` read/write (QSettings INI and `@Variant` values), file-name patterns.
- [ ] `sp-cli`: the reference command-line grammar and output combination rules.

**Gate:** golden-image tests for every annotation type and effect; real `.sp1` history and `config.ini` round-trip; CLI parser accepts every documented example.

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
