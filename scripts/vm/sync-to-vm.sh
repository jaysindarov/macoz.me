#!/usr/bin/env bash
# Copy the working tree (no target/, .git, .idea, docs/, design/, .claude/: the guest only builds) into the Macoz test VM at C:\Users\lumen\lumen
# and refresh the guest-side run-as-user helper. target\ in the guest is kept, so builds stay
# incremental.
set -euo pipefail
VM=${LUMEN_VM:-lumen-win11}; UTMCTL=${UTMCTL:-utmctl}
cd "$(dirname "$0")/../.."
"$UTMCTL" file push "$VM" 'C:\lumen\run-as-user.ps1' < scripts/vm/guest-run-as-user.ps1
# A fresh name each time: an interrupted push leaves the old file locked in the guest.
N="macoz-src-$$.tar"
T=$(mktemp -d)/src.tar
COPYFILE_DISABLE=1 tar --exclude='./target' --exclude='./.git' --exclude='./.idea' \
  --exclude='./macoz.bundle' --exclude='./docs' --exclude='./design' --exclude='./.claude' --exclude='.DS_Store' -cf "$T" .
"$UTMCTL" file push "$VM" "C:\\lumen\\$N" < "$T"; rm -f "$T"
scripts/vm/vmrun.sh "tar -xf C:\\lumen\\$N -C C:\\Users\\lumen\\lumen & del C:\\lumen\\$N & echo synced"
