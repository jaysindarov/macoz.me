# plan.md — Project Macoz development plan

> Target: **Windows 11 Home + Pro, build 22000+, x64 + arm64.** Windows 10 is out of scope.
> Read `knowledge.md` first (stack, API map, hard constraints, safety rules).
> §15 of that file is the element-by-element feature inventory taken from the reference
> screenshots in `design/reference/` — that inventory is what these phases implement.
> Phases are ordered so each one ships something usable on its own.
> Rule: **no phase is "done" until its exit criteria pass on a real Windows 11 machine.**

Legend: `[ ]` todo · `[~]` in progress · `[x]` done · **R:** risk · **X:** exit criteria

---

## Phase 0 — Foundations (1–2 weeks) — **in progress**

> Scaffolded and committed 2026-11-30. Typechecks, lints and formats clean for
> **both** `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` (checked from macOS —
> checking does not link), and `macoz-core`'s 7 unit tests pass. **Never linked or run**:
> that needs Windows. Everything still unticked below needs Windows hardware, a designer,
> or money.

Goal: a signed-ish, installable, do-nothing tray app that builds on CI, plus the
design system. Nothing visual yet. This phase prevents 80% of later pain.

- [ ] Set up the Windows dev box (Parallels Win11 arm64 and/or physical x64 laptop);
      install Rust stable MSVC, VS Build Tools, Windows SDK, WebView2 runtime
- [ ] **Build the VM test bench now, not at release** (`knowledge.md` §17.5):
      Win11 Home 24H2, Win11 Pro 24H2, Win11 22H2, and one 21H2 image for the
      no-Mica + classic-tray path. 21H2 is the one that catches capability-gating bugs
- [ ] **Take a snapshot of every VM before Macoz ever touches the shell**
- [x] **`macoz-winapi::caps`** — the OS capability module (`knowledge.md` §17):
      `RtlGetVersion` build detection, feature probing over version checks, `Caps` struct,
      `managed_device` policy detection. Built once at startup, immutable, queried everywhere.
      Nothing else in the codebase is allowed to check a Windows version
- [x] Lint/CI guard: fail the build on any `#[cfg]` or literal build-number check outside
      `macoz-winapi::caps`
- [x] `tokens.json` carries one material set with a `mica` → `acrylic` → `custom`
      resolution chain, picked from `caps` at startup
- [x] `git init`, Cargo workspace, crate skeletons per `knowledge.md` §4
- [x] `macoz-winapi` crate: the only `unsafe` crate; `#![forbid(unsafe_code)]` everywhere else
- [x] `macoz-core`: config (`config.toml` + serde), logging (`tracing` to file), paths,
      error types — *hot reload and the token loader land with the first surface*
- [~] Named-pipe IPC: versioned message enum **defined** (`macoz_core::ipc`); server and
      client transport land with the first surface in Phase 1
- [x] `macoz-shell`: tray icon, quit, autostart toggle, **panic hotkey Ctrl+Alt+Shift+L**
- [x] `restore.json` write-through module + `macoz-restore.exe` stub (safety rules §11)
- [x] GitHub Actions: `windows-latest`, build x64 + arm64 from one tree, clippy, fmt, tests
- [ ] Installer probes for WebView2 and chains the Evergreen bootstrapper if absent —
      preinstalled on Win11, but removable by users and enterprise images
- [x] `design/tokens.json`: colours (light/dark), radii, blur levels, type scale,
      spring constants, spacing grid — consumed by Rust *and* CSS
- [ ] Figma pass on dock, menu bar, widget canvas, Launchpad — matched to
      `design/reference/` — exported to `design/`
- [ ] Source the licensed assets: Inter, mono font, base glyph set; `assets/LICENSES.md`
- [ ] Commission the original icon set (long lead time — start it in Phase 0, not later)

**R:** arm64-only testing hides x64 bugs — CI must build both from day 1. Developing
only on 24H2 hides the 21H2 capability-gating bugs.
**X:** `cargo build --release` green on CI for both arches; **the same binary** installs,
autostarts, shows its tray icon and restores cleanly on uninstall on Win11 Home, Win11 Pro
and the 21H2 image; `caps` reports correct values on each; panic hotkey works everywhere.

---

## Phase 1 — The Dock (4–6 weeks) — **in progress** ← **first shippable product**

