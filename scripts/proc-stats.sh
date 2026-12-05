#!/usr/bin/env bash
set -euo pipefail

# Read-only footprint of a running Windows process (by image name, without
# .exe): private bytes, working set, threads, handles, loaded modules, CPU.
#
# Usage: ./scripts/proc-stats.sh <ProcessName>     e.g. Snipaste, snipaste-reimpl

NAME="${1:?process name}"
powershell.exe -NoProfile -Command "
  Get-Process -Name '${NAME}' -ErrorAction Stop | ForEach-Object {
    [pscustomobject]@{
      Id = \$_.Id
      PrivateMB = [math]::Round(\$_.PrivateMemorySize64 / 1MB, 1)
      WorkingSetMB = [math]::Round(\$_.WorkingSet64 / 1MB, 1)
      PeakWorkingSetMB = [math]::Round(\$_.PeakWorkingSet64 / 1MB, 1)
      Threads = \$_.Threads.Count
      Handles = \$_.HandleCount
      Modules = \$_.Modules.Count
      CpuSeconds = [math]::Round(\$_.CPU, 1)
      Started = \$_.StartTime
    }
  } | Format-List" </dev/null | tr -d '\r' | sed '/^$/d'
