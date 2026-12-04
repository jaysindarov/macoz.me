#!/usr/bin/env bash
# Type into the VM in small chunks (a busy guest drops keystrokes from a fast burst), then Enter.
#   vmtype-slow.sh "text" [chunk-size] [pause-seconds]
set -euo pipefail
cd "$(dirname "$0")"
text=$1; n=${2:-10}; pause=${3:-0.4}
VM=${LUMEN_VM:-lumen-win11}
i=0
while [ $i -lt ${#text} ]; do
  chunk=${text:$i:$n}
  osascript -e 'on run argv' -e 'tell application "UTM" to input keystroke (virtual machine named (item 1 of argv)) text (item 2 of argv)' -e 'end run' -- "$VM" "$chunk"
  sleep "$pause"; i=$((i+n))
done
osascript -e 'on run argv' -e 'tell application "UTM" to input keystroke (virtual machine named (item 1 of argv)) text return' -e 'end run' -- "$VM"