> **Shell services built and tested on real Windows** (2026-12-01, Windows 11 24H2 ARM64 VM):
> taskbar coexistence, Explorer-restart watchdog, window registry, app inventory, icons,
> tray host, panic hotkey, `macoz-restore`. Every check passes after six fixes. Full results:
> [`docs/phase1-test-report.md`](docs/phase1-test-report.md).
> **Dock v1 built and tested on Windows** (2026-12-02): pinned + running items, magnification,
> launch / focus / minimize, crash restart, Explorer-restart recovery, 0.00 % idle CPU. Five more
> fixes; see the report. Remaining: menus, stacks, trash, badges, previews, polish.

Reference: `design/reference/02-dock.webp`. The single highest-impact surface; ship it
standalone as the proof of craft.

Core
- [x] Auto-hide the Windows taskbar via `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE)`
      on primary + `Shell_SecondaryTrayWnd` monitors; restore on exit. Never kill Explorer
- [x] Explorer-restart watchdog: handle the `TaskbarCreated` broadcast and re-apply state
- [x] Appbar: the dock reserves its edge, renegotiates on `ABN_POSCHANGED`, re-registers after an
      Explorer restart, releases it on exit (module: `ABM_NEW`/`ABM_QUERYPOS`/`ABM_SETPOS`/`ABM_REMOVE`, removal on
      drop, thickness pinned after Windows slides the bar). The **dock process registers
      it** once it exists — reserving space with nothing drawn in it would just shrink
      the desktop
- [x] App inventory service from `shell:AppsFolder` (Win32 + UWP), launch by
      AppUserModelID, icons via `IShellItemImageFactory` (not `SHGetFileInfo`, which caps
      at 32px and ignores packaged apps), PNG disk cache keyed by app id + size
- [x] Window registry service: `RegisterShellHookWindow` events + `EnumWindows` seed;
      filter `DWMWA_CLOAKED` ghosts; map HWND → app identity → process
      *(both services live in `macoz-shell` — Phases 2, 4, 5 depend on them)*

