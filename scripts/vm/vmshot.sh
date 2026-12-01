#!/usr/bin/env bash
# Save a PNG of the Lumen test VM's screen.   usage: vmshot.sh <output.png>
set -euo pipefail
VM=${LUMEN_VM:-lumen-win11}
osascript -e 'on run argv' \
  -e 'tell application "UTM" to capture screen (virtual machine named (item 1 of argv)) to (POSIX file (item 2 of argv))' \
  -e 'end run' -- "$VM" "$1"
