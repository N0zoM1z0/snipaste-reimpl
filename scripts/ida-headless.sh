#!/usr/bin/env bash
set -euo pipefail

# Run IDA Pro 9.3 in autonomous headless mode (`idat.exe -A`) on the Windows
# host from WSL2, at below-normal priority so the host stays responsive.
#
# Usage:
#   ./scripts/ida-headless.sh <target.exe|target.i64> <script.py> [script args...]
#
# A raw binary is analysed into %TEMP%\snipaste-reimpl-re\<name>.i64 (local
# Windows disk: the database is large and IDA works on it in place); pass that
# .i64 back in for later runs. Script outputs should go to re-cache/.
#
# Environment overrides:
#   IDA_DIR   IDA installation as a WSL path (default: "/mnt/d/Sec-Tools/Reverse/IDA Pro 9.3")
#   IDB_DIR   Windows folder for databases (default: %TEMP%\snipaste-reimpl-re)
#   IDA_LOG   Log file (default: build/ida/idat.log)

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <target.exe|target.i64> <script.py> [script args...]" >&2
  exit 2
fi

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IDA_DIR="${IDA_DIR:-/mnt/d/Sec-Tools/Reverse/IDA Pro 9.3}"
IDAT="${IDA_DIR}/idat.exe"
[[ -x "${IDAT}" ]] || { echo "error: idat.exe not found at ${IDAT}" >&2; exit 1; }

TARGET_WSL="$1"
SCRIPT_WSL="$2"
shift 2

if [[ -z "${IDB_DIR:-}" ]]; then
  WIN_TEMP="$(cmd.exe /c echo %TEMP% </dev/null 2>/dev/null | tr -d '\r')"
  IDB_DIR="${WIN_TEMP}\\snipaste-reimpl-re"
fi
mkdir -p "$(wslpath -u "${IDB_DIR}")" "${ROOT_DIR}/build/ida" "${ROOT_DIR}/re-cache"

TARGET_WIN="$(wslpath -w "${TARGET_WSL}")"
SCRIPT_WIN="$(wslpath -w "${SCRIPT_WSL}")"
LOG_WSL="${IDA_LOG:-${ROOT_DIR}/build/ida/idat.log}"
LOG_WIN="$(wslpath -w "${LOG_WSL}")"

EXTRA_ARGS=()
if [[ "${TARGET_WSL,,}" != *.i64 ]]; then
  EXTRA_ARGS+=("-o${IDB_DIR}\\$(basename "${TARGET_WSL}").i64")
fi

# -S"<script> arg1 arg2 ...": IDA splits the script arguments on spaces.
SCRIPT_INVOCATION="${SCRIPT_WIN}"
for arg in "$@"; do
  SCRIPT_INVOCATION+=" ${arg}"
done

# stdin from /dev/null: WSL interop must never wait for console input.
"${IDAT}" -A "${EXTRA_ARGS[@]}" -L"${LOG_WIN}" -S"${SCRIPT_INVOCATION}" "${TARGET_WIN}" </dev/null &
pid=$!
sleep 3
powershell.exe -NoProfile -Command \
  "Get-Process idat -ErrorAction SilentlyContinue | ForEach-Object { \$_.PriorityClass = 'BelowNormal' }" \
  </dev/null >/dev/null 2>&1 || true
wait "${pid}"