Visual parity with the reference
- [x] Renderer: **v1 is software** (`tiny-skia` into a layered window, `knowledge.md` #24):
      rounded translucent slab, pinned items, drop shadow, hover labels. Backdrop blur needs the later GPU path
- [x] Running-indicator dots under active apps (window→app matching rules in `macoz_core::dock`)
- [~] **Separators**: pinned │ running done; minimized + Trash section with those features
- [ ] **Notification badges** (the red "1") — per-app unread counts from the Phase 3
      notification listener; stub the count source until then
- [ ] **Minimized window thumbnails** in their own section — capture the last frame with
      `PrintWindow` *before* minimize (a minimized window's live DWM thumbnail is blank)
- [ ] **Stacks**: pin a folder (Downloads, Documents); fan / grid / list views, recents sort
- [~] **Trash done**: Recycle Bin at the right end after its own separator, full/empty icon
      kept live by shell change notifications, click opens it, menu has Open and Empty Recycle
      Bin (Windows confirms). Still to do: drop-to-delete via `IDropTarget`, "Put Back"
      (`docs/phase1/13-dock-trash-full.png`)
- [~] Motion: **magnification curve + springs, launch bounce done**; open/close, genie minimize to do —
      all driven by `tokens.json` spring constants

Interaction
- [x] **Dock steps aside for the Windows taskbar**: when the auto-hidden taskbar slides up, the
      dock rises above it and comes back down when it hides (user's choice, 2026-12-02;
      `docs/phase1/09-dock-steps-aside.png`)
- [x] Hover labels: name pill above the hovered icon, rides magnification, shortened with an
      ellipsis past 320 px (`docs/phase1/10-dock-hover-label.png`). Text via `ab_glyph` and
      system fonts for now (#27); shaping for Arabic/Indic names still to do
- [~] **Click to launch/focus/minimize done; right-click menu done** (window list, Keep in Dock,
      Open/Quit; `docs/phase1/11-dock-context-menu.png`). **Drag to reorder done**
      (pinned items; drag well above the dock to remove; `docs/phase1/14-…`, `15-…`).
      Still to do: Open at Login, middle-click new instance, drag a running app in to pin it
- [x] **Add apps easily**: on first run the dock starts with the apps pinned to the Windows
      taskbar (not a fixed list); drop a program or a shortcut to one on the dock to pin it
      where it lands, including programs with no Start-menu entry (`path:` pins)
      (`docs/phase1/16-…`, `17-…`). Still to do: a gap that opens under the pointer while
      dragging (needs `IDropTarget`), a searchable "Add app" list, dropping folders, re-import
- [ ] Drag-and-drop files onto dock items to *open* them with that app, and onto the Trash to
      delete (`IDropTarget` + `ShellExecuteEx`); dropping programs to *pin* them is done above
- [ ] Hover previews via `DwmRegisterThumbnail`
- [~] **Auto-hide, size and magnification done; position left/right not done.** `config.toml`
      is re-read while the dock runs (icon size, magnification, auto-hide, monitor, pins apply
      within a second; a typo is logged and ignored, the file is never touched). Auto-hide slides
      the dock below the edge, reserves no screen space, and reveals it when the pointer reaches
      the bottom edge (`docs/phase1/18-…`). **Deferred to the dock-polish pass:** left/right
      placement (needs a vertical layout and renderer) and a settings window (Phase 8) —
      neither blocks the menu bar
- [~] **Multi-monitor:** `monitor = "primary"` (default) or `"focused"` (the dock follows the
      window in front); the choice, the move and the screen-edge reservation per monitor are
      written and host-tested; display-size and scale changes (100 % ↔ 125 %, 1024×768 ↔
      1280×1024) were tested live. **Not yet run on two real monitors** — checklist A in
      `docs/testing-on-windows.md` §7
- [x] Fullscreen detection via `ABN_FULLSCREENAPP` → hide dock, show it again after: tested
      (found and fixed a repaint that re-showed the hidden dock)
- [ ] 21H2 pass: no Mica — acrylic or our own `wgpu` backdrop, verified side by side
      (needs a Windows 11 21H2 machine or VM — checklist B)
- [~] Measure against the perf budget (`knowledge.md` §10): release build in the VM passes (see
      report). Accelerated soak in the VM passed: 24 cycles of Explorer restarts, display changes,
      full-screen windows and app launches, no growth after the first launch
      (`docs/phase1/soak-2026-12-02.csv`). **Still needed: 24 hours on real hardware and the
      oldest PC available** — checklist C, with `scripts/windows/collect-macoz-stats.ps1`

**R:** always-on-top fights other always-on-top apps and the real taskbar re-asserting
itself after an Explorer restart — the watchdog above is not optional.
**X:** on **21H2 and 24H2**, the dock survives 24 h uptime, Explorer restart, monitor
hot-plug, DPI change, a fullscreen game session, and log-off/log-on, with the taskbar
fully restored on quit. Side-by-side screenshots on both builds are visually identical.

---

## Phase 2 — Menu bar + status items (3–4 weeks)

Reference: `design/reference/01-menubar.png`. Be honest about what it is: a status bar,
not per-app menus (`knowledge.md` §7.1, §15.1).

- [~] **Top appbar done** (reserves 26 px, follows display size/DPI and a 125 % scale change, hides
      for full-screen apps, re-registers after an Explorer restart; `docs/phase2/01-…`, `10-…`).
      **Monitor:** `menubar.monitor = "primary"` (default) or `"focused"` (follows the window in
      front, like the dock). **Auto-hide:** `menubar.autohide = true` slides it away, reserves no
      space and reveals it at the top edge (`docs/phase2/11-…`). Settings reload live. **Not
      done: a bar on every monitor at once** (one window per screen; needs a second display to
      test) and the second-monitor behaviour itself, untested
- [x] **Clock + date + popover calendar**: `Wed 2 Dec  10:50 AM` (follows Windows' 12/24-hour
      setting); click it for a month grid with today highlighted, previous/next month, the
      title returns to today, week starts on Windows' first day of the week
      (`docs/phase2/03-menubar-calendar.png`). Day and month names are English only for now
- [~] **Built-in status items done**: Bluetooth, volume, input language, Do Not Disturb (shown
      while on), network (Wi-Fi bars / wired / offline), battery % + charging bolt, Spotlight
      and Control Center glyphs, in the reference's order; items a PC cannot have are left
      out; a click opens the matching `ms-settings:` page
      (`docs/phase2/02-menubar-status-items.png`). Spotlight and Control Center do nothing
      yet (Phases 4 and 3); values refresh every 10 s, event subscriptions would be cheaper
- [x] **Privacy indicators**: an orange (microphone), green (camera) or blue (location) dot
      while an app uses the sensor, read from Windows' own `ConsentStore` records every 2 s;
      hover a dot for the app names (`docs/phase2/04-menubar-privacy-dots.png`). Tested by
      writing real consent records in the VM, since it has no camera or microphone
- [~] **Third-party status items — mirror mode** (built for the Windows 11 XAML tray; the
      21H2 classic-toolbar path is not built):
      - [x] **Icons, names and the running check** from `HKCU\Control Panel\NotifyIconSettings`
            (Windows keeps a PNG snapshot, the executable and the tooltip per icon), kept to
            programs that are running; Windows' own and Macoz's icons are left out
            (`docs/phase2/05-…`)
      - [x] **Left click** → UI Automation `Invoke` on the real tray button (opens the app's own
            flyout); an icon in the hidden-icons flyout is reached by opening that first
      - [x] **Right click** → the real button is focused and sent the Menu key: its own context
            menu appears (`docs/phase2/06-…`)
      - [x] Fails safe: the work runs on a worker thread, Explorer being dead gave "not found"
            and the bar stayed responsive; `menubar.tray_mirror = false` turns it off
      - [ ] 21H2 (build 22000) path: classic `ToolbarWindow32` — not built, no 21H2 machine yet
      - [ ] Live icon changes (a tray icon that animates or changes); the snapshot is taken
            when Windows last saved it
      - [x] **Hide an icon**: `menubar.hidden_tray_icons = ["OneDrive.exe"]`, applied live
      - [ ] Order as in the tray, Windows' own icons (Security, update)
- [x] **App-name chip + Macoz commands menu**: a Macoz mark at the far left opens About,
      Open Settings File, Show Log Folder, Lock Screen, Sleep, Restart…, Shut Down…, Log Out…,
      Quit Macoz (the ones that close programs ask first, with No as the default); the app
      name opens Hide / Quit for the app in front. Windows' own hosts get names ("Start", not
      `StartMenuExperienceHost`) (`docs/phase2/07-…`, `08-…`, `09-…`). Restart, Shut Down, Log
      Out, Lock and Sleep were **not run** in the VM
- [~] Shared popover framework: **v1 inside the bar's own window** (light-dismiss on an outside
      click or Escape, shadow, hangs from its item); backdrop blur and springs still to do — to
      be reused by Phase 3
- [ ] Experimental: UIA menu extraction for apps that expose a real MenuBar; off by
      default, labelled as experimental in the UI itself
- [x] Status-item plugin API sketch: `docs/status-item-plugin-api-sketch.md` (design only)

**R:** mirror mode is the most Windows-version-fragile code in the product. It must fail
to "no status items", never to a crash or a hang (never block the UI thread on a
cross-process read).
**X:** menu bar + dock coexist, maximized windows fit exactly between them at every DPI;
at least Telegram, Discord, Steam and one Qt app's tray icons mirror and respond to
clicks **on both the XAML and the classic tray path**.

---

## Phase 3 — Notification Center, Widgets & Control Center (5–6 weeks)

Reference: `design/reference/03-notification-center-widgets.webp`. **Do the MSIX
packaging work at the start of this phase**, not the end — it changes how everything
launches and debugs. Report: `docs/phase1-test-report.md`, "Phase 3". Screens: `docs/phase3/`.
**Legend for this phase:** `[x]` built and run in the VM; `[~]` built and host-tested, but the VM
has no hardware to run it on (said plainly on each line).

Packaging + notifications
- [x] MSIX package identity + `userNotificationListener` capability (`packaging/`,
      `scripts/windows/macoz-package.ps1`, `docs/packaging.md`); test certificate only
- [~] `UserNotificationListener`: access, history, group by app, dismiss one/all and click
      through to the source app **run in the VM**; the *denied* and *policy-blocked* states are
      host-tested only (the consent registry value does not deny it, and there is no domain-joined image)
- [x] Per-app unread counts reach the dock badges (`badges.json`, `docs/phase3/03-dock-badge.png`)
- [x] Notification Center panel: grouped stacks, "show N more", clear all, Focus toggle

Widget framework
- [x] Widget host: 2-column canvas, S / M / L, drag-reorder, resize, **Edit** mode, per-widget
      settings (flip 12/24 h, °C/°F, weather on/off, photo folder in `widgets.json`), layout saved
      in `%APPDATA%\Macoz\widgets.json`; the panel scrolls when taller than the screen
- [~] Built-in widgets (all draw; what each needs from hardware is noted):
      - [~] Battery rings — laptop battery plus paired Bluetooth devices that report
            `BatteryLifePercent`; classic headsets show "unknown". No battery or Bluetooth in the VM
      - [x] Calendar month grid (events deferred — Windows has no system calendar API)
      - [~] Weather + hourly strip — opt-in, coarse location, 0.1° rounding, Open-Meteo. Parser
            host-tested; live fetch only as far as the VM has internet
      - [x] Analog clock + flip clock
      - [x] Photos (local folder; JPEG and PNG)
      - [~] Now Playing (`GlobalSystemMediaTransportControlsSessionManager`) — no media in the VM
- [x] Widget SDK shape written down (`docs/widget-sdk-sketch.md`, design only)

Control Center
- [x] Appearance (dark/light) and Focus toggles, reflecting a change made elsewhere within one tick
- [~] Wi-Fi toggle + network list, Bluetooth toggle + paired devices — no radios in the VM; the
      panel hides what the PC cannot do
- [~] Volume slider, mute, **per-app mixer** (`IAudioSessionManager2`); the output picker opens
      Windows' Sound page (switching the default device needs an undocumented interface). No audio device in the VM
- [~] Brightness: WMI for the internal panel, DDC/CI for external; **hidden** where unsupported (it
      is hidden in the VM, which is the only path run)
- [~] Now Playing tile with title, artist and transport. **Album art and a scrub bar are not done**
- [~] Keyboard navigation: Tab, arrows, Enter/Space, Escape, arrows move sliders, in both panels
      (works by polling keys, see `knowledge.md` §18). **Screen-reader exposure (UI Automation
      provider) is not done**: the panels are software-drawn bitmaps

**R:** external-monitor brightness (DDC/CI) is genuinely unreliable; notification access
can be denied by Group Policy on managed Pro machines (`knowledge.md` §17.4). Both need
graceful empty states, and the policy path must be tested on a domain-joined Pro image.
**X:** toggles reflect reality within 200 ms of a change made from Windows' own UI;
no polling loop faster than 1 s; widget layout survives restart and DPI change.
Open-panel CPU: 0.23 % (Notification Center), 0.47 % (Control Center), release, VM.
Status: Appearance and Focus follow a change in at most 250 ms (the tick); the 250 ms tick runs
only while a panel is open, nothing runs while closed (#36). Layout is stored in logical pixels.

---

## Phase 4 — Spotlight + Launchpad / Apps view (4–5 weeks)

Reference: the Applications grid in `design/reference/04-…webp`.

Spotlight
- [x] Global hotkey (`RegisterHotKey`, default Ctrl+Space, remappable), centred blurred
      window, show in < 50 ms
- [x] Providers behind one trait: Apps, Files (Windows Search `Search.CollatorDSO` SQL
      over `SystemIndex`), Calculator + unit/currency conversion, Settings pages,
      **Clipboard history**, Run-command, Web fallback
- [x] Ranking: local private frecency store, fuzzy match, provider weights
- [x] Quick-Look-ish preview pane: images, text, PDF first page, audio metadata
- [x] Keyboard-only flow; result actions (open, reveal in Explorer, copy path)
- [ ] (not built) Optional Everything integration only if installed and license-cleared (§8)

Launchpad / Apps view
- [x] Full app grid from the Phase 1 inventory; pages, search-to-filter, folders,
      drag-reorder, persisted layout
- [x] **Category tabs** (Productivity & Finance, Social, Developer Tools, Utilities,
      Entertainment, Creativity, Other) from: curated `categories.toml` → Start-menu
      folder / publisher / exe metadata heuristics → "Other" → user override by drag
- [x] Uninstall from the grid (ARP `UninstallString`, `Get-AppxPackage` removal),
      with confirmation
- [ ] Open from dock icon, hotkey (done) and 4-finger pinch (gesture lands in Phase 5)

**R:** a stale or disabled Windows Search index returns nothing — detect it and offer to
turn indexing on instead of showing an empty list.
**X:** app results painted < 80 ms after the first keystroke; file results < 300 ms on a
1M-file index; categories look sane for the top 100 Windows apps.

Phase 4 status (2026-12-03): built and run in the VM except the items below; report in
`docs/phase1-test-report.md`. Still open: Everything integration, currency rate fetch (opt-in UI),
the 4-finger pinch (Phase 5), 1M-file latency, a real removable-app uninstall, drag edge page-turn.

---

## Phase 5 — Window management, Spaces & gestures (5–6 weeks)

Reference: the Mission Control strip at the bottom of `design/reference/04-…webp`.

- [x] Snap/tiling engine (hotkeys + drag-to-edge ghost done; VM-tested 2026-12-03): halves, quarters, thirds, centre, maximize; keyboard shortcuts;
      drag-to-edge zones with a macOS-style ghost preview overlay
- [x] Foreign-window chrome without injection: `DWMWA_CAPTION_COLOR`, `DWMWA_TEXT_COLOR`,
      `DWMWA_WINDOW_CORNER_PREFERENCE` applied to other processes' HWNDs
- [x] Traffic-light overlay tracking the focused window's titlebar rect,
      mapping close/minimize/zoom to `WM_SYSCOMMAND`. Per-app blocklist, obvious kill switch.
      **2026-12-09:** replaces Windows' own buttons and is on by default (decision #46); classic
      title bars get a full macOS bar with a centred title
- [x] **Cmd-Tab switcher** with live thumbnails, macOS-styled (treat as required — the
      user runs AltTab on macOS today)
- [x] Spaces: `IVirtualDesktopManagerInternal` shim table keyed per Windows 11 build
      (CLSIDs changed at 22621 and again at 26100), with an "unsupported build" mode
      that hides all Spaces UI
- [x] Mission Control: full-screen grid of live DWM thumbnails, grouped by desktop,
      click to focus, drag between desktops, spring layout
- [x] **Spaces bar** with per-desktop thumbnails — cache a composite per desktop, since
      windows on other desktops are cloaked and thumbnail blank (`knowledge.md` §15.5)
- [x] App Exposé (the "Apps" button): same grid filtered to the focused app
- [x] Touchpad gestures via raw HID (`RegisterRawInputDevices` + `WM_INPUT`):
      3-finger up = Mission Control, 3-finger left/right = switch desktop,
      4-finger pinch = Launchpad. Detect precision touchpad; disable gracefully otherwise
- [x] Hot corners

Phase 5 status (2026-12-03): all items built. Deviations, each in `knowledge.md` #41:
Alt+Tab itself needs an opt-in keyboard hook (default hotkey is Alt+`); switcher/Mission Control pictures
are snapshots taken at open, not live DWM thumbnails; Spaces uses the registry, `IVirtualDesktopManager`
and Ctrl+Win shortcuts instead of the private `IVirtualDesktopManagerInternal` shim, so dragging windows
between desktops is not offered; on the 24H2 test VM Windows no longer writes the ordered desktop list, so
Spaces switches itself off ("unsupported build" mode, no bar) when there is more than one desktop;
gestures are written and host-tested but not run on a touchpad.

**R:** the phase most likely to break on a Windows update (virtual desktop internals) and
most likely to annoy anti-cheat (raw input, hooks). Both behind feature flags.
**X:** a Windows build bump with changed virtual-desktop CLSIDs degrades to "Spaces
unavailable" instead of crashing; gestures verified on 3 different precision touchpads.

---

## Phase 6 — System look, settings app, polish (3–4 weeks)

- [x] Settings app: macOS-System-Settings-style sidebar covering every surface, live
      preview, reset-to-defaults, visible **"Restore Windows defaults"** button
- [x] Theme engine: dark / light / auto (sunrise-sunset), accent colour propagated to
      Windows (`AppsUseLightTheme`, DWM accent) + `WM_SETTINGCHANGE` broadcast
- [x] Original cursor set, original sound scheme, original wallpapers — all reversible
      through `restore.json`
- [x] Rounded corners + Mica/Acrylic on our surfaces and on foreign windows via
      `DWMWA_*` (21H2: acrylic or our own backdrop instead of Mica, §17.3)
- [x] Onboarding: 60-second first run — dock position, notification access, dark/light,
      the panic hotkey, the restore tool
- [x] Accessibility: keyboard navigation everywhere, UIA provider labels, reduced-motion
      mode, high-contrast respect
- [x] Perf pass against every budget in `knowledge.md` §10
- [x] Localisation plumbing proven with one extra language

Phase 6 status (2026-12-03): all items built; deviations in `knowledge.md` #42. The settings app is native
(not Tauri); its live preview is real for the dock and the Windows look and "next start" for the rest;
rounded corners/Mica on **our own** surfaces are not possible (layered windows), only on foreign windows;
UIA, high contrast and keyboard navigation cover the settings app, not yet every Macoz surface; the
second language (Uzbek) covers the settings app, not the menu bar or dock text; uninstall (the installer)
is Phase 7, so the registry diff was run through the restore tool, not an uninstaller.

**X:** uninstall + `macoz-restore.exe` return the machine to bit-identical Windows
defaults, verified by registry diff.

---

## Phase 7 — Release engineering (2 weeks, overlaps Phase 6)

- [ ] Code-signing certificate; all binaries + MSIX signed
- [ ] Velopack update channels (stable/beta), delta updates, rollback
- [~] Opt-in crash reporting that strips window titles, file paths and app names
- [~] Installer UX: single `.exe` bootstrapper → MSIX, restore tool documented
- [~] Defender / SmartScreen reputation plan
- [~] Compatibility matrix, every row green before release:
      Win11 Home 24H2 · Win11 Pro 24H2 · Win11 Pro domain-joined · 23H2 · 22H2 ·
      21H2 · x64 + arm64 · 100–200% DPI · 1–3 monitors · laptop + desktop ·
      with/without precision touchpad
- [~] Clean-machine install test on a freshly imaged Win11 box with WebView2 removed
- [~] App-zoo smoke test (`knowledge.md` §15.7)
- [~] Docs site: what Macoz does, **what Windows will not let it do** (explicit),
      FAQ, uninstall guide
- [ ] Licensing/trial mechanics if paid

Phase 7 status (2026-12-03), `[~]` = partly, honest list in `docs/release.md` and `docs/compatibility.md`:
built and run: single-file installer and uninstaller (VM install, run, uninstall, registry and folder diff), scrubbed
local crash reports, update rules and feed, release script and CI files, docs pages. **Not possible from here and not
done:** code-signing certificate and signing, Velopack (deliberately not adopted, #43), the update downloader and
deltas, SmartScreen reputation, every compatibility row except Windows 11 Pro 24H2 arm64, a freshly imaged machine,
the app zoo beyond a few Windows programs, licensing (undecided). Reports/crash upload: none.

**X:** a stranger on a clean Windows 11 laptop installs, uses and uninstalls Macoz
without reading anything, and the machine is fine afterwards.

---

## Phase 8 — Later / optional (post-1.0)

- [ ] Finder-equivalent file manager (column view, tags, Quick Look) — a project of its own
- [~] Third-party widget + status-item SDK, published, with a gallery  (status-item SDK built and run; widget host not built; no gallery)
- [ ] Calendar/mail account integrations for the widgets (Graph, Google)
- [~] Stage-Manager-style layouts, Shortcuts-equivalent automation  (automations built and run; Stage Manager layouts not built)
- [x] "Macoz Menu SDK" so apps can publish a real menu to our menu bar  (protocol, bar side and client built; the live app-menu path is unit-tested only)
- [ ] Continuity-style phone pairing

Phase 8 status (2026-12-03): the bar SDK (`docs/sdk.md`) and automations (`docs/automations.md`) are built and were run in the
VM. Not built, with reasons in `knowledge.md` #44: file manager, calendar/mail integrations, phone pairing,
Stage Manager layouts, widget host.

---

## Phase 9 — Full Shell Mode (opt-in, high risk) — `knowledge.md` §16

Only start this once 1.0 is stable and Coexist Mode is proven.

- [ ] `macoz-shell.exe` registered as the per-user Winlogon shell
- [ ] Own `Shell_TrayWnd`: receive `Shell_NotifyIcon` directly → **perfect status items**,
      real tooltips and context menus, no scraping
- [ ] Provide desktop window, wallpaper, desktop icons, desktop context menu, drag-and-drop
- [ ] Provide Alt-Tab / Win+Tab replacements (Explorer's are gone)
- [ ] Verify file dialogs and Explorer file windows still work
- [ ] **Recovery, mandatory before any release:** watchdog restoring `explorer.exe` after
      N failed starts, `macoz-restore.exe` runnable from Task Manager → Run new task,
      documented Safe Mode path, tested on a VM with snapshots

**R:** a failure here is a black screen on someone's PC. Ship it behind a warning dialog,
a required reboot-recovery explanation, and nothing less.
**X:** 20 forced-failure tests (kill the shell process at startup) all recover to a
working Explorer desktop without user expertise.

Phase 9 status (2026-12-04, in progress; `knowledge.md` section 19 has the handover and section 12 decision #45):
- [x] Recovery watchdog `macoz-guard` + registration through the restore ledger + `macoz-restore` starting Explorer:
      20/20 stand-in forced failures and one real Winlogon give-up recovered in the VM.
- [x] `macoz-shell` as the per-user Winlogon shell: ran for real in the VM (bar, dock, wallpaper, no Explorer);
      the panic hotkey returned to Explorer every time (six times in this session).
- [x] Own `Shell_TrayWnd` (appbars, notification icons): ran in the VM. Work area read 0,26,1024,742, a maximized
      File Explorer started below the bar; OneDrive and Outlook notification icons appeared in the bar.
      Clicks on those icons reaching the program: **not verified**. The appbar *reply* path (`write_appbar_rect`): not verified.
- [x] Desktop window, wallpaper, icons, context menu: ran (wallpaper, "New Folder" made an icon). Double-click,
      Open/Delete menus, drag-drop: not tried.
- [x] Alt-Tab / Win+Tab: a switcher opened in Full Shell Mode (Win+Tab through UTM). Alt+Tab itself not tried.
- [x] File dialogs and Explorer file windows: Notepad's Open dialog and a File Explorer window worked.
- [x] Start-up programs (Run keys, Startup folders) started by Macoz once per sign-in (found missing; fixed).
- [x] Packaged apps launch without Explorer (activation manager); Outlook launched. **Windows Settings does not
      open** in Full Shell Mode (no window, no error): open issue.
- [ ] Safe Mode path, `guard.disabled`, `macoz-restore` from Task Manager: untested.
- [ ] 20 forced failures with the real shell (not the stand-in): not done.
- [x] Settings entry with warning, packaging lists, recovery guide, decision #45; [ ] Phase 9 test report finished,
      README refresh.

---

## Working order & dependencies

```
Phase 0 ──┬─> Phase 1 (dock) ──┬─> Phase 2 (menu bar + status items) ──> Phase 3 (notifications,
          │                    │                                          widgets, control center)
          │                    └─> Phase 4 (spotlight + launchpad)              │
          └─> shell services ──────> Phase 5 (windows, spaces, gestures)        │
                                            └──────────> Phase 6 ──> Phase 7 ──> 8 / 9
```

- Phase 1's **app inventory** and **window registry** are services in `macoz-shell` and
  are dependencies of Phases 2, 4 and 5. Do not bury them inside the dock.
- Phase 3's dock badges feed back into Phase 1 — leave the badge count plumbed but stubbed.
- Phases 4 and 5 are independent of each other and can run in parallel with help.

## Milestones to show people

- **M1 (end Phase 1):** "Here's a Mac dock on my Windows laptop" — with stacks, trash,
  badges and minimized thumbnails. Public demo video.
- **M2 (end Phase 3):** dock + menu bar + status items + widgets + Control Center =
  daily-driver beta.
- **M3 (end Phase 5):** gestures + Mission Control + Spaces + tiling = the "it actually
  feels like macOS" moment.
- **M4 (Phase 7):** 1.0, signed, with honest docs.

## Standing rules

1. Never kill `explorer.exe` (until Phase 9, and only with the recovery story tested).
2. Every system write goes through the restore-recording module.
3. All `unsafe` stays in `macoz-winapi`.
4. No Apple assets, ever.
5. Any feature depending on an undocumented API ships behind a feature flag with a
   degraded fallback — and degrades to "unavailable", never to a crash.
6. Measure against the perf budget at the end of every phase.
7. **Windows 11 only (build 22000+), Home and Pro, one binary per architecture.**
   Capability checks go through `macoz-winapi::caps` at runtime — never `#[cfg]`,
   never a separate build per Windows release.
8. **Every phase's exit criteria must pass on 21H2 as well as 24H2.** A feature an older
   build cannot do is removed from the UI there, never greyed out.
