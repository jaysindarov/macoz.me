# Phase 1 test report: shell services on real Windows

**Date:** 2026-12-01 · **Machine:** UTM VM `lumen-win11` on an M4 Mac · Windows 11 Pro
24H2 (build 26100) ARM64 · native `aarch64-pc-windows-msvc` build · MSVC 14.44, SDK 10.0.26100,
Rust 1.100.1. How the VM was built: [`vm-setup.md`](vm-setup.md).

**Scope.** Everything Phase 1 has built so far: the `macoz-shell` background process,
taskbar coexistence, the window registry, the app inventory, icons, the tray host, the panic
hotkey and `macoz-restore`. **Not in scope, because it does not exist yet:** the dock itself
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
| Hard kill, then `macoz-restore` | **pass** | ledger kept the user's **original** value although auto-hide had been re-applied over an already-hidden taskbar; [screenshot](phase1/04-macoz-restore-after-crash.png) |
| VM powered off while Macoz ran | **pass** (unplanned) | stale ledger entry; the next restore cleared it harmlessly |
| Data folder is `%APPDATA%\Macoz` | **pass** (after fix 6) | config, logs, ledger all there |

## Bugs found, all fixed

1. **App IDs truncated.** Path-based AppsFolder IDs (`{FOLDERID}\path.exe`) were cut at the last
   backslash, so 4 of 5 icons failed and those apps could not have been launched. Now the ID
   comes from `SIGDN_PARENTRELATIVEPARSING`; the parsing fallback lives in `macoz_core::app_id`.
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
6. **Data folder** was `%APPDATA%\Macoz\Macoz\data` (how `ProjectDirs` nests on Windows) while
   all documentation said `%APPDATA%\Macoz`. Now `%APPDATA%\Macoz`.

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

---

# Dock v1 on real Windows (2026-12-02)

