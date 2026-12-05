# 03 — Settings (`config.ini`)

Sources: settings-key literals in the executable (`re-cache/survey/`),
Qt property names of the settings objects, the Preferences dialog's
widget and tab names, the "Advanced Configs" help page, and a real
`config.ini`. Default values are collected per key in P1 (`sp-settings`);
the reference resolves them at each use site (`value(key, default)`), with a
small override map in its `Settings` object.

## Location

- Default: `config.ini` next to `Snipaste.exe` (portable). The Microsoft
  Store build uses its package `LocalState` folder.
- `--config=PATH` (absolute or relative) selects another file at startup;
  Preferences → General → Configuration Storage can switch to another file
  at run time (its settings replace the current ones).
- Symbolic links to `config.ini` are followed. If the file is not writable the
  reference shows "No write permission on the config file!" and runs with
  defaults.
- Only values that differ from the defaults are written (since 1.15).
- History lives in `history/` next to the executable unless
  `General/history_dir` (environment variables allowed, relative to the
  executable, must exist) says otherwise; temp files in `history/temp`.

## File format

Qt `QSettings` INI format:

- Keys without a group are written under `[General]`; a real group named
  `General` would be written `[%General]` (Qt escaping). Snipaste's own
  "general" options (`first_run`, `language`, `auto_backup`, `startup_fix`,
  `read_tips`, `last_save_folder`, …) are top-level keys, so they appear
  under `[General]`.
