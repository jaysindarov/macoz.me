# Lumen

A macOS-inspired desktop experience for **Windows 11** — dock, menu bar, Control Center,
notifications, widgets, Spotlight, Launchpad, Mission Control and window management,
built as native shell surfaces rather than a theme pack.

> Codename "Lumen" is a placeholder pending a trademark search.
> Lumen is **not** affiliated with or endorsed by Apple. It ships no Apple assets.

## Status

**Phase 1 — the dock, shell side.** Phase 0 (workspace, capability gate, config, logging,
restore ledger, tray host, CI) is done. Phase 1's background services are in:

- taskbar coexistence — auto-hide via `SHAppBarMessage`, recorded and reversible, with an
  **Explorer-restart watchdog** on `TaskbarCreated` that puts the tray icon, the shell
  hook and the taskbar state back
- the **window registry** — seeded by `EnumWindows`, kept current by shell hooks, with
  DWM-cloaked ghost windows filtered out
- the **app inventory** — `shell:AppsFolder`, so Win32 and MSIX apps enumerate and launch
  through one AppUserModelID, with icons from `IShellItemImageFactory` and a PNG cache
- **per-monitor DPI awareness**, set before any window exists, and an **appbar** module
  so the dock can reserve screen edge space that maximized windows respect
- `lumen-shell --dump` — prints capabilities, taskbar state, open windows, installed apps
  and a live icon-extraction check; changes nothing outside Lumen's own cache, then exits

No pixels yet: the dock renderer is next, and it wants a screen.

Verified from macOS against both Windows targets: `cargo check`, `cargo clippy
-D warnings` and `cargo fmt --check` are clean for `x86_64-pc-windows-msvc` and
`aarch64-pc-windows-msvc`, and `lumen-core`'s 7 unit tests pass on the host.

> ⚠️ It has never been **linked or run**, because the MSVC linker does not exist on
> macOS. Typechecking proves the Win32 signatures are right; it does not prove the tray
> icon appears or the hotkey fires. First action on a Windows box:
> `cargo run -p lumen-shell`.

See [`plan.md`](plan.md) for the phases and [`knowledge.md`](knowledge.md) for the
architecture, the Windows API map, and the constraints that shaped both.

## Requirements

- **Windows 11 build 22000 or newer** (21H2). 22H2+ recommended — that is where Mica is.
  Home and Pro are both supported; they are the same API surface.
- x64 or arm64.
- Rust stable with the MSVC toolchain, Visual Studio Build Tools and the Windows SDK.

## Build

On Windows:

```powershell
cargo build --workspace
cargo run -p lumen-shell
```

From macOS or Linux you can still typecheck and lint the whole workspace — checking does
not link, so no MSVC toolchain is needed:

```bash
cargo check --workspace --target x86_64-pc-windows-msvc
```

```bash
cargo clippy --workspace --all-targets --target x86_64-pc-windows-msvc
```

```bash
cargo test -p lumen-core
```

`lumen-core` is platform-independent on purpose, so its tests run anywhere.

Start with the read-only diagnostic, which touches nothing:

```powershell
cargo run -p lumen-shell -- --dump
```

Then the real thing. `lumen-shell` puts an icon in the notification area; right-click it
for About, "Restore Windows shell and quit", and Quit. **Ctrl+Alt+Shift+L is the panic
hotkey**: it restores the Windows shell and exits, from anywhere, always.

## Layout

| Crate | What it is | Phase |
|---|---|---|
| `lumen-winapi` | **the only crate allowed to use `unsafe`** — Win32/COM/WinRT wrapped safely | 0 |
| `lumen-core` | config, paths, logging, restore ledger, IPC schema | 0 |
| `lumen-shell` | background process: capability gate, tray, hotkeys, taskbar, window registry, app inventory | 0–1 |
| `lumen-restore` | standalone revert tool, works when nothing else does | 0 |
| `lumen-dock` | the Dock | 1 |
| `lumen-menubar` | menu bar + mirrored status items | 2 |
| `lumen-panels` | Control Center, Notification Center, widgets | 3 |
| `lumen-spotlight` | search + Launchpad | 4 |
| `lumen-missioncontrol` | Mission Control, Spaces, App Exposé | 5 |
| `lumen-settings` | settings app | 6 |

## Rules that are enforced, not just written down

CI fails if any of these break:

1. **All `unsafe` stays in `lumen-winapi`** — every other crate carries
   `#![forbid(unsafe_code)]` (`scripts/check-unsafe-boundary.sh`).
2. **No compile-time OS branching** — no `#[cfg]` per Windows version and no hardcoded
   build numbers outside `lumen-winapi::caps` (`scripts/check-no-os-branching.sh`).
   Capability differences are resolved at runtime through `Caps`.
3. `cargo fmt --check` and `cargo clippy -D warnings` on x64 **and** arm64.

Three more that reviewers enforce:

4. **Never kill `explorer.exe`.** The taskbar is auto-hidden and restored, never removed.
5. **Every system change is recorded in the restore ledger before it is made**, so
   `lumen-restore.exe` can always undo it.
6. **No Apple assets.** See [`assets/LICENSES.md`](assets/LICENSES.md).

## Safety

Lumen is a shell *addition*, not a shell *replacement* (Full Shell Mode is a far-future,
opt-in Phase 9 with its own recovery story). If anything goes wrong:

- press **Ctrl+Alt+Shift+L**, or
- run **`lumen-restore.exe`** — from Explorer, a terminal, or Task Manager → Run new task.
