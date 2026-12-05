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
- **Custom snip dialog** (`snip --custom`, hotkey `custom_snip`): check
  boxes "Top left" (x × y, −50000…50000), "Size" (w × h, 1…50000, with a
  "Preset" menu) and "Delay" (0.0–60.0 s); OK needs one checked. Top left +
  size snip that area, size alone is centred on the cursor, then the delay.
  The fields are remembered in `Snip/custom_snip_args`
  (`false, @Point(0 0), true, @Size(100 100), false, 2, 2`: the three
  check boxes and values, then the group that had focus). The Preset menu
  lists `Snip/preset_regions` (QStringList, default `100 100, 500 500,
  640 480, 1024 768`; a line is `w h` or `x y w h`, then an optional name;
  `---` separates; duplicates and invalid lines are dropped; the older
  `Snip/preset_sizes` of `@Size` items is migrated), "Add to presets"
  (enabled with Size checked) and "Edit presets..." (one preset per line).
  Picking a preset only fills the fields. Clicking the size label while
  snipping opens the same dialog as "Adjust the snipping area" (no delay,
  size in the label's unit, top-left unchecked, placed under the
  selection).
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

Pinned down from the decompiled `WindowDetector`, `WindowDetector_win`,
`ThreadedWindowDetector` and `Snipper` code.

- **Modes.** Before a selection exists the region under the cursor is
  highlighted: whole windows or UI elements. Element mode is the start
  mode (`Snip/detect_ui_elements`, on); `Snip/detect_windows` switches
  detection off entirely. Tab toggles the mode. The wheel: in window mode
  wheel-down enters element mode (wheel-up does nothing); in element mode
  wheel-up grows to the enclosing level, up to the window, and wheel-down
  goes back. A level chosen with the wheel stays while the cursor moves
  inside it. Holding the left button pauses detection; a click selects the
  highlight. The region under the cursor is shown when the window appears,
  before any mouse movement.
- **Windows** are snapshotted once per snip (`EnumWindows`, z-order):
  visible, not minimized, on the current virtual desktop, not
  `WS_EX_TRANSPARENT`, not disabled, not cloaked; programs in
  `Snip/exclude_from_detection` are left out. The rectangle is the DWM
  extended frame, inset by the visible border on Windows 11 when not
  maximized. Maximized windows and windows on one monitor are clipped to
  that monitor's work area; the taskbar is kept as is; the desktop
  background counts as the work area of the monitor under the cursor.
  Each window's visible child windows are recorded too, clipped, without
  duplicates, smallest first, plus the rest of a pane beside a full-width
  or full-height child.
- **Elements** are not snapshotted: each query does a live Microsoft
  Active Accessibility walk on a worker thread (no UI Automation). From
  `AccessibleObjectFromWindow(hwnd, OBJID_WINDOW)` — so title bar, menu
  bar and client area are levels — it follows `accHitTest` to the deepest
  object at the point, each level's `accLocation` clipped to the window.
  Invisible objects end the descent; a walk stops after 100 ms or 60
  levels; hung windows are not asked (60 ms `WM_NULL` probe). A child
  window inside the found element wins over it. A walk taking over 500 ms
  restarts the worker and adds the program to `Snip/crashes`; programs
  there are detected by their child windows only.
- **Timing.** The cursor is polled every 66 ms, one query in flight (at
  most three queued). In element mode two re-checks follow 66 ms apart once
  the cursor stops; a re-check may refine the highlight but never make it
  larger (lazily built accessibility trees answer better the second time).
- **Border** (`MaskItem::paint` `0x1401EF840` → `0x14025F870`): the region
  (detected or selected) gets a solid frame entirely outside it — the
  rectangle grown by the width minus the rectangle, filled without
  antialiasing in the theme color; width 2 by default (`Snip/border_width`),
  rounded with the corner radius when one is set. Outside the frame the
  mask color darkens the screen.
- **Save As** shows the file dialog over the snipping window, which stays
  (`Disable masking when File Dialog is shown` hides only the mask); a
  cancelled dialog returns to the snip.
- **Animation** (`Snip/animated_region_transition`): the drawn highlight
  moves to a new region in 88 ms with an out-circ curve, starting from
  where it is drawn (also mid-flight); the logical region changes at once.

snipaste-reimpl follows this (`sp_snip::Snipper` element chain, re-checks
and transitions; `sp_win::screen::snapshot_regions`, `sp_win::msaa`). It
asks on cursor movement instead of polling, with the same one-in-flight
rule.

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
