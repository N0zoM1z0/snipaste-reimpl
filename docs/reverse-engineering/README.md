# Reverse-Engineering Workflow & Clean-Room Rules

The goal is behavioural compatibility, so most knowledge comes from the
reference's own documentation, its UI strings and observation; the
disassembly answers specific questions (record layouts, defaults, detection
rules). Everything runs headlessly from WSL2 against the Windows host.

## Tools

| Tool | Output (in `re-cache/`, gitignored) |
| --- | --- |
| [`scripts/re-dump.sh`](../../scripts/re-dump.sh) | runs the four tools below |
| [`tools/re/rcc_extract.py`](../../tools/re/rcc_extract.py) | Qt resource trees: finds every `qRegisterResourceData` call, recovers its arguments from the preceding RIP-relative `lea`s and walks the tree → `rcc/` (embedded Markdown docs in English and Chinese, GLSL shaders, icons) |
| [`tools/re/qm_dump.py`](../../tools/re/qm_dump.py) | Qt `.qm` catalogs → `qm/<lang>.tsv` (context = class, English source text, translation): the UI string inventory |
| [`tools/re/survey.py`](../../tools/re/survey.py) | `survey/`: `Group/key` settings literals, bare setting names, RTTI classes, imports, UTF-16BE strings |
| [`tools/re/inventory.py`](../../tools/re/inventory.py) | `inventory.md`: every shipped file with version and SHA-256 |
| [`tools/re/log_stats.py`](../../tools/re/log_stats.py) | latency and usage statistics from the reference's own log |
| [`scripts/ida-headless.sh`](../../scripts/ida-headless.sh) | IDA 9.3 `idat -A` at below-normal priority; database in `%TEMP%\snipaste-reimpl-re\` |
| [`tools/ida/inventory.py`](../../tools/ida/inventory.py) | `ida/inventory.json`: functions, strings with referencing functions, imports, vftables |
| [`tools/ida/decompile_all.py`](../../tools/ida/decompile_all.py) | `ida/decomp/`: Hex-Rays output of every non-library function + index |
| [`tools/ida/query.py`](../../tools/ida/query.py) | offline queries: `str`, `vft`, `fn`, `dec`, `grep` |
| [`scripts/proc-stats.sh`](../../scripts/proc-stats.sh) | read-only footprint of a running process |
| [`oracle/`](../../oracle) (`sp-oracle`) + [`scripts/oracle-run.sh`](../../scripts/oracle-run.sh) | private copy of the reference in its own window station, driven by a step script (`tools/oracle/*.txt`); reports in `build/oracle/` |
| [`scripts/check-inventory.sh`](../../scripts/check-inventory.sh) | gate check: every UI catalog context is mapped in the feature inventory |

```bash
./scripts/re-dump.sh
./scripts/ida-headless.sh /mnt/d/Tools/Snipaste/Snipaste.exe tools/ida/inventory.py "$(wslpath -w re-cache/ida/inventory.json)"
./scripts/ida-headless.sh "<%TEMP%>/snipaste-reimpl-re/Snipaste.exe.i64" tools/ida/decompile_all.py "$(wslpath -w re-cache/ida/decomp)"
python3 -I tools/ida/query.py str 'history record'
```

## Clean-room policy

- Raw decompiler output, extracted resources (docs, shaders, icons, sounds),
  string dumps and analyzer databases stay in the gitignored `re-cache/`.
- Committed notes describe interfaces, formats, measured behaviour and test
  vectors in our own words. Code is written from these notes, never
  transcribed from decompiler output.
- The reference's assets (icons, sounds, translations, documentation) are not
  copied into the repository; ours are drawn or written anew.
- User data (the user's `config.ini`, `history/`, `splog*.txt`) is read in
  place, read-only, and never committed.
- Licensing, activation, update checks and crash reporting are documented so
  we know what not to build; they are never reimplemented, patched or
  bypassed.
- The user's running Snipaste instance is never touched. Probes of the
  reference run a separate copy with its own `--config=` in its own window
  station and desktop, so they share neither windows, clipboard nor
  single-instance channel with it.

## Notes

1. [01-reference-architecture.md](01-reference-architecture.md) — modules, classes, threads, third-party code, mapping to our crates
2. [02-command-line.md](02-command-line.md) — command grammar, outputs, forwarding to the running instance
3. [03-settings.md](03-settings.md) — `config.ini` format, every key, value encodings
4. [04-data-formats.md](04-data-formats.md) — snip history, restore and group records
5. [05-pro-features.md](05-pro-features.md) — what the Pro license gates (all free here)
6. [06-snip.md](06-snip.md) — capture, detection, snipping window, outputs, history
7. [07-annotation.md](07-annotation.md) — annotation tools, parameters, editing, effects
8. [08-paste.md](08-paste.md) — image windows, clipboard conversion, groups
9. [09-key-bindings.md](09-key-bindings.md) — in-app keys, mouse actions, global hotkeys
