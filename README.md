# snipaste-reimpl

An independent, high-performance, cross-platform **Rust** reimplementation of
[Snipaste](https://www.snipaste.com/), the snip-and-pin screenshot tool:
region capture with window and UI-element detection, a full annotation
editor, pinned image windows, groups, history, OCR and barcode scanning.

This is a *reimplementation*, not a reconstruction: the goal is feature and
behaviour parity with Snipaste 2.11.2 while being much lighter and faster, not
byte-for-byte equivalence. The reference install is studied for behaviour,
data formats and interfaces; all code here is written from those
specifications. Every feature the reference reserves for its Pro license is
an ordinary feature here; there is no license, activation or account logic of
any kind.

> Not affiliated with or endorsed by the makers of Snipaste. "Snipaste" names
> the reference application this project is compatible with.

## Why

The reference is a Qt 6 Widgets application (C++, OpenGL for blur and
mosaic) that ships ~70 MB of Qt, OpenSSL and plugin DLLs. On the development
machine the running instance keeps **~67.5 MB** of private memory and 173
loaded modules while idle, and from hotkey to a ready snipping window it takes
**76 ms (p50) / 206 ms (p99)** over 2 073 real snips.

snipaste-reimpl keeps everything native: an OS-independent core (image
operations, the annotation model and its CPU rasterizer, file formats,
settings, the command-line grammar) under thin platform shells, Windows
first.

| | Reference 2.11.2 | Target |
| --- | ---: | ---: |
| Private memory, idle | ~67.5 MB | < 8 MB |
| Loaded modules, idle | 173 | < 40 |
| Hotkey → snipping window ready (p50 / p99) | 76 / 206 ms | < 25 / < 50 ms |

## Status

The Windows application covers Snipaste 2.11.2's features, Pro ones
included: snipping with window and UI-element detection, every annotation
tool, all outputs, image windows (zoom, rotate, crop, thumbnails,
multi-selection, groups, animations, rich HTML), hotkeys for every action,
hot corners, Preferences, offline OCR and QR/barcode recognition, and
importing an existing Snipaste profile. Still open: HDR correction, the
share panel, virtual desktops, and the macOS/Linux shells — see
[ROADMAP.md](ROADMAP.md) and [docs/feature-inventory.md](docs/feature-inventory.md).
How to build and use it: [docs/usage.md](docs/usage.md); releases:
[CHANGELOG.md](CHANGELOG.md).

## Workspace

```text
crates/
  core/      sp-core      geometry, colors and picker formats, Qt-compatible key chords
  image/     sp-image     premultiplied images: blur, mosaic, shadows, transforms, resampling, codecs
  paint/     sp-paint     annotation scene, undo/redo, hit testing, CPU renderer
  formats/   sp-formats   QDataStream primitives, the reference's history/group records
  settings/  sp-settings  config.ini exactly like QSettings, file-name patterns
  cli/       sp-cli       the reference command grammar
  snip/      sp-snip      the snipping window as a state machine (selection, toolbar, magnifier, outputs)
  pin/       sp-pin       image windows as state (view transforms, frame, input)
  barcode/   sp-barcode   QR codes and barcodes (rxing)
  ocr/       sp-ocr       OCR engine trait, built-in PP-OCR (pure Rust), Tesseract
  text/      sp-text      rich text: HTML subset layout and rendering
  win/       sp-win       Windows: capture, detection, clipboard, GDI text, OCR, dialogs, instance pipe
  app/       sp-app       snipaste-reimpl.exe
oracle/      sp-oracle    runs the reference isolated (own window station, own config)
tools/
  re/  ida/  oracle/     reverse-engineering helpers and oracle scripts (outputs stay in re-cache/)
scripts/                 WSL2 wrappers (re-dump, headless IDA, oracle runs, gate checks)
docs/                    architecture, binary inventory, feature inventory, RE specifications
```

## Documentation

- [Roadmap](ROADMAP.md) — phases P0–P5 and their gates
- [Architecture](docs/architecture.md) — crates, process model, rendering, performance levers
- [Feature inventory](docs/feature-inventory.md) — parity matrix
- [Binary inventory](docs/binary-inventory.md) — pinned reference build
- [Performance baseline](docs/performance-baseline.md)
- [Reverse-engineering notes](docs/reverse-engineering/README.md)

## Build

```bash
cargo test --workspace                                   # OS-independent crates, any host
cargo build --release --target x86_64-pc-windows-gnu     # Windows binaries from WSL2
./scripts/re-dump.sh                                     # regenerate re-cache/ from the reference install
./scripts/oracle-run.sh                                  # run tools/oracle/probe.txt against an isolated reference copy
```

## Clean-room boundary

- No vendor binaries, decompiler output, analyzer databases, extracted vendor
  resources or user data are committed. Raw analysis output stays in the
  gitignored `re-cache/`.
- `docs/reverse-engineering/` holds specifications written in our own words:
  interfaces, data formats, behaviour and test vectors.
- Licensing, activation, update checks and crash reporting of the reference
  are documented for completeness but never reimplemented, patched or
  bypassed.

## License

[MIT](LICENSE)
