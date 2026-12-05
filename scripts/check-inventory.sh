#!/usr/bin/env bash
set -euo pipefail

# Gate check: every translation context of the reference's UI catalogs
# (re-cache/qm/*.tsv, from scripts/re-dump.sh) is mapped in
# docs/feature-inventory.md.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT_DIR}"
missing=0
total=0
while read -r ctx; do
  total=$((total + 1))
  if ! grep -qF "\`${ctx}\`" docs/feature-inventory.md; then
    echo "unmapped UI context: ${ctx}"
    missing=$((missing + 1))
  fi
done < <(cut -f1 re-cache/qm/*.tsv | sort -u)
echo "${total} contexts, ${missing} unmapped"
[[ ${missing} == 0 ]]
