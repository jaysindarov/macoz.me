#!/usr/bin/env bash
# Click in the Lumen test VM at screen pixel x y.   usage: vmclick.sh <x> <y> [left|right]
set -euo pipefail
VM=${LUMEN_VM:-lumen-win11}; BTN=${3:-left}
osascript -e 'on run argv' \
  -e "tell application \"UTM\" to input mouse click (virtual machine named (item 1 of argv)) at {(item 2 of argv) as integer, (item 3 of argv) as integer} with mouse button ${BTN}" \
  -e 'end run' -- "$VM" "$1" "$2"
