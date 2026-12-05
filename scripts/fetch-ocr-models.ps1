# Downloads the built-in OCR models (PaddleOCR PP-OCRv4 mobile, Apache-2.0)
# into -Dest (default: .\ocr). Put that folder next to snipaste-reimpl.exe.
#   powershell -ExecutionPolicy Bypass -File scripts\fetch-ocr-models.ps1 -Dest "C:\Apps\snipaste-reimpl\ocr"
param([string]$Dest = "ocr", [string]$HfEndpoint = "https://huggingface.co")
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $Dest | Out-Null
$files = @(
    @("ch_PP-OCRv4_det_infer.onnx", "$HfEndpoint/SWHL/RapidOCR/resolve/main/PP-OCRv4/ch_PP-OCRv4_det_infer.onnx", "d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9"),
    @("ch_PP-OCRv4_rec_infer.onnx", "$HfEndpoint/SWHL/RapidOCR/resolve/main/PP-OCRv4/ch_PP-OCRv4_rec_infer.onnx", "48fc40f24f6d2a207a2b1091d3437eb3cc3eb6b676dc3ef9c37384005483683b"),
    @("ppocr_keys_v1.txt", "https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/release/2.7/ppocr/utils/ppocr_keys_v1.txt", "28b2362ad4ab2dc38769aa72feb535e3a9ddb3fd2a7585a05920e6393b1dc7f7")
)
foreach ($f in $files) {
    $out = Join-Path $Dest $f[0]
    if ((Test-Path $out) -and ((Get-FileHash -Algorithm SHA256 $out).Hash -eq $f[2])) { "ok      $($f[0])"; continue }
    Invoke-WebRequest -UseBasicParsing -Uri $f[1] -OutFile "$out.part"
    if ((Get-FileHash -Algorithm SHA256 "$out.part").Hash -ne $f[2]) { Remove-Item "$out.part"; throw "checksum mismatch: $($f[0])" }
    Move-Item -Force "$out.part" $out
    "fetched $($f[0])"
}
