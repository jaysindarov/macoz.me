#!/usr/bin/env bash
# Clean-machine style install / run / uninstall test in the Lumen VM, with before/after diffs.
# Builds release, packs one installer, installs it silently, checks it runs, uninstalls with
# --purge, and diffs the registry keys and folders Lumen could touch.
set -euo pipefail
cd "$(dirname "$0")/../.."
R='scripts/vm/vmrun.sh'
G='powershell -ExecutionPolicy Bypass -File C:\Users\lumen\lumen\scripts\vm'
$R 'echo start' >/dev/null
scripts/vm/vmtype.sh -k l control option shift || true
sleep 2
for p in lumen-shell lumen-dock lumen-menubar lumen-panels lumen-spotlight lumen-missioncontrol lumen-settings lumen-desktop; do $R -s "taskkill /f /im $p.exe" >/dev/null 2>&1 || true; done
scripts/vm/sync-to-vm.sh | tail -1
$R 'cd /d C:\Users\lumen\lumen && cargo build --release --workspace 2>&1 | findstr /R "^error Finished"'
EXES=""
for n in shell dock menubar panels spotlight missioncontrol settings restore guard desktop; do EXES="$EXES target\\release\\lumen-$n.exe"; done
$R "cd /d C:\\Users\\lumen\\lumen && target\\release\\lumen-pack.exe setup --setup target\\release\\lumen-setup.exe --out C:\\lumen\\Lumen-setup.exe $EXES"
$R 'rd /s /q %APPDATA%\Lumen' >/dev/null 2>&1 || true
$R "$G\\guest-install-state.ps1 -Out C:\\lumen\\inst-a.txt"
echo "--- install"
$R 'C:\lumen\Lumen-setup.exe --silent'
sleep 12
$R "$G\\guest-install-state.ps1 -Out C:\\lumen\\inst-b.txt"
$R 'tasklist' | grep -i lumen || true
scripts/vm/vmshot.sh /tmp/inst-running.png
echo "--- uninstall"
$R '%LOCALAPPDATA%\Programs\Lumen\lumen-setup.exe --uninstall --silent --purge'
sleep 12
$R "$G\\guest-install-state.ps1 -Out C:\\lumen\\inst-c.txt"
echo "--- left running after uninstall:"; $R 'tasklist' | grep -i lumen || echo none
echo "--- diff before vs after uninstall:"
$R "$G\\guest-regdiff.ps1 -A C:\\lumen\\inst-a.txt -B C:\\lumen\\inst-c.txt"
echo "--- what install added:"
$R "$G\\guest-regdiff.ps1 -A C:\\lumen\\inst-a.txt -B C:\\lumen\\inst-b.txt" | head -40
