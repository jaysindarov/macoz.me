#!/usr/bin/env bash
# Like spot-cycle.sh, but does not wait for lumen-panels (use when panels are disabled in config).
set -euo pipefail
cd "$(dirname "$0")/../.."
scripts/vm/vmtype.sh -k l control option shift || true
sleep 2
for p in lumen-shell lumen-dock lumen-menubar lumen-panels lumen-spotlight lumen-missioncontrol lumen-settings; do scripts/vm/vmrun.sh -s "taskkill /f /im $p.exe" >/dev/null 2>&1 || true; done
scripts/vm/sync-to-vm.sh | tail -1
scripts/vm/vmrun.sh 'cd /d C:\Users\lumen\lumen && cargo build --workspace 2>&1 | findstr /R "^error Finished"'
scripts/vm/vmrun.sh "set LUMEN_NO_AUTOCLOSE=${LUMEN_NO_AUTOCLOSE:-}& set LUMEN_LOG=${LUMEN_LOG:-info}& start \"\" C:\\Users\\lumen\\lumen\\target\\debug\\lumen-shell.exe" >/dev/null 2>&1 || true
until scripts/vm/vmrun.sh 'tasklist' 2>&1 | grep -q lumen-missioncontrol; do :; done
sleep 3
