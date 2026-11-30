#!/usr/bin/env bash
# Everything that can be verified without a Windows machine.
# On Windows, run `cargo test --workspace` as well — it covers what this cannot.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> formatting"
cargo fmt --all -- --check

echo "==> architecture guards"
bash scripts/check-unsafe-boundary.sh
bash scripts/check-no-os-branching.sh

echo "==> typecheck + lint: x86_64-pc-windows-msvc"
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --target x86_64-pc-windows-msvc

echo "==> typecheck + lint: aarch64-pc-windows-msvc"
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --target aarch64-pc-windows-msvc

echo "==> host tests (lumen-core)"
cargo test -p lumen-core

echo
echo "All host-side checks passed."
echo "Not covered here: anything that talks to Windows — the taskbar, shell hooks, COM,"
echo "icon extraction, the tray. Those need a Windows machine or the CI runners."
