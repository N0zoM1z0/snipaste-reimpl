# Usage

Releases: download `snipaste-reimpl-<version>-windows-x64.zip` from the
GitHub releases page (program + offline OCR models) and run the exe; no
installer. `scripts/package-release.sh` builds the same package.

## Build

```bash
cargo test --workspace                                              # core crates, any OS
cargo build --release --target x86_64-pc-windows-gnu -p sp-app      # target/x86_64-pc-windows-gnu/release/snipaste-reimpl.exe
```

Copy `snipaste-reimpl.exe` into a folder of its own and run it. It keeps
`config.ini` and `history/` next to the executable (portable), like the
reference; `--config=PATH` selects another settings file. Placed in a
Snipaste folder it reads and writes the same `config.ini`. Quit the
reference first: both want the same hotkeys.

## Keys

| | |
| --- | --- |
| F1 | snip (tray left click too) |
| Ctrl+F1 | snip and copy |
| F3 | paste the clipboard as an image window (brings back the last closed one first) |
| Shift+F3 | hide / show all image windows |

While snipping: click a highlighted window or drag an area; arrows move
it, Ctrl/Shift+arrows grow/shrink it, W/A/S/D move the cursor by a pixel,
Ctrl+A takes the screen (again: all screens), Tab switches window/element
detection, holding Alt shows the magnifier (C copies the color, Shift
changes its format) and a single Alt press toggles auxiliary lines through
the cursor and along the selection's edges (with a pixel grid in the
magnifier); a panel in a free corner lists the keys for the current state
(`Snip/show_tips`), Ctrl+1…9 or T/B/E pick tools, Ctrl+Z/Ctrl+Y undo/redo, Enter or
double click copies, Ctrl+S saves, Ctrl+Shift+S quick-saves, Ctrl+T or
middle click pins, `,` / `.` replay earlier snips, R reuses earlier areas,
F5 refreshes the screenshot, Esc or right click leaves.
Hovering a toolbar button, a property-bar control or a size-label button
shows a short English description with its key (ours; the reference has
none).

The size label above the selection takes a typed size (click the
numbers), switches units (px, dip, pt), locks the aspect ratio for
resizing and new selections, and turns rounded corners on (the wheel over
that button sets the radius).

Hot corners (Preferences, Hot corners): resting the cursor in a screen
corner runs the super-snip action (`snip` by default), optionally only with
a modifier held and never over listed programs. Every global action and
any command line can have a hotkey (Hotkeys and Commands tabs).

Image windows: wheel zooms at the cursor, Ctrl+wheel changes opacity,
1/2 rotate, 3/4 flip, 5 grayscale, 6 inverts, middle click resets (twice
restores the zoom), Shift+double click toggles the thumbnail, Esc or
double click closes (F3 brings it back), Shift+Esc destroys, Ctrl+C
copies, right click opens the menu. Space (or the menu's Annotate) shows
the annotation toolbar under the image: the snipping tools, undo/redo,
save, and ✓ to finish; annotations are drawn in image pixels and follow
zooming and rotation. Esc puts the tool down, a second Esc finishes.
Animated GIF, APNG and WebP files play; the window menu pauses them,
steps frames and sets the speed.
Dragging a window snaps its edges to the screen's and to other windows'
(`Paste/magnetic_attach_threshold`, Alt drags freely). Image files dropped
on a window replace its image (Shift: new windows). Ctrl+click selects
several windows (Ctrl+A all of them): keys, the wheel, the menu and
dragging act on all, Esc closes them together, and the menu exports them
to a folder. The menu also crops (drag the grips, Enter applies), sets
the background (checkerboards, any colour), hides the annotations or the
other windows for now, extracts text, copies the source file's path and
opens Preferences (also Ctrl+Shift+P).

Image groups: the tray menu's Images submenu lists the groups (click to
switch) and creates, renames, closes and cleans up groups; Manage groups
opens the Group Manager (reorder, import/export `.zip`). A window's menu
moves it to another group. Only the current group is on screen (and in
memory); the others are kept in the history folder. Hotkeys
`Hotkey/switch_group`, `switch_group_prev`, `empty_group` (unassigned)
and the CLI commands `create-group`, `switch-group(s)`,
`switch-group-prev`, `empty-group`, `show-group-manager` do the same.

## Command line

The reference's grammar (`docs/reverse-engineering/02-command-line.md`),
forwarded to the running instance:

```text
snipaste-reimpl snip --full -o "D:\shots\$yyyy-MM-dd_HH-mm-ss$.png"
snipaste-reimpl snip --active-window --shadow -o clipboard
snipaste-reimpl snip -o file-dialog;clipboard
snipaste-reimpl paste --files D:\pics\ a.png b.png --pos 100 100
snipaste-reimpl barcode-decode D:\qr.png
snipaste-reimpl whiteboard --color white
snipaste-reimpl exit
```

## Settings

Tray menu → Preferences for the common options; everything else is in
`config.ini` with the reference's keys (see
`docs/reverse-engineering/03-settings.md`). Additions of ours:
`Snip/fast_capture=true` keeps a DXGI duplication alive for ~23 ms snips
on one monitor (costs GPU and memory while idle).

## Text recognition (OCR)

The built-in engine runs PaddleOCR's PP-OCRv4 models (Chinese and
English, Apache-2.0) with pure-Rust inference: offline, no system OCR, no
external program. The models are not in the repository; fetch them into
an `ocr` folder next to the executable:

```text
scripts/fetch-ocr-models.sh <exe folder>/ocr          (bash; HF_ENDPOINT=https://hf-mirror.com for the mirror)
scripts\fetch-ocr-models.ps1 -Dest <exe folder>\ocr   (PowerShell)
```

`OCR/provider`: `builtin` (default; Windows OCR when the models are
missing), `win`, or `tesseract` (`OCR/tesseract_executable`,
`OCR/tesseract_options`). `OCR/model_dir` points elsewhere. The engine is
loaded on first use (~0.1 s) and released after three idle minutes.

## Diagnostics

`snipaste-reimpl.log` next to the executable records start-up, hotkey
registration (a tray notice appears when a hotkey is taken by another
program), every paste (what the clipboard held and what came of it, with
the clipboard's format names when nothing usable was found) and panics.
It is kept under 1 MB.

## Self-tests (no window on your desktop)

```text
snipaste-reimpl --selftest-snip <dir>    snipping window on a hidden desktop, Quick Save checked
snipaste-reimpl --selftest-pin           image windows on a hidden desktop (SP_SELFTEST_DIR=<dir> saves an annotated frame)
snipaste-reimpl --selftest-groups        image groups on a hidden desktop (SP_SELFTEST_DIR=<dir> saves the Group Manager)
snipaste-reimpl --selftest-elements      UI Automation element lookup on standard controls (hidden desktop)
snipaste-reimpl --selftest-html <samples> <out>       HTML samples pinned through `paste --html`
snipaste-reimpl --selftest-clipboard <samples> <out>  the paste hotkey with each HTML sample on a private clipboard (own window station)
snipaste-reimpl --selftest-ocr [models]  Windows OCR and the built-in engine on rendered text
snipaste-reimpl --selftest-prefs <png>   picture of the Preferences window
snipaste-reimpl --bench-capture [N]      timings of a snip start (captures into memory only)
```
