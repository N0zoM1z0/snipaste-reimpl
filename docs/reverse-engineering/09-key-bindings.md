# 09 — Key Bindings

The reference shows its in-app keys in a "Key Bindings" dialog (a table with
"Common", "Snip only" and "Paste only" sections and a Copy button). The
key texts are encrypted in the executable; the table below combines the
documented keys (help pages, changelog). Rows marked † still need the key
text from the dialog itself (P2: decode the encrypted literals or copy the
dialog's table through the oracle).

## Global hotkeys (configurable)

| Action | Default |
| --- | --- |
| Snip | F1 |
| Snip and copy | Ctrl+F1 |
| Paste | F3 |
| Hide / show all images | Shift+F3 |
| Disable / enable global hotkeys | † (stays registered while hotkeys are disabled) |
| Snip and pin; snip, copy and pin; snip with shadow; snip and copy the full screen; snip the active window / active screen; snip and copy the same area as last time; delayed snip; custom snip | none |
| Paste as image; paste as plain text; pick color; scan QR code / barcode; OCR and copy | none |
| Switch to another group; switch to the previous group; empty the current group | none |
| Toggle mouse click-through (window under the cursor) | none (deliberately unassigned) |
| Whiteboard; transparent whiteboard | none |
| Disable/enable hot corners; clear snip history; show tray menu; open Notepad; custom commands ("Edit command") | none |

Rules: simple keys (single letters, digits, punctuation, arrows, Esc,
Enter, Shift+letter …) are refused unless `Hotkey2/allow_simple_hotkeys`;
a key already registered by another program is reported; Win-key
combinations reserved by Windows cannot be used.

## Common (snipping and image windows)

| Keys | Action |
| --- | --- |
| Ctrl+C, Ctrl+Insert | copy the image |
| Ctrl+S / Ctrl+Shift+S | save / quick save |
| Ctrl+P | print |
| Ctrl+Z / † | undo / redo |
| Space | show/hide the toolbar |
| Wheel, `1`/`2`, `[`/`]` | pen width while editing |
| Ctrl+1/2/3… | select annotation tool |
| T, B, E | text, pencil, eraser |
| Tab | rectangle ↔ ellipse, line ↔ arrow while editing |
| Alt | magnifier |
| C / Shift (with magnifier) | copy color / switch color format |
| Ctrl+Shift+C / Ctrl+Shift+V | copy / paste an annotation |
| Arrows | move the selected annotation, else the area / window (1 px) |
| Right click | finish the current shape / deselect |

## Snip only

| Keys | Action |
| --- | --- |
| Esc | abort (or end text editing) |
| Enter, double click | copy and quit (configurable) |
| Ctrl+T, middle click | pin |
| Ctrl+Alt+C | copy image as file |
| `,` / `.` | previous / next history record |
| R / Shift+R | previous / next history area |
| Ctrl+A | active screen, then all screens |
| W/A/S/D | move the cursor by 1 px (exchangeable with arrows) |
| Ctrl+arrows / Shift+arrows | enlarge / shrink the area by 1 px |
| Left button + W/A/S/D | adjust the area by 1 px |
| Shift (drag) | square / axis-constrained move |
| Ctrl (drag) | resize from the centre |
| Space (drag) | move the area while resizing |
| Tab, wheel | window ↔ element detection; parent/child element |
| `` ` ``, `!` | show/hide the captured cursor |
| F5 (hold) | refresh the screenshot (keep refreshing) |
| V | copy the size of the area |
| Alt (tap) | show/hide the auxiliary lines |
| Alt+C | pick the screen color into the pen |
| † | selection thumbnail; toggle grayscale; toggle inversion |

## Paste only

| Keys | Action |
| --- | --- |
| Esc, double click / Ctrl+W | close (recoverable) |
| Shift+Esc | destroy |
| Middle click | reset size and opacity |
| Shift+double click | thumbnail mode |
| Wheel, `+`/`-` | zoom |
| Ctrl+wheel, Ctrl+`+`/`-` | opacity |
| `1` / `2` | rotate left / right |
| `3` / `4` | flip horizontally / vertically |
| `6` | invert colors |
| Ctrl+V | replace with the clipboard content |
| Ctrl+Shift+C | copy the plain text of a text image |
| Ctrl+Shift+P | Preferences |
| Ctrl+A | select all visible image windows |
| Left button + W/A/S/D, arrows | move the window by 1 px |
| Menu key, right click | context menu |
