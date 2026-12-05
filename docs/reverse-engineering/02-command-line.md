# 02 — Command Line

Sources: the embedded "Command Line Options" page, the changelog, the
reference's log of forwarded commands, and `sp-oracle` runs
(`snip --full -o <file>`, `snip --full -o clipboard`, `exit`).

## Invocation and forwarding

```text
Snipaste.exe [--config=PATH] [COMMAND [OPTIONS]] [--block [SECONDS]]
```

- The first instance becomes the primary. A later invocation of the *same
  executable* connects to it and forwards its whole argument vector; the
  primary logs `Second instance: <n>` and `Parsing command arguments [<n>]:
  (<argv0>, <args>…)` and handles it as if typed locally. The secondary exits
  with code 0 once the message is delivered (~1.6 s observed; with
  `--block` it waits for the command to finish or for SECONDS).
- Instance identity: a SHA-256 hash over the application name,
  organization, domain and the *resolved* path of the executable (symlinks
  and `\\?\` prefixes stripped through the final path of the file); version
  and raw path are excluded. Two copies in different folders are therefore
  independent; a symlink to the same executable is the same instance.
- Only `--config=PATH` works without a running instance (`*` in the manual):
  it selects the settings file the new primary imports.
- Unknown commands: "Invalid command line options." message.

snipaste-reimpl keeps the grammar. Its instance channel is a named pipe
(unix socket elsewhere) named from the resolved executable path; `--block`
is answered when the command's work is complete.

## Snip

| Command | Meaning |
| --- | --- |
| `snip` | start snipping |
| `snip --area X Y W H` | start with this selection |
| `snip --size W H [--keep_aspect_ratio]` | selection of this size centred on the cursor; optionally locks the ratio |
| `snip --full` | selection = all screens |
| `snip --last` | selection = last successful snip |
| `snip --active-window` | selection = active window |
| `snip --active-screen` | selection = screen of the active window |
| `snip --custom` | open the Custom Snip dialog (position, size, delay, presets) |

Modifiers: `--delay SECONDS` (fractional), `--shadow` / `--no-shadow` (apply
to this snip only), `--hold` (keep the snipping window for annotation until
the user confirms, then perform the outputs), `-o` / `--output OUTPUTS`.

### Outputs

`OUTPUTS` is one destination or several joined with `;`. Whatever the written
order, they run in this order:

```text
FILE_NAME → file-dialog → printer → quick-save → clipboard → pin → success → exec(COMMAND)
```

| Output | Effect |
| --- | --- |
| `FILE_NAME` | save to that path; file-name variables apply; quote paths with spaces |
| `file-dialog` | show the save dialog |
| `printer` | print |
| `quick-save` | save into the Quick Save folder |
| `clipboard` | copy |
| `ocr_clipboard` | recognise text and copy it |
| `pin` | pin as an image window |
| `success` | no destination, but count as a successful snip (history, auto save) |
| `exec(COMMAND)` | run COMMAND afterwards (environment variables expanded) |
| `no-auto-save` | flag: skip Auto Save for this snip |
| `silent` | flag: no notifications |

Observed in the primary's log: a snip request carries a destination bit set
(`dest: 4` for clipboard, `dest: 128` for file names, `0` for an interactive
snip); with `-o`, the snip is taken without showing the snipping window
(`--full -o FILE` saved 2240×1400 at once) unless `--hold` is given.

Saved screenshots are PNG by extension, with the screen DPI in `pHYs`, and
`tEXt` chunks `Software=Snipaste` and `User Comment=Screenshot`
(`Misc/software_metadata`); the alpha channel is dropped when fully opaque
(`Output/auto_alpha_channel_removal`). The clipboard receives `CF_DIB`,
`CF_DIBV5` (and the synthesized `CF_BITMAP`), no `PNG` format.

## Paste

| Command | Meaning |
| --- | --- |
| `paste` / `paste --clipboard` | pin the clipboard content |
| `paste --plain TEXT` | pin TEXT rendered as plain text |
| `paste --html TEXT` | pin TEXT rendered as HTML |
| `paste --files F1 F2 …` | pin image files; `--files DIR1/ F1 F2 DIR2/ F3` resolves relative names against the preceding folder (folders end with `/` or `\`) |
| `… --pos X Y` | top-left corner of the new image window |

## Other commands

| Command | Meaning |
| --- | --- |
| `toggle-images`, `show-images`, `hide-images` | show/hide all image windows |
| `create-group [NAME]` | create an image group (prompt without NAME) |
| `switch-groups` | show the group switcher |
| `switch-group [NAME]` | switch to the first group named NAME, or to the next group |
| `switch-group-prev` | switch to the previously active group |
| `empty-group` | close every image of the current group |
| `show-group-manager` | open the Image Group Manager |
| `no-click-through`, `toggle-click-through` | click-through of image windows |
| `show-tray-menu` | tray menu under the cursor |
| `whiteboard [--color COLOR] [--active-screen]` | frozen-screen whiteboard (Esc-to-quit disabled, toolbar hidden until Space; double Esc quits) |
| `transparent-whiteboard` | whiteboard over the live, transparent desktop |
| `external COMMAND` | run a program (environment variables expanded) |
| `pick-color` | pick a screen pixel and copy its value |
| `barcode-scan` | scan a QR/barcode on screen, copy the result (clipboard cleared on failure) |
| `barcode-decode FILE` | the same for an image file |
| `paste-as-image` | convert the clipboard (e.g. text) to an image and send Ctrl+V |
| `paste-as-plain-text` | convert clipboard HTML to plain text and send Ctrl+V |
| `disable-hotkeys`, `enable-hotkeys`, `toggle-hotkeys` | global hotkeys |
| `disable-hot-corners`, `enable-hot-corners`, `toggle-hot-corners` | hot corners |
| `clear-snip-history` | delete the snip records |
| `open-preferences`, `docs` | Preferences / Help |
| `exit` | quit (observed: `Quit (source: 5)`, normal exit) |
| `show-purchase-dialog` | licensing UI; accepted and ignored by snipaste-reimpl |

Every command can also be bound to a global hotkey ("Edit command" in the
hotkey preferences; custom commands may carry a program blacklist).

## Legacy 1.x options

The 1.x grammar (`--snip-full`, `--output`, `--paste-files`, `--at`,
`--switch-to`, `--snip-whiteboard`, `--no-click-through`) was rewritten in
1.16; 2.x documents only the grammar above. snipaste-reimpl accepts the 2.x
grammar only.
