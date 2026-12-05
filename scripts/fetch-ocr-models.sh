#!/usr/bin/env bash
# Downloads the built-in OCR models (PaddleOCR PP-OCRv4 mobile, Apache-2.0)
# into DEST (default: ./ocr). Put that folder next to snipaste-reimpl.exe,
# or point OCR/model_dir at it. Checksums are pinned.
#   HF_ENDPOINT=https://hf-mirror.com scripts/fetch-ocr-models.sh dist/ocr
set -euo pipefail
dest="${1:-ocr}"
hf="${HF_ENDPOINT:-https://huggingface.co}"
mkdir -p "$dest"
fetch() { # name url sha256
    local out="$dest/$1"
    if [[ -f "$out" ]] && echo "$3  $out" | sha256sum -c --quiet - 2>/dev/null; then
        echo "ok      $1"
        return
    fi
    curl -fsSL --retry 3 -o "$out.part" "$2"
    echo "$3  $out.part" | sha256sum -c --quiet - || { echo "checksum mismatch: $1" >&2; rm -f "$out.part"; exit 1; }
    mv "$out.part" "$out"
    echo "fetched $1"
}
fetch ch_PP-OCRv4_det_infer.onnx "$hf/SWHL/RapidOCR/resolve/main/PP-OCRv4/ch_PP-OCRv4_det_infer.onnx" \
    d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9
fetch ch_PP-OCRv4_rec_infer.onnx "$hf/SWHL/RapidOCR/resolve/main/PP-OCRv4/ch_PP-OCRv4_rec_infer.onnx" \
    48fc40f24f6d2a207a2b1091d3437eb3cc3eb6b676dc3ef9c37384005483683b
fetch ppocr_keys_v1.txt "https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/release/2.7/ppocr/utils/ppocr_keys_v1.txt" \
    28b2362ad4ab2dc38769aa72feb535e3a9ddb3fd2a7585a05920e6393b1dc7f7
