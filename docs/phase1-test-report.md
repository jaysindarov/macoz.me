# Phase 1 test report: shell services on real Windows

**Date:** 2026-12-01 · **Machine:** UTM VM `lumen-win11` on an M4 Mac · Windows 11 Pro
24H2 (build 26100) ARM64 · native `aarch64-pc-windows-msvc` build · MSVC 14.44, SDK 10.0.26100,
Rust 1.100.1. How the VM was built: [`vm-setup.md`](vm-setup.md).

**Scope.** Everything Phase 1 has built so far: the `lumen-shell` background process,
taskbar coexistence, the window registry, the app inventory, icons, the tray host, the panic
hotkey and `lumen-restore`. **Not in scope, because it does not exist yet:** the dock itself
(renderer, magnification, previews, stacks, trash, badges). That is 20 of Phase 1's 25 items.

## Result: every check passes after six fixes

| Check | Result | Evidence |
|---|---|---|
| Native ARM64 build of the whole workspace | **pass** | 2 min 12 s cold, ~5 s incremental |
| `cargo test --workspace` on Windows | **pass** | 52 / 52 |
| `--dump`: capabilities | **pass** (after fix 2) | build 26100, Mica, XAML tray, WebView2, `managed=false` |
| `--dump`: window list | **pass** | exactly the open windows, no cloaked UWP ghosts |
| `--dump`: app inventory | **pass** (after fix 1) | 62 apps incl. Store apps; all three app-ID shapes correct |
| `--dump`: icons | **pass** (after fix 1) | package, auto-generated and path-based IDs all extract |
| Shell start: config, ledger, tray, hotkey, registry seed | **pass** | log: "shell ready" |
| Taskbar auto-hide | **pass** | `ABM_GETSTATE` reports it; [screenshot](phase1/01-taskbar-auto-hidden.png) |
| Live shell-hook events | **pass** | `Added` / `FocusChanged` / `Removed` for Notepad in the log |
| Tray icon and menu | **pass** | [screenshot](phase1/02-tray-menu.png) |
| About dialog | **pass** | correct capabilities, window count and focus; [screenshot](phase1/03-about-dialog.png) |
| Explorer killed and restarted | **pass** (after fix 4) | auto-hide re-applied, registry resynced, events keep flowing, no errors |
| Panic hotkey Ctrl+Alt+Shift+L | **pass** | taskbar restored, ledger emptied, clean exit |
| Quit from the tray menu | **pass** | taskbar restored, ledger emptied, process gone |
| Hard kill, then `lumen-restore` | **pass** | ledger kept the user's **original** value although auto-hide had been re-applied over an already-hidden taskbar; [screenshot](phase1/04-lumen-restore-after-crash.png) |
| VM powered off while Lumen ran | **pass** (unplanned) | stale ledger entry; the next restore cleared it harmlessly |
| Data folder is `%APPDATA%\Lumen` | **pass** (after fix 6) | config, logs, ledger all there |

## Bugs found, all fixed

1. **App IDs truncated.** Path-based AppsFolder IDs (`{FOLDERID}\path.exe`) were cut at the last
   backslash, so 4 of 5 icons failed and those apps could not have been launched. Now the ID
   comes from `SIGDN_PARENTRELATIVEPARSING`; the parsing fallback lives in `lumen_core::app_id`.
2. **Every machine reported as managed**, twice over. A clean install has 18 default policy
   keys, 32 built-in enrollments, and three of those carry a `ProviderID` (`Local`, `Deploy`,
   `Cloud Authority`). Now: domain join via `NetGetJoinInformation`, Entra join via
   `CloudDomainJoin\JoinInfo`, MDM only for a provider that is not a built-in authority.
3. **Phantom "always on top" warning** on every taskbar change: Windows has not reported or
   honoured `ABS_ALWAYSONTOP` since Windows 7. No longer modelled.
4. **Explorer restart broke re-subscription.** The shell-hook registration *survives* an
   Explorer restart, so re-registering failed and the error path skipped the registry resync.
   Now deregister-then-register, and resync unconditionally.
5. **Garbled output** (`—` and `×`): `--dump` output is now ASCII, and the test helper reads
   output as UTF-8.
6. **Data folder** was `%APPDATA%\Lumen\Lumen\data` (how `ProjectDirs` nests on Windows) while
   all documentation said `%APPDATA%\Lumen`. Now `%APPDATA%\Lumen`.

## Findings that shape the dock (not bugs yet)

- **UWP windows report `ApplicationFrameHost.exe`** as their executable (Settings did). The
  dock must group windows by AppUserModelID from the window's property store, not by `.exe`.
- **Store app icons can come back at 44×44** when 96 is asked for (Outlook did). The renderer
  needs the package's own large logo assets.
- **An auto-hidden taskbar stays up while the pointer sits on the bottom edge.** In the VM the
  pointer rests there after some clicks; move it before judging auto-hide.
- The About dialog took 2–4 s to paint in the VM. Harmless, but screenshot after a pause.

## Not covered

Multi-monitor, DPI other than 100%, 24-hour uptime, a full-screen game, x64 hardware, the
appbar module (written but unused until the dock exists), and everything in the dock itself.
