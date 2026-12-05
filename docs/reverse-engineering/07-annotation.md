# 07 — Annotation

The same editor works in the snipping window and on image windows (Space
shows/hides the toolbar). Sources: the toolbar strings (`PaintBar`,
`paintbar0/1`), the help pages, the changelog and the shader sources.

## Tools

| Tool | Parameters and behaviour |
| --- | --- |
| Rectangle / ellipse | Tab switches shape; outline or filled (filled rectangle / filled ellipse / "fill with stroke"); rounded rectangle with corner radius; rotation; Ctrl resizes from the centre, Shift keeps the aspect ratio; Shift+wheel scales the selected shape |
| Line strip / arrow | click points for a polyline, press-drag for a single line; Tab or "Toggle arrow" switches line/arrow; line start and end styles (arrow heads, hollow, two-way, reverse); pen styles solid / dashed / dotted |
| Pencil | freehand with smoothing ("Toggle smoothness": polyline simplification + curve fitting); dashed / dotted styles |
| Marker pen | translucent highlighter (alpha), freehand or rectangle / ellipse highlight |
| Mosaic / blur | brush or rectangle / ellipse fill; click the icon to toggle mosaic and Gaussian blur; independent levels for each, wheel adjusts the level in fill mode |
| Text | font family, size (dropdown and wheel), bold, italic, outlined text, stroke color and width, background fill and color, drop shadow when opaque; drag corners to scale, drag the dot handle to rotate, Shift straightens; middle click pastes while editing; Esc ends editing |
| Eraser | restores the original image under annotations; brush or rectangle / ellipse; rotatable; re-edit can be disabled |
| Number | numbered markers; start value, `+` / `-` adjust the next number, grouping of counters, styles |
| Magnify | a magnified callout of a source region |
| Text Recognition | OCR of the area (not an annotation) |

Common: colors from a palette (mspaint-like, size configurable; "Use
separate colors for different shapes"), a big color button for a custom
color with alpha (rainbow corner = pick from screen, Alt+C picks into the
pen), pen width by wheel, `1`/`2` or `[`/`]` (number of preset widths
configurable), Ctrl+1/2/3… selects tools, T = text, B = pencil, E = eraser.

## Editing

- Right click finishes the current shape; the newly created annotation can be
  auto-selected (`Annotate/auto_select_on_creation`).
- Hovering selects annotations of the active tool, or of any tool with
  "Free select"; selected annotations can be moved (drag, arrow keys;
  Shift constrains the axis), resized, rotated, deleted, cloned
  (Ctrl+drag), copied and pasted (Ctrl+Shift+C / Ctrl+Shift+V).
- Undo (Ctrl+Z) / redo cover creation, modification,
  movement and rotation; "Remove all edits" cannot be undone.
- Right click outside the area while annotating a snip marks the whole area.
- A new image window inherits the annotation settings of the snip.

## Effects (reference implementation, for visual parity)

- **Gaussian blur:** separable, two passes; per pixel a weighted average of
  the pixels within `radius` along the axis with weights
  `exp(-d² / (2σ²))`, `σ = clamp(radius / 2.2, 0.02, 100)`, normalised by
  the weight sum, edges clamped.
- **Mosaic:** for each output pixel, a tile-sized neighbourhood is averaged
  around a point jittered pseudo-randomly within the tile
  (`(rand2(uv, seed) − 0.5) · tile`), sampling a square of half-size
  `max(1, floor(tile · 0.375 − 0.5))`; this gives a pixelated look without
  hard tile grids.
- Both run on OpenGL when available, otherwise on the CPU; snipaste-reimpl
  uses CPU implementations with the same visual parameters (box-filter
  approximation of the Gaussian; block averages for the mosaic).
