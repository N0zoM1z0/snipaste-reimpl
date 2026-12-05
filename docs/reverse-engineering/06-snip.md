# 06 — Snipping

Sources: the embedded "Getting Started" page, the UI catalogs (`Snipper`,
`KeybindingModel`, `GlobalShortcutContainer`, Preferences), the changelog
and the reference's log. Key bindings are listed in
[09-key-bindings.md](09-key-bindings.md).

## Starting a snip

- Global hotkeys: Snip (default F1), Snip and copy (Ctrl+F1), and optional
  bindings for snip-and-pin, snip-copy-and-pin, snip with shadow, the full
  screen, the active window, the active screen, the last area, delayed and
  custom snip, whiteboard and transparent whiteboard.
- Tray icon left click; command line (`snip …`).
- **Hot corner / super snip:** moving the cursor into a screen corner
  (size, trigger delay, program blacklist, enable/disable by hotkey) starts a
  "super snip"; a modifier key can be required; it can trigger a normal snip
  or a bound action ("snip, copy and pin" …); the magnifier can show
  automatically for it.
- **Custom snip dialog:** top-left position, size (presets with names and
  `---` separators; "Add to presets"; "Edit presets…"), delay in seconds.
- While snipping, other global hotkeys are disabled except Paste.

## Capture

- The whole virtual desktop is captured when the snip starts (log: desktop
  rectangle, background size, every screen with name, DPI and device pixel
  ratio). Typical cost on the reference: ~55 ms for 2240×1400.
- The cursor is captured as a separate image with its position (shown or
  hidden with `` ` `` / `!` while snipping; option "Capture the cursor";
  "Never capture the cursor" skips the cost entirely).
- HDR monitors: optional color correction to SDR using the display's SDR
  white level.
- "Refresh screenshot" (F5, toolbar button; long press keeps refreshing)
  recaptures while keeping the selection and annotations.

## Window and element detection

- Before a selection exists, the area under the cursor is highlighted:
  top-level windows ("Auto detect windows") or UI elements — buttons,
  menus, web page regions ("Auto detect UI elements"; Tab toggles between
  the two; the mouse wheel enters element mode and walks parent/child
  elements). A click selects the highlighted area.
- Windows are taken in z-order with their visible frame (DWM bounds);
  transparent, cloaked and Snipaste's own snipping windows are skipped;
  Snipaste's image-window shadow and thumbnail frames are detectable.
- Element detection queries accessibility interfaces off the UI thread and
  avoids hung windows; programs listed in `Snip/crashes` use a safer
  algorithm, programs in `Snip/exclude_from_detection` are ignored.
- Optional animated transitions between detected regions
  (`Snip/animated_region_transition`).

## Selection

- Drag to select; Shift for a square; a single click without drag keeps
  the detected region. Right click re-decides the area (or aborts when there
  is none).
- Keyboard: arrows move the area, Ctrl+arrows enlarge, Shift+arrows shrink,
  holding the left button + W/A/S/D adjusts the edge under the cursor;
  W/A/S/D alone move the cursor by one pixel (with acceleration; can be
  exchanged with the arrows); Ctrl+A selects the active screen, again for all
  screens; R / Shift+R cycle through the last areas ("history areas",
  optional loop); Space while dragging moves the area; Ctrl resizes from the
  centre.
- Size/position label with an editable size (units px, dip, pt), lock
  aspect ratio (remembered), rounded corners with a corner radius,
  "Hide 1×1" indicator option, `V` copies the size.
- Anchors (handles) shown around the area unless it is larger than
  `Snip/anchors_threshold`; anchor border color; border width; mask color
  outside the area.

## Visual aids

- Magnifier near the cursor when useful, forced with Alt: pixel scale,
  optional grid lines, optional mask / border / anchors inside it, the
  pixel's color in the chosen formats (RGB, HEX, HSV, HSL, HSI, CMYK; colour
  space on macOS; upper-case hex; with or without `#`) and usage tips.
  `C` copies the color value; Shift cycles formats.
- Full-screen cross lines through the cursor (Alt toggles; optional at every
  start; can be disabled), screen coordinates display.
- Key-binding tips and red-dot usage tips (dismissable).

## Ending a snip

| Action | Default triggers |
| --- | --- |
| Copy | Ctrl+C, Ctrl+Insert, Enter, double click in the area, toolbar copy |
| Save to file | Ctrl+S, toolbar save (file dialog; remembers folder and extension) |
| Quick save | Ctrl+Shift+S, Shift+toolbar save (Quick Save folder, optional notification and sound) |
| Pin | Ctrl+T, middle click in the area, toolbar pin |
| Print | Ctrl+P |
| Copy as file | Ctrl+Alt+C (file named by the naming pattern) |
| Share | toolbar share button (Windows share panel; option) |
| OCR | toolbar "Text Recognition" |
| QR/barcode | toolbar button; result popup with "Copy text" / "Follow link" (Ctrl+click follows) |
| Abort | Esc (optionally confirmed), toolbar X, right click outside edit mode, activation of another program's window (option) |

- Enter, double click and middle click actions are configurable, each with
  "then quit snipping" options.
- Holding Ctrl while clicking copy / pin / save produces the image with a
  shadow; the toolbar's Output Options set shadow and border (color, width)
  for outputs.
- Auto Save stores every successful screenshot into a folder (path
  variables allowed); a sound can play on copy and on quick save.
- A successful snip is recorded in history; `,` / `.` while snipping replay
  previous records (with their annotations), up to "Max number of history
  records".

## Whiteboard modes

`whiteboard` freezes the screen (or fills it with a color, optionally only
the active screen) as a drawing surface: Esc-to-quit is disabled, double Esc
quits, the toolbar is hidden until Space. `transparent-whiteboard` draws
over the live desktop and can be made click-through.

## File dialogs

With "Disable masking / hide image windows when a file dialog is shown",
the snipping mask and image windows step aside while a save dialog is open
so tools like Listary can navigate it.
