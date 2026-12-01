#!/usr/bin/env bash
# Copy the working tree (no target/, .git, .idea) into the Lumen test VM at C:\Users\lumen\lumen
# and refresh the guest-side run-as-user helper. target\ in the guest is kept, so builds stay
# incremental.
set -euo pipefail
VM=${LUMEN_VM:-lumen-win11}; UTMCTL=${UTMCTL:-utmctl}
cd "$(dirname "$0")/../.."
"$UTMCTL" file push "$VM" 'C:\lumen\run-as-user.ps1' < scripts/vm/guest-run-as-user.ps1
T=$(mktemp -d)/src.tar
COPYFILE_DISABLE=1 tar --exclude='./target' --exclude='./.git' --exclude='./.idea' \
  --exclude='./lumen.bundle' --exclude='.DS_Store' -cf "$T" .
"$UTMCTL" file push "$VM" 'C:\lumen\lumen-src.tar' < "$T"; rm -f "$T"
scripts/vm/vmrun.sh 'tar -xf C:\lumen\lumen-src.tar -C C:\Users\lumen\lumen & echo synced'
