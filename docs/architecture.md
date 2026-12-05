# Architecture

Status: design for P1–P5; sections are updated as the code lands.

## Goals that shape the design

1. **Instant snipping.** The time from hotkey to a ready snipping window is
   the number users feel. Everything it needs exists before the hotkey:
   the snipping window is created at startup and kept hidden, capture writes
   straight into the buffer that window presents, and nothing is loaded,
   allocated or initialised lazily on that path.
2. **Small and quiet when idle.** One executable, no plugins, no GPU context
   while idle, ≤ 3 threads, no periodic work. Large buffers (the screenshot,
   decoded pin images) are released or compressed when not in use.
3. **One renderer.** Annotations and effects are rasterized by our own CPU
   pipeline into premultiplied RGBA buffers. What the user sees is what gets
   copied, saved, printed and pinned, and every tool is testable pixel by
   pixel on any OS.
4. **Cross-platform core.** Everything except the platform shell is
   OS-independent and tested on Linux. Platform services sit behind traits;
   Windows is implemented first, macOS and Linux follow over the same core.

## Crates

```text
sp-core      geometry, colors and color formats (RGB/HEX/HSV/HSL/HSI/CMYK), key chords
             compatible with Qt key codes, dp/px units
sp-image     premultiplied RGBA images; blur, mosaic, shadow, border, rounded corners,
             rotate/flip, grayscale/invert, resampling, HDR→SDR; codecs (PNG, JPEG, WebP,
             BMP, GIF/APNG frames)
sp-paint     annotation scene: every tool as data, transforms, hit testing and handles,
             undo/redo commands, number counters, rasterization (tiny-skia for paths,
             sp-image for effects); text through a shaping trait
sp-text      text-to-image: plain text and an HTML subset laid out into styled lines
sp-formats   QDataStream primitives; the reference's .sp0/.sp1/.sp2 records and group
             archives; our own history records
sp-settings  every setting with its reference key and default; config.ini (QSettings INI,
             @Variant values) read/write; file-name patterns; key bindings
sp-cli       the reference command grammar (snip/paste/… and -o outputs) as typed commands
sp-barcode   QR / barcode decoding (pure Rust)
sp-ocr       OCR provider trait; built-in PP-OCR (rten), Tesseract (process)
sp-text      rich text: HTML fragments parsed, styled (inline CSS), laid out and painted through a text shaper
sp-platform  platform traits: capture, monitors, windows/elements, clipboard, hotkeys,
             tray, instance channel, text shaping, OCR engine, sound, notifications
sp-win       Windows implementation of sp-platform (Win32, DXGI, DirectWrite, UIA, WinRT OCR)
sp-app       snipaste-reimpl: controller, snipping window, image windows, toolbar,
             preferences, tray menu, groups, history
sp-oracle    (Windows) isolated copy of the reference for differential checks
```

Dependencies point downwards only: `sp-app → sp-win/sp-platform → sp-paint/sp-text →
sp-image → sp-core`. Nothing below `sp-platform` knows about windows,
threads of the UI or the OS.

## Process model

```text
 snipaste-reimpl.exe (user; optionally started elevated at logon)
 ├─ UI thread: message loop; tray, hotkeys, snipping window, image windows, dialogs
 ├─ worker (1–2 threads, parked when idle): encode/save, history records, clipboard
 │   rendering, text-to-image, OCR, barcode
 └─ detector (started per snip): UI-element queries (UIA / MSAA) with timeouts
```

A second invocation connects to the running instance over a named pipe
(unix socket elsewhere) whose name hashes the resolved executable path, sends
its arguments and, with `--block`, waits for completion. Without a running
instance only `--config` takes effect, as in the reference.

## Snipping

