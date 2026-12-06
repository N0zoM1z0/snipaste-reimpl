#!/usr/bin/env bash
set -euo pipefail
# Builds the stripped Windows binary (profile `dist`) and packages it into
# dist/: the bare exe, a zip with the exe, the PP-OCRv4 models (fetched and
# checked by fetch-ocr-models.sh), license, changelog and notes, SHA256SUMS.
# Usage: scripts/package-release.sh [ocr-model-dir]
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT_DIR}"
V="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
OCR="${1:-dist/ocr-cache}"
[[ -f "${OCR}/ch_PP-OCRv4_rec_infer.onnx" ]] || scripts/fetch-ocr-models.sh "${OCR}"
nice -n 19 cargo build --profile dist --target x86_64-pc-windows-gnu -p sp-app
EXE=target/x86_64-pc-windows-gnu/dist/snipaste-reimpl.exe
mkdir -p dist
rm -f dist/snipaste-reimpl-*
cp "${EXE}" "dist/snipaste-reimpl-${V}-windows-x64.exe"
python3 - "${V}" "${EXE}" "${OCR}" <<'PY'
import os, sys, zipfile
v, exe, ocr = sys.argv[1:4]
root = f"snipaste-reimpl-{v}/"
readme = f"""snipaste-reimpl {v} for Windows 10/11 (x86-64)

Run snipaste-reimpl.exe (no installer). F1 snips, F3 pastes; the tray icon
has the menu, Preferences and "Import from Snipaste...". Settings live in
config.ini next to the program, in the same format as Snipaste's.

The ocr folder holds PaddleOCR's PP-OCRv4 models for the built-in offline
text recognition (keep it next to the program; without it Windows OCR is used).

Source, documentation and issues: https://github.com/N0zoM1z0/snipaste-reimpl
Not affiliated with or endorsed by the makers of Snipaste.
"""
third = """Third-party components

ocr/ch_PP-OCRv4_det_infer.onnx, ocr/ch_PP-OCRv4_rec_infer.onnx, ocr/ppocr_keys_v1.txt
  PaddleOCR PP-OCRv4 (https://github.com/PaddlePaddle/PaddleOCR)
  Licensed under the Apache License, Version 2.0
  (https://www.apache.org/licenses/LICENSE-2.0). ONNX conversions of the
  published inference models, unmodified.

snipaste-reimpl.exe is built from Rust crates under MIT and/or Apache-2.0
(and compatible) licenses; see Cargo.lock in the source repository for the
full list (among them rten, image, png, tiny-skia, rxing, windows-rs).
"""
with zipfile.ZipFile(f"dist/snipaste-reimpl-{v}-windows-x64.zip", "w", zipfile.ZIP_DEFLATED) as z:
    z.write(exe, root + "snipaste-reimpl.exe")
    for f in ("ch_PP-OCRv4_det_infer.onnx", "ch_PP-OCRv4_rec_infer.onnx", "ppocr_keys_v1.txt"):
        z.write(os.path.join(ocr, f), root + "ocr/" + f)
    z.write("LICENSE", root + "LICENSE.txt")
    z.write("CHANGELOG.md", root + "CHANGELOG.md")
    z.writestr(root + "README.txt", readme.replace("\n", "\r\n"))
    z.writestr(root + "THIRD-PARTY.txt", third.replace("\n", "\r\n"))
PY
(cd dist && sha256sum "snipaste-reimpl-${V}-windows-x64.exe" "snipaste-reimpl-${V}-windows-x64.zip" > SHA256SUMS.txt && cat SHA256SUMS.txt)
