#!/usr/bin/env bash
set -euo pipefail

# Run an oracle script against an isolated copy of the reference (see
# oracle/src/main.rs). The copy lives in %TEMP%\sp-oracle; outputs land in
# %TEMP%\sp-oracle\out and the step report in build/oracle/<script>.jsonl.
#
# Usage: ./scripts/oracle-run.sh [script]      (default tools/oracle/probe.txt)
# Environment: SNIPASTE_WIN_DIR (default D:\Tools\Snipaste), ORACLE_PREPARE=1 to recopy

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT="${1:-${ROOT_DIR}/tools/oracle/probe.txt}"
SNIPASTE_WIN_DIR="${SNIPASTE_WIN_DIR:-D:\\Tools\\Snipaste}"
cd "${ROOT_DIR}"

cargo build --release --target x86_64-pc-windows-gnu -p sp-oracle
WIN_TEMP="$(cmd.exe /c echo %TEMP% </dev/null 2>/dev/null | tr -d '\r')"
WORK="${WIN_TEMP}\\sp-oracle"
WORK_WSL="$(wslpath -u "${WORK}")"
mkdir -p "${WORK_WSL}" build/oracle
cp target/x86_64-pc-windows-gnu/release/sp-oracle.exe "${WORK_WSL}/"
cp "${SCRIPT}" "${WORK_WSL}/script.txt"
if [[ "${ORACLE_PREPARE:-0}" == 1 || ! -f "${WORK_WSL}/app/Snipaste.exe" ]]; then
  "${WORK_WSL}/sp-oracle.exe" prepare "${SNIPASTE_WIN_DIR}" "${WORK}" </dev/null
fi
rm -rf "${WORK_WSL}/out" && mkdir -p "${WORK_WSL}/out"
"${WORK_WSL}/sp-oracle.exe" run "${WORK}" "${WORK}\\script.txt" </dev/null | tee "build/oracle/$(basename "${SCRIPT}" .txt).jsonl"