Same VM. The dock is a software-rendered layered window (`knowledge.md` #24), started and
supervised by the shell (#25).

## Result: every check passes after five more fixes

| Check | Result | Evidence |
|---|---|---|
| Shell starts the dock; dock reserves the bottom edge | **pass** | work area 1024×688 with an 80 px strip |
| Pinned items, separator, running dots | **pass** | [screenshot](phase1/05-dock-explorer-running.png) |
| Magnification follows the real pointer, springs settle | **pass** | [screenshot](phase1/06-dock-magnification-and-launch.png) |
| Click a pinned app that is not running → launches | **pass** | File Explorer opened; log "launching" |
| Click the app that is in front → minimizes; again → restores | **pass** | |
| A new unpinned app appears after the separator | **pass** | [screenshot](phase1/07-dock-new-app-appears.png) |
| Explorer windows light the pinned File Explorer item | **pass** (after fix 7) | |
| Dock killed hard → shell restarts it | **pass** | "exited unexpectedly; restarting it" within 2 s |
| Quit / panic hotkey → dock closes politely, strip released | **pass** | "close requested" → "appbar removed" → "dock stopped" |
| Explorer restarted under Macoz → dock re-reserves its edge | **pass** (after fixes 9, 10) | work area 688 before and after |
| Taskbar restore survives a later Explorer restart | **pass** (after fix 8) | live and saved both `false` after restart |
| Idle CPU over 30 s | **pass** | dock 0.00 %, shell 0.10 % of one core (budget: 0.5 % total) |
| Memory (debug builds) | watch | dock 34 MB, shell 19 MB; budget is dock < 25 MB in release |

## Bugs found and fixed

7. **Explorer windows grouped under the wrong app.** Explorer windows have no AppUserModelID,
   "File Explorer"'s target is a shell folder, and an *SDK* shortcut targets `explorer.exe`;
   several VS prompts target `cmd.exe`. Matching by executable took the first shortcut.
   Now: own AUMID, then known hosts (`explorer.exe` → File Explorer), then executable only when
   unambiguous. Tests use the VM's real values.
8. **Taskbar restore did not survive an Explorer restart.** `ABM_SETSTATE` changes the live
   taskbar; Explorer saves it whenever it likes. An unrelated restart reloaded a stale saved
   "auto-hide on" after Macoz had restored "off". Restore now also writes the auto-hide bit in
   `StuckRects3` (`macoz_core::stuck_rects`, tested against the VM's bytes).
9. **The elevated dock missed `TaskbarCreated`.** UI Privilege Isolation blocks registered
   messages from medium-integrity Explorer to a higher-integrity window. Both Macoz windows now
   allow it (and the appbar callback) with `ChangeWindowMessageFilterEx`.
10. **Re-reservation race after an Explorer restart.** The dock re-reserved while the taskbar
    was still visible, landed above it, and stayed there after the shell re-hid the taskbar
    (work area 640). The dock now follows `ABN_POSCHANGED` and renegotiates, as the appbar
    protocol intends.
11. **Dock showed its own console as a running app.** It is now a GUI-subsystem program.

## Known issues (open)

- ~~The auto-hidden Windows taskbar slides up over the dock~~ ([before](phase1/08-known-issue-taskbar-over-dock.png)):
  fixed, see "Dock steps aside" below.
- No hover labels yet (needs text rendering), no right-click menu, no launch bounce.
- No backdrop blur: layered windows cannot have one (#24).
- Store apps can supply only 44×44 icons; they upscale soft.
- The debug shell's own console shows in the dock as `macoz-shell.exe`; release builds will be
  GUI programs.
- Untested: `ABN_FULLSCREENAPP` hiding (needs a full-screen app), DPI other than 100 %,
  multiple monitors, release-build memory.

Also learned: a hard-killed dock's appbar reservation **is** cleaned up by Windows (work area
was correct after `taskkill /f`), so the polite stop is good practice rather than critical.

---

# Dock steps aside for the taskbar (2026-12-02)

The user chose to keep the Windows taskbar auto-hidden and have the dock rise above it when it
slides up (`knowledge.md` #26). Same VM, debug build.

| Check | Result | Evidence |
|---|---|---|
| Taskbar revealed (pointer on bottom edge, Start open) → dock rises above it | **pass** | slab sits just above the taskbar's top edge (y 720) |
| Taskbar hides → dock comes back down | **pass** | within 1 s, every round |
| Explorer restarted, then reveal and hide | **pass** (after fixes 12–14) | [screenshot](phase1/09-dock-steps-aside.png) |
| Cold starts (3) → dock at rest, work area 688 | **pass** | one reservation logged per start |
| Idle CPU over 30 s, safety read running | **pass** | dock 0.05 %, shell 0.00 % of one core |

## Bugs found and fixed

12. **Missed taskbar events.** The WinEvent move hook delivered a hide 20+ s late, and after an
    Explorer restart never delivered the reveal, leaving the taskbar over the dock. A 1 s safety
    read of the taskbar rect now backs up the hook (200 ms while the taskbar is up).
13. **Reservation storm after an Explorer restart.** Re-sending `ABM_SETPOS` on every
    `ABN_POSCHANGED` ping-ponged with Windows (57 reservations in milliseconds, 13 % CPU for a
    moment). `AppBar` now skips `ABM_SETPOS` when nothing would change; the dock logs only changes.
14. **`ShowWindow` on every frame** fed the same notifications. The layered window is shown once.

Noticed, not a bug: the debug shell's console loses its title after a while; untitled windows are
not "open" (same filter for enumeration and shell-hook events), so it drops out of the dock on
the next resync.

---

# Dock hover labels (2026-12-02)

The hovered item's name shows in a pill above its icon (`knowledge.md` #27). Same VM.

| Check | Result | Evidence |
|---|---|---|
| Simulated pointer over File Explorer → "File Explorer" label, crisp text | **pass** | rendered with Segoe UI Variable at 13 px |
| Real pointer over Settings → label above the magnified icon, over other windows | **pass** | [screenshot](phase1/10-dock-hover-label.png) |
| Pointer leaves the dock → label gone | **pass** | |
| Work area unchanged (window taller, reservation not) | **pass** | 1024×688 |
| Idle CPU over 30 s | **pass** | dock 0.10 %, shell 0.00 % |
| Memory, fresh start with a label shown | watch | working set 36.7 MB (34 MB before), private 11.7 MB; debug build |

Covered by host tests only: ellipsis for long names, CJK fallback loading on demand, label
kept inside the window at the screen sides. Not yet: right-to-left and Indic shaping.

Also learned: launching an app through the shell from the dock loads shell DLLs into the dock
process; its working set rose to 45 MB while private memory stayed at 11.6 MB. Judge the dock's
memory budget by private bytes.

---

# Dock right-click menu (2026-12-02)

Right-clicking an item opens a native menu above its icon (`knowledge.md` #28): the app's
windows (the one in front checked), **Keep in Dock**, then **Open** or **Quit**. Same VM.

| Check | Result | Evidence |
|---|---|---|
| Menu for a pinned app that is not running: Keep in Dock (checked), Open | **pass** | |
| Open launches the app | **pass** | Settings and File Explorer |
| Menu for a running app lists its windows, front one checked | **pass** | [screenshot](phase1/11-dock-context-menu.png) |
| Keep in Dock off → item moves past the separator, `config.toml` updated; on → back | **pass** | |
| Quit closes the app's windows and the running dot goes | **pass** (after fix 16) | Settings at once; Explorer after a few seconds |
| Clicking outside / Escape dismisses without changing focus | **pass** | |
| Dock keeps responding while an app launches | **pass** (after fix 17) | next click handled at once |
| Idle CPU over 30 s, pointer parked on the dock | **pass** (after fix 15) | dock 0.05–0.26 %, shell 0.05 % |
| Memory after launches | watch | private 11.4 MB; working set 49 MB (shell DLLs) |

## Bugs found and fixed

15. **The dock rendered forever with the pointer resting on it** (39 % CPU). Every repaint
    made Windows send a synthetic `WM_MOUSEMOVE`, which retargeted and repainted. Moves that do
    not change the position are now ignored. This was in dock v1 from the start; earlier idle
    measurements had the pointer elsewhere.
16. **Closed Settings kept its running dot.** UWP frames are hidden, not destroyed, on close.
    The registry now drops tracked windows that stopped counting as open on each focus change
    or redraw.
17. **The dock froze for 5–10 s on every launch.** `ShellExecuteW` waited for the app to
    start. Launches now run on a short-lived thread.

Not yet: Open at Login, Show in File Explorer, a macOS-style menu look.

---

# Dock launch bounce (2026-12-02)

Clicking an app that is not running (or choosing Open) bounces its icon until the app shows a
window; the jump in progress always lands, and an app that never shows a window stops after
10 s. Same VM.

| Check | Result | Evidence |
|---|---|---|
| File Explorer: one jump, lands, running dot appears | **pass** | |
| Settings after Quit: icon high, then lower, then landed with dot | **pass** | [frame](phase1/12-dock-launch-bounce.png) |
| Hover label hidden while the icon bounces | **pass** | |
| Curve, landing, give-up after 10 s, room in the window | **pass** | host tests (`bounce_tests`) |
| Idle CPU afterwards | **pass** | dock 0.00–0.05 % |
| Menu held open 20 s, then closed: no CPU burst | **pass** (after fix 18) | 0.05 % right after |

## Bugs found and fixed

18. **Closing a long-open menu replayed every frame queued meanwhile** (3,380 frames, 96 % of
    a core for a minute). Frame events are now coalesced in the surface queue.

Both "watch" items from this test were settled by the release check below.

---

# Release build check (2026-12-02)

`cargo build --workspace --release` in the VM (38 s): `macoz-dock.exe` 2.2 MB,
`macoz-shell.exe` 2.0 MB. Measured against `knowledge.md` §10.

| Budget | Result | Measured |
|---|---|---|
| Idle CPU, all Macoz processes < 0.5 % | **pass** | pointer away: dock 0.00 %, shell 0.00 %; pointer resting on the dock: 0.05 % |
| Dock memory < 25 MB (private working set) | **pass** | dock 10.0 MB, shell 5.3 MB (after launching apps) |
| Dock frame ≤ 8 ms | **pass** | average 0.9–1.9 ms, slowest 5.9 ms over bounce and magnification |
| Dock visible < 1.5 s after start | **pass** | dock ready 128 ms after the shell starts (login itself not measured) |

- The ~1 % CPU with the pointer resting on the dock was a debug-build effect: release shows
  0.05 % and 1.1 M cycles/s (debug: 17.5 M).
- Plain working set is 34 MB at start and 45 MB after launching apps, almost all shared system
  DLLs. The budget is now defined on private working set (`knowledge.md` §10).
- Frame pacing uses a 16 ms timer (Windows rounds to 15.6 ms ticks): about 60 fps, not locked
  to the display. Vsync pacing is a later polish item.
- Not measured: a real PC, 120 Hz displays, time from login to dock.

---

# Dock Trash and drag to reorder (2026-12-02)

Same VM, debug build.

| Check | Result | Evidence |
|---|---|---|
| Trash at the right end after its own separator, empty icon | **pass** | |
| A file recycled from another process → icon turns full within a second | **pass** | [screenshot](phase1/13-dock-trash-full.png) |
| Trash menu: Open, Empty Recycle Bin (greyed when empty) | **pass** | |
| Empty → Windows' confirmation lists the file → Yes → icon empty | **pass** | bin held only the test file |
| Click Trash → Recycle Bin opens in File Explorer | **pass** | |
| Drag a pinned app past another → order changes live, others slide, saved | **pass** | [mid-drag](phase1/14-dock-drag-reorder.png); `config.toml` order updated |
| Drag a pinned app well above the dock → "Remove" label; drop removes it | **pass** | [mid-drag](phase1/15-dock-drag-remove.png); still-running app moves past the separator |
| Keep in Dock re-adds it; dragging back restores the order | **pass** | |
| Idle CPU afterwards | **pass** | dock 0.00 %, shell 0.00 % |
| Layout with two separators, trash menu, drop index, reordering | **pass** | host tests (106) |

## Bugs found and fixed

19. **The dock listed itself** while Windows' Empty Recycle Bin confirmation was open (the
    dialog belongs to the dock process). The dock's own windows are now left out.

Not yet: dropping files on the Trash, dragging a running app in to pin it, a real mouse (drags
were injected inside the guest).

---

# Adding apps to the dock: taskbar import and drop to pin (2026-12-02)

Same VM, debug build.

| Check | Result | Evidence |
|---|---|---|
| `--dump` previews the import from the VM's real taskbar | **pass** | File Explorer + Outlook |
| First run (`taskbar_imported = false`) → dock starts with those apps, saved once | **pass** | [screenshot](phase1/16-dock-imported-taskbar-pins.png) |
| A config file without the setting keeps its own pins | **pass** | restored config untouched after restart |
| Drag a program from Explorer onto the dock → pinned where dropped, with its icon | **pass** | [screenshot](phase1/17-dock-dropped-programs.png); log "pinned a dropped program" |
| Drop a `.lnk` → followed to its program and pinned | **pass** | Notes Shortcut → notepad.exe |
| Click a dropped program → it launches; running dot, bounce | **pass** | |
| Drop at an elevated dock from normal Explorer | **blocked by Windows** | UIPI; works at medium integrity |
| Real-blob parsing, either alignment, uninstalled apps skipped, pin insertion/move, drop choice | **pass** | host tests (113) |

Not yet: a gap opening under the pointer while dragging, dropping folders or documents, a
searchable "Add app" list, re-importing later, dragging a running app's icon in.

---

# Phase 1 exit work (2026-12-02)

Same VM (restarted fresh at the start of this session), debug build.

| Check | Result | Evidence |
|---|---|---|
| Full-screen window → dock hides; closing it → dock returns | **pass** (after fix 20) | log `full-screen app open=true/false`; screenshot during = plain green |
| Resolution 1024×768 → 1280×1024 → back, live | **pass** | dock re-centred, edge re-reserved at 944–1024 then 688–768 |
| Scale 100 % → 125 % → 100 %, live | **pass** | reservation 80 → 100 → 80 px; labels, menu and taskbar step-aside correct at 125 % |
| Change icon size / magnification in `config.toml` while running | **pass** | icons 48 → 64 px, reservation 80 → 96, work area 688 → 672 |
| Auto-hide: dock slides away, full-height work area (768), no reservation | **pass** | |
| Auto-hide reveal: pointer at the bottom edge → dock rises above the taskbar; leaves → hides | **pass** (after fix 22) | [screenshot](phase1/18-dock-autohide-revealed.png) |
| `monitor = "focused"` loads and applies on one monitor | **pass** | log "dock monitor setting changed"; moving between monitors **not tested** |
| Typo saved in `config.toml` while running → warning, file untouched; then valid edit applies | **pass** (after fix 21) | no `.bad` file |
| Accelerated soak: 6 Explorer restarts, 6 resolution changes, 6 full-screen windows, 6 app launches | **pass** | [CSV](phase1/soak-2026-12-02.csv): no growth after the first launch; no ERROR/PANIC; only the deliberate Explorer-restart warnings |
| Pick-monitor and auto-hide geometry | **pass** | host tests (119) |

## Bugs found and fixed

20. **A hidden dock reappeared over a full-screen app** as soon as another window opened (its
    repaint showed the window again). Hidden is now a state that painting respects.
21. **Live config reload could destroy the user's file**: a typo saved mid-edit made the
    running dock move `config.toml` aside and write defaults. Live reload now reads without
    touching the file and keeps the current settings on an error.
22. **Auto-hide never revealed**: the Windows taskbar sits on the same two bottom rows as the
    dock's catch strip and is on top. The dock now reveals when the taskbar slides up.

## Not done, and why

- **Two real monitors, a second DPI, hot-plug, Windows 11 21H2, 24 hours on real hardware, a
  real mouse**: the VM has one display, one build and simulated input. Written up as a
  checklist with a stats collector: `docs/testing-on-windows.md` §7.
- **Dock on the left or right edge**, and a settings window: deferred (`knowledge.md` #31).

---

# Menu bar v1 (Phase 2, 2026-12-02)

Same VM, debug build. Shell starts dock and menu bar; `MACOZ_FAKE_BATTERY=78c` supplies a battery.

| Check | Result | Evidence |
|---|---|---|
| Bar on the top edge, 26 px, reserves its strip | **pass** | work area `0,26 1024×662`; [screenshot](phase2/01-menubar-v1.png) |
| App in front named on the left, follows focus | **pass** | "Desktop" → "File Explorer" |
| Battery percent, glyph and charging bolt on the right | **pass** | |
| Clock `Wed 2 Dec  10:50 AM`, ticks at the minute | **pass** | 10:49 → 10:50 |
| Resolution 1024×768 → 1280×1024 → back | **pass** | full width each time, reservation 26 px |
| Full-screen window → bar hidden | **pass** | |
| Panic hotkey → both surfaces stop, strips released, taskbar restored | **pass** | `stopped surface="dock"` / `"menu bar"`, clean exit |
| Clock text, 12/24-hour, minute timer, battery flags, right-alignment | **pass** | host tests (124) |

Not yet: clicks (popover calendar), one bar per monitor, auto-hide, scaling other than 100 % for
the bar, localised names, the other status items.

---

# Menu bar: calendar popover and status items (Phase 2, 2026-12-02)

Same VM, debug build, `MACOZ_FAKE_BATTERY=78c` and `MACOZ_FAKE_STATUS=wifi:4,bluetooth:on,volume:50,input:EN,dnd`
(the VM has none of that hardware).

| Check | Result | Evidence |
|---|---|---|
| Status icons in the reference's order, laid out against the right edge | **pass** | [screenshot](phase2/02-menubar-status-items.png) |
| Real readings with no fakes | **pass** | `--dump`: wired, no battery/Bluetooth/audio, one layout, DND off |
| Click the clock → month popover with today highlighted | **pass** | [screenshot](phase2/03-menubar-calendar.png) |
| Next / previous month; title returns to today | **pass** | Jan, Feb 2027 → Dec 2026 |
| Click outside → popover closes and the click still reaches the app | **pass** (after fix 24) | |
| Another window to the front → popover closes | **pass** | |
| Click the network item → `ms-settings:network` opens | **pass** | Settings on "Network & internet" |
| Escape closes the popover | **not verified** | the test harness's own console takes focus first |
| Release build, idle, all surfaces | **pass** | menu bar 0.21 %, dock 0.16 %, shell 0 % |
| Calendar maths, hit-testing, item order and visibility, signal/volume glyph levels, fakes | **pass** | host tests (138) |

## Bugs found and fixed

23. **Popover clicks passed through to the app underneath** (and the popover closed): pointer
    capture is not granted to a window that is not the foreground window.
24. **Popover closed by its own window re-announcing itself** (an `Activated` event for the same
    window). It now closes only when a different window comes to the front.

Not yet: real Wi-Fi, Bluetooth, audio and keyboard-layout hardware; dismissal by Escape; the
popover on a second monitor or at scales other than 100 %.

---

# Menu bar: privacy dots (Phase 2, 2026-12-02)

Same VM. It has no camera or microphone, so consent records were written to the real registry in
the format Windows uses (`scripts` in the session: `New-ItemProperty ... LastUsedTimeStart`).

| Check | Result | Evidence |
|---|---|---|
| Classic app starts using the microphone → orange dot within ~5 s | **pass** | |
| Store app starts using the camera → green dot | **pass** | [screenshot](phase2/04-menubar-privacy-dots.png) |
| Hover a dot → tooltip names the apps | **pass** | "Microphone: Zoom / Camera: WindowsCamera" |
| App stops (Stop later than Start) → its dot goes | **pass** | |
| Record removed → dot goes | **pass** | |
| No sensor in use → no dots | **pass** | |
| Location dot | host tests only | |
| Release, idle, all surfaces | **watch** | 0.37 % and 0.53 % in two runs; shell jitter in the VM |
| In-use rule, names, sorting and de-duplication, item order, fakes | **pass** | host tests (143) |

Not yet: a real camera or microphone (Windows writing the records itself), location, and the
dots on a second monitor.

---

# Menu bar: tray mirroring (Phase 2, 2026-12-02)

Same VM (24H2). The only third-party tray app that runs in it is OneDrive.

| Check | Result | Evidence |
|---|---|---|
| OneDrive's icon appears in the bar from its registry snapshot | **pass** | |
| Left click on it opens OneDrive's real flyout | **pass** | [screenshot](phase2/05-menubar-tray-mirror-click.png); log `outcome=Done` |
| Right click opens OneDrive's real context menu | **pass** (after fix 25) | [screenshot](phase2/06-menubar-tray-mirror-rightclick.png) |
| Windows' own icons and Macoz's own icon are not mirrored | **pass** | host tests on the VM's real keys |
| Explorer killed, then the icon clicked | **pass** | `outcome=NotFound`; calendar still opens, all three processes alive |
| Explorer restarted | **pass** | icon back, bar and dock recovered |
| `menubar.tray_mirror = false` | **pass** | no icon |
| Hidden-icons flyout path (an icon in the overflow) | **not tested** | no third-party overflow icon in the VM |
| Idle, release, all surfaces | **watch** | 0.53 % and 0.36 % in two runs (0.93 % before fix 26) |
| Filtering, naming, name matching, ordering, real PNG signature | **pass** | host tests (150) |

## Bugs found and fixed

25. **Right-click sent the Menu key to whichever window was in front** (a console), not to the
    tray. The taskbar is now made the foreground window first.
26. **Listing running programs with their full paths tripled the menu bar's idle cost**
    (0.16 % → 0.52 %). It now compares file names from the process snapshot.

Not yet: Windows 11 21H2, icons that change at run time, an icon in the overflow, another
third-party tray app, a second monitor.

---

# Menu bar: Macoz menu and app menu (Phase 2, 2026-12-02)

Same VM, debug build.

| Check | Result | Evidence |
|---|---|---|
| Macoz mark at the left; click → menu under the bar | **pass** | [screenshot](phase2/07-menubar-macoz-menu.png) |
| App name click → Hide / Quit for the app in front | **pass** | [screenshot](phase2/08-menubar-app-menu.png) |
| Hide minimises the app's windows | **pass** | Notepad |
| Quit closes the app's windows | **pass** | Notepad process gone, dock icon gone |
| About Macoz | **pass** | |
| Show Log Folder opens it in Explorer | **pass** | |
| Restart… asks first; No (the default) does nothing | **pass** | [screenshot](phase2/09-menubar-confirm-restart.png); no `shutdown.exe` started |
| Quit Macoz… asks; Yes stops dock and bar, restores the taskbar | **pass** | shell log; taskbar back |
| Lock Screen, Sleep, Restart, Shut Down, Log Out actually executing | **not run** | would end or interrupt the test VM |
| Open Settings File | **not run** | opens an editor |
| Menu item order, confirmations, naming of Windows' host programs | **pass** | host tests (155) |

## Bugs found and fixed

27. **The front-app name went stale** after the Start menu closed (it showed
    `StartMenuExperienceHost`): no focus event follows. Windows' host programs now have human
    names and the name is re-read on the 10 s tick.
28. A tidy-up: the About text repeated "Windows 11", and a bare file name showed in lower case.

Not yet: keyboard access to the menus, Settings window (Phase 8), localisation, the menu on a
second monitor.

---

# Phase 2 closing checks (2026-12-02)

| Check | Result | Evidence |
|---|---|---|
| Escape closes the calendar | **pass** | log `escape=true outside=false` (a real key press) |
| Bar and calendar at 125 % scale | **pass** | [screenshot](phase2/10-menubar-125-percent.png); back at 100 % cleanly |
| `menubar.autohide = true` live: bar gone, top strip not reserved | **pass** | [screenshot](phase2/11-menubar-autohide.png) |
| `menubar.hidden_tray_icons = ["OneDrive.exe"]` live, and removed again | **pass** (after fix 29) | icon gone, then back |
| `menubar.monitor = "focused"` | host tests + one monitor | moving between screens **not tested** |
| Reveal at the top edge by moving the pointer | **not verified** | simulated clicks only; the strip's behaviour is the dock's, which was tested |

29. **Hiding the only mirrored icon did nothing**: an empty result compared equal to the empty
    previous list, so the old icon stayed. The reload now clears what is shown first.


---

# Phase 3 — Notification Center, Widgets & Control Center (2026-12-02)

VM: Windows 11 24H2 ARM64, no Wi-Fi, Bluetooth, audio device, battery, brightness panel,
camera, location, second monitor or domain join. Anything that needs those is **written and
host-tested only**, and said so here.

## Run in the VM

| Check | Result | Evidence |
|---|---|---|
| Package installs (self-signed cert, user-approved), panels run with identity | **pass** | log `package=Some("Macoz.Shell_0.1.0.0_arm64__qaenbyf9f17x6")` |
| Control Center opens from its bar icon; Focus and Appearance toggles write the real settings | **pass** | [01](phase3/01-control-center.png); `AppsUseLightTheme`, toasts-enabled |
| Panel follows an outside change of those settings | **pass** | within one 250 ms tick |
| Light-dismiss: click outside, Escape | **pass** | |
| Notification Center: access, history, group by app, stacks, "Show N more" | **pass** | [02](phase3/02-notification-center.png) |
| Dismiss one, clear one app, clear all, click-through to the source app | **pass** | badge 3→2 on click-through |
| Dock badge from the unread count | **pass** | [03](phase3/03-dock-badge.png) |
| Widgets: calendar, analog clock, flip clock, batteries ("No batteries") | **pass** | [05](phase3/05-widgets-default.png) |
| Photos: JPEG and PNG, cover-fit, rotates every 30 s | **pass** | picture changed 0→2→1 across opens |
| Weather: off state with privacy text; on → real forecast (London, 0.1° rounding) with hourly strip | **pass** after fix 2 | [04](phase3/04-widgets-weather-flip-photos.png) |
| Edit mode: remove, add chips, size badge; layout saved to `widgets.json` | **pass** | [06](phase3/06-widgets-edit-mode.png) |
| Layout survives restart of the panels process | **pass** | killed `macoz-panels.exe`; supervisor restarted it; same widgets |
| Keyboard: Tab moves focus ring, Enter activates (Clear emptied the list) | **pass** | [07](phase3/07-keyboard-focus.png) |
| Panel taller than the screen is capped and shows a scroll bar | **pass** (drawn) | wheel scrolling **not** driven in the VM (no wheel tool) |

## Not verified (no hardware / no tool)

Wi-Fi toggle and list, Bluetooth toggle and list, volume, mute, output list, per-app mixer, internal
and DDC/CI brightness, Now Playing data and transport, laptop and Bluetooth peripheral batteries,
"use my location" for Weather, denied and Group-Policy-blocked notification access, mouse-wheel scrolling, layout at 125 % DPI, multi-monitor. The Control Center
omits any control the PC cannot do, so on this VM it shows only Focus and Appearance.

## Findings

1. **Test toasts had no app info** (`AppInfo()` → `E_NOTIMPL`) when posted under an AUMID with no
   registered display info; real apps are fine. Tests use registered test AUMIDs.
2. **Weather failed with `0x80072F8F`** from the packaged panels process although `curl.exe` and the
   browser reached the same host. The package also lacked `internetClient` and `location`
   capabilities (added). The WinRT `HttpClient` still failed, so the forecast is fetched with the
   system's `curl.exe` (hidden window, 10 s limit). The root cause of the TLS failure is **not
   established**; it may be specific to this VM.
3. The consent registry value does not deny the notification listener, so denial is host-tested only.
4. In Edit mode the remove badge covered widget titles; titles now move right.
6. **27 % CPU with a panel open** (see Budget) from per-tick audio enumeration; fixed.
5. Keys also reach the app that has focus (Enter in PowerShell added a prompt line while the panel
   acted on it). Navigation starts only after the first Tab or arrow. Not fixable without taking focus.

## Budget

Release build, 30 s idle, no panel open (`scripts/vm/guest-idle-all.ps1`):

| Process | CPU (of one core) | Private memory |
|---|---|---|
| macoz-shell | 0.05 % | 8.2 MB |
| macoz-dock | 0.10 % | 11.1 MB |
| macoz-menubar | 0.31 % | 10.4 MB |
| macoz-panels | 0.05 % | 9.1 MB |
| **total** | **0.52 %** | |

**With a panel open** (release, 20 s): Notification Center **0.23 %**, Control Center **0.47 %** of one core.
The first measurement was **27 %**: the 250 ms tick re-created the audio endpoint enumerator every
time, even in the Notification Center. Audio is now read once a second and only in the Control
Center, the notification list every 5 s, Now Playing every 4 s (finding 6).

Drag-reorder with a real pointer (`drag.ps1`): Weather dragged above Flip Clock and the order
changed and was saved ([08](phase3/08-widgets-drag-reorder.png)).

The panels process adds about 0.05 % and 9 MB while closed. The total is at the edge of the 0.5 %
budget (earlier runs without panels measured 0.36–0.53 %, so this is within the VM's noise, not
a measured regression). The 250 ms refresh tick exists only while a panel is open.


# Phase 4 — Spotlight & Launchpad (2026-12-03)

VM: Windows 11 24H2 ARM64, small Windows Search index, few installed apps, no network, no audio.

## Run in the VM

| Check | Result | Evidence |
|---|---|---|
| Ctrl+Space opens Spotlight, keyboard focus | works; open **30 ms** (release) | [01](phase4/01-spotlight-results.png) |
| App results after a keystroke | **<= 28 ms** (target 80) | [01](phase4/01-spotlight-results.png) |
| Files via Windows Search (OLE DB) | 25-70 ms on the small index | [02](phase4/02-spotlight-files.png) |
| Calculator, units, copy result | works | [03](phase4/03-spotlight-calc.png) |
| Preview: image, text, PDF first page (Windows.Data.Pdf), audio tags, folder | works | [04](phase4/04-preview-image.png), [05](phase4/05-preview-text.png) |
| Clipboard history | works | [06](phase4/06-clipboard-history.png) |
| Stale or off index notice | shown, offers to turn indexing on | log |
| Launchpad: Ctrl+Alt+Space, grid, category tabs, paging | works; open **27 ms** | [07](phase4/07-launchpad-grid.png), [08](phase4/08-launchpad-tabs.png), [14](phase4/14-launchpad-page2.png) |
| Search-to-filter, folder merge, open, rename | works | [09](phase4/09-launchpad-search.png), [10](phase4/10-launchpad-folder.png), [13](phase4/13-launchpad-rename.png) |
| Context menu, uninstall confirm, toast | works | [11](phase4/11-launchpad-menu.png), [12](phase4/12-uninstall-confirm.png) |
| Layout persists across restarts | works | [15](phase4/15-launchpad-persisted.png) |
| Uninstall of a system package | Windows refused it; Macoz showed the failure | log |

Idle (release): spotlight **0.00 %** CPU, 19.7 MB; all Macoz processes together 0.63 % of one core.

## Not verified

1M-file index latency; uninstall of a removable Store app and of a Win32 app through the ARP string
(the VM has almost none); real shell PDF thumbnails (the Windows.Data.Pdf path is used); currency
rates (opt-in fetch not built); Everything integration (not built); dragging to a page edge to turn
the page; 125 % DPI and a second monitor; 4-finger pinch (Phase 5); the dock icon click path was seen
in the dock but not clicked in this run. Category sanity is host-tested on a 100+ app table, not on a
real PC's app list.

## Findings

1. Windows Search `FileAttributes <> 'hidden'` is not valid SQL there (0x80040E07); filter in code.
2. Build folders outranked real files until the noise penalty reached 250.
3. A hidden layered window skips `present`; call `unhide()` before the first render.
4. The main loop sleeps in `pump_one`; worker threads must post a message to wake it.
5. Running any guest command steals focus and closes Spotlight; the harness sets `MACOZ_NO_AUTOCLOSE`.


# Phase 5, slice 1 — snapping (2026-12-03)

VM: Windows 11 24H2 ARM64, one 1024x768 display. Host tests: 11 snap tests (layouts, gap, cycles,
drag zones, monitor transfer, binding parse).

| Check | Result | Evidence |
|---|---|---|
| Ctrl+Alt+U (top-left quarter) | window lands on the quarter, logged `TopLeft 0,26-512,357` | [03](phase5/03-top-left-quarter.png) |
| Ctrl+Alt+C (centre, 60 %) | 614x397 centred | [02](phase5/02-center-hotkey.png) |
| Ctrl+Alt+F (centre third) | `341,26-682,688` | log |
| Drag Notepad to the right edge | `RightHalf 512,26-1024,688` | [01](phase5/01-drag-to-right-edge.png) |
| Drag to the top-left corner | top-left quarter | [03](phase5/03-top-left-quarter.png) |
| Windows' own snap suspended while running | native snap no longer resizes first | log |

**Not verified:** the ghost preview itself (the zone is computed and the overlay is drawn, but no
screenshot caught it mid-drag); arrow-key hotkeys (the test harness can only type characters, so
only letter bindings were pressed); second monitor / Next-monitor; 125 % DPI; gap > 0; restoring
Windows' native snap after a crash (non-persisted, so next sign-in); apps running as administrator
(Windows refuses `SetWindowPos` from a normal process; the log says so).

**Finding:** the test console sits over the screen, so `drag.ps1` needs `-focus Notepad` to hide it
or the drag lands on the console.


# Phase 5, remaining items (2026-12-03)

Same VM (Windows 11 24H2 ARM64, one display, no touchpad). Host tests: 253 in `macoz-core` (mission grid,
MRU order, gestures, hot-corner dwell, desktop-list parsing).

| Check | Result | Evidence |
|---|---|---|
| Ctrl+Alt+M Mission Control: Spaces bar with desktop picture, "+" button, window grid, titles, selection ring | works, opens in about 0.9 s (captures dominate) | [04](phase5/04-mission-control.png) |
| Ctrl+Alt+E App Exposé: only the front program's windows | works | [05](phase5/05-app-expose.png) |
| Click a tile closes Mission Control and brings that window forward | works | log + screen |
| Esc closes it | works | screen |
| Hot corner (top-right = Mission Control, 300 ms dwell) | opened Mission Control | log |
| Switcher: Alt+Tab taken over (opt-in hook), Tab press opens, 7 cards laid out, releasing Alt commits the second window | open/render/commit logged | log (no screenshot, see below) |
| Traffic lights over the front window's title bar | drawn at the right place; click not tested | earlier screenshots |
| More than one desktop on 24H2: Spaces turns itself off, bar hidden, grid still works | works | [06](phase5/06-mission-control-no-spaces.png) |
| Snap, ghost, hotkeys | see slice 1 above | |

**Not verified:** the switcher on screen (the guest test harness stalled whenever Alt was held while it
took a screenshot, so there is a log trail but no picture); touchpad gestures (no precision touchpad, so
the HID reading code in `touchpad.rs` has never run); title-bar recolouring (enabled once; no visible
difference on a light-theme VM, dark theme untested); traffic-light buttons' close/minimize/zoom clicks;
Ctrl+Win desktop switching and "+" (Windows 24H2 made the count uncheckable, see finding 2); switching
Windows' own snap back on a crash; any non-ARM64 build; gestures on 3 touchpads (the plan's bar).

**Findings**
1. `PrintWindow` waits for the target. A stalled window froze the window manager, and with the Alt+Tab
   keyboard hook installed that stalled typing system-wide and left the VM's guest agent unreachable
   (two forced restarts). Captures now run on a helper thread with a time budget and skip windows
   `IsHungAppWindow` reports.
2. Windows 11 24H2 no longer writes `VirtualDesktopIDs` under `HKCU\...\Explorer\VirtualDesktops`, only
   unordered `Desktops\{guid}` keys. With more than one desktop Macoz cannot map an index to a desktop
   from public data, so Spaces reports `Support::None` and hides its UI.
3. Alt+Tab and Ctrl+Alt+Tab cannot be registered with `RegisterHotKey`; the default is Alt+` and an
   opt-in keyboard hook handles Alt+Tab itself.
4. The package-installed `macoz-panels.exe` in the VM is an old build; it rejects any newer config section
   (`deny_unknown_fields`) and resets `config.toml` to defaults. Panels are disabled in the VM config
   while testing; the package needs rebuilding for a full run.
5. `utmctl file push` leaves a file locked in the guest if interrupted; `sync-to-vm.sh` now uses a fresh
   file name each time.
6. Test debris left in the VM: two extra virtual desktops (from clicking "+"), config with panels off.


# Phase 6 — system look, settings app, polish (2026-12-03)

Same VM (Windows 11 24H2 ARM64). Host tests: 284 in `macoz-core` (theme maths, sunrise/sunset for Tashkent,
settings model, page model, i18n completeness, look assets, typed restore ledger).

| Check | Result | Evidence |
|---|---|---|
| First run opens the walkthrough by itself; Next/Back/Done; Done marks `onboarded` | works | [01](phase6/01-onboarding-welcome.png) |
| Settings pages show the right fields, controls change `config.toml` at once | works (found and fixed a bug where every row showed the first field) | [02](phase6/02-settings-appearance.png) |
| Dark + accent `#0a84ff` + Macoz cursors, sounds and wallpaper applied to Windows from the settings app | wallpaper and dark apps changed on screen; 24 registry values changed | [03](phase6/03-appearance-applied-to-windows.png) |
| **Restore Windows defaults** (confirm, then `macoz-restore`) | wallpaper and theme back | [04](phase6/04-restore-page.png), [05](phase6/05-after-restore.png) |
| **Registry diff, before applying vs after restore** (cursors, desktop, sound scheme, personalize, accent, DWM) | **IDENTICAL**; restore ledger empty | `guest-regdiff.ps1` |
| UI Automation: a real UIA client lists every control with a name, role, position and focus | 14 elements, switch state in the name ("Start when I sign in, On") | `guest-uia.ps1` |
| Language set to Uzbek: titles, sidebar, rows, notes, buttons | all translated | [06](phase6/06-settings-uzbek.png) |
| Idle cost, release build, panels off, 25 s after start | **0.47 %** of one core in total; shell 6.2 MB, dock 11.1, menu bar 10.4, search 9.8, window manager 9.8 | `guest-idle-all.ps1` |

**Not verified**
- Narrator reading the window (a UIA client sees it; no screen reader ran).
- High contrast mode (the palette exists; the VM was not switched to a high-contrast theme).
- The sunrise-sunset switch happening at dusk (the maths is host-tested; no clock was moved in the VM).
- Mica / Acrylic on a foreign window (setting is wired and gated on the build; not looked at).
- Cursor and sound files being used by Windows (the registry values were written and reverted; the cursors were not
  looked at, no audio in the VM).
- Light theme of the settings app; the second language beyond the settings app.
- The idle figure is with panels off and two hot corners configured (the corner check is why the window manager shows
  0.16 %); the full set with panels needs a rebuilt package (finding 3).
- Uninstall (Phase 7).

**Findings**
1. A `const` table of fields copies on every use, so `ptr::eq` on its elements never matched and every row looked
   like the first; the table is now a `static` and a test pins the General page's three fields.
2. Windows' own `TranscodedImageCache` changes when the wallpaper does; it matched again after restore here, but it is
   Windows' to regenerate, so "identical" means the keys Macoz wrote, plus what the diff covers.
3. The package-installed `macoz-panels.exe` still rejects newer config sections; rebuild the package before testing
   panels with the new config.
4. `RegisterHotKey` cannot take the settings app's close key, and Esc closes the walkthrough, which marks it done:
   closing early is treated as "seen" so it does not come back every start.


# Phase 7 — release engineering (2026-12-03)

Same VM (Windows 11 Pro 24H2 arm64). Host tests: 304 in `macoz-core` (SHA-256 vectors, installer payload,
update rules, crash-report scrubber).

| Check | Result | Evidence |
|---|---|---|
| Release build of the whole workspace and one packed installer (8 programs, 20.5 MB) | built in the VM | `install-test.sh` |
| `Macoz-setup.exe --silent` on a PC with no Macoz files and no settings | installs per user, no prompt; adds 9 files, the Apps & features entry, the install marker, the sign-in entry and a Start menu shortcut; Macoz starts and the first-run walkthrough opens | [01](phase7/01-installed-and-running.png) |
| All Macoz programs running after install | 7 of 7 | `tasklist` |
| `macoz-setup.exe --uninstall --silent --purge` | everything quit; restore tool ran; nothing left running; shortcut, registry entries and folder removed | `guest-install-state.ps1` diff |
| **Registry keys and folders before install vs after uninstall** (Run, Uninstall, `Software\Macoz`, `Programs`, Start menu, `%APPDATA%\Macoz`) | **identical** (the second run, after the folder-removal fix) | `guest-regdiff.ps1` |
| Panic report from a deliberate panic with a fake path, program and window title | written to `crashes\`; path, program, title removed; Macoz source paths kept | below |
| App zoo (Notepad, Calculator, Explorer, Command Prompt, PowerShell, Control Panel, Task Manager, Character Map) opened with Macoz running | no Macoz process lost, no panic, no crash report | `guest-zoo.ps1`, [02](phase7/02-app-zoo.png) |

The scrubbed report from the deliberate panic read: `message: test panic while opening <path> in <program>,
title: "<hidden>"`, with `crates\macoz-settings\src\main.rs:423` as the location.

**Not done, and why**
- **Code signing, SmartScreen reputation, Defender submission:** need a certificate and a publisher identity.
  The plan is in `docs/release.md`; `scripts/package.ps1 -Sign` and `release.yml` are written and **have never run**.
- **Velopack, delta updates, the update downloader:** not adopted / not built (`knowledge.md` #43). The decision
  rules and feed format are built and tested.
- **Crash-report upload:** deliberately absent; there is no server and reports stay on disk.
- **Compatibility matrix:** one row run (Windows 11 Pro 24H2 arm64, 100 % DPI, one monitor, no touchpad). The rest
  are listed with honest status in `docs/compatibility.md`.
- **Fresh image, WebView2 removed:** the VM was not re-imaged. WebView2 is not used by Macoz, so the question
  no longer applies; "clean machine" here means no Macoz files or settings.
- **App zoo:** Chrome, Firefox, Edge, Telegram, Discord, Office, Spotify, Steam, a full-screen game, VS Code and a
  UWP/MSIX app are not installed in the VM, and Edge, Paint and WordPad were missing; only Windows' own programs ran.
- **Signed MSIX / notification panel through the installer:** the installer installs a `Macoz.Shell.msix` only if
  the payload carries one; none was built (no certificate), so that path never ran.
- **Licensing:** undecided.
- **A stranger without instructions:** nobody but the test harness has done this; the VM run is the nearest check.

**Findings**
1. The first self-delete of the install folder failed: Rust quoted the `cmd /C` command line and `cmd` rejected it.
   `raw_arg` fixed it; the second run left nothing behind.
2. A path with spaces ("secret plan.docx") leaked its tail through the scrubber; it now absorbs up to four words
   until one with a file extension, and a test pins it.
3. A user called "macoz" turned Macoz's own crate names into `<private>`; the name "macoz" is no longer treated
   as private.
4. `guest-zoo.ps1` counted a log line that says "panic hotkey registered" as a panic; the match is now case-sensitive.


# Phase 8 — bar SDK and automations (2026-12-03)

Same VM (Windows 11 Pro 24H2 arm64). Host tests: 323 in `macoz-core` (the SDK hub and frame codec, base64, the
automation parser and scheduler) and 3 in `macoz-sdk` (client against a fake stream).

| Check | Result | Evidence |
|---|---|---|
| Demo plugin connects to the bar's pipe | `Welcome { approved: false }` | `demo.log` |
| Approval question names the program's real file path | shown, nothing drawn until answered | [01](phase8/01-approval-prompt.png) |
| After **Yes**: the plugin's item (a blue dot) appears in the bar and the plugin hears `Approved` | works | [02](phase8/02-plugin-item-in-bar.png) |
| Click the item: its menu opens as a native menu under the bar | works | [03](phase8/03-plugin-menu.png) |
| Choose *Say hello*: the plugin receives `MenuCommand("hello")`; choose *Quit the demo*: it receives `quit`, exits, and its item leaves the bar | works | `demo.log`, screen |
| Automation hotkey rule (`ctrl+alt+9`: open Notepad, wait, snap left) | ran; Notepad opened and was snapped | [04](phase8/04-automation-hotkey-and-opened.png) |
| `when_opened = "notepad.exe"` rule | ran when Notepad's window appeared | `windows.log` |
| Timed rule (`at`, a minute or two ahead) | ran once at its time (`Show(Search)`) | `windows.log` |
| File re-read when it changes | rules reloaded each minute (`automations loaded rules=3`) | `windows.log` |

In the hotkey test both rules snapped the same window, left then right: a rule that starts while another is
running queues behind it (documented), and the later snap wins.

**Not built:** the file manager, calendar and mail integrations, phone pairing, Stage Manager layouts, the widget host,
a widget/plugin gallery, `label` drawing on plugin items, non-Rust bindings.

**Not verified:** the app-menu path with a real window (the bar finds an app menu by the connecting process's id; the
demo has no window, so only the hub's lookup is unit-tested); two plugins at once; a plugin that stops reading; a plugin
from a different user or over the network (the pipe's access list says no; not attempted); `appearance` steps and
`open` steps with web addresses; day-of-week limits; a PC sleeping through a timed rule.

**Findings**
1. PowerShell's `Set-Content -Encoding UTF8` writes a byte-order mark; the first automations parser rejected it. The parser
   now ignores a leading BOM (a test pins it). Notepad does the same, so real users would have hit it.
2. `cargo build --workspace --examples` builds *only* the examples, not the programs, so the VM kept running stale
   binaries until `--bins` was added; the test scripts now pass both.
3. A synchronous pipe handle serialises reads and writes, so the pipe uses overlapped I/O and one wait for either.


---

# Phase 9 — Full Shell Mode (2026-12-04, VM `lumen-win11`, Windows 11 build 26300 arm64)

Run in the UTM VM only. The VM's guest agent died, so the build and every command went in through the keyboard
(Win+R, small typed commands that fetched a script from the Mac) and every result was read from screenshots and
uploaded log files. No physical PC.

| Check | Result | Evidence |
|---|---|---|
| Watchdog rules, 20 forced start-up failures with stand-in programs | 20/20 ended at a running stand-in Explorer, 2.2–2.8 s each | `scripts/vm/guest-guard-test.ps1` |
| Real sign-in with `macoz-guard` as the Winlogon shell | Windows started it; Macoz's bar and dock ran with no Explorer | [03](phase9/03-full-shell-running.png) |
| Ctrl+Alt+Shift+L | quit Macoz, started Explorer with wallpaper and icons (six times) | [04](phase9/04-panic-hotkey-back-to-explorer.png) |
| Wallpaper drawn by Macoz, auto-hiding dock | works | [05](phase9/05-full-shell-wallpaper-dock.png) |
| Work area | `Screen.WorkingArea` = 0,26,1024,742 (bar reserved); a maximized File Explorer starts under the bar | [06](phase9/06-file-explorer-maximized.png) |
| Window switcher (Win+Tab) | opened with a preview and title | [07](phase9/07-full-shell-switcher.png) |
| Desktop right-click menu; New Folder | menu shown; the folder appeared as an icon | [08](phase9/08-full-shell-desktop-menu.png), [09](phase9/09-full-shell-desktop-icons.png) |
| Notepad > Open | common file dialog works | [10](phase9/10-full-shell-file-dialog.png) |
| Start-up programs | after the fix: `start-up programs started started=2`; OneDrive's notification icons appeared in the bar | [11](phase9/11-full-shell-tray-icons.png) |
| Packaged app (Outlook) from the dock | launched; its notification icon appeared | [12](phase9/12-full-shell-packaged-app-and-tray.png) |

**Bugs found by running it**
1. `macoz-desktop` (and the Settings toast) used timer id 1, which `LayeredWindow` keeps for its frame timer: a debug
   assertion killed the desktop at once, so the desktop was black. Both moved to id 2.
2. Without Explorer `ShellExecute` cannot open `shell:AppsFolder\...` items: packaged apps (Outlook, Macoz's own
   panels package) failed, and the shell retried the panels every 16 s. Opening now falls back to
   `IApplicationActivationManager`, then to the program's real path.
3. Explorer starts the `Run`/`RunOnce` keys and Startup folders; nothing did in Full Shell Mode. `macoz-shell` now
   does, once per sign-in (flag in `HKCU\Volatile Environment`), skipping what the user turned off.
4. The shell logged "Explorer restarted; re-applying shell state" when it received its own `TaskbarCreated`
   broadcast, and tried to add a tray icon to a taskbar that is itself. Skipped in Full Shell Mode.
5. The taskbar window's handler panicked with `RefCell already borrowed` at start-up (twice before the shell came
   up) when a program's appbar message arrived while the handler was waiting on another program: the work-area change
   was *sent* to every window. It is now posted, and a re-entrant message is answered "not handled".
6. A running `macoz-guard` (it supervises Explorer for the whole session) locks its exe, so a rebuild in the same
   session failed; the test script renames the running exe first.

**Not verified**
- Clicks on mirrored notification icons reaching their programs; icon menus and tooltips.
- The appbar *reply* path (rectangle written back into the caller's shared memory).
- Windows Settings (`ms-settings:` and the Settings app): **does not open** in Full Shell Mode; no error.
- Spotlight's web-search result shows a Windows error box (partly off-screen, top-left) in this VM, which has no
  browser; not diagnosed.
- Desktop: double-click open, Delete/Properties menu items, drag and drop, multi-monitor.
- Alt+Tab (the low-level hook path), Win+E/Win+R/Win+L/Win+D (Explorer handles Win+R and Win+D; they do nothing now).
- Windows' own system tray (volume, network, battery) is gone; Control Center covers part of it.
- Safe Mode, `guard.disabled`, `macoz-restore` from Task Manager, 20 forced failures with the real shell.
- Physical hardware, x64, any other Windows build.

**Harness findings:** the UTM guest agent stops answering (`Port is not connected`) and cannot be revived without a
reboot; typed keystrokes get dropped or repeat when the guest is busy right after boot (`scripts/vm/vmtype-slow.sh`
sends small chunks); a stuck Shift is cleared by sending Shift+key twice; pushing 59 MB through the agent stalls, so
the sync leaves out `docs/`, `design/` and `.claude/`.
