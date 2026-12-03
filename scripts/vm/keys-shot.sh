#!/usr/bin/env bash
# Hold modifiers, tap keys, grab the screen while still holding.
#   keys-shot.sh out.jpg alt tab,tab        (modifiers, comma-separated keys)
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$1; mods=$2; keys=$3
raw=$(scripts/vm/vmrun.sh "powershell -ExecutionPolicy Bypass -File C:\\Users\\lumen\\lumen\\scripts\\vm\\guest-keys.ps1 -mods $mods -keys $keys -hold 1200 -shot x")
echo "$raw" | tr -d '\r' | sed -n '/SHOT-BEGIN/,/SHOT-END/p' | grep -v SHOT- | tr -d '\n' | base64 -D > "$out"
ls -la "$out"
