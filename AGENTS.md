# Macoz — agent instructions

Macoz: Windows 11 shell in Rust that looks and behaves like macOS. Read `knowledge.md` (§19 handover) first, then `plan.md`. Repo: `jaysindarov/macoz.me`, default branch `master`.

## Rules
- `unsafe` only in `crates/macoz-winapi`. Guards: `scripts/check-unsafe-boundary.sh`, `scripts/check-no-os-branching.sh`.
- Lint must pass for both targets: `RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --target aarch64-pc-windows-msvc` and `--target x86_64-pc-windows-msvc`.
- Tests: `cargo test -p macoz-core` (346 pass). MSRV 1.80.
- No Apple assets (icons, fonts, wallpapers, sounds).
- Full Shell Mode (`macoz-guard` as Winlogon Shell) is opt-in, not part of the normal release.
- Be honest about VM limits: only the UTM VM `lumen-win11` (Windows 11 arm64) and the user's one real PC are tested.
- Keep `knowledge.md` current when decisions or status change.
- Confirm before security changes, pushes, or anything outward-facing. Never use SSH as root on the user's server.
- Never put the user's email or project details in requests to outside services.
- Licensing and payment are deferred by the user; do not add them unasked.

## Git
- Commit messages end with: `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` when Claude wrote them; Codex sessions use their own attribution.
- Do not commit `dist/`, `/site/`, secrets, or `.claude/`.

## Layout
- `crates/macoz-*`: shell, dock, menubar, panels, spotlight, missioncontrol, settings, desktop, guard, restore, setup, pack, core, winapi.
- Installer: `scripts/package.ps1`, release workflow `.github/workflows/release.yml` (x64 + arm64 unsigned).
- VM harness: `scripts/vm/` (HTTP file serving + typed keystrokes; no guest agent).
- Website lives outside the repo: `~/macoz-site` (static, nginx on VPS; deploy by the user via `deploy/deploy.sh`).

## Style
- Reply to the user terse and plain. Code, commits and PRs written normally.
