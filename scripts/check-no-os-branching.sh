#!/usr/bin/env bash
# knowledge.md §17.1 — capability gating happens at runtime, in one place.
# Fails the build if a Windows build number is hardcoded anywhere but caps.rs.
set -euo pipefail

CAPS="crates/lumen-winapi/src/caps.rs"
PATTERN='\b(22000|22621|22631|26100|19041|17763)\b'
fail=0

while IFS= read -r file; do
  [ "$file" = "$CAPS" ] && continue
  if grep -nE "$PATTERN" "$file" >/dev/null; then
    echo "error: hardcoded Windows build number in $file" >&2
    grep -nE "$PATTERN" "$file" >&2
    fail=1
  fi
done < <(find crates -name '*.rs' -type f)

if grep -rnE '#\[cfg\((target_os|windows_version)' crates --include='*.rs' | grep -v "$CAPS" ; then
  echo "error: compile-time OS branching found; use lumen_winapi::Caps instead" >&2
  fail=1
fi

[ "$fail" -eq 0 ] && echo "ok: no OS branching outside caps.rs"
exit "$fail"
