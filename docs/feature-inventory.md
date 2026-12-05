# Feature Inventory (parity matrix)

Status of snipaste-reimpl against Snipaste 2.11.2. "core done" means the
OS-independent part exists and is tested; the feature is complete when its
platform shell lands. "Pro" marks features the
reference reserves for its Pro license — ordinary features here
([05-pro-features.md](reverse-engineering/05-pro-features.md)). Phase =
roadmap phase that delivers it. Status: done / partial (what is missing) / open. Checks: unit and golden
tests (`cargo test`), and the self-tests `--selftest-snip`,
`--selftest-pin`, `--selftest-ocr`, `--selftest-prefs` (hidden desktop).

| Area | Feature | Pro | Phase | Status |
| --- | --- | :-: | :-: | --- |
| **Capture** | All screens, per-monitor DPI, cursor capture (toggle, never-capture) | | P2 | done (BitBlt; DXGI fast capture opt-in) |
| | HDR color correction (SDR white level) | | P5 | open |
| | Refresh screenshot keeping annotations; long-press refresh | Pro | P2 | done (F5; long press open) |
| **Detection** | Window detection (z-order, DWM frame, cloaked/transparent filtered, exclusions) | | P2 | done |
| | UI-element detection (Tab / wheel; parent/child), safe mode for listed programs | wheel: Pro | P2 | done (MSAA hit-test descent like the reference, re-checks, wheel levels, animated transitions, `crashes` / `exclude_from_detection`) |
| | Animated region transitions | Pro | P2 | done (88 ms out-circ, as the reference) |
| **Selection** | Drag, square, keyboard move/grow/shrink, LMB+WASD, Space-move, Ctrl-centre | | P2 | done |
| | Ctrl+A active/all screens; history areas (R / Shift+R, loop) | | P2 | done |
| | Size label with editable size; units px / dip / pt | units: Pro | P2 | done (click the size to type one; unit button) |
| | Lock aspect ratio (remembered); rounded corners with radius | Pro | P2 | done (lock button on the size label, remembered; corner button, wheel sets the radius) |
| | Anchors (threshold, border color), mask color, border width, hide 1×1 | | P2 | done |
| | Selection thumbnail with configurable shortcut (image windows: right-drag) | Pro | P2 | done |
| **Visual aids** | Magnifier (scale, grid, mask/border/anchors, tips) | | P2 | done |
| | Color picker: RGB/HEX/HSV/HSL/HSI/CMYK, upper-case, without `#`, color space | HSV & others: Pro | P2 | done (C copies, Shift cycles) |
| | Cross lines (Alt / auto / never), coordinates, key-binding tips, usage tips | | P2 | done (Alt toggles cross lines + selection edges; key-binding tips panel; magnifier hints; usage tips open) |
| **Snip outputs** | Copy, save (dialog, last folder/extension), quick save, pin, print | | P2 | done (print open) |
| | Auto save to folder; path variables in save folders | variables: Pro | P2 | done |
| | Copy image as file (Ctrl+Alt+C, naming pattern) | Pro | P2 | done |
| | Output with shadow (Ctrl+button) / border; shadow and border options | Pro | P2 | done (Ctrl+button shadow; `Output/border_width` border, rounded with the corners) |
| | Copy as Windows bitmap; alpha removal; PNG metadata (DPI, Software, comment) | metadata switch: Pro | P2 | partial (DIBV5 + PNG; PNG metadata done) |
| | Configurable Enter / double-click / middle-click actions | | P2 | done (defaults; settings keys open) |
| | Sounds (copy, quick save), notifications (click reveals file) | | P4 | done (tray balloons; built-in or custom sound on copy, quick save, OCR) |
| | Share button (Windows share panel) | Pro | P4 | open |
| | `--hold` annotate-then-output | Pro | P2 | done |
| **History** | Snip records, replay with `,` / `.`, max records, unsaved records, clear | | P2 | done (own format) |
| **Annotation** | Rectangle / ellipse (filled, rotation) | rotation: Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Rounded rectangle | Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Line strip / single line / arrow; arrow styles, two-way, reverse | styles: Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Dashed / dotted pen styles | Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Pencil with smoothing | | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Marker pen (freehand, rectangle/ellipse highlight) | ellipse: Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Mosaic / Gaussian blur (brush, rectangle, ellipse; levels) | ellipse: Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Text (font, size, bold, italic, outline, stroke color/width, background fill, rotate, scale) | stroke/background: Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Eraser (brush, rectangle, ellipse, rotatable, re-edit option) | Pro (shapes, rotation) | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Number markers (start value, ± adjust, groups) | Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Magnify callout | Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Palette (size), custom color + alpha, separate colors per shape, pen widths | palette size: Pro | P2 | done (20-color palette, per-tool colors and sizes, custom colour from the colour dialog; no alpha picker) |
| | Undo/redo incl. moves and rotations; remove all edits | | P1 | core done (`Scene`) |
| | Select, move, resize from centre / with ratio, clone (Ctrl-drag), copy/paste annotations, free select | centre/ratio/clone/free: Pro | P1–P2 | done (toolbar; tool shortcuts T/B/E, Ctrl+1…9) |
| | Default annotation tool for snipping | Pro | P2 | done (`Snip/default_tool`) |
| **Paste sources** | Image, color card, plain text, HTML (text-to-image), file images and paths | | P3 | done (HTML as rich text through `sp-text`; `Paste/ignore_text_format` pastes it as plain text) |
| | GIF / APNG animation (play, pause, frame step, speed, loop) | | P3 | done (GIF, APNG, animated WebP files; 256 MB frame budget; kept across restarts) |
| | Drag & drop files; web image auto-download | auto-download: Pro | P3 | done (OLE drops: files, image data, links with placeholder + WinHTTP download, HTML, text) |
| | Paste as image / as plain text into other programs | Pro | P3 | done |
| **Image windows** | Move, magnetic attach, zoom (wheel, keys, presets, custom), opacity | custom zoom: Pro | P3 | done (move, magnetic attach, zoom, presets, custom zoom in percent, opacity) |
| | Rotate, flip, invert, grayscale | invert/grayscale: Pro | P3 | done |
| | Reset, thumbnail mode, close/recover/destroy, hide/show all, click-through | | P3 | done |
| | Shadow, smoothing, stay on top, background modes incl. custom color | custom color: Pro | P3 | done (the reference's five modes, pseudo transparent by default; custom colour kept in output) |
| | Annotate on windows (incl. thumbnail mode), toggle annotations | thumbnail/toggle: Pro | P3 | partial (annotate: Space / menu, all tools, follows zoom/rotation; show/hide annotations; thumbnails annotated at their scale) |
| | Crop, copy/save (unscaled), copy text/HTML/path, view in folder, print | unscaled: Pro | P3 | done (copy, save, quick save, crop, copy file path, view in folder, print) |
| | Multi-selection, bulk operations, export selected | Pro | P3 | done (Ctrl+click, Ctrl+A, keys/wheel/menu on all, drag together, close with confirmation, export) |
| | Esc / Shift+Esc actions; configurable mouse actions | Esc actions: Pro | P3 | done (defaults) |
| | Virtual desktops: assign, all desktops | assign: Pro | P4 | open |
| | Hide other images for now / show hidden | Pro | P3 | done |
| **Groups** | Create, rename, switch (next/prev/name/list), empty, close, flash after switch | | P3 | done (tray "Images" menu, window menu "Move to group", CLI, hotkeys; idle groups live on disk) |
| | Group manager, import/export `.zip`, remove empty | manager: Pro | P3 | done (our archive format; importing the reference's `.zip` open) |
| | Session backup and restore; restore off-screen images | | P3 | done (own format) |
| **Recognition** | OCR (Windows OCR, Tesseract, Baidu; macOS Vision later) | Pro | P5 | done (built-in PP-OCR via rten, Windows OCR, Tesseract; Baidu dropped: an offline engine instead) |
| | QR / barcode scan on screen and from files | Pro | P5 | done (rxing) |
| **Shell** | Tray icon (colored, theme-adaptive, hidden), tray menu (enhanced with Shift) | | P4 | done (custom icon colors open) |
| | Global hotkeys for every action + custom commands with blacklists | commands: Pro | P4 | done (every action of the hotkey list, any command line; six custom commands with program blacklists) |
| | Hot corners, super snip (modifier, actions, blacklist, toggle hotkey) | Pro | P4 | done (polled only while on; magnifier-on-super-snip open) |
| | Whiteboard (color, active screen), transparent whiteboard (click-through) | options: Pro | P4 | done (transparent variant open) |
| | Single instance and CLI forwarding, `--block` | `--block`: Pro | P4 | done |
| | Every CLI command of [02-command-line.md](reverse-engineering/02-command-line.md) | bold ones: Pro | P1 (parse), P4 | parsing done (`sp-cli`); execution P4 |
| | Run on startup (incl. elevated), process priority | | P4 | done (process priority open) |
| | Hide windows while a file dialog is open | Pro | P4 | done (our Save As: mask and/or image windows) |
| | Theme color (follow system), interface font, language | follow system: Pro | P4 | partial (theme color, follow the Windows accent color; interface font and language open) |
| **Settings** | Preferences window (all tabs), Restore Defaults, open/switch config file | | P4 | done (eight tabs, colour and choice fields, Restore defaults, Open config file) |
| | `config.ini` compatible read/write, Advanced Configs | | P1 | core done (`sp-settings`; real file round-trips byte for byte) |
| | Naming rules (date/time, window title, environment variables) | | P1 | core done (`pattern::expand`, oracle-verified) |
| | Custom snip dialog, size/region presets | names/separators: Pro | P2 | done (the reference's dialog and preset format; also adjusts the selection from the size label) |
| | Import of an existing Snipaste profile (config, history, groups) | | P5 | partial (config.ini shared; snip history imported from the tray menu without annotations; groups open) |
| **Not implemented** | Updater, licensing / activation, trial, purchase dialogs, Tencent PC Manager channel, crash reporter, help window (docs are linked instead) | | — | by design |

## UI catalog coverage

Every translation context of the reference maps to rows above:

| Context(s) | Covered by |
| --- | --- |
| `Snipper`, `ColorPicker`, `PixelUnitButton`, `RoundedCornerButton`, `PlusMinusButton`, `BarcodeButton` | Capture, Detection, Selection, Visual aids, Snip outputs, Recognition |
| `PaintBar`, `paintbar0`, `paintbar1`, `ColorBoard`, `outputoptionswidget` | Annotation, Snip outputs |
| `Paster`, `zoominputdialog`, `doubleinputdialog` | Paste sources, Image windows |
| `Snipaste`, `TrayMenu`, `groupmanager`, `GroupManagerDialog`, `newgroup`, `Snipaste::PGroup` | Groups, Shell |
| `GlobalShortcutContainer`, `LocalShortcutContainer`, `ShortcutEdit`, `MouseActionEdit`, `KeybindingModel`, `keybindingdialog`, `CommandDialog`, `commanddialog` | Shell (hotkeys, commands) |
| `OptionsDialog`, `optionsdialog`, `SettingBinder`, `Settings`, `NamingRulesDialog`, `Constants`, `QObject` | Settings |
| `CustomSnipDialog`, `customsnipdialog`, `SizePresetsDialog`, `textinputdialog` | Settings (presets) |
| `HelpDialog`, `helpdialog`, `TipsDialog`, `tipsdialog` | Visual aids (tips); help → not implemented |
| `FvUpdater`, `UpdaterDialog`, `updatedialog`, `UnlockProDialog`, `unlockprodialog`, `LicenseDialog`, `licensedialog`, `Licensing`, `LicensingClient`, `Licensing_uwp`, `TxPCMgr` | Not implemented |
