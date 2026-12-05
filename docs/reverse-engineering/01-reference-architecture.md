# 01 — Reference Architecture

Snipaste 2.11.2 for Windows is one Qt 6.2.4 Widgets process. Class names come
from MSVC RTTI (`re-cache/survey/rtti-classes.txt`), behaviour from the
embedded documentation, the UI catalogs and the reference's log.

## Process model

```text
 Snipaste.exe (user, optionally elevated at startup through a scheduled task)
 ├─ main thread: Qt event loop
 │   ├─ Snipaste            application controller: tray, hotkeys, CLI requests, groups
 │   ├─ Snipper             the full-screen snipping window (one per snip, reused)
 │   ├─ PasterController    owns every image window (Paster) and the image groups
 │   └─ OptionsDialog …     preferences and helper dialogs
 ├─ window/element detection thread (ThreadedWindowDetector)
 ├─ OCR worker (OcrWorker; Tesseract runs as a child process)
 ├─ QtConcurrent pool: blur tiles, image encoding for saves and history, clipboard reads
 └─ spdlog async logger thread → splog.txt (rotating)
```

A second invocation (`Snipaste.exe snip -o clipboard`) finds the primary
instance through SingleApplication (a shared-memory block plus a local socket
named from the application identity) and forwards its arguments; the
primary logs them as `Parsing command arguments [n]: (sp, snip, …)`. Only
`--config` works without a running instance.

Window titles the reference gives its own top-level windows (also used to
exclude them from detection): `Snipper - Snipaste`, `Paster - Snipaste`,
`ShareUiHelper - Snipaste`.

## Modules

| Area | Classes | Notes |
| --- | --- | --- |
| App shell | `Snipaste`, `TrayIcon`, `TrayMenu`, `Themer`, `SoundPlayer`, `GlobalEventFilter`, `TooltipFixer` | tray left click = snip, middle click = paste; theme color can follow the system (`DwmGetColorizationColor`) |
| Hotkeys | `GlobalShortcutContainer`, `QxtGlobalShortcut`, `LocalShortcutContainer`, `KeybindingModel`, `KeyBindingView`, `ShortcutEdit`, `MouseActionEdit` | global hotkeys through `RegisterHotKey`; in-app keys are a fixed table with a few configurable rows |
| Single instance | `SingleApplication`, `SingleApplicationPrivate` | shared memory + `QLocalServer` |
| Settings | `Settings`, `SettingBinder`, `OptionsDialog`, `NamingRulesDialog`, `CommandDialog`, `SizePresetsDialog`, `CustomSnipDialog` | `QSettings` INI next to the exe (or `--config`) |
| Capture | `ScreenGrabber`, `ScreenGrabber_win` | `BitBlt` per screen; HDR path through D3D11 and the display's SDR white level; cursor through `GetCursorInfo` |
| Detection | `WindowDetector`, `WindowDetector_win`, `ThreadedWindowDetector` | top-level windows from `EnumWindows` + DWM frame bounds; UI elements from MSAA/UIA, queried off the UI thread; per-program exclusions (`Snip/exclude_from_detection`, `Snip/crashes`) |
| Snipping window | `Snipper`, `PaintView`, `MaskItem`, `AxisLineItem`, `CornerTipItem`, `StatsItem`, `TooltipItem`, `ButtonContainerItem`, `MarkerItem`, `ColorPicker`, `ResolutionButton`, `LockAspectRatioButton`, `PixelUnitButton`, `RefreshButton`, `RoundedCornerButton`, `BarcodeButton` | a `QGraphicsView` over the frozen screenshot; items for mask, anchors, auxiliary lines, size label, magnifier |
| Annotation | `PaintScene`, `PaintBar`, `PaintItem`, `SimplePaintItem`, `RectEllipsePaintItem`, `LinePaintItem`, `LinestripPaintItem`, `ArrowPaintItem`, `PencilPaintItem`, `HightlightPaintItem`, `MosaicPaintItem`, `EraserPaintItem`, `TextPaintItem`, `NumberPaintItem`, `NumberCounter`, `MagnifyPaintItem`, `SmoothMousePath` | `QGraphicsScene` of `QGraphicsObject`s; undo stack of `AddCommand`, `DeleteCommand`, `ModifyCommand`, `NumberAdjustCommand`, `ObsoleteCommand`, `PaintCommand` |
| Effects | `BlurSurface`, `MosaicSurface`, `ShadowSurface`, `OffscreenSurface`, `FboPaintDevice`, `OpenGLBlurEffect`, `OpenGLMosaicEffect` | OpenGL FBOs and shaders (`shaders/blur_h.comp`, `blur_v.comp`, `mosaic.frag`), CPU fallback; `General/gpu_acceleration` |
| Image windows | `PasterController`, `Paster`, `PasterOptions`, `MagneticWindow`, `MovieLabel`, `ZoomInputDialog`, `GroupManagerDialog` | one top-level widget per pinned image; GIF/APNG through `QMovie`; edge attachment |
| Clipboard & text | `Clipboard`, `WindowsClipboard`, `Text2Image`, `CustomDocument` | plain text and HTML are laid out with `QTextDocument` and rendered to an image |
| Recognition | `OcrWorker`, `OcrProviderBase`, `WinOcr`, `TesseractOcr`, `BaiduOcr`, `BarcodeDecoder` | Windows OCR through WinRT, Tesseract as an external program, Baidu over HTTPS; zxing-cpp for QR/barcodes |
| Platform extras | `VirtualDesktop`, `VirtualDesktop_win`, `ShareUI`, `ShareUI_win`, `ShareData` | undocumented virtual-desktop COM interfaces; WinRT share panel |
| Help | `HelpDialog`, `TipsDialog`, `TipBadge`, `TipLabel` | Markdown pages from Qt resources rendered with hoedown |
| Not reimplemented | `FvUpdater`, `UpdaterDialog`, `Licensing*`, `LicenseDialog`, `UnlockProDialog`, `SerialValidator`, `EmailValidator` | updater and licensing |

## Resources compiled into the executable

`re-cache/rcc/` after `scripts/re-dump.sh`: the help pages
(`Getting-Started`, `Command-Line-Options`, `Advanced-Configs`, `FAQ`,
`Troubleshooting`, `Changelog`, `Beta-for-Mac`, each in English and Chinese),
four GLSL shaders, a handful of SVG icons (copy, save, pin, heart), the app
icon, Qt's OpenGL blacklist. Toolbar icons are drawn in code.

## Mapping to snipaste-reimpl

| Reference | Replacement |
| --- | --- |
| Qt Widgets, `QGraphicsScene`, OpenGL effects | `sp-paint` (scene model, CPU rasterizer) + `sp-image` (effects) + native shells |
| `ScreenGrabber_win`, `WindowDetector_win` | platform capture / detection modules behind traits |
| `Snipper`, `PaintBar`, magnifier items | snipping window in the app crate, drawn with the same rasterizer |
| `Paster`, `PasterController` | layered windows (per-pixel alpha), one image buffer each |
| `Text2Image` + `QTextDocument` | own text-to-image layout (plain text + HTML subset) over platform text shaping |
| `Settings` / `QSettings` INI | `sp-settings` (reads and writes the same `config.ini`) |
| `.sp0` / `.sp1` / `.sp2` (QDataStream) | `sp-formats` (reads the reference's files; own compact records) |
| clipp CLI + SingleApplication | `sp-cli` + named pipe / unix socket forwarding |
| zxing-cpp, WinRT OCR, Tesseract, Baidu | `sp-barcode`, `sp-ocr` |
| spdlog | small logger |
| FvUpdater, licensing, crash dumps | not implemented |
