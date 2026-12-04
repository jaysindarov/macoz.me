#!/usr/bin/env bash
# knowledge.md §4 — all unsafe lives in macoz-winapi. Everything else forbids it.
set -euo pipefail

fail=0
for crate in crates/*/; do
  name=$(basename "$crate")
  [ "$name" = "macoz-winapi" ] && continue

  entry=""
  [ -f "$crate/src/lib.rs" ] && entry="$crate/src/lib.rs"
  [ -f "$crate/src/main.rs" ] && entry="$crate/src/main.rs"
  [ -z "$entry" ] && continue

  if ! grep -q '#!\[forbid(unsafe_code)\]' "$entry"; then
    echo "error: $entry is missing #![forbid(unsafe_code)]" >&2
    fail=1
  fi
done

[ "$fail" -eq 0 ] && echo "ok: unsafe is confined to macoz-winapi"
exit "$fail"
