# 08 — Paste and Image Windows

"Paste" turns the clipboard content into a topmost floating image window.
Sources: the "Getting Started" page, the `Paster`, `TrayMenu`, `Snipaste`,
group and Preferences strings, the changelog.

## What can be pasted

| Clipboard content | Result |
| --- | --- |
| Image | the image (alpha kept; DPI from the source respected) |
| Color: three 0–255 integers, three 0–1 floats, or `#hex` | a color card showing the color and its values |
| Plain text | text rendered to an image (font, text and background colors, margin, maximum line width); leading/trailing whitespace trimmed |
| HTML | rendered with its formatting (code editors' syntax colours); "Ignore format" / always treat as plain text; optional forced wrapping at the maximum width |
| Copied image file(s) | first paste shows the image, a second paste the file path; non-image files paste their path; "Never paste file paths" |
| Animated GIF / APNG | animated window: play/pause, previous/next frame, speed, loop |

Also: dropping onto a window (not while annotating) creates new windows
at its image's top-left — each further one dpi(20) lower right, the first
too when the original is kept — inheriting its opacity, background,
shadow and smoothing; the original is then closed (recoverable) unless
Shift is held or `Paste/drag_n_drop_no_replace`. The first kind found
wins: local files (images; other files as their path in text), image data
(with the first `http(s)` `<img src>` of the dropped HTML as its source),
web links (a text placeholder showing the address), HTML, text; ten or
more ask first. A source link is downloaded (20 s timeouts; refused when
`Content-Length` exceeds `Misc/auto_download_max_image_size_mb`, default
20, or the content subtype is not one of png, jpg, jpeg, bmp, tga, apng,
svg, ico, tiff, dds, webp, gif; `i.pximg.net` gets Pixiv's referer) and
replaces the placeholder when it is still shown and unmodified; failures
are only logged. Ctrl+V on an
image window replaces its content with the clipboard. `paste-as-image` and
`paste-as-plain-text` convert the clipboard and send Ctrl+V to the active
program.

A new window appears where the image was snipped (option) or centred on
the primary screen, or at `--pos X Y`; it can take keyboard focus, flash its
border (translucent while flashing) and be limited by "Max window size".
Pasting while a window flashes can hide all windows instead.

## Window operations

| Operation | Triggers |
| --- | --- |
| Move | drag; arrow keys; left button + W/A/S/D by pixel; magnetic attachment to screen and window edges (`Paste/magnetic_attach_threshold`) |
| Zoom | wheel or `+`/`-` (configurable modifier), at the cursor or top-left; preset zooms in the menu (incl. 33.3 %); custom zoom dialog (size or percent); drag the border (unless disabled) |
| Opacity | Ctrl+wheel, Ctrl+`+`/`-`; default opacity for new windows (10–100) |
| Rotate / flip | `1`/`2` rotate 90° left/right, `3`/`4` flip horizontally/vertically; menu "Image processing" |
| Color inversion / grayscale | key `6` / menu |
| Reset | middle click (100 % size and opacity; resetting twice restores the previous zoom); optionally also in thumbnail mode |
| Thumbnail mode | the window shrinks to a part of the image, whose pixels stay where they were: Shift+double click shows a `Paste/thumbnail_width` × `thumbnail_height` (dpi(50)) part around the cursor (the last thumbnail's size once there was one); a right-drag (`Hotkey2/mouse_for_selection_thumbnail` 1, modifier `Hotkey2/mod_for_selection_thumbnail`: 0 none, 1 Ctrl, 2 Shift, 3 Win, 4 Alt) over more than 100 px² selects the part (nested inside a thumbnail), a smaller one is a right click; middle click leaves it (`Paste/reset_on_thumbnail`) |
| Close / destroy | Esc or double click / Ctrl+W close (recoverable by pasting again, up to "Max recoverable closed images"); Shift+Esc destroys; Esc and Shift+Esc actions configurable |
| Click-through | global hotkey toggles the window under the cursor (or makes all clickable again) |
| Hide / show all | Shift+F3 (hotkey); "Hide other images for now" / "Show hidden images" |
| Shadow, smoothing, stay on top | menu toggles; defaults in Preferences |
| Background | `Paste2/default_background_mode`: 0 transparent, 1 pseudo transparent (default; black at alpha 1/255 under the image so transparent pixels can be clicked), 2 dark checkerboard (dpi(20) squares, (32,32,32) / (48,48,48)), 3 light checkerboard (white / (222,222,222)), 4 custom colour (`Paste2/custom_background_color`, `#aarrggbb`); grey / inverted with the window; only the custom colour is kept in copies and saved files; stored per window |
| Annotate | Space shows the toolbar; "Quit annotating"; show/hide annotations; annotate in thumbnail mode |
| Crop | menu "Crop" |
| Copy / save | Ctrl+C copy, Ctrl+S save, quick save, copy / save unscaled, copy annotation text, copy plain text / HTML / raw HTML of text images, copy path of the source file, view in folder, print |
| Color picker | Alt shows the magnifier, `C` copies the pixel color (window-local coordinates) |
| OCR | "Extract text and copy" |
| Preferences | Ctrl+Shift+P on any image window (useful with a hidden tray icon) |

Mouse actions (left/right/middle click, double click, wheel with modifiers)
for close, zoom, opacity, reset, thumbnail and text copy are configurable.

## Selection of several windows

Ctrl+click (and "Select all images", Ctrl+A) builds a multi-selection; every
image operation, zoom, move (with a common offset), shadow and topmost
toggles apply to all selected windows; "Export selected images to…" saves
them at once. Closing or destroying several windows asks for confirmation.

`Paste/include_active_window_for_multiselection` (default on) adds the
window that had focus to a new selection on the first Ctrl+click; the
confirmations are `Paste/ask_for_confirm_on_bulk_close` and
`Paste/ask_for_confirm_on_bulk_destroy` (default on). A selected window
glows in the theme colour.

## Crop (ours)

"Crop" in the window menu selects the whole image; the eight grips and the
inside drag the part to keep, dragging outside draws a new one; Enter or a
double click cuts the image (annotations move along, the kept part stays
where it is on screen), Esc or a right click cancels. The reference's
crop interaction is not reverse-engineered (its UI strings are encrypted).

## Groups

- Image windows belong to the current image group; groups are created
  (optionally activated), renamed, switched (next, previous, by name, from a
  list), emptied, closed and managed in the Group Manager (import / export
  `.zip`, remove empty groups). Switching can flash the windows of the new
  group.
- "Move to group", "New group…" from the window menu.
- The session (all groups) is backed up automatically ("Auto backup") and
  restored on the next start; off-screen windows after a display change stay
  where they are and can be brought back from the tray ("Restore off-screen
  images (n)").

## Virtual desktops (Windows 10/11)

Windows can be assigned to a specific virtual desktop or pinned to all
desktops ("Pin on all virtual desktops" default).

## Window frame (from `Paster::drawForeground`, 0x1402B13D0)

- No border line. The frame is a glow of width `dpiScaled(12)` on all
  sides (`dpiScaled(n) = round(n·s − 0.01)`, s = display scale): a cached
  nine-patch made from an opaque rectangle in a (3W+1)² square, blurred with
  Qt's exponential blur (radius W), its inside cleared, tinted with the
  colour's RGB (the tile keeps its alpha: ~93/255 next to the image at
  100 %, ~106 at 175 %, gone within about half of W).
- Colour: the theme colour while the window has focus, `Paste/shadow_color`
  (`#7f7f7f`, from the defaults table) otherwise and for click-through
  windows — the edge "changes colour" with focus.
- Theme colour: `Interface/theme_color`, default `#2080F0` (`.data`
  0x140618920); `Interface/auto_theme_color` takes the Windows accent colour.
- Flash on paste: a `dpiScaled(1)` ring on the image's outermost pixels in
  `#FF0000`, `#FFC90E`, `#55D555`, 250 ms each, once.
- Thumbnail: a `dpiScaled(2)` ring around it in four quadrants — `#4D90FE`
  (top left), `#FFC700` (top right), `#80C342` (bottom right), `#E94242`
  (bottom left) — with the window's opacity; a colour card uses its colour.
