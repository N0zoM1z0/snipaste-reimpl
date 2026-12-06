# Changelog

## 0.2.0 — 2026-12-06

First public build of the Windows application (`snipaste-reimpl.exe`,
x86-64, Windows 10/11). Everything the reference reserves for Pro is an
ordinary feature.

**Snipping**
- Window and UI-element detection like the reference (MSAA hit-test
  descent, wheel levels, animated transitions), magnifier and colour
  picker, cross lines, key tips, history replay (`,` `.`), refresh (F5).
- Every annotation tool, undo/redo, custom colours, default tool.
- Size label: typed position and size ("Adjust the snipping area"),
  px/dip/pt, aspect-ratio lock, rounded corners.
- Custom Snip dialog with size/region presets (`snip --custom`).
- Outputs: copy, Save As, quick save, pin, print, OCR, QR/barcode, copy as
  file, auto save, shadow and border, sounds, `-o` chains.
- Hover descriptions of every toolbar control (ours).

**Image windows**
- Zoom, opacity, rotate/flip, grayscale/invert, crop, magnetic edges,
  thumbnails (Shift+double click; right-drag selects a part), background
  modes (pseudo transparent by default), the reference's glow frame and
  colour flash.
- Annotating on windows, multi-selection (Ctrl+click, Ctrl+A), export,
  hide others, click-through, groups with a manager and `.zip` archives.
- Animated GIF/APNG/WebP, rich HTML, colour cards, text; drops of files,
  image data and web images (downloaded).

**Shell**
- Tray, single instance with the reference's command line, hotkeys for
  every action plus custom commands, hot corners / super snip, tabbed
  Preferences sharing the reference's `config.ini` keys, run on startup,
  whiteboards, offline OCR (PP-OCR) and Windows OCR.
- Import of an existing Snipaste profile: snip history with annotations
  and image groups (tray menu).

Known gaps: HDR correction, the share panel, virtual desktops,
macOS/Linux. The built-in OCR needs the PP-OCR model files next to the
executable (`scripts/fetch-ocr-models.sh`); without them Windows OCR is used.
