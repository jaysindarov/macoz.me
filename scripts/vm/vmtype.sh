#!/usr/bin/env bash
# Type into the Lumen test VM.
#   vmtype.sh "text"                      types text, then Enter (backslashes stay literal)
#   vmtype.sh -k <key> [modifiers...]     one key with modifiers, e.g. -k l control option shift
set -euo pipefail
VM=${LUMEN_VM:-lumen-win11}
if [ "${1:-}" = "-k" ]; then
  key=$2; shift 2
  mods=$(printf '%s, ' "$@"); mods=${mods%, }
  osascript -e 'on run argv' \
    -e "tell application \"UTM\" to input keystroke (virtual machine named (item 1 of argv)) text (item 2 of argv) with modifiers {${mods}}" \
    -e 'end run' -- "$VM" "$key"
else
  osascript -e 'on run argv' \
    -e 'tell application "UTM" to input keystroke (virtual machine named (item 1 of argv)) text ((item 2 of argv) & return)' \
    -e 'end run' -- "$VM" "$1"
fi
