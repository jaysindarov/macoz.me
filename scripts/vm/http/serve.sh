#!/usr/bin/env bash
# Keyboard-route deploy for when the UTM guest agent is dead ("Port is not connected").
#   scripts/vm/http/serve.sh      packs the tree, serves it on :8099, starts the log upload server on :8100
# Then, in the VM (Win+R, "cmd"; type with scripts/vm/vmtype-slow.sh):
#   curl -so c:\macoz\boot.ps1 192.168.64.1:8099/boot.ps1
#   powershell -ep bypass -f c:\macoz\boot.ps1        (extract, build, enable Full Shell Mode, reboot)
# Progress shows in the access log as GET /st/<stage>. u.cmd uploads the Macoz logs to ./up/.
set -euo pipefail
cd "$(dirname "$0")"
S=$(mktemp -d); mkdir -p "$S/up"
cp boot.ps1 u.cmd release.ps1 "$S/"
(cd ../../.. && COPYFILE_DISABLE=1 tar --exclude='./target' --exclude='./.git' --exclude='./.idea' --exclude='./macoz.bundle' --exclude='./docs' --exclude='./design' --exclude='./.claude' --exclude='.DS_Store' -cf "$S/src.tar" .)
python3 upload-server.py "$S/up" >/dev/null 2>&1 &
echo "serving $S on :8099 (uploads to $S/up on :8100); Ctrl+C to stop"
cd "$S" && exec python3 -m http.server 8099 --bind 0.0.0.0
