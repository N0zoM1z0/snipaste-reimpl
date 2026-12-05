# 05 — What the Pro License Gates

Snipaste 2.x is free for personal use; a Pro license (one-time purchase,
up to three devices, online or offline activation, or a Microsoft Store
in-app purchase) unlocks "more than 40" features and commercial use.
snipaste-reimpl is independent software: it implements every one of these
features as an ordinary feature and contains no license, activation, device
code or trial logic of any kind.

## Gating mechanism (for orientation only)

- A licensing component (`Licensing`, `Licensing_desktop`, `LicensingClient`,
  `Licensing_uwp`) verifies a signed license with Crypto++ and exposes one
  "is Pro" switch; the device code uses machine identifiers
  (`NetWkstaGetInfo`, `SQMClient\MachineId`). Not documented further.
- UI: Pro-only options carry a `PRO` badge; the key-binding list marks
  entries with `[PRO]`; the command-line manual marks commands in bold.
- Changelog entries for Pro features are tagged `[PRO]`.

## Gated features

Collected from the embedded changelog (`[PRO]` entries), the command-line
manual (bold commands), the key-binding list and the Advanced Configs page.
Each row is an ordinary feature in snipaste-reimpl.

| Area | Feature |
| --- | --- |
| **Snip** | Refresh screenshot while keeping annotations (F5; long press keeps refreshing) |
| | Snipping with a locked aspect ratio; remember the locked ratio from the last snip |
| | Rounded-corner screenshots (large radii allowed) |
| | Size unit (dp / px) for the snipping area |
| | Preset snipping sizes/regions with names and `---` separators; "Add to presets" |
| | Element-detection mode by mouse wheel even when auto element detection is off |
| | Configurable shortcut for the selection thumbnail |
| | Hide the snipping window / image windows while a file dialog is open |
| | `Snip/animated_region_transition` |
| **Annotation** | Number marking (start value, grouping, `+`/`-` adjustment) |
| | Magnify annotation |
| | Rounded rectangle; ellipse shape for highlight / mosaic / blur / eraser |
| | Rotation of rectangle/ellipse and most annotations; rotatable eraser |
| | Resize from center (Ctrl) and with fixed aspect ratio (Shift) |
| | More arrow styles; two-way and reverse arrows; "Toggle arrow" |
| | Dashed / dotted lines for line strip, arrow and pencil |
| | Text annotation: stroke color and width, background fill, custom background color |
| | Clone an annotation by Ctrl-drag; "Free select" (select any annotation type on hover) |
| | Disable re-edition for the eraser; re-edit of the rectangular eraser |
| | Customizable palette size (number of colors) |
| | "Use separate colors for different shapes" on by default |
| | Default annotation tool for snipping |
| **Output** | Copy / save with shadow (Ctrl + toolbar button), customizable shadow color and width |
| | Output with a border (color and width) |
| | Variables in auto-save / quick-save paths (date folders) |
| | "Copy image as file" (Ctrl+Alt+C) with names from the file-name pattern |
| | Native Windows "Share" button |
| | `Interface/hide_output_options`, `Misc/software_metadata` |
| **Image windows** | Color inversion (key 6), grayscale |
| | Custom zoom level; custom background color (kept for copy/save) |
| | Copy / save the unscaled image of a zoomed window |
| | Multi-selection (Ctrl+A selects all visible), bulk zoom / move / shadow / topmost and every image operation on the selection |
| | Export several selected image windows at once |
| | Annotate in thumbnail mode; toggle annotations from the context menu |
| | Hide other images for now / show hidden images |
| | Move to a specific virtual desktop, pin on all desktops (Windows 11 incl. 22H2, 23H2) |
| | Customizable actions for Esc and Shift+Esc |
| | Auto-download of a dragged web image (`Misc/auto_download_max_image_size_mb`) |
| **Recognition** | Text extraction (OCR) with Windows OCR, Tesseract or Baidu |
| | QR code / barcode scan (improved on dark backgrounds) |
| **Hotkeys & CLI** | Bind any command to a global hotkey; custom output commands with shortcuts |
| | Super snip with modifier customization, triggering a normal snip or "snip, copy and paste" |
| | Hot-corner program blacklist; enable/disable hot corners by hotkey |
| | Combined outputs `-o a;b;c` (fixed output order) and `exec(COMMAND)` chains |
| | `--hold`, `--block [SECONDS]`, `-o ocr_clipboard`, `-o no-auto-save`, `-o silent`, `--keep_aspect_ratio` |
| | `whiteboard --color/--active-screen`, `transparent-whiteboard` (with click-through), `external`, `pick-color`, `barcode-scan`, `barcode-decode FILE`, `paste-as-image`, `paste-as-plain-text`, `switch-group-prev`, `show-group-manager`, `disable/enable/toggle-hotkeys`, `disable/enable/toggle-hot-corners`, `clear-snip-history`, `open-preferences`, `docs`, `exit` |
| | Environment variables in `external` commands |
| **Appearance** | Follow the system theme color |
| **Licensing** | Commercial use (license terms only) |

## Not reimplemented

`UnlockProDialog`, `LicenseDialog`, `Licensing*`, offline activation
requests, device codes, the trial, the "Purchase PRO" entries and
`show-purchase-dialog` (accepted by our CLI and ignored).