- Key and section names escape special characters as `%XX`; values
  containing `,`, `=`, `;`, `"`, leading/trailing spaces are double-quoted;
  backslash escapes `\\ \" \0 \a \b \f \n \r \t \v \xHH…` (hex escapes are
  greedy, so a following hex digit forces a `\` + digit split).
- A string list is written as its items joined by `, ` (each item quoted if
  needed); a single string that contains `, ` is written quoted
  (`snip="201326657, 201326657"`).
- Non-string values use `@Type(...)` forms: `@ByteArray(raw)`,
  `@Variant(raw)`, `@Rect(x y w h)`, `@Size(w h)`, `@Point(x y)`.
  `@Variant` holds a `QVariant` serialized with `QDataStream` **version Qt
  4.0** (no is-null byte): `quint32 typeId` followed by the value. Example:
  `tray_color=@Variant(\0\0\0\x43\x1\0\0\xff\xff\xff\xff\xff\xff\0\0)` is
  type 67 (`QColor`) then the color as `qint8 spec, quint16 alpha, red,
  green, blue, pad` (spec 1 = RGB, 16-bit channels).
- Booleans are `true`/`false`; numbers are plain text.

snipaste-reimpl reads and writes this format and preserves keys it does not
know, so the same file can be shared with the reference.

## Value encodings

| Kind | Encoding |
| --- | --- |
| Hotkey | string of comma-separated Qt key combinations: `modifiers \| key` with Shift `0x02000000`, Ctrl `0x04000000`, Alt `0x08000000`, Meta/Win `0x10000000`, keypad `0x20000000`, key codes of `Qt::Key` (`0x41` = A, `0x01000030` = F1). `201326657` = `0x0C000041` = Ctrl+Alt+A |
| Color | `@Variant` QColor (above) or `#RRGGBB` / `#AARRGGBB` strings |
| Font | `QFont::toString()` (family, point size, pixel size, style hint, weight, style, …) |
| Path | `/` or `\\` separators, environment variables (`%USERNAME%`), date variables in save folders |
| List | `, `-joined (program lists for detection exclusions, hot-corner blacklist, OCR languages) |

## Keys by section

Literal `Group/key` names found in the executable, plus top-level names and
names seen in a real file. "Adv." marks keys documented as Advanced Configs
(no UI).

| Section | Keys |
| --- | --- |
| top level (`[General]`) | `first_run`, `language`, `auto_backup`, `startup_fix`, `read_tips`, `last_save_folder`, `last_save_suffix`, `start_on_boot`, `as_admin`, `history_dir` (Adv.), `hide_tray_icon` (Adv.), `gpu_acceleration` (Adv.: 0 off, 1 on, 2 auto), `process_priority` (Adv.: 0–3), `high_process_priority` (obsolete) |
| `Snip` | `ask_for_confirm_on_esc`, `crashes` (Adv.), `exclude_from_detection` (Adv.), `anchors_threshold` (Adv.), `animated_region_transition` (Adv.), `corner_radius`, `never_capture_cursor`, `hidden_on_file_dialog`, `ignore_simulated_copy_command`, `ctrl_c_min_interval`, `clipboard_sound`, `quick_save_sound`, `sound_file`, `preset_sizes`, `preset_regions`, `custom_snip_args` |
| `Paste` | `max_window_size`, `max_text_line_width`, `text_font`, `text_color`, `text_backgroud_color` (sic), `text_margin`, `force_html_wrap` (Adv.), `magnetic_attach_threshold` (Adv.), `disable_frame_resize` (Adv.), `include_active_window_for_multiselection` (Adv.), `hidden_on_file_dialog`, `debug_html` |
| `Output` | `file_name_pattern`, `image_quality` (0–100, −1 = auto), `quick_save_path`, `auto_save_path`, `quick_save_notification`, `remember_image_extension`, `copy_as_file_trigger`, `copy_as_windows_bitmap_for_snip`, `copy_as_windows_bitmap_for_paste`, `shadow_color`, `shadow_width`, `border_color`, `border_width`, `commands`, `auto_alpha_channel_removal` (Adv.) |
| `Interface` | `tray_color`, `hide_tray_icon`, `auto_theme_color`, `font`, `palette`, `max_pens`, `separate_colors_for_shapes`, `free_select`, `reedit_eraser`, `color_values`, `color_space`, `uppercase_hex`, `copy_without_sharp`, `show_coordinate`, `magnifier_pixel_scale`, `show_magnifier_grid_lines`, `show_magnifier_tips`, `show_share_button`, `hide_output_options` (Adv.) |
| `Annotate` | `auto_select_on_creation` (Adv.), `instant_update_on_keyboard_modifier` |
| `Hotkey` | one entry per global action (e.g. `snip`), `enable` (all global hotkeys on/off; only the toggle hotkey stays registered when off), `all`, `super_snip`, `mod_key_for_super_snip` (ours names the group actions `switch_group`, `switch_group_prev`, `empty_group`; the reference's names for them are encrypted and not confirmed) |
| `Hotkey2` | `exchange_wasd_and_arrow_keys` (Adv.), `allow_simple_hotkeys` (Adv.) |
| `OCR` | `provider`, `win_lang`, `tesseract_executable`, `tesseract_options`, `baidu_api`, `baidu_api_key`, `baidu_secret_key`, `baidu_lang`, `play_sound`, `sound_file` (ours adds `provider=builtin` and `model_dir`; the Baidu keys are kept but unused) |
| `Misc` | `uppercase_hex_color` (Adv.), `auto_download_max_image_size_mb` (Adv., 20), `double_tap_interval` (Adv., 400 ms), `software_metadata` (Adv., true), `allowed_url_schemes`, `keep_responsive`, `squeeze_memory`, `preload_dlls_*`, `preload_buffer_size_kb`, `reload_config_interval_sec`, `save_config_interval_sec`, `reload_image_plugins_timer`, `dev_mode` |
| `Log` | `level`, `file` (Adv., `splog.txt`), `flush_interval` (Adv., 0), `rotate` (Adv., 1), `rotate_size_mb` (Adv., 2.0), `max_dumps`, `silent_crash` |
| `Update` | update checker and its proxy (`check_on_start`, `check_every`, `include_beta`, `proxy_*`, …) — not reimplemented; the keys are preserved |
| `Internal` | `history_dir`, `temp_dir`, `lang_dir`, `lastest_startup_fix` |

Further option names bound to Preferences widgets (group assigned in P1):
`abort_on_focus_out`, `activate_on_pasted`, `anchor_border_color`,
`appear_where_snipped`, `auto_cross_lines`, `auto_detect`, `auto_hide_all`,
`auto_magnifier_for_normal_snip`, `auto_magnifier_for_super_snip`,
`auto_save`, `border_width`, `capture_cursor`, `checker_board`,
`custom_background_color`, `default_background_mode`, `default_opacity`,
`default_shape`, `detect_ui_elements`, `detect_windows`,
`disable_auxiliary_lines`, `disable_high_dpi_scaling`,
`disable_mouse_scroll`, `do_not_paste_file_path`, `double_click_output`,
`drag_n_drop_no_replace`, `draw_outside_area`, `enable_hot_corner`,
`enable_tips`, `enhanced_tray_menu`, `enter_key_output`, `esc_action`,
`shift_esc_action`, `flash_after_switch`, `flash_on_pasted`,
`hdr_color_correction`, `hide_1x1`, `hot_corner_black_list`,
`hot_corner_size`, `hot_corner_timer_interval`, `hot_corner_trigger_delay`,
`ignore_text_format`, `key_for_opacity`, `key_for_zoom`,
`loop_history_areas`, `mask_color`, `max_areas`, `max_hidden`,
`max_records`, `middle_click_output`, `mnemonics_on_context_menu`,
`mod_for_selection_thumbnail`, `mouse_for_selection_thumbnail`,
`mouse_action_for_close`, `mouse_action_for_opacity`,
`mouse_action_for_reset`, `mouse_action_for_text_copy`,
`mouse_action_for_thumbnail`, `mouse_action_for_zoom`, `pin_over_desktops`,
`quit_after_double_click`, `quit_after_enter_key`,
`quit_after_middle_click`, `record_unsaved_screenshots`,
`reset_on_thumbnail`, `show_anchors`, `show_anchors_in_magnifier`,
`show_border_in_magnifier`, `show_mask_in_magnifier`, `show_shadow`,
`show_tips`, `smooth_scaling`, `text_to_image`, `theme_color`,
`thumbnail_width`, `thumbnail_height`, `translucent_when_flashing`,
`wheel_for_opacity`, `wheel_for_zoom`, `white_level`, `zoom_at_cursor`.

## Preferences layout

Tabs (widget names in the reference): General · Interface (general,
toolbar, magnifier) · Snip (behaviour, display, keys) · Output (file,
clipboard, keys) · Paste (behaviour, display, conversion, keys) · Hotkeys
(global, mouse) · OCR (Windows, Tesseract, Baidu, macOS) · Update · About.
Every page has "Restore Defaults"; hovering an option shows its explanation.

## File-name pattern variables

Observed through `sp-oracle` (`snip --full -o <pattern>`):

- `$…$` encloses a Qt date/time format, expanded with English names:
  `$yyyy-MM-dd_HH-mm-ss-zzz$` → `2026-12-05_09-35-46-608`,
  `$yy-M-d_H-m-s-z_MMMM_MMM_dddd_ddd_ap_AP$` →
  `26-12-5_9-35-49-68_December_Dec_Saturday_Sat_am_AM`; `t` gives the
  localized time-zone name.
- `%title%` is the title of the window that was active before snipping
  (empty when there is none); a variant limited to 50 characters exists
  (token spelling still to confirm with a real window title).
- Any other `%NAME%` is an environment variable (case-insensitive on
  Windows: `%OS%` → `Windows_NT`, `%COMPUTERNAME%`, `%USERNAME%`); unknown
  names expand to the empty string.
- The default name is `Snipaste_$yyyy-MM-dd_HH-mm-ss$` (e.g.
  `Snipaste_2026-12-05_09-34-27.png`).
- `Output/quick_save_path` and `Output/auto_save_path` are full path
  templates *including* the file name and extension
  (`<folder>/Snipaste_$yyyy-MM-dd_HH-mm-ss$.png`); a folder alone is rejected
  as "Invalid image file name". The default Quick Save folder is the user's
  Desktop.
- `-o FILE` paths are used as given: characters invalid in Windows file
  names make the save fail rather than being replaced.

## Keys of our own

Settings snipaste-reimpl adds where the reference's names are encrypted or
it has none (the reference ignores them):

| Key | Meaning |
| --- | --- |
| `Snip/size_unit` | size label unit: `px`, `dip`, `pt` |
| `Snip/aspect_ratio` | locked aspect ratio (`W:H` or a number), empty = unlocked |
| `Snip/super_snip_action` | command line run by a hot corner (default `snip`) |
| `Snip/default_tool` | tool picked up after selecting: `shape`, `line`, `pencil`, `marker`, `mosaic`, `text`, `eraser`, `number`, `magnifier` |
| `Snip/fast_capture` | keep a DXGI duplication for faster captures |
| `Hotkey/<action>` | the actions of `COMMAND_HOTKEYS` (`snip_and_pin`, `snip_full_screen`, `ocr`, `pick_color`, `whiteboard`, `toggle_hotkeys`, …) |
| `Commands/N_hotkey`, `N_command`, `N_blacklist` | custom commands 1–6: a hotkey runs a command line unless a listed program is in front |
| `OCR/provider=builtin`, `OCR/model_dir` | the built-in PP-OCR engine |

## Groups of the paste settings (decoded defaults tables)

The reference keeps the image-window toggles in a `Paste2` group:
`show_shadow` 1, `smooth_scaling` 1, `pin_over_desktops` 1, `auto_hide_all` 0,
`appear_where_snipped` 1, `ignore_text_format` 0, `flash_on_pasted` 1,
`flash_after_switch` 1, `do_not_paste_file_path` 1, `max_hidden` 1,
`default_opacity` 100, `default_background_mode` (1), `custom_background_color`
(`#ffffff`). `Paste` keeps, among others, `shadow_color` `#7f7f7f`,
`thumbnail_width`/`thumbnail_height` dpi(50), `reset_on_thumbnail` 1,
`drag_n_drop_no_replace` 0, `ask_for_confirm_on_bulk_close`/`_destroy` 1,
`text_margin` dpi(10), `max_text_line_width` dpi(600). Mouse options are in
`Hotkey2` (`mouse_for_selection_thumbnail` 1, `mod_for_selection_thumbnail`
0, `mouse_action_for_thumbnail` 48 = Shift + left double click). Our earlier
builds wrote some of these under `Paste/`; they are moved on start.
