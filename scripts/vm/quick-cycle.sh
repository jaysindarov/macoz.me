#!/usr/bin/env bash
# Like spot-cycle.sh, but does not wait for macoz-panels (use when panels are disabled in config).
set -euo pipefail
cd "$(dirname "$0")/../.."
scripts/vm/vmtype.sh -k l control option shift || true
sleep 2
for p in macoz-shell macoz-dock macoz-menubar macoz-panels macoz-spotlight macoz-missioncontrol macoz-settings; do scripts/vm/vmrun.sh -s "taskkill /f /im $p.exe" >/dev/null 2>&1 || true; done
scripts/vm/sync-to-vm.sh | tail -1
scripts/vm/vmrun.sh 'cd /d C:\Users\lumen\lumen && cargo build --workspace 2>&1 | findstr /R "^error Finished"'
scripts/vm/vmrun.sh "set MACOZ_NO_AUTOCLOSE=${MACOZ_NO_AUTOCLOSE:-}& set MACOZ_LOG=${MACOZ_LOG:-info}& start \"\" C:\\Users\\lumen\\lumen\\target\\debug\\macoz-shell.exe" >/dev/null 2>&1 || true
until scripts/vm/vmrun.sh 'tasklist' 2>&1 | grep -q macoz-missioncontrol; do :; done
sleep 3
