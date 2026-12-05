#!/usr/bin/env bash
set -euo pipefail

# Regenerate the string-level analysis material of the reference install into
# re-cache/ (gitignored): Qt resources (embedded docs, shaders, icons), UI
# string catalogs, settings keys, RTTI classes, imports, binary inventory.
# The IDA database and decompilation are separate (scripts/ida-headless.sh).
#
# Usage: ./scripts/re-dump.sh
# Environment: SNIPASTE_DIR (default /mnt/d/Tools/Snipaste)

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SNIPASTE_DIR="${SNIPASTE_DIR:-/mnt/d/Tools/Snipaste}"
OUT="${ROOT_DIR}/re-cache"
cd "${ROOT_DIR}"

rm -rf "${OUT}/rcc" "${OUT}/qm" "${OUT}/survey"
mkdir -p "${OUT}/qm" "${OUT}/survey"

python3 -I tools/re/rcc_extract.py "${SNIPASTE_DIR}/Snipaste.exe" "${OUT}/rcc" >"${OUT}/rcc.txt"
python3 -I tools/re/survey.py "${SNIPASTE_DIR}/Snipaste.exe" "${OUT}/survey"
for qm in "${SNIPASTE_DIR}"/lang/[!q]*.qm; do  # skip Qt's own qt_*.qm
  name="$(basename "${qm}" .qm)"
  python3 -I tools/re/qm_dump.py "${qm}" >"${OUT}/qm/${name}.tsv"
done
python3 -I tools/re/inventory.py "${SNIPASTE_DIR}" >"${OUT}/inventory.md"
echo "re-cache updated: $(find "${OUT}/rcc" -type f | wc -l) resources, $(ls "${OUT}/qm" | wc -l) catalogs"
