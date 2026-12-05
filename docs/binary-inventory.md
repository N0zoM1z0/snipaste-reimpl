# Reference Binary Inventory

All observations are pinned to **Snipaste 2.11.2** for Windows desktop
(portable build, `FileVersion 2.11.2`, release date 2025-12-15), installed under
`D:\Tools\Snipaste`. No vendor binary or data file is stored in this
repository. `tools/re/inventory.py` regenerates the full table
(`re-cache/inventory.md`).

## Main executable

| File | Kind | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| `Snipaste.exe` | PE32+ x64, MSVC 14.44, Qt 6.2.4, not packed | 6,833,152 | `b72106bda2804440687f92c19d836a391bcb616a4359d75e17d978d51a277de0` |

Sections: `.text` 4.0 MB, `.rdata` 2.1 MB (Qt resources, embedded Markdown
documentation, GLSL shaders, license texts), `.rsrc` icons and version info.
MSVC RTTI type names are intact (430 classes, `re-cache/survey/rtti-classes.txt`),
which makes the module structure readable; see
[reverse-engineering/01-reference-architecture.md](reverse-engineering/01-reference-architecture.md).
Some literals are encrypted at compile time (ADVobfuscator), e.g. the magic
strings of the history files.

IDA 9.3 auto-analysis: 29 937 functions (952 recognised library functions,
1 391 thunks), 16 130 strings, 886 vftables, 3 926 imports.

## Runtime libraries shipped next to it

| File | Version | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| `Qt6Core.dll` | 6.2.4 | 5,436,928 | `52b3c90045952d689732e432ea6586c1b6b4a713a9ac09e2975afe71d5c86cb2` |
| `Qt6Gui.dll` | 6.2.4 | 7,112,704 | `89ee68586d7343a7c41ff31085c55055b6cb5e0537778fda94ffa0a567fdd983` |
| `Qt6Widgets.dll` | 6.2.4 | 5,860,352 | `2003a241719fa41e17ba951811f5226607f06ce617b2e1207ab493bce072ec87` |
| `Qt6OpenGL.dll` | 6.2.4 | 1,925,632 | `743955c63526720a2463503ae23b192a64c4485b7bc02b831257c59603e95d61` |
| `Qt6Network.dll` | 6.2.4 | 1,420,288 | `e212fa9bbf89653eb2c8e3b7695a6773e450ea8e8e645331e37b3fd440e7b89b` |
| `Qt6Svg.dll`, `Qt6Xml.dll`, `Qt6PrintSupport.dll`, `Qt6Concurrent.dll`, `Qt6Core5Compat.dll` | 6.2.4 | — | — |
| `quazip.dll` | QuaZIP (Qt 6 build) | 204,288 | `f182b5d075cfdcad90b75df22f0ec1acd2d174b27e88b584de75327ea0f761aa` |
| `hoedown.dll` | hoedown (Markdown → HTML for the help window) | 186,880 | `2b242b679d9dbfa9913446512f10f0e71a813e9b349202dbedb40d989788d486` |
| `libcrypto-3-x64.dll`, `libssl-3-x64.dll` | OpenSSL 3.4.1 (Qt TLS backend) | — | — |
| `D3Dcompiler_47.dll` | 10.0.22000.653 | 4,575,232 | `baf188105c5d5ebca2b3d3f3cff3449e05eedd5c2fd4540020056fb4e66a475c` |
| `msvcp140*.dll`, `vcruntime140*.dll`, `ucrtbase.dll`, `api-ms-win-*.dll` | MSVC 14.44 runtime | — | — |

Qt plugins: `platforms/qwindows`, `styles/qwindowsvistastyle`,
`imageformats/{qapng,qgif,qicns,qico,qjpeg,qsvg,qtga,qtiff,qwbmp,qwebp}`,
`iconengines/qsvgicon`, `tls/{qopenssl,qschannel,qcertonly}backend`,
`networkinformation/qnetworklistmanager`.

