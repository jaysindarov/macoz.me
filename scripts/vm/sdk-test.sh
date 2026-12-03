#!/usr/bin/env bash
# Build everything plus the SDK demo in the VM and start Lumen (panels off), ready for the SDK test.
set -euo pipefail
cd "$(dirname "$0")/../.."
scripts/vm/vmtype.sh -k l control option shift || true
sleep 2
for p in lumen-shell lumen-dock lumen-menubar lumen-panels lumen-spotlight lumen-missioncontrol lumen-settings bar-demo; do scripts/vm/vmrun.sh -s "taskkill /f /im $p.exe" >/dev/null 2>&1 || true; done
scripts/vm/sync-to-vm.sh | tail -1
scripts/vm/vmrun.sh 'cd /d C:\Users\lumen\lumen && cargo build --workspace --bins --examples 2>&1 | findstr /R "^error Finished"'
scripts/vm/vmrun.sh "set LUMEN_NO_AUTOCLOSE=1& set LUMEN_LOG=debug& start \"\" C:\\Users\\lumen\\lumen\\target\\debug\\lumen-shell.exe" >/dev/null 2>&1 || true
sleep 15
