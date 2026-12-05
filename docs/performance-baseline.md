# Performance Baseline

Reference: Snipaste 2.11.2 (x64, Qt 6.2.4) on the development machine
(Windows 11, single monitor; 20 logical cores). Our numbers are added per
phase as the matching feature lands.

## Idle footprint

`scripts/proc-stats.sh Snipaste` on a long-running instance (started
2026-11-27, measured 2026-12-05, 8.9 s CPU in eight days):

| | Reference | Target |
| --- | ---: | ---: |
| Private bytes | 67.5 MB | < 8 MB |
| Working set | 0–7 MB (trimmed, see below) | < 8 MB without trimming |
| Peak working set | 131.4 MB | < 60 MB at 2560×1440 |
| Threads | 10–12 | ≤ 3 idle |
| Handles | ~700 | < 200 |
| Loaded modules | 173 | < 40 |

The reference keeps its working set small only by trimming it on purpose
(`Misc/squeeze_memory`, empty-working-set after use); the private commit
stays at ~67 MB. To still respond quickly after trimming it re-reads its 28
DLLs from disk every 15–30 minutes (`Misc/preload_dlls_*`, logged as
"Preloaded 28 files: N ms", median 31 ms, p99 1.4 s over 10 905 runs). Our
design has nothing to preload: one executable, no plugins.

## Snip latency

The reference logs the time from a snip request (hotkey or CLI) to a ready
snipping window ("Snipper: ready [N ms]"). `tools/re/log_stats.py` over the
logs of the development machine (2026-03-15 … 2026-12-05):

| | Reference |
| --- | ---: |
| Samples | 2 073 snips |
| p50 | 76 ms |
| p90 | 113 ms |
| p99 | 206 ms |
| min / max | 38 ms / 5.6 s |

Screens in those samples: always one; 1920×1080 at 120 DPI (62 %),
2560×1440 at 144 DPI (28 %), 2240×1400 at 168 DPI (10 %). Destinations: copy
to clipboard 85 %, aborted 12 %, file dialog 1.4 %, pin 1 %.

The steps visible in the log for a typical snip (2240×1400): request →
desktop geometry 0 ms → background captured +54 ms → focus set +27 ms →
window shown +3 ms → ready. After the snip, the history record is written
~200–500 ms later ("scene saved"), off the critical path.

Target: p50 < 25 ms, p99 < 50 ms at 2560×1440, measured the same way
(request → first frame of the snipping window presented).

## History records

`history/snip/*.sp1` hold the whole screen as PNG plus the snip state: 0.2–1.8 MB
per record at 2240×1400 (20 records ≈ 10.6 MB). Encoding cost is measured in
P1 (`sp-formats`); target: never on the UI thread, ≤ 50 % of the reference's
encode time for the same image.

## Effects

The reference renders Gaussian blur with two OpenGL 4.3 compute passes
(per-pixel cost proportional to the radius) and mosaic with a fragment
shader; both fall back to the CPU when OpenGL is unusable
(`General/gpu_acceleration`). Targets for our CPU path (single core,
2560×1440 region): blur at any radius < 15 ms, mosaic < 5 ms. Measured in P1.

### sp-image, first measurements (P1)

`cargo run --release -p sp-image --example bench`, 2560×1440 synthetic
screen, one thread, best of 5, x86-64-v2 build. Measured while other jobs
kept the machine at load ≈ 11–15 on 20 cores, so these are upper bounds;
to be re-measured on an idle machine.

| Operation | Time |
| --- | ---: |
| Blur, full image, radius 10 / 30 / 100 | 50 / 21 / 17 ms |
| Blur, 400×300 region, radius 30 | 1.0 ms |
| Mosaic, full image, tile 8 / 20 | 8.6 / 7.1 ms |
| Box shadow 1280×720, spread 20 | 7.5 ms |
| Resize to 50 % (area) / 150 % (bilinear) | 16 / 76 ms |
| PNG encode, fast (history) / zlib 6 (save) | 30 / 213 ms (1.37 / 0.54 MB) |

Blur at σ ≥ 4 runs on a 2×/4×/8× downsampled copy, so wide blurs are
cheaper than narrow ones. Next steps (P2, when the snipping window uses
them): split rows/columns over 2–4 threads for full-screen operations and
render zoomed image windows only for their visible part.

### Snip start-up, first measurement (P2)

`snipaste-reimpl.exe --bench-capture 20` on the development machine
(2240×1400 at 168 DPI, load ≈ 6), capturing into memory only:

| Stage | p50 / p90 |
| --- | ---: |
| Capture with BitBlt | 37 / 49 ms |
| Monitors, window snapshot, cursor | 1.0 / 1.6 ms |
| Prepare (shown + masked copies) | 3.4 / 5.2 ms |
| First frame composed | 8.0 / 12.2 ms |
| **Total to first frame** | **49 / 66 ms** (reference: 76 / 113 ms, p99 206 ms) |
| DXGI duplication, created per snip | 114 / 185 ms |
| DXGI duplication, kept alive | 10 / 17 ms |

BitBlt is the default: a kept-alive duplication would make the total
≈ 23 ms but holds a D3D11 device and a CPU-readable copy of the screen while
idle. It is available as `Snip/fast_capture=true` (single monitor; falls
back to BitBlt). Showing and painting the window adds a few milliseconds
(`--selftest-snip` opens a session in ~33 ms on a hidden desktop, where
painting is not throttled by DWM).

## Image windows

Rendering an image window's bitmap (shadow, content, border) at 100 %
zoom, `sp-pin` `frame_timing` (release, Linux, one core):

| Size | Before | After |
|---|---|---|
| 640×480 | 4.2 ms | 0.46 ms |
| 1920×1080 | 33.4 ms | 3.4 ms |

The image is used in place when nothing changes it (no copy), 100 % zoom
skips resampling, transparent backgrounds are copied rather than blended,
and the shadow is cached per size and color. Animated windows redraw at
their frame rate with this cost.

Text: the GDI shaper keeps the last 128 short strings it rasterized, so
the snipping window's key tips and labels cost nothing after the first
snip (first frame p50 12 ms with or without the tips panel; uncached the
panel added 6–8 ms).