`Qt5*.dll`, `libcrypto-1_1`, `libssl-1_1`, `msvcr120.dll`, `audio/*` and
`printsupport/windowsprintersupport.dll` are 2019 leftovers of an older
Snipaste 1.x install in the same folder; `Snipaste.exe` does not import them.

Data: `lang/*.qm` (23 Snipaste catalogs + Qt catalogs), `sound/snip.wav`
(capture sound), `sound/bubble.wav` (OCR / notification sound).

## Imports of interest (`Snipaste.exe`)

| DLL | Functions | Used for |
| --- | --- | --- |
| `USER32` | `RegisterHotKey`, `SetWindowsHookExW`, `SendInput`, `EnumWindows`/`EnumChildWindows`, `GetCursorInfo`/`GetIconInfo`/`DrawIconEx`, `QueryDisplayConfig`/`DisplayConfigGetDeviceInfo`, clipboard, `OpenInputDesktop` | hotkeys, keyboard hook while snipping, window detection, cursor capture, HDR white level, simulated paste |
| `GDI32` | `BitBlt`, `CreateDIBSection`, `GetDIBits` | screen capture |
| `dwmapi` | `DwmGetWindowAttribute`, `DwmSetWindowAttribute`, `DwmEnableBlurBehindWindow`, `DwmGetColorizationColor` | real window bounds, cloaked windows, theme color |
| `OLEACC` | `AccessibleObjectFromWindow` | UI-element detection (MSAA; UIA through COM) |
| `d3d11` | `D3D11CreateDevice` | HDR capture path |
| `WINMM` | `PlaySoundW` | sound effects |
| `WTSAPI32` | `WTSRegisterSessionNotification` | lock / remote session changes |
| `NETAPI32` | `NetWkstaGetInfo` | licensing device code (not reimplemented) |
| `ADVAPI32` | registry, token privileges | startup, elevation checks |
| WinRT (via `combase`) | `Windows.Media.Ocr.OcrEngine`, `Windows.Graphics.Imaging.BitmapDecoder`, `DataTransferManager`, `StorageFile` | Windows OCR, share panel |

## Statically linked third-party components

Named by the about box (`re-cache` holds the license texts):

| Component | Role in the reference | Our replacement |
| --- | --- | --- |
| Qt 6.2.4 (Widgets, Gui, OpenGL, Network, Svg, Xml, PrintSupport, Concurrent) | everything UI | native shells + `sp-*` cores |
| itay-grudev/SingleApplication | single instance + argument forwarding (shared memory + local socket) | named pipe / unix socket |
| LibQxt `QxtGlobalShortcut` | global hotkeys | `RegisterHotKey` / platform equivalents |
| zxing-cpp | QR / barcode decoding | Rust decoder (`rxing` or own) |
| paper.js (path fitting), SINTEF-9012/SimplifyUnreal (polyline simplification) | smooth pencil strokes | own implementation |
| KDE khtml `imagefilter.cpp` | blur / shadow filter | own separable filters |
| microsoft/Win2D (MIT code) | effect code | — |
| GEEKiDoS/bitblt-hdr | HDR screen capture | own HDR path |
| Ciantic/VirtualDesktopAccessor | virtual desktop COM interfaces | own (documented `IVirtualDesktopManager` + internal interfaces) |
| Skycoder42/QtApng, Chromium APNG decoder | APNG image windows | Rust `png` crate (APNG) |
| stbrumme/toojpeg | JPEG encoder | Rust encoder |
| hoedown | help Markdown | not needed (docs open in the browser) |
| QuaZIP | image group import/export (`.zip`) | Rust zip |
| muellan/clipp | command-line parsing | `sp-cli` |
| spdlog + fmt | log file `splog.txt` | small own logger |
| benlau/asyncfuture, QtWaitingSpinner | async helpers, spinner | — |
| pypt/fervor | auto-updater | not implemented |
| Crypto++ | license signature verification | not implemented |
| ADVobfuscator | compile-time string encryption | — |
| Chuyu-Team/YY-Thunks | Windows XP/7 API thunks | — |
| Google Breakpad-style minidumps (`%s\%s.dmp`, `crashes/`) | crash dumps | not implemented |
