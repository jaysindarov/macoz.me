#!/usr/bin/env bash
# Clean-machine style install / run / uninstall test in the Macoz VM, with before/after diffs.
# Builds release, packs one installer, installs it silently, checks it runs, uninstalls with
# --purge, and diffs the registry keys and folders Macoz could touch.
set -euo pipefail
cd "$(dirname "$0")/../.."
R='scripts/vm/vmrun.sh'
G='powershell -ExecutionPolicy Bypass -File C:\Users\lumen\lumen\scripts\vm'
$R 'echo start' >/dev/null
scripts/vm/vmtype.sh -k l control option shift || true
sleep 2
for p in macoz-shell macoz-dock macoz-menubar macoz-panels macoz-spotlight macoz-missioncontrol macoz-settings macoz-desktop; do $R -s "taskkill /f /im $p.exe" >/dev/null 2>&1 || true; done
scripts/vm/sync-to-vm.sh | tail -1
$R 'cd /d C:\Users\lumen\lumen && cargo build --release --workspace 2>&1 | findstr /R "^error Finished"'
EXES=""
for n in shell dock menubar panels spotlight missioncontrol settings restore guard desktop; do EXES="$EXES target\\release\\macoz-$n.exe"; done
$R "cd /d C:\\Users\\lumen\\lumen && target\\release\\macoz-pack.exe setup --setup target\\release\\macoz-setup.exe --out C:\\lumen\\Macoz-setup.exe $EXES"
$R 'rd /s /q %APPDATA%\Macoz' >/dev/null 2>&1 || true
$R "$G\\guest-install-state.ps1 -Out C:\\lumen\\inst-a.txt"
echo "--- install"
$R 'C:\lumen\Macoz-setup.exe --silent'
sleep 12
$R "$G\\guest-install-state.ps1 -Out C:\\lumen\\inst-b.txt"
$R 'tasklist' | grep -i macoz || true
scripts/vm/vmshot.sh /tmp/inst-running.png
echo "--- uninstall"
$R '%LOCALAPPDATA%\Programs\Macoz\macoz-setup.exe --uninstall --silent --purge'
sleep 12
$R "$G\\guest-install-state.ps1 -Out C:\\lumen\\inst-c.txt"
echo "--- left running after uninstall:"; $R 'tasklist' | grep -i macoz || echo none
echo "--- diff before vs after uninstall:"
$R "$G\\guest-regdiff.ps1 -A C:\\lumen\\inst-a.txt -B C:\\lumen\\inst-c.txt"
echo "--- what install added:"
$R "$G\\guest-regdiff.ps1 -A C:\\lumen\\inst-a.txt -B C:\\lumen\\inst-b.txt" | head -40
