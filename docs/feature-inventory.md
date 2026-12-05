# Feature Inventory (parity matrix)

Status of snipaste-reimpl against Snipaste 2.11.2. "core done" means the
OS-independent part exists and is tested; the feature is complete when its
platform shell lands. "Pro" marks features the
reference reserves for its Pro license — ordinary features here
([05-pro-features.md](reverse-engineering/05-pro-features.md)). Phase =
roadmap phase that delivers it. Status: planned / in progress / done (with
the check that verifies it).

| Area | Feature | Pro | Phase | Status |
| --- | --- | :-: | :-: | --- |
| **Capture** | All screens, per-monitor DPI, cursor capture (toggle, never-capture) | | P2 | planned |
| | HDR color correction (SDR white level) | | P5 | planned |
| | Refresh screenshot keeping annotations; long-press refresh | Pro | P2 | planned |
| **Detection** | Window detection (z-order, DWM frame, cloaked/transparent filtered, exclusions) | | P2 | planned |
| | UI-element detection (Tab / wheel; parent/child), safe mode for listed programs | wheel: Pro | P2 | planned |
| | Animated region transitions | Pro | P2 | planned |
| **Selection** | Drag, square, keyboard move/grow/shrink, LMB+WASD, Space-move, Ctrl-centre | | P2 | planned |
| | Ctrl+A active/all screens; history areas (R / Shift+R, loop) | | P2 | planned |
| | Size label with editable size; units px / dip / pt | units: Pro | P2 | planned |
| | Lock aspect ratio (remembered); rounded corners with radius | Pro | P2 | planned |
| | Anchors (threshold, border color), mask color, border width, hide 1×1 | | P2 | planned |
| | Selection thumbnail with configurable shortcut | Pro | P2 | planned |
| **Visual aids** | Magnifier (scale, grid, mask/border/anchors, tips) | | P2 | planned |
| | Color picker: RGB/HEX/HSV/HSL/HSI/CMYK, upper-case, without `#`, color space | HSV & others: Pro | P2 | planned |
| | Cross lines (Alt / auto / never), coordinates, key-binding tips, usage tips | | P2 | planned |
| **Snip outputs** | Copy, save (dialog, last folder/extension), quick save, pin, print | | P2 | planned |
| | Auto save to folder; path variables in save folders | variables: Pro | P2 | planned |
| | Copy image as file (Ctrl+Alt+C, naming pattern) | Pro | P2 | planned |
| | Output with shadow (Ctrl+button) / border; shadow and border options | Pro | P2 | planned |
| | Copy as Windows bitmap; alpha removal; PNG metadata (DPI, Software, comment) | metadata switch: Pro | P2 | planned |
| | Configurable Enter / double-click / middle-click actions | | P2 | planned |
| | Sounds (copy, quick save), notifications (click reveals file) | | P4 | planned |
| | Share button (Windows share panel) | Pro | P4 | planned |
| | `--hold` annotate-then-output | Pro | P2 | planned |
| **History** | Snip records, replay with `,` / `.`, max records, unsaved records, clear | | P2 | planned |
| **Annotation** | Rectangle / ellipse (filled, rotation) | rotation: Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Rounded rectangle | Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Line strip / single line / arrow; arrow styles, two-way, reverse | styles: Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Dashed / dotted pen styles | Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Pencil with smoothing | | P1–P2 | core done (`sp-paint`); UI P2 |
| | Marker pen (freehand, rectangle/ellipse highlight) | ellipse: Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Mosaic / Gaussian blur (brush, rectangle, ellipse; levels) | ellipse: Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Text (font, size, bold, italic, outline, stroke color/width, background fill, rotate, scale) | stroke/background: Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Eraser (brush, rectangle, ellipse, rotatable, re-edit option) | Pro (shapes, rotation) | P1–P2 | core done (`sp-paint`); UI P2 |
| | Number markers (start value, ± adjust, groups) | Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Magnify callout | Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Palette (size), custom color + alpha, separate colors per shape, pen widths | palette size: Pro | P2 | planned |
| | Undo/redo incl. moves and rotations; remove all edits | | P1 | core done (`Scene`) |
| | Select, move, resize from centre / with ratio, clone (Ctrl-drag), copy/paste annotations, free select | centre/ratio/clone/free: Pro | P1–P2 | core done (`sp-paint`); UI P2 |
| | Default annotation tool for snipping | Pro | P2 | planned |
| **Paste sources** | Image, color card, plain text, HTML (text-to-image), file images and paths | | P3 | planned |
| | GIF / APNG animation (play, pause, frame step, speed, loop) | | P3 | planned |
| | Drag & drop files; web image auto-download | auto-download: Pro | P3 | planned |
| | Paste as image / as plain text into other programs | Pro | P3 | planned |
| **Image windows** | Move, magnetic attach, zoom (wheel, keys, presets, custom), opacity | custom zoom: Pro | P3 | planned |
| | Rotate, flip, invert, grayscale | invert/grayscale: Pro | P3 | planned |
| | Reset, thumbnail mode, close/recover/destroy, hide/show all, click-through | | P3 | planned |
| | Shadow, smoothing, stay on top, background modes incl. custom color | custom color: Pro | P3 | planned |
| | Annotate on windows (incl. thumbnail mode), toggle annotations | thumbnail/toggle: Pro | P3 | planned |
| | Crop, copy/save (unscaled), copy text/HTML/path, view in folder, print | unscaled: Pro | P3 | planned |
| | Multi-selection, bulk operations, export selected | Pro | P3 | planned |
| | Esc / Shift+Esc actions; configurable mouse actions | Esc actions: Pro | P3 | planned |
| | Virtual desktops: assign, all desktops | assign: Pro | P4 | planned |
| | Hide other images for now / show hidden | Pro | P3 | planned |
| **Groups** | Create, rename, switch (next/prev/name/list), empty, close, flash after switch | | P3 | planned |
| | Group manager, import/export `.zip`, remove empty | manager: Pro | P3 | planned |
| | Session backup and restore; restore off-screen images | | P3 | planned |
| **Recognition** | OCR (Windows OCR, Tesseract, Baidu; macOS Vision later) | Pro | P5 | planned |
| | QR / barcode scan on screen and from files | Pro | P5 | planned |
| **Shell** | Tray icon (colored, theme-adaptive, hidden), tray menu (enhanced with Shift) | | P4 | planned |
| | Global hotkeys for every action + custom commands with blacklists | commands: Pro | P4 | planned |
| | Hot corners, super snip (modifier, actions, blacklist, toggle hotkey) | Pro | P4 | planned |
| | Whiteboard (color, active screen), transparent whiteboard (click-through) | options: Pro | P4 | planned |
| | Single instance and CLI forwarding, `--block` | `--block`: Pro | P4 | planned |
| | Every CLI command of [02-command-line.md](reverse-engineering/02-command-line.md) | bold ones: Pro | P1 (parse), P4 | parsing done (`sp-cli`); execution P4 |
| | Run on startup (incl. elevated), process priority | | P4 | planned |
| | Hide windows while a file dialog is open | Pro | P4 | planned |
| | Theme color (follow system), interface font, language | follow system: Pro | P4 | planned |
| **Settings** | Preferences window (all tabs), Restore Defaults, open/switch config file | | P4 | planned |
| | `config.ini` compatible read/write, Advanced Configs | | P1 | core done (`sp-settings`; real file round-trips byte for byte) |
| | Naming rules (date/time, window title, environment variables) | | P1 | core done (`pattern::expand`, oracle-verified) |
| | Custom snip dialog, size/region presets | names/separators: Pro | P2 | planned |
| | Import of an existing Snipaste profile (config, history, groups) | | P5 | planned |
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
