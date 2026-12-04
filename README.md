# Macoz

A macOS-inspired desktop experience for **Windows 11** — dock, menu bar, Control Center,
notifications, widgets, Spotlight, Launchpad, Mission Control and window management,
built as native shell surfaces rather than a theme pack.

> Codename "Macoz" is a placeholder pending a trademark search.
> Macoz is **not** affiliated with or endorsed by Apple. It ships no Apple assets.

## Install (users)

Download `Macoz-<version>-<arch>.exe` from the website or the GitHub release, run it, done: it installs for you only, needs no
administrator rights, starts at sign-in, and **Ctrl+Alt+Shift+L** quits it and gives you Windows back. See `docs/site/`
(built into a website by `scripts/build-site.py`).

## Status

> **Update (2026-12-04):** the notes below describe Phase 1. The project is much further along: dock, menu bar, Spotlight,
> Launchpad, window management, Control Center and notifications, a native settings app, an installer, a bar SDK and
> an opt-in **Full Shell Mode** (replaces Explorer, with a watchdog that brings Explorer back). Everything was tested in a
> Windows 11 arm64 VM only, never on a physical PC. See [`plan.md`](plan.md) for the phase status and
> [`knowledge.md`](knowledge.md) section 19 for where things stand.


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
- `macoz-shell --dump` — prints capabilities, taskbar state, open windows, installed apps
  and a live icon-extraction check; changes nothing outside Macoz's own cache, then exits

No pixels yet: the dock renderer is next, and it wants a screen.

Verified from macOS against both Windows targets: `cargo check`, `cargo clippy
-D warnings` and `cargo fmt --check` are clean for `x86_64-pc-windows-msvc` and
`aarch64-pc-windows-msvc`, and `macoz-core`'s 7 unit tests pass on the host.

> ⚠️ It has never been **linked or run**, because the MSVC linker does not exist on
> macOS. Typechecking proves the Win32 signatures are right; it does not prove the tray
> icon appears or the hotkey fires. First action on a Windows box:
> `cargo run -p macoz-shell`.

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
cargo run -p macoz-shell
```

## Testing without a Windows machine

One command runs everything that can be verified on macOS or Linux — formatting, the
architecture guards, typecheck and clippy against both Windows targets, and the full
`macoz-core` test suite:

```bash
./scripts/dev-check.sh
```

Note `cargo test --workspace` **cannot** work off Windows: `macoz-winapi` links
Windows-only crates. Use the aliases instead:

```bash
cargo host-test
```

```bash
cargo win-check
```

**`macoz-core` holds every piece of logic that does not have to talk to Windows**, which
is deliberate — it is what makes that suite worth running. It covers the window registry
(focus tracking, windows that arrive before they have a title, Explorer-restart resync),
appbar geometry including monitors at negative coordinates, DPI scaling, premultiplied
BGRA to straight RGBA conversion, the icon cache, the restore ledger, config parsing and
the IPC schema — all against fakes rather than the real shell.

What it cannot cover: anything that actually talks to Windows. The taskbar, shell hooks,
COM enumeration, icon extraction, the tray icon, the hotkey. Those need either a Windows
machine or a push to CI, where `windows-latest` and `windows-11-arm` runners build both
architectures and run the whole suite on real Windows.

Three tiers, cheapest first:

| Tier | Where | Covers |
|---|---|---|
| `./scripts/dev-check.sh` | here, seconds | all logic, both targets typechecked |
| GitHub Actions | push, minutes | the above **plus** every Windows-only test, on real Windows |
| Windows 11 VM | UTM (free) or Parallels, on this Mac | the only way to *see* it — tray, taskbar, icons, the dock |

On a Windows machine, start with [`docs/testing-on-windows.md`](docs/testing-on-windows.md)
— toolchain, how to move the repository without a server, and the manual checklist
including the Explorer-restart test.

Start with the read-only diagnostic, which touches nothing:

```powershell
cargo run -p macoz-shell -- --dump
```

Then the real thing. `macoz-shell` puts an icon in the notification area; right-click it
for About, "Restore Windows shell and quit", and Quit. **Ctrl+Alt+Shift+L is the panic
hotkey**: it restores the Windows shell and exits, from anywhere, always.

## Layout

| Crate | What it is | Phase |
|---|---|---|
| `macoz-winapi` | **the only crate allowed to use `unsafe`** — Win32/COM/WinRT wrapped safely | 0 |
| `macoz-core` | config, paths, logging, restore ledger, IPC schema | 0 |
| `macoz-shell` | background process: capability gate, tray, hotkeys, taskbar, window registry, app inventory | 0–1 |
| `macoz-restore` | standalone revert tool, works when nothing else does | 0 |
| `macoz-dock` | the Dock | 1 |
| `macoz-menubar` | menu bar + mirrored status items | 2 |
| `macoz-panels` | Control Center, Notification Center, widgets | 3 |
| `macoz-spotlight` | search + Launchpad | 4 |
| `macoz-missioncontrol` | Mission Control, Spaces, App Exposé | 5 |
| `macoz-settings` | settings app | 6 |

## Rules that are enforced, not just written down

CI fails if any of these break:

1. **All `unsafe` stays in `macoz-winapi`** — every other crate carries
   `#![forbid(unsafe_code)]` (`scripts/check-unsafe-boundary.sh`).
2. **No compile-time OS branching** — no `#[cfg]` per Windows version and no hardcoded
   build numbers outside `macoz-winapi::caps` (`scripts/check-no-os-branching.sh`).
   Capability differences are resolved at runtime through `Caps`.
3. `cargo fmt --check` and `cargo clippy -D warnings` on x64 **and** arm64.

Three more that reviewers enforce:

4. **Never kill `explorer.exe`.** The taskbar is auto-hidden and restored, never removed.
5. **Every system change is recorded in the restore ledger before it is made**, so
   `macoz-restore.exe` can always undo it.
6. **No Apple assets.** See [`assets/LICENSES.md`](assets/LICENSES.md).

## Safety

Macoz is a shell *addition*, not a shell *replacement* (Full Shell Mode is a far-future,
opt-in Phase 9 with its own recovery story). If anything goes wrong:

- press **Ctrl+Alt+Shift+L**, or
- run **`macoz-restore.exe`** — from Explorer, a terminal, or Task Manager → Run new task.
