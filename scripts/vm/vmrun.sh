#!/usr/bin/env bash
# Run a command inside the Lumen test VM and print its output.
#   vmrun.sh <cmd.exe command line>        as user "lumen" in the desktop session (default)
#   vmrun.sh -s <cmd.exe command line>     as SYSTEM through the guest agent (installers, services)
# Needs the UTM guest tools in the guest and C:\lumen\run-as-user.ps1 pushed once (see vm-setup.md).
set -euo pipefail
VM=${LUMEN_VM:-lumen-win11}; UTMCTL=${UTMCTL:-utmctl}
if [ "${1:-}" = "-s" ]; then shift; exec "$UTMCTL" exec "$VM" --cmd cmd.exe /c "$*"; fi
exec "$UTMCTL" exec "$VM" --cmd powershell.exe -NoProfile -ExecutionPolicy Bypass -File 'C:\lumen\run-as-user.ps1' -Command "$*"
