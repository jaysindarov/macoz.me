#!/usr/bin/env bash
# The guest agent only answers for a few minutes after boot, so: restart the VM, wait for the agent, and
# straight away push the sources and start the detached build + enable + reboot pipeline.
set -uo pipefail
cd "$(dirname "$0")/../.."
utmctl stop lumen-win11 --request >/dev/null 2>&1 || true
for i in $(seq 1 30); do utmctl status lumen-win11 2>&1 | grep -q stopped && break; sleep 5; done
utmctl start lumen-win11 >/dev/null 2>&1
for i in $(seq 1 90); do utmctl exec lumen-win11 --cmd cmd.exe /c echo alive 2>&1 | grep -q alive && break; sleep 4; done
echo "agent up"
for i in 1 2 3; do scripts/vm/sync-to-vm.sh 2>&1 | tail -1 | grep -q synced && { echo synced; break; }; done
scripts/vm/vmrun.sh 'powershell -ExecutionPolicy Bypass -File C:\Users\lumen\lumen\scripts\vm\guest-deploy-fullshell.ps1' 2>&1 | tail -1