```text
hotkey ─► capture every monitor (BitBlt into the persistent DIB section; DXGI path
          for HDR monitors) ─► window snapshot (EnumWindows z-order + DWM frame bounds,
          cloaked/transparent filtered) ─► show the pre-created window (one popup over the
          virtual desktop, physical pixels) ─► first frame: screenshot + mask
then:     element queries on the detector thread; magnifier, anchors and label redrawn
          by dirty rectangles; annotations edited in sp-paint; output on the worker
```

- The composed frame = screenshot ⊕ committed annotations (cached layer) ⊕
  the item being edited ⊕ mask outside the selection ⊕ chrome (anchors,
  label, magnifier, toolbar). Only dirty rectangles are recomposed and
  presented (`BitBlt` from the back buffer, or a flip-model swap chain where
  it measures faster).
- Toolbar and chrome are drawn with the same rasterizer at the DPI of the
  monitor they sit on.
- After a successful snip the record (screen, selection, scene) is written to
  history on the worker; the window is hidden at once and the screenshot
  buffer is kept only for history replay (`,` / `.`) until memory pressure or
  a timeout.

## Image windows (pins)

- Each pin is a layered top-level window updated with `UpdateLayeredWindow`
  (per-pixel alpha for shadows, opacity and rounded corners). The system
  keeps the window surface; our window-sized buffer is dropped after each
  update.
- A pin holds its source image once. Idle pins keep it compressed (fast PNG
  or QOI) and decode on demand for zoom, rotation, annotation or export; the
  decoded copy is dropped after a few seconds without use.
- Animated GIF/APNG pins decode frames lazily into a small ring.
- Groups, hidden pins and recoverable closed pins are bookkeeping over the
  same objects; the restore file is written on change, off the UI thread.

## Effects

| Effect | Reference | Ours |
| --- | --- | --- |
| Gaussian blur | two OpenGL compute passes, cost ∝ radius | three box passes per axis (≈ Gaussian), cost independent of the radius, only over the affected region |
| Mosaic | fragment shader with jittered tile sampling | block averages from an integral image of the region |
| Shadow | blur of the alpha channel (OpenGL or CPU) | alpha box blur, cached per pin size |

All effects run on the CPU with explicit SIMD-friendly loops; no OpenGL or
D3D device is created for them. x86-64 builds target `x86-64-v2` (SSE4.2,
POPCNT — already required by Windows 11 24H2) so those loops get packed
32-bit integer multiplies and min/max.

## Text

Text annotations and text-to-image need shaping (fonts, fallback, IME input,
bidi). `sp-platform` exposes a `TextShaper` returning glyph outlines or
coverage masks; Windows uses DirectWrite (loaded on first use), other
platforms use a pure-Rust shaper. `sp-text` parses plain text and the HTML
subset clipboards actually carry (spans with inline styles, `pre`, `div`,
`br`, `p`, `b`/`i`/`u`, `font`, tables, lists) into styled runs and lays them
out with the configured font, colors, margin and maximum width.

## Data on disk

| Data | Location | Format |
| --- | --- | --- |
| Settings | `config.ini` next to the executable or `--config=` | same QSettings INI as the reference; unknown keys preserved |
| Snip history | `history/snip/` | own compact records; the reference's `.sp1` read on import |
| Pins restore | `history/` | own record; the reference's `.sp0` read on import |
| Groups | `history/<group>/` | own record; `.sp2` and exported `.zip` read on import |

## Platform notes

- **Windows:** Per-Monitor-V2 DPI awareness; `RegisterHotKey`; a low-level
  keyboard hook only while snipping (Win-key suppression); UIA for elements,
  MSAA for programs listed in `Snip/crashes`; WinRT OCR and share through
  the `windows` crate; virtual desktops through `IVirtualDesktopManager`
  plus the per-build internal interfaces.
- **macOS (later):** ScreenCaptureKit, `CGWindowList`, Accessibility API,
  Vision OCR, non-activating panels for pins.
- **Linux (later):** X11 (XShm, EWMH stacking, AT-SPI) and Wayland through
  xdg-desktop-portal (no global window geometry, so no window detection).
