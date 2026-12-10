# knowledge.md — Project Macoz

> Persistent engineering memory. Read this first in any new session.
> Codename **Macoz**. Product goal: a **Windows 11** desktop app suite that replaces
> the Windows shell surfaces (taskbar, notifications, app launching, window
> management, theming) with a macOS-grade minimalist experience.
> Last updated: 2026-11-30

---

## 1. What this project is

Not a theme pack. Not a reskin of Explorer. It is a **set of always-running native
shell surfaces** that sit on top of Windows, plus a settings app:

| Surface | macOS analogue | Windows replacement strategy |
|---|---|---|
| Dock | Dock | Own always-on-top appbar window; Windows taskbar auto-hidden |
| Menu bar | Menu bar | Own top appbar: clock, status items, popovers (NOT per-app menus — see §7) |
| Control Center | Control Center | Own panel: volume, brightness, Wi-Fi, Bluetooth, Now Playing, focus |
| Notification Center | Notification Center | Own panel fed by WinRT `UserNotificationListener` |
| Spotlight | Spotlight | Own search window: apps, files, calculator, unit conversion, web |
| Mission Control | Mission Control / Spaces | Virtual Desktop API + DWM live thumbnails grid |
| Window chrome | Traffic lights, tiling | Overlay buttons + snap/tiling engine (no DLL injection in v1) |
| System look | Aqua | Dark mode, accent, rounded corners, cursors, sounds, wallpaper, Inter font |

**Non-goal (v1):** replacing Explorer.exe, replacing File Explorer, patching
`uxtheme.dll`, injecting into other processes. Those are opt-in "advanced" territory
or later phases (§ plan.md Phase 7+).

---

## 2. Target & scope — **Windows 11 only, Home and Pro**

**Decided 2026-11-30 (revised): Windows 11 only.** Windows 10 support was considered and
dropped before any code was written. One codebase, one binary per architecture, running
on Windows 11 Home and Windows 11 Pro.

1. **Home vs Pro is NOT a build target.** Pro and Home expose an identical Win32/WinRT
   API surface. Pro differs only in Group Policy, BitLocker, Hyper-V, domain/Intune
   join. We never branch on edition — we branch on **policy being able to block us**
   (notification access, shell replacement, registry writes on managed machines), and we
   test on Pro to catch exactly that.
2. **Windows 11 is still not one platform.** 21H2 (22000), 22H2 (22621), 23H2 (22631)
   and 24H2 (26100) differ in ways that matter to us: Mica needs 22621, the tray became
   XAML at 22621, and virtual-desktop internals change per build. So runtime capability
   gating (§17) stays — it is just a narrower matrix now.

- **Minimum supported build: Windows 11 21H2 (22000).**
  **Recommended: 22H2 (22621) or later**, where Mica and the modern backdrops exist.
- **Architectures:** x64 and arm64, both tested.
- Multi-monitor and per-monitor DPI are first-class from day one. Every surface handles
  `WM_DPICHANGED`, display hot-plug and resolution change.
- English only in v1, but all strings go through a resource layer from the start.

**What dropping Windows 10 buys us:** no legacy-acrylic path, no "foreign titlebars can't
be themed" caveat, no classic-tray-only story, WebView2 preinstalled, one material set in
`tokens.json` instead of two. Roughly 3–4 weeks of work and a permanent class of bug.

**What it costs:** the large Windows 10 install base, which was arguably the audience most
annoyed by their UI. If that is ever revisited, §17 shows exactly what would have to come
back — the gating architecture is built to make re-adding an OS cheap.

---

## 3. Stack decision — **Rust**

**Chosen: Rust (stable, MSVC toolchain) with the `windows` crate (windows-rs).**

Why Rust wins here:
- The project is ~70% Win32 + COM + WinRT interop. `windows-rs` is generated from
  Microsoft's own Windows Metadata, so it covers Win32, COM **and** WinRT (needed for
  notification listener, media transport controls, Bluetooth radio) in one crate.
  No other non-Microsoft language has that coverage.
- A shell surface runs 24/7 on the user's machine. No GC pauses, no runtime to install,
  ~10–20 MB resident per process, single static `.exe`. This is the exact workload
  where Rust's lack of a runtime is a real user-visible win.
- Memory safety matters more than usual: we hold raw HWNDs, COM pointers, hook
  callbacks and shell-hook messages. A crash in the dock looks like "Windows broke".

Rejected alternatives (recorded so we don't relitigate):
- **C# + WinUI 3 / WPF** — fastest UI development, best WinRT ergonomics. Rejected as
  the *core*: .NET runtime weight + GC jitter in an always-on compositor-adjacent
  process, and WinUI 3 unpackaged/always-on-top/click-through behaviour is fragile.
  *Still allowed* as a tool for one-off prototypes.
- **C++ / Win32 direct** — maximum control, worst iteration speed, and we'd hand-roll
  every COM lifetime. No upside over Rust here.
- **Python** — ruled out. Cannot ship a low-latency, low-memory, always-on-top,
  hook-installing shell surface in Python. Fine for build scripts only.
- **Electron for everything** — ~120 MB+ per surface, poor input latency, battery cost.
  Ironic for a "minimalist UX" product.

### UI rendering decision (the part that actually decides the look)

Two tiers, on purpose:

1. **Performance-critical, always-visible surfaces — dock, menu bar, Mission Control:**
   custom GPU renderer. `winit` (window + input) + `wgpu` (draw) + `cosmic-text`
   (text shaping) + `lyon`/`vello` (vector). Gives us real spring animations, dock
   magnification at display refresh rate, pixel control, and click-through hit testing.
2. **Content-heavy, occasionally-visible surfaces — Settings, Control Center,
   Notification Center, Spotlight results:** WebView2 via **Tauri 2**. CSS gets us
   blur, typography and layout iteration 5× faster, and these windows are not hot paths.

Phase 0 ships a Tauri-only prototype of *everything* to validate design fast; the dock
is then rewritten on tier 1 once its motion budget (§10) is measured and missed.
**Decision rule:** a surface moves to tier 1 only when it provably misses the budget.

Supporting crates to standardise on: `tokio` (async, current-thread per surface),
`serde` + `toml` (config), `tracing` + `tracing-appender` (logs), `thiserror`,
`parking_lot`, `notify` (config hot-reload).

---

## 4. Repo layout (target)

```
macoz/
  Cargo.toml                # workspace
  crates/
    macoz-core/             # config, IPC client/server, theme tokens, logging, errors
    macoz-winapi/           # ALL unsafe Win32/COM/WinRT wrapped in safe APIs. No unsafe outside this crate.
    macoz-shell/             # background service: shell hooks, window registry, virtual desktops, hotkeys
    macoz-dock/             # dock surface (tier 1)
    macoz-menubar/          # menu bar surface (tier 1)
    macoz-panels/           # Control Center + Notification Center (Tauri)
    macoz-spotlight/        # search surface (Tauri)
    macoz-missioncontrol/   # expose grid (tier 1, DWM thumbnails)
    macoz-settings/         # settings app (Tauri)
  assets/                   # ORIGINAL icons, cursors, sounds, wallpapers (see §8)
  design/                   # Figma exports, motion specs, design tokens json
  installer/                # MSIX manifest, bootstrapper, signing scripts
  docs/                     # ADRs, API notes
  knowledge.md  plan.md
```

Rule: **all `unsafe` lives in `macoz-winapi`.** Every other crate is
`#![forbid(unsafe_code)]`. This is the single most important structural rule.

---

## 5. Architecture

- **One background process (`macoz-shell`)** owns global state: window registry,
  shell hook messages, virtual desktop state, global hotkeys, config, and the
  tray/recovery UI. It is the only process allowed to install hooks.
- **Each surface is its own process**, so a dock crash doesn't take down notifications.
  Surfaces are supervised and restarted by `macoz-shell` with backoff.
- **IPC:** Windows named pipes, length-prefixed JSON (serde) in v1; switch to a binary
  codec only if profiling demands it. Schema versioned from commit 1.
- **Config:** single `%APPDATA%\Macoz\config.toml`, hot-reloaded via `notify`.
  Settings app writes it; `macoz-shell` broadcasts changes over IPC.
- **Design tokens** (`design/tokens.json`) are the single source of colours, radii,
  blurs, type scale, spring constants — consumed by both the Rust renderer and the
  WebView CSS. Never hardcode a colour in a surface.

---

## 6. Windows API map (the actual hard knowledge)

Hide / coexist with the real taskbar
- Prefer `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE | ABS_ALWAYSONTOP)` over killing
  `explorer.exe`. Never kill Explorer — it owns the desktop, wallpaper, Alt-Tab, drag/drop.
- Find it via `FindWindow("Shell_TrayWnd", null)`; secondary monitors use
  `Shell_SecondaryTrayWnd`.

Reserve screen space for our dock/menu bar
- Register our windows as appbars: `SHAppBarMessage` `ABM_NEW` → `ABM_QUERYPOS` →
  `ABM_SETPOS`. Without this, maximized windows sit under the dock.

App inventory + icons
- Installed apps: shell namespace `shell:AppsFolder` (`FOLDERID_AppsFolder`) via
  `IShellItem`/`IEnumShellItems` — gives Win32 **and** UWP/MSIX entries uniformly.
- High-res icons: `IShellItemImageFactory::GetImage` (ask for 256px, not `SHGetFileInfo`).

Running windows / focus events
- `RegisterShellHookWindow` + `RegisterWindowMessage("SHELLHOOK")` → `HSHELL_WINDOWCREATED`,
  `HSHELL_WINDOWDESTROYED`, `HSHELL_WINDOWACTIVATED`, `HSHELL_REDRAW`.
- Enumerate with `EnumWindows`, filter cloaked windows via
  `DwmGetWindowAttribute(DWMWA_CLOAKED)` (critical: UWP apps leave ghost HWNDs).
- Owner process: `GetWindowThreadProcessId` + `QueryFullProcessImageNameW`.

Live window previews (dock hover, Mission Control)
- `DwmRegisterThumbnail` / `DwmUpdateThumbnailProperties`. Can position + scale a live
  thumbnail into our window. Cannot rotate or 3D-transform it — accept that limit.

Virtual desktops / Spaces
- Public `IVirtualDesktopManager` only answers "is this window on the current desktop".
- Switching/creating desktops needs **undocumented** `IVirtualDesktopManagerInternal`,
  whose CLSID and vtable **change between Windows builds**. Must be behind a
  build-gated shim table with a graceful "unsupported build" fallback. Treat every
  Windows update as a possible break here.

Notifications
- `Windows.UI.Notifications.Management.UserNotificationListener`.
  **Requires the `userNotificationListener` capability → requires package identity.**
  Consequence: Macoz must ship as an **MSIX (packaged full-trust Win32)**, or carry a
  sparse package for identity. This is a hard packaging constraint, decided early.
- User must grant access; handle denial without breaking the panel.

Audio / brightness / radios / battery / media
- Volume: `IAudioEndpointVolume`; per-app: `IAudioSessionManager2`.
- Brightness: internal panel via WMI `WmiMonitorBrightnessMethods`; external monitors
  via DDC/CI `SetMonitorBrightness` (`dxva2.dll`) — flaky, feature-detect per monitor.
- Wi-Fi: `WlanOpenHandle` / `WlanEnumInterfaces` / `WlanScan` / `WlanGetAvailableNetworkList`.
- Bluetooth: WinRT `Windows.Devices.Radios.Radio` to toggle, `Windows.Devices.Bluetooth` to enumerate.
- Battery: `GetSystemPowerStatus` (fast) or WinRT `Windows.Devices.Power.Battery` (detail).
- Now Playing: `GlobalSystemMediaTransportControlsSessionManager` (WinRT) — gives
  title/artist/art/transport for Spotify, browsers, etc.

Search (Spotlight)
- Files: Windows Search index via OLE DB provider `Search.CollatorDSO`, SQL over
  `SystemIndex`. No extra install, respects the user's index.
- Do **not** link the Everything SDK into the shipped binary without a license review
  (§8). Optional detect-and-use integration only.

Input
- Hotkeys: `RegisterHotKey` for fixed combos; `WH_KEYBOARD_LL` low-level hook only for
  the opt-in "Cmd-key profile". Document that low-level hooks can trip anti-cheat.
- Touchpad gestures: Windows Precision Touchpad exposes raw HID digitizer reports via
  `RegisterRawInputDevices` + `WM_INPUT` → parse contacts for 3/4-finger swipes.
  Legacy Synaptics/ELAN non-precision touchpads cannot do this — detect and disable.

Look & feel
- Blur/vibrancy: Win11 22H2+ `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)`
  (Mica / Acrylic). Older: undocumented `SetWindowCompositionAttribute`
  (`ACCENT_ENABLE_ACRYLICBLURBEHIND`) or our own backdrop blur in `wgpu`.
- Rounded corners: `DWMWA_WINDOW_CORNER_PREFERENCE` (Win11 only).
- Other apps' titlebars: `DWMWA_CAPTION_COLOR` / `DWMWA_TEXT_COLOR` can be set on
  **another process's HWND** from outside — that is our no-injection lever for making
  foreign titlebars dark/consistent.
- System dark mode: registry `HKCU\...\Themes\Personalize\AppsUseLightTheme` and
  `SystemUsesLightTheme`, then broadcast `WM_SETTINGCHANGE` with `"ImmersiveColorSet"`.
- Cursors: `HKCU\Control Panel\Cursors` + `SystemParametersInfo(SPI_SETCURSORS)`.
- Sounds: `HKCU\AppEvents\Schemes`.

Lifecycle
- Autostart: MSIX `StartupTask` extension (preferred) or `HKCU\...\Run`.
- Updates: **Velopack** (works well with Rust, delta updates, handles the Windows
  install/update dance) — chosen over hand-rolling.
- Must be signed. Unsigned shell software + hooks = SmartScreen + Defender friction.
  Budget a code-signing certificate (standard OV + reputation build-up, or EV).

---

## 7. Hard constraints — what cannot be cloned, and the honest substitute

Write these on the wall. Half of this project's risk is promising macOS behaviour
Windows physically does not expose.

1. **No global application menu.** macOS apps publish their menu to the system;
   Windows has no such protocol. Best effort is scraping a focused window's menu via
   UI Automation, which fails for Office, Electron, Chrome, Qt and most modern apps.
   → **Substitute:** our menu bar is a status bar (clock, status items, popovers) plus
   an app-name chip with Macoz-provided commands. Market it that way. Optional
   experimental UIA menu extraction, off by default.
2. **No restyling other apps' internals without injection.** Win32 common controls
   need a patched `uxtheme.dll` (SecureUxTheme-class hacks) to accept unsigned
   `.msstyles`. We will not bundle that: it breaks on Windows updates and is a support
   nightmare. → Substitute: titlebar colour + corner API + dark mode + our own surfaces.
3. **Traffic lights on arbitrary windows** require either injection or a floating
   overlay window tracking the focused window's titlebar rect. v1 = overlay, flagged
   experimental; it will flicker on some apps and must be easy to turn off.
4. **Cmd-key semantics conflict.** Windows uses Ctrl for copy/paste and Win for shell
   shortcuts. A global Win↔Ctrl remap breaks muscle memory and some apps. Ship as an
   opt-in profile with a visible kill switch, never a default.
5. **Virtual desktop internals are undocumented** and break on Windows builds. Plan for
   a per-build shim and a degraded mode.
6. **Mission Control fidelity is capped** by DWM thumbnails: live, scalable, but not
   freely transformable; windows cannot be "lifted" in 3D like macOS.
7. **System-wide font substitution is destructive** (registry `FontSubstitutes` /
   replacing Segoe UI breaks apps). → Substitute: our surfaces use Inter; offer a
   documented, reversible, opt-in system font tweak at most.
8. **Fullscreen/exclusive games and anti-cheat** dislike always-on-top overlays and
   low-level hooks. Need auto-suspend of all surfaces when a fullscreen exclusive
   window is foreground (`QueryFullscreenWindow` heuristics via shell hook).
9. **Login/lock screen, boot animation, Alt-Tab chrome** are not ours. Windows owns
   them. Don't promise them.

---

## 8. Legal & asset rules (non-negotiable)

- **Ship zero Apple assets.** No SF Pro / SF Symbols (Apple's license permits use only
  for Apple-platform UI work, and forbids redistribution), no Apple icons, no macOS
  wallpapers, no macOS system sounds, no Finder/Launchpad/Siri marks.
- Fonts: **Inter** (OFL) for UI, **JetBrains Mono** or **Geist Mono** (OFL) for mono.
- Icons: commission or draw an **original** set in the same visual language
  (squircle, soft gradient, consistent grid). Lucide/Phosphor (MIT/ISC) as a base for
  glyphs.
- Wallpapers, cursors, sounds: original or clearly-licensed (CC0/OFL/MIT). Record the
  license of every asset in `assets/LICENSES.md`.
- Naming/marketing: position as *"macOS-inspired"*, never as macOS, never using Apple
  marks, never "macOS for Windows" in the product name. Trade-dress risk scales with
  how literally you copy; the differentiator is "same calm, our own craft".
- Check the license of every third-party SDK before linking (Everything SDK, any
  GPL tool). A proprietary paid product cannot statically link GPL code.
- MSIX + Store distribution has its own content rules; the Store may reject shell
  replacements — assume direct distribution first.

---

## 9. Dev environment (we are on macOS)

Current host is macOS 26.3.1 (Apple Silicon), no Rust installed, Node 22 present.
Cross-compiling Rust → `*-pc-windows-msvc` from macOS is not practical (MSVC linker,
WebView2, MSIX tooling, and nothing can be *tested*). So:

- **Primary dev happens inside Windows 11**, one of:
  (a) Parallels Desktop / VMware Fusion running Windows 11 **arm64** on this Mac —
      good for UI work; note you are then testing arm64, so CI must also build x64;
  (b) a physical x64 Windows laptop — required at least for final verification,
      touchpad gestures, multi-monitor, battery, and real-world app zoo testing;
  (c) a cloud Windows box (Azure/AWS) for CI-adjacent manual testing.
- **This macOS checkout is for planning, design and docs** (knowledge.md, plan.md,
  design tokens, Figma, asset pipeline). Treat it as the design/repo home; the Rust
  build must be exercised on Windows.
- **CI:** GitHub Actions `windows-latest` runners — build x64 + arm64, run tests,
  produce MSIX artifacts. Set this up in Phase 0 so "it builds on Windows" is never a
  question.
- Required on the Windows box: Rust stable + MSVC toolchain, Visual Studio Build Tools,
  Windows SDK, WebView2 Evergreen runtime, Windows Terminal, and **a VM snapshot taken
  before the first time Macoz touches the shell** (see §11).

---

## 10. Performance & quality budget (treat as acceptance criteria)

- Idle total CPU across all Macoz processes: **< 0.5%** on a 4-core laptop.
- Total resident memory: **< 150 MB** with all surfaces loaded; dock alone < 25 MB. Measured as
  **private working set** (Task Manager's Memory column), on release builds: the plain working set
  also counts shared system DLLs, and launching an app through the shell adds ~10 MB of them.
- Dock magnification / hover animation: hold display refresh (60/120 Hz), no frame
  over 8 ms at 120 Hz.
- Spotlight: first keystroke → results painted **< 80 ms** for app results.
- Panel open animation start: **< 50 ms** after click.
- Cold start to dock visible after login: **< 1.5 s**.
- Battery: no measurable wake-up storm — no polling loop faster than 1 s, prefer
  event subscriptions (shell hook, WinRT events) over timers everywhere.

---

## 11. Safety rules (the user's PC must always be recoverable)

1. **Never kill or replace `explorer.exe`.** Auto-hide the taskbar; never delete it.
2. Every system change (registry, taskbar state, cursors, theme) is written through one
   module that records the previous value to `%APPDATA%\Macoz\restore.json`.
3. Ship `macoz-restore.exe`: a tiny standalone binary that reverts **everything** and
   can run even if the main app won't start. Document it in the installer.
4. Global panic hook: any surface panic → log, restore taskbar visibility, show a
   tray balloon, restart surface. A crash must never leave the user with no taskbar.
5. Hotkey **Ctrl+Alt+Shift+L = panic exit** (restore shell, quit Macoz) hardcoded.
6. Uninstall reverts all system changes and asks nothing beyond confirmation.
7. No telemetry without explicit opt-in; no personal data (file names, window titles,
   app usage) ever leaves the machine.

---

## 12. Decision log

| # | Date | Decision | Why |
|---|---|---|---|
| 1 | 2026-11-30 | Rust + windows-rs as core language | WinRT+Win32+COM coverage, no runtime, always-on process |
| 2 | 2026-11-30 | Two-tier UI: wgpu for dock/menubar/expose, Tauri 2 (WebView2) for panels/settings | motion fidelity where it's seen, iteration speed where it isn't |
| 3 | 2026-11-30 | Multi-process, supervised by `macoz-shell` | one surface crashing must not kill the shell experience |
| 4 | 2026-11-30 | MSIX packaged full-trust distribution | `userNotificationListener` capability needs package identity |
| 5 | 2026-11-30 | No DLL injection, no uxtheme patching in v1 | update fragility, AV flags, support cost |
| 6 | 2026-11-30 | All unsafe confined to `macoz-winapi` | the only way this stays maintainable |
| 7 | 2026-11-30 | Zero Apple assets; Inter + original icon set | license + trade-dress risk |
| 8 | 2026-11-30 | Velopack for updates | handles Windows update semantics; not worth hand-rolling |
| 9 | 2026-11-30 | Dock ships first as the standalone proof | highest visible value per unit of work |
| 10 | 2026-11-30 | Tray/status items: mirror mode by default, Full Shell Mode opt-in | Explorer owns the tray; mirroring is fragile but safe, shell replacement is perfect but risky |
| 11 | 2026-11-30 | Build our own widget framework + SDK | Windows 11 Widgets are not hostable by third parties |
| 12 | 2026-11-30 | Dock badges come from our notification counts | other apps' taskbar overlay badges are not readable from outside |
| 13 | 2026-11-30 | App categories from a curated list + heuristics + user override | Windows ships no reliable app category metadata |
| 14 | 2026-11-30 | ~~Win10 + Win11~~ → **Windows 11 only (22000+), Home and Pro** | revised same day, before any code: drops the legacy-acrylic, classic-tray and foreign-titlebar caveats; ~3–4 weeks saved |
| 15 | 2026-11-30 | Runtime capability gating only — no compile-time OS branching | one binary, one test surface, no "Windows 10 edition" to maintain |
| 16 | 2026-11-30 | Missing capability = feature removed from the UI, not greyed out | 21H2 must feel complete, not crippled |
| 17 | 2026-11-30 | Installer probes WebView2 and chains the bootstrapper if absent | preinstalled on Win11 but removable by users/enterprise; every Tauri surface depends on it |
| 18 | 2026-11-30 | Both `windows-sys` and `windows` crates, deliberately | `windows-sys` gives raw, stable signatures for plain Win32 (windows, messages, the tray) with no generics to guess at; the `windows` crate is required for COM and WinRT (shell namespace, notification listener). Using one for everything costs either COM ergonomics or compile time |
| 19 | 2026-11-30 | App identity is the AppUserModelID, from `shell:AppsFolder` | the only enumeration that lists Win32 and MSIX apps uniformly, and the same id launches both — the dock never needs to know which kind an item is |
| 20 | 2026-11-30 | Every piece of logic that need not touch Win32 lives in `macoz-core`, behind traits where it needs facts from Windows (`WindowSource`) | makes the registry, geometry, pixel and cache logic testable on any machine — 41 tests run on macOS instead of 13, and only a ten-line adapter is untestable off Windows |
| 21 | 2026-11-30 | Test Phase 1 in a Windows 11 ARM64 VM under UTM on the dev Mac, driven with `utmctl` | Smart App Control blocks cargo build scripts on the real Windows PC (os error 4551); a throwaway VM can have it off and be snapshotted. ARM64 is a tested target in CI, and Phase 1 behaviour does not depend on architecture. Setup in `docs/vm-setup.md` |
| 22 | 2026-12-01 | Pure logic that Windows facts feed (app IDs, managed-device rules) lives in `macoz-core`, tested with values read from a real install | the first Windows run disproved three of my assumptions; tests built from observed data stop them coming back |
| 23 | 2026-12-01 | Data folder is `%APPDATA%\Macoz` via `BaseDirs`, not `ProjectDirs` | `ProjectDirs` nests as `%APPDATA%\Macoz\Macoz\data` on Windows, contradicting every doc |
| 24 | 2026-12-02 | **Revises #2 for the dock:** dock v1 renders in software (`tiny-skia`) into a per-pixel-alpha layered window (`UpdateLayeredWindow`), not `wgpu` | the only test machine (UTM VM) has no GPU; layered windows give exact transparency with click-through on transparent pixels and are what established Windows docks use. Cost: no backdrop blur (layered windows cannot have one) and CPU work that grows with dock size. Rendering sits behind one function, so a GPU/DirectComposition path can replace it when the perf budget (§10) says so |
| 25 | 2026-12-02 | Dock v1 reads the window registry and app inventory itself; the shell spawns and restarts the dock process. Named-pipe IPC waits until a second surface needs shared state | one consumer does not justify a protocol; process isolation (#3) is kept |
| 26 | 2026-12-02 | The taskbar stays auto-hidden; when it slides up the dock rises above it ("steps aside"). Followed by a WinEvent move hook, a 1 s safety read at rest and a 200 ms read while the taskbar is up | the user's choice over hiding the taskbar or letting it cover the dock. The hook alone proved unreliable on Windows 11 (§18), and one window-rect read a second costs nothing measurable (dock idle 0.05 %) |
| 27 | 2026-12-02 | **Revises #2 for dock v1 text:** hover labels rasterise with `ab_glyph` from fonts Windows already has (Segoe UI Variable, then Segoe UI; CJK/Korean/Indic/symbol fonts loaded only when a name needs them), not `cosmic-text` + bundled Inter | a label is one short line; `ab_glyph` is pure Rust and small, and needs no font shipped before packaging exists. Cost: no shaping, so joined/reordered scripts (Arabic, Indic) render wrongly; a CJK fallback costs ~20 MB once loaded. `cosmic-text` + Inter return with the menu bar, which needs real text layout |
| 28 | 2026-12-02 | Dock right-click menu v1 is a native Win32 popup (`TrackPopupMenu`), opened above the icon | Windows 11 themes it and it handles keyboard, accessibility and screen edges for free; a custom-drawn macOS-style menu needs the text stack the menu bar will bring (#27). Cost: looks like Windows, not macOS |
| 29 | 2026-12-02 | The dock's Trash is the Windows Recycle Bin, named "Recycle Bin"; emptying goes through `SHEmptyRecycleBinW` with Windows' own confirmation | Windows users know it by that name and its confirmation dialog; Macoz never deletes anything permanently on its own |
| 30 | 2026-12-02 | The dock's first run copies the Windows taskbar's pins instead of using a fixed list; programs dropped on the dock are pinned, and programs without a Start-menu entry are stored as `path:<exe>` pins. A config file that predates the `taskbar_imported` setting counts as already imported | people should not rebuild their dock by hand; a user's saved pins must never be overwritten by an import. `WM_DROPFILES` (not `IDropTarget`) for v1: it is enough to receive files, at the cost of no live gap while dragging |
| 31 | 2026-12-02 | The running dock re-reads `config.toml` once a second (a file-time check, nothing else) and **never** moves or rewrites it on a parse error; `load_or_create` (which does) is for start-up only. Auto-hide reveals the dock when the Windows taskbar slides up. Left/right dock placement is deferred | a person editing the file mid-typo must not lose it; the Windows taskbar sits on the screen rows an auto-hide dock would watch for the pointer, so its own reveal is the reliable signal. A vertical dock is a layout and renderer change that menus, drag and labels all depend on, and no later phase needs it |
| 32 | 2026-12-02 | The menu bar is its own process (`macoz-menubar`), started and supervised by the shell like the dock (one generic `Supervisor`), a top-edge appbar drawn with the same software renderer and system fonts. It wakes for the clock once a minute (a timer aimed at the minute change), for the battery every 30 s, and for shell-hook events | same reasons as #3/#24/#25; a timer aimed at the next minute is the cheapest correct clock, and nothing in the bar needs to run faster |
| 33 | 2026-12-02 | Menu bar popovers are drawn inside the bar's own layered window (the window grows downward while one is open) and light-dismissed by a 60 ms timer that runs only while it is open; status items open `ms-settings:` pages until Phase 3's Control Center exists | a separate popover window needs focus handling a never-foreground surface cannot have; pointer capture does not work for such a surface (§18); a timer that exists only while a popover is open respects the no-polling-at-rest budget |
| 34 | 2026-12-02 | Tray mirroring takes the icon list from `HKCU\Control Panel\NotifyIconSettings` plus the process list, and uses UI Automation only to click; it never enumerates Explorer's tray to build the list, and it runs on a worker thread | the registry already has each icon's PNG, executable and tooltip, so no pixel scraping and no UI Automation on the hot path; opening the hidden-icons flyout just to list it would flash UI every refresh; a hung Explorer must not hang the bar |
| 35 | 2026-12-02 | The Macoz menu and app menu are native Win32 popup menus under the bar; every command that closes the user's programs asks first (Yes/No, No default, topmost), and Quit Macoz works by posting a message to the shell's host window | native menus need no new popover work and behave like Windows' own; a missed click on Shut Down must not lose someone's work; the menu bar must not stop the shell by any route but the shell's own clean exit |
| 36 | 2026-12-02 | The Control Center and Notification Center are one process, `macoz-panels`, with one hidden layered window drawn by the software renderer (tiny-skia), like the dock and bar; the menu bar wakes it with `WM_APP+10` / `+11`. It reads Windows on worker threads and sends finished snapshots back over a channel, and it runs a refresh tick (250 ms) only while a panel is open. **This revises #2 for panels**: no XAML Islands / WinUI | the menu bar, dock and popovers already share one renderer, one font stack and one light-dismiss design; XAML Islands would add a second UI stack, a runtime dependency and a never-foreground focus problem for a window that must not take focus. The 250 ms tick is a deliberate deviation from "no polling faster than 1 s" (the budget is for idle): nothing runs while the panels are closed |
| 37 | 2026-12-02 | `UserNotificationListener` needs package identity, so `macoz-panels.exe` ships in a sparse-style MSIX (`packaging/AppxManifest.xml`, family `Macoz.Shell_…`, `runFullTrust`, `userNotificationListener`), launched by the shell as `shell:AppsFolder\<family>!MacozPanels` and judged alive by its window class. Without the package the panel says so in plain words and the rest of Macoz is unaffected. Dock badges travel through `%APPDATA%\Macoz\badges.json` (written atomically by the panels process, read by the dock on its 1 s safety tick) | Windows grants the listener only to a packaged process; a packaged process does not get the harness's environment, so logging and config come from files. A file is the simplest channel between two processes that must never block each other, and the dock already has a 1 s tick. Test builds sign with a self-signed certificate the user approved in the VM (§18); a release needs a real certificate |
| 38 | 2026-12-02 | Widgets are built in (seven kinds), laid out by pure code in `macoz-core` (2-column packing, S/M/L, Edit mode, drag-reorder) and saved to `%APPDATA%\Macoz\widgets.json`; unknown kinds from a newer file are dropped, a broken file gives the default. **Weather is off until the user turns it on**; it then sends **only** coordinates rounded to 0.1° to Open-Meteo (no key, no account), through Windows' own HTTP client, and refreshes at most every 15 minutes while the panel is open. Photos reads a local folder (Pictures by default) and decodes JPEG at reduced size so a 12-megapixel photo never sits in memory | a widget that phones home must ask first and say where; 0.1° is about a neighbourhood, not a street; the layout is in logical pixels so it cannot depend on DPI. The third-party widget SDK is a design only (`docs/widget-sdk-sketch.md`) |
| 39 | 2026-12-03 | Spotlight and Launchpad are one process, `macoz-spotlight`: one input layered window with two modes, hotkeys Ctrl+Space (search) and Ctrl+Alt+Space (Launchpad, `launchpad_hotkey`), woken by `WM_APP+12/+13` from the menu bar and dock. Search is pure code in `macoz-core` (providers, fuzzy, frecency, calculator, units, settings, clipboard, web); Files uses Windows Search over OLE DB and says so when the index is stale or off. **Privacy:** frecency stays in a local file; clipboard history is a setting, keeps text only in memory and skips items marked private; currency rates are opt-in and off by default (the fetch is not built); nothing is sent anywhere by default. Launchpad layout (pages, folders, category overrides) is `%APPDATA%\Macoz\launchpad.json`; categories come from `crates/macoz-core/data/categories.toml`, then keyword heuristics, then Other. Uninstall: packaged apps through `Remove-AppxPackage`, others through the ARP `UninstallString`, always after a confirm | one process idles at 0.00 % CPU and about 20 MB and avoids a second window stack; search logic stays host-testable; a search box that quietly phones home or stores what you copied would break the project's privacy stance |
| 40 | 2026-12-03 | Window management is one process, `macoz-missioncontrol` (class `MacozWindows`, supervised by the shell). Snapping is pure geometry in `macoz-core::snap` (layouts on a 1/6 grid, repeat-arrow cycles, drag zones, monitor transfer) and the process applies it with `SetWindowPos`, widened by the invisible frame found from `DWMWA_EXTENDED_FRAME_BOUNDS` so neighbours touch. Drag-to-edge uses a WinEvent (`EVENT_SYSTEM_MOVESIZESTART/END`) plus a 16 ms timer that exists only during a drag; **no low-level mouse or keyboard hook**. While drag-to-snap is on, Windows' own edge snapping (`SPI_SETWINARRANGING`) is turned off, not persisted, and put back on exit, because the two fight. Every feature has its own `[windows]` switch | a hook-free design keeps anti-cheat and a Windows update from breaking the basics; snapping must be exact to the pixel or it looks broken; the native snap changes the window size before we see the drop |
| 41 | 2026-12-03 | The rest of Phase 5 lives in the same process and uses only public surfaces. **Switcher:** Windows refuses `RegisterHotKey` for Alt+Tab and Ctrl+Alt+Tab, so the default is **Alt+`** (hold Alt, press the key to walk the list, let go to switch, Shift reverses); replacing Alt+Tab itself needs a low-level keyboard hook (`takeover_alt_tab`, **off by default**, sees one key, removed on exit). Cards use `PrintWindow(PW_RENDERFULLCONTENT)` pictures taken when it opens — a snapshot, not a live DWM thumbnail. **Spaces:** the desktop list and current desktop come from `HKCU\...\Explorer\VirtualDesktops`, a window's desktop from the documented `IVirtualDesktopManager`, switching/adding from Ctrl+Win shortcuts sent as input; the private `IVirtualDesktopManagerInternal` is **not used**, so moving other programs' windows between desktops is not offered (`spaces::Support::Basic`). **Mission Control / App Exposé / Spaces bar:** a full-screen grid, pictures kept from the last time a window was visible stand in for windows on other desktops (they are cloaked), the bar shows the composite taken when each desktop was last in front. **Chrome:** `DWMWA_CAPTION_COLOR/TEXT_COLOR/BORDER_COLOR/WINDOW_CORNER_PREFERENCE` on other programs' windows, undone on exit. **Traffic lights:** experimental, off, per-program blocklist, Ctrl+Alt+Shift+T kills them for the session; buttons post `WM_SYSCOMMAND`. **Gestures:** precision-touchpad HID reports through `RegisterRawInputDevices` (a copy; no hook), classified by pure code in `macoz-core::gesture`; they do nothing without a precision touchpad. **Hot corners:** a 120 ms cursor check that exists only while a corner action is set (a deliberate exception to the no-polling rule, opt-in) | everything that could break on a Windows update or upset anti-cheat is either avoided (private virtual-desktop interface) or opt-in (keyboard hook, traffic lights, corners); pictures taken at open time are honest about not being live |
| 42 | 2026-12-03 | **Settings app is native, not Tauri/WebView2** (`macoz-settings`, the same tiny-skia renderer and input window as Spotlight): a table of fields over `config.toml` (`macoz-core::settings_model`, dotted paths through `toml::Value`, a value that would make the file invalid is refused), a page model that is pure and tested (`settings_ui`), and a visible **Restore Windows defaults** button that switches Macoz's look off in the config and runs `macoz-restore`. It writes each change immediately, so the dock and other file watchers show it live; fields marked "next start" say so. A first-run walkthrough (`--onboarding`, started by the shell until `general.onboarded`) covers language, dark/light, dock hiding, notification access, the panic hotkey and the restore tool. **Windows look** (dark/light/sunrise-sunset, accent, Macoz's own cursors, sounds, wallpaper) is opt-in per item, applied by `macoz-winapi::look::sync` (shell at start and every minute, settings on each change), and **every write goes through the restore ledger with its previous typed value first** (`Change::Registry`); `macoz-restore` and a normal Macoz exit put them back. Assets are generated from code (`macoz-core::look`: PNG-in-CUR cursors, synthesized WAVs, a gradient wallpaper), no Apple material. Sunrise/sunset uses a typed-in location, never the OS location. **Backdrop** (`windows.backdrop`: Mica/Acrylic/Mica Alt) and dark frames are set on foreign windows with `DWMWA_SYSTEMBACKDROP_TYPE` where the build has it (`Caps::mica`), and our own surfaces keep drawing their own translucent look (they are layered windows, which DWM cannot give Mica). **Accessibility:** high contrast switches the settings app to an opaque black/white/yellow palette, `animations = auto` follows Windows' "Animation effects" (the dock stops bouncing and magnifying), the whole settings app works from the keyboard. **Localisation:** `macoz-core::i18n` string table with English and Uzbek (Latin; unreviewed by a native speaker), picked from `general.language` or Windows' locale | the project already has one renderer and one input-window pattern, and a web view would add a runtime, a toolchain and a second UI stack for a settings list; a settings app that can silently break the config, or a theme feature that cannot be undone exactly, would break the project's first rule (§11) |
| 43 | 2026-12-03 | **Release engineering without Velopack or WebView2.** One installer `.exe`: `macoz-setup` with the program files appended by `macoz-pack` (a checksummed flat archive, names that could escape the folder refused). It installs per user (`%LOCALAPPDATA%\Programs\Macoz`, the Apps & features entry, an install marker, a sign-in entry and a Start menu shortcut, all in HKCU), keeps the replaced version in `Macoz.previous`, and `--uninstall` quits Macoz, runs `macoz-restore --quiet`, removes everything it added and asks (default no) before deleting settings. Start-at-sign-in is reconciled by the shell with the `start_at_login` setting **only when the install marker exists**. **Updates:** `macoz-core::update` holds the rules (stable/beta channels, never a downgrade, stable never offered a pre-release, HTTPS and SHA-256 required) and a JSON feed per channel written by `macoz-pack feed`; **the background downloader and delta packages are not built**, and Velopack is not adopted: it brings a .NET packer and its own bootstrapper, and cannot be run or checked from this machine, while a 150-line installer can be tested in the VM. Revisit when a signing certificate and a download host exist. **Crash reports:** every process writes a scrubbed report (paths, program names, window titles, user and PC names removed; Macoz's own source paths kept) to `%APPDATA%\Macoz\crashes`; nothing is ever sent. **No WebView2:** nothing in Macoz uses it (#36, #42), so the installer does not chain it and the shell no longer warns about it. **No self-signed certificates in an installer:** the notification panel needs a signed MSIX, which the installer installs only if the payload carries one | the project's rule is that a stranger can install, use and uninstall it and the PC is fine; an installer that quietly trusts its own certificate, or an updater that cannot be tested, breaks that. A scrubber that is wrong leaks someone's file names, so it is a tested pure function, not a regex someone hopes about |
| 44 | 2026-12-03 | **Phase 8 scope and shape.** Built: the **bar SDK** (status items and app menus, `macoz-core::sdk` protocol + `Hub`, `macoz-winapi::pipe`, `macoz-menubar::plugins`, the `macoz-sdk` crate with a demo) and **automations** (`macoz-core::automation`, run by `macoz-missioncontrol`). The bar SDK follows the status-item sketch: a per-user named pipe (current user and SYSTEM only, remote clients refused), length-prefixed JSON with a `schema`, nothing trusted (every length limited, icon must be a PNG), **a plugin shows nothing until the person approves it**, and the approval is remembered as `id|program path` with the path read from the pipe so another program cannot reuse an id. Pipe I/O is overlapped so one thread can wait for data and for something to send; a synchronous handle would let a pending read block every write. The "Macoz Menu SDK" is the same pipe: `SetAppMenu` publishes a menu the bar shows under the app's name when a window of that process is in front. Automations are a TOML file of rules (hotkey, time, or program-opened triggers; open, snap, appearance, show and wait steps), with **no run-a-command step**. **Not built, on purpose:** the Finder-style file manager (a project of its own), calendar and mail integrations (need real accounts and an OAuth app to test), phone pairing, Stage Manager layouts, and the WebView widget host (WebView2 is gone, #36/#42; `docs/widget-sdk-sketch.md` now says how it would change). | a status item or menu that any program can add is the first place a stranger's code touches the bar, so the person must say yes, the bar must draw it, and the bar must never wait on it; an automation file is a way to run programs, so it can open things the way a double-click does and nothing more |

| 45 | 2026-12-04 | **Full Shell Mode shape (Phase 9).** `macoz-guard` is the per-user Winlogon shell (`HKCU\...\Winlogon\Shell`, never HKLM): it starts `macoz-shell --full-shell`, restarts it, and starts Explorer after 3 fast failures (<20 s), in Safe Mode, or when `%APPDATA%\Macoz\guard.disabled` exists; it never exits (a session ends with its shell). Recovery layers, in order: the watchdog (~3 s), Ctrl+Alt+Shift+L, `macoz-restore.exe` from Task Manager, Safe Mode, `guard.disabled`, a SYSTEM script that deletes the value. **Quitting Macoz in Full Shell Mode removes the registration** (the shell's exit reverts the `shell.*` ledger), so the next sign-in is plain Explorer: the safe choice, documented in Settings. The shell hosts `Shell_TrayWnd` (appbar + notification-icon `WM_COPYDATA`) so other programs keep working; icons are mirrored into the bar; `macoz-desktop` draws wallpaper and icons on `Progman`. Switch is a button on the Settings Restore page that runs `macoz-guard --enable/--disable` (which shows the warning). The uninstaller never kills `macoz-guard`. |
| 46 | 2026-12-09 | **macOS window buttons replace Windows' own, on by default** (was: experimental overlay beside Windows' buttons). Still no injection. `macoz-core::titlebar` classifies the focused window from `GetTitleBarInfo`, `ClientToScreen` and `DWMWA_CAPTION_BUTTON_BOUNDS`. **Classic** title bar (Windows draws it; client area starts below it): remove `WS_SYSMENU` (Windows' buttons, icon and system menu go; the min/max style bits stay, so double-click-to-zoom, Win+arrows and `WM_SYSCOMMAND` still work) and cover the strip with a click-through macOS bar (centred title, followed via `EVENT_OBJECT_NAMECHANGE`) plus the three buttons on the left. **Custom** title bar (program draws in its client area: Explorer with tabs, browsers, WinUI) or a window that refuses the style change (elevated): only Windows' buttons are covered, with the title-bar colour sampled once beside them, and the macOS buttons drawn there, because the left of those strips is the program's own content (tabs). Stripped handles are kept in `window-buttons.txt` so a crashed window manager hands them back or takes them over on its next start; exit and Ctrl+Alt+Shift+T give them back. Config schema 2 turns the feature on for schema-1 files | the user wants Windows' buttons gone, not joined; covering a custom title bar's left edge would hide Explorer's first tab |
| 47 | 2026-12-09 | **Macoz icon look** (`macoz-core::icon_art`, `general.macoz_icons`, on by default). Original artwork drawn in code with tiny-skia, no Apple or Microsoft icon copied: Files (File Explorer), folders with Desktop/Documents/Downloads/Pictures/Music/Videos glyphs, Trash empty/full, Settings, Notes, Calculator, Terminal (consoles, PowerShell, VS command prompts), Activity (Task Manager, Resource/Performance Monitor), Calendar, Clock, Photos, Paint, Store, Camera, Screenshot, Launchpad. Matched by AppUserModelID, exe name, folder name, or display name for `Microsoft.AutoGenerated.{GUID}` shortcuts. Every other program's own icon goes on a continuous-corner tile tinted with its own colour (a plated, already-square icon is cut to the tile instead); documents stay as Windows draws them. Applied once in `macoz-winapi::icons` (`styled_app`/`styled_path`/`styled_trash`, cache keys prefixed `m3:`, bump on art changes), so the dock, Launchpad, Spotlight, desktop and switcher all follow. Only Macoz's surfaces change; Windows keeps its icons. Preview: `cargo run -p macoz-core --example icon-sheet out.png` | the user wants a look that is not Windows' and fits the macOS-style shell, while the project ships no Apple assets (#7); third-party logos are kept, only framed |
| 48 | 2026-12-09 | **Frosted glass and a scrolling Launchpad.** Layered windows cannot get a DWM blur, so `macoz-ui::glass` makes one: just before Spotlight, Launchpad, Control Center or Notification Center opens (window hidden), the owner takes a quarter-size picture of the monitor (`capture::screen`), blurs it (three box-blur passes, ~30 screen px) and lifts saturation 1.45x; `panel_body` and `glass::glass` paint it inside their rounded shapes with a tint and a hairline rim, so corners stay anti-aliased and every card is its own pane. It is a snapshot taken at open, not live: windows moving behind an open panel do not move in its glass (panels are open for seconds). No `SetWindowCompositionAttribute` (undocumented) and no `WDA_EXCLUDEFROMCAPTURE` (it would hide Macoz from the user's own screen recordings). **Notification Center** no longer has a panel: notifications, widgets and buttons float as separate glass cards (a 2/255 fill keeps the gaps clickable). **Launchpad** is one long grid that scrolls down (wheel, touchpad, Page Up/Down, arrow keys, dragging an icon to the top or bottom edge) with the rows fading at the edges and a slim scroll bar, as in current macOS; page dots and sideways paging are gone. Menu bar and dock keep their own translucency (they are on screen all the time; a snapshot would go stale) | the user wants macOS-like transparency and separation, and Launchpad to scroll down |
| 49 | 2026-12-09 | **macOS-faithful widgets and a Finder-style title bar on File Explorer.** Widgets: each kind has its own card as on macOS (blue glass battery with a ring and big percentage; dark calendar with a red month, bold days, grey weekends, red today; slate weather with place, big temperature, tomorrow's summary and a 5-day list from Open-Meteo `daily`; white analog face with numerals and an orange second hand on navy; white digital clock with a minute-tick ring; edge-to-edge photo), 22 px corners, 14 px gaps, no title labels, an "Edit Widgets" glass pill. Calendar and the digital clock may now be small. `weather_place` is typed in (Macoz never reverse-geocodes). Explorer: `titlebar::Frame::Full` covers its 40 px tab row with a macOS bar in the colour of its toolbar (sampled under the bar, and re-sampled for 1.2 s while a new window finishes opening, which fixed the wallpaper-coloured patch), buttons on the left, the folder name centred; dragging it moves the window with `SetWindowPos` (Explorer ignores a posted `SC_MOVE|HTCAPTION` from another process), double-click zooms. Costs: Explorer's tabs are hidden (Ctrl+T / Ctrl+Tab still work), dragging this bar does not snap, and only the focused Explorer window gets the bar | the user asked for widgets identical to macOS's and folder windows without the Windows feel |
| 50 | 2026-12-10 | **Windows' own Recycle Bin icon follows `general.macoz_icons`.** Explorer's desktop (normal mode) draws its own icons, so Macoz art never reached it. `look::sync_icons` (run at shell start and by Settings' sync) writes `trash-empty-1.ico`/`trash-full-1.ico` (PNG-in-ICO, 16–256 px, from `icon_art`) to `%APPDATA%\Macoz\look` and points `HKCU\...\Explorer\CLSID\{645FF040-…}\DefaultIcon` (default/empty/full) at them, ledgered as `look.icons.*`; `SHCNE_ASSOCCHANGED` refreshes Explorer live. Bump the file number when the art changes (Explorer caches by path). **Generic folder icons cannot follow per user**: tested on Windows 11, `Explorer\Shell Icons` 3/4 and `Software\Classes\{Directory,Folder}\DefaultIcon` under HKCU are ignored; only HKLM `Shell Icons` works (after an Explorer restart), which breaks the no-machine-wide-keys rule. Decided in #51. |
| 51 | 2026-12-10 | **Machine-wide folder icons: opt-in, behind Windows' administrator prompt — the one HKLM write.** User chose this over per-folder `desktop.ini`. Settings > Appearance switch `general.folder_icons_everywhere` (off by default) and a Yes/No question after install (default No; `--folder-icons` for silent installs). `folder_icons::request` starts the calling exe elevated (`ShellExecuteEx` "runas") with `--machine-folder-icons on|off`; settings, setup and restore handle that switch first thing in `main`. The elevated half writes `%ProgramData%\Macoz\icons\folder-1.ico` (every account can read it), keeps the replaced `Shell Icons` 3/4 values in `folder-icons-previous.json` beside it (machine state lives with the machine, not in one user's ledger, since another admin may undo it), then writes HKLM. Explorer only reads it at start, so the caller restarts Explorer through the Restart Manager (not killed; skipped in Full Shell Mode), falling back to starting it after 6 s. The machine is the truth: Settings reconciles the config value from `folder_icons::is_on()` when it opens. `macoz-restore` (and so uninstall) puts Windows' icon back, with one admin prompt; declining leaves it on and says so. Special folders with their own `desktop.ini` icons (Documents, Contacts, Saved Games…) keep Windows' icons. Message boxes are now topmost: the restart notice opened hidden behind the Settings window in the first VM run. Verified in the Windows 11 VM: on, off, restore. |
| 50 | 2026-12-09 | **Finder window (`macoz-finder`) and macOS window animations.** Instead of a new file manager, a normal top-level window hosts Windows' own file view through the documented `IExplorerBrowser` (`macoz-winapi::finder_host`), view only (`EBO_NOBORDER`, no command bar or panes, no headers in icon view), and Macoz draws the frame: traffic lights, a frosted sidebar (Favourites, drives, Trash) on DWM acrylic limited to the sidebar (`DwmExtendFrameIntoClientArea` left margin; glass over the whole window made the file view see-through), a toolbar that is the window's caption (`WM_NCHITTEST` → `HTCAPTION`, so dragging, snapping and double-click-zoom are Windows' own) with back/forward, folder name, icons/list/columns and a search field that opens Spotlight. Dark file view: `IVisualProperties::SetColor` plus `uxtheme` ordinals 135/133 (`SetPreferredAppMode`, `AllowDarkModeForWindow`; undocumented but widely used, harmless when missing) and `DarkMode_ItemsView`. Folders opened by Macoz (dock, Spotlight, Launchpad, desktop, Trash, the File Explorer pin when it has no window) go to it while `general.finder` is on. **Animations** (`macoz-winapi::window_anim`) for every window's traffic lights and the Finder's: close shrinks 6 % and fades, zoom animates the window's picture between sizes, minimize slides into the dock narrowing like the genie; Windows' own transition is switched off for that window (`DWMWA_TRANSITIONS_FORCEDISABLED`). The overlay is one hidden layered window reused per thread: destroying a Macoz surface posts `WM_QUIT` and ended the program | the user wants folders to feel like macOS without building a file manager; Windows keeps doing every file operation |
---

## 13. Open questions (answer as we learn)

- [ ] Which Windows dev machine is primary — Parallels arm64 VM, or physical x64 laptop?
- [ ] Monetization: one-time license + trial, or free dock with paid suite?
- [ ] Settings app: Tauri now, or defer and ship a config.toml + tray menu in v0.1?
- [ ] Is the "Cmd-key profile" worth the anti-cheat/low-level-hook risk at all?
- [ ] Product name (must survive a trademark search; "Macoz" is a placeholder).
- [ ] Full Shell Mode: ship it at all, or stay Coexist-only forever?
- [ ] Minimum build: hold at 22000, or raise to 22621 and make Mica mandatory?
- [ ] Weather + calendar widgets need network/accounts — own proxy, or direct API keys?
- [ ] Who draws the original icon set, and when (it gates every screenshot we publish)? *(2026-12-09: a code-drawn set exists, #47; a designer pass is still open)*

---

## 14. Glossary

- **Appbar** — a Win32 window registered via `SHAppBarMessage` that reserves desktop
  edge space so maximized windows don't cover it.
- **Cloaked window** — an HWND that exists but is hidden by DWM (common for UWP).
  Must be filtered out of any window list.
- **DWM** — Desktop Window Manager, Windows' compositor. Source of thumbnails, blur,
  corners, titlebar colour.
- **Mica / Acrylic** — Windows 11 system backdrop materials (vibrancy equivalents).
- **MSIX** — modern Windows package format; grants package identity and capabilities.
- **Shell hook** — mechanism to receive window create/destroy/activate events.
- **Surface** — one Macoz UI process (dock, menu bar, panel, …).
- **UIA** — UI Automation, Windows' accessibility API; our only (partial) route to
  another app's menus.

---

## 15. Reference UI inventory (from the user's own macOS, `design/reference/`)

Source screenshots, kept in repo:
`01-menubar.png`, `02-dock.webp`, `03-notification-center-widgets.webp`,
`04-desktop-launchpad-missioncontrol.webp`.

These are the target. Every element below is listed with its Windows feasibility, so no
one re-discovers the hard parts later.

Legend: **F** = full parity possible · **P** = partial / degraded · **S** = needs
Full Shell Mode (§16) · **N** = not possible, substitute required.

### 15.1 Menu bar (`01-menubar.png`, `04-…`)

| Element | Rating | Windows route |
|---|---|---|
| Clock + date, calendar popover | F | our own |
| Battery % + charging bolt | F | `GetSystemPowerStatus`, WinRT `Battery` for detail |
| Wi-Fi glyph + network list | F | `WlanOpenHandle`/`WlanGetAvailableNetworkList` |
| Do Not Disturb / Focus moon | P | read Windows focus state with `SHQueryUserNotificationState`; our own DND suppresses Macoz alerts. Setting Windows' own Focus Assist is undocumented — don't promise it |
| Spotlight glyph | F | ours |
| Control Center glyph | F | ours |
| Location-in-use arrow | P | poll `HKCU\…\CapabilityAccessManager\ConsentStore\location\*` `LastUsedTimeStart/Stop` (2 s). Same trick gives **mic and camera in-use dots** — a privacy feature worth shipping |
| **Third-party status items** (Telegram, Claude, WPS…) | **P / S** | see 15.1.1 — the single hardest item in the whole product |
| Per-app menus (File Edit View Window Help) | **N** | no protocol on Windows (§7.1). Substitute: app chip + Macoz commands; opt-in UIA scrape; long-shot "Macoz Menu SDK" apps can publish to |

#### 15.1.1 Getting other apps' tray icons into our menu bar

Windows' equivalent of macOS status items is the **system tray**, and the tray is owned
by `explorer.exe`. Apps call `Shell_NotifyIcon`, which sends `WM_COPYDATA` to the window
of class `Shell_TrayWnd`. Only the registered shell receives those.

Two routes, both planned:

- **(a) Mirror mode — Phase 2, best effort, ships by default.**
  **Primary path (22621+, the common case):** the tray is XAML and the classic toolbar is
  gone for primary icons — use **UI Automation** over the tray and
  `NotifyIconOverflowWindow` to enumerate and `Invoke` items.
  **Fallback path (21H2 / 22000):** walk `Shell_TrayWnd → TrayNotifyWnd → SysPager →
  ToolbarWindow32` and read `TBBUTTON` structs cross-process (`TB_GETBUTTON` +
  `ReadProcessMemory` into the Explorer process), proxying clicks back as the tray would. Icons come back low-res or not at all → fall back to `PrintWindow`
  cropping the tray rect.
  Verdict: works, version-sensitive, will break on Windows updates. Feature-flag it,
  degrade to "status items unavailable" rather than crash.

- **(b) Full Shell Mode — Phase 9, opt-in.** See §16. We become the shell, so we receive
  `Shell_NotifyIcon` directly: real icons, real tooltips, real context menus, zero
  scraping. Perfect fidelity, much higher risk.

### 15.2 Dock (`02-dock.webp`)

| Element | Rating | Route |
|---|---|---|
| Magnification, hover label tooltip | F | our renderer |
| Running indicator dots | F | window registry (shell hook) |
| Separator between pinned / recent / minimized | F | ours |
| **Notification badge** (red "1" on Settings) | F | count per-app unread from `UserNotificationListener` and badge the dock item. Reading other apps' own taskbar overlay icons is not exposed — our count is the source |
| **Minimized window thumbnails** (right section) | F | capture the last frame with `PrintWindow`/DWM **before** minimize; a minimized window's live DWM thumbnail is blank |
| **Stacks / folders** (Downloads fan) | F | shell folder enumeration + fan/grid/list views, our animation |
| **Trash** | F | `SHQueryRecycleBin` (full/empty state + count), `SHEmptyRecycleBin`, drop-to-delete via `IDropTarget` |
| Drag file onto app icon to open with it | F | `IDropTarget` + `ShellExecuteEx` |
| Launch bounce, genie minimize | F | our renderer |

### 15.3 Notification Center / Widgets (`03-…webp`)

This screenshot is a **widget canvas**, which Windows has no third-party-hostable
equivalent of. Windows 11's own Widgets board is closed: the `Windows.Widgets` API lets
apps *provide* widgets to Microsoft's board, not for us to *consume* them. So we build
our own widget framework and our own SDK.

| Widget | Rating | Route |
|---|---|---|
| Battery rings — laptop | F | `GetSystemPowerStatus` |
| Battery rings — headphones / peripherals | P | BLE GATT Battery Service `0x180F` via `Windows.Devices.Bluetooth.GenericAttributeProfile`, and HID battery usage page `0x85` for mice/keyboards. **Classic Bluetooth headsets (HFP `AT+IPHONEACCEV`) are not exposed by Windows** — those will show "unknown" |
| Calendar month grid | F | ours |
| Calendar *events* | P | Windows has no system calendar API for third parties. v1: month grid only; later: per-provider OAuth (Microsoft Graph, Google) or local `.ics` |
| Weather + hourly | F | third-party weather API; coarse location only, opt-in, no PII (§8/§11) |
| Analog clock, flip clock | F | ours |
| Photo widget | F | local folder |
| Edit mode: add / drag-reorder / resize (S,M,L) | F | ours |
| Third-party widgets | F (later) | our own widget SDK — a declarative manifest + WebView render target |

### 15.4 Launchpad / "Applications" view (`04-…webp`)

Grid of all apps with auto categories (Productivity & Finance, Social, Developer Tools,
Utilities, Entertainment, Creativity, Other), search-to-filter, pages.

- App list: F — `shell:AppsFolder` already built in Phase 1.
- **Categorisation: P** — Windows ships no reliable app category metadata. Strategy, in
  order: (1) a curated `categories.toml` we ship and update for the top ~2000 apps,
  (2) Start-menu folder + publisher + exe version-info heuristics, (3) "Other",
  (4) user override by drag, which is remembered. Be honest that it's a curated list.
- Uninstall from the grid: F — ARP `UninstallString` for Win32, `Get-AppxPackage`
  removal for MSIX/UWP.
- Folders, drag-reorder, pages: F.

### 15.5 Mission Control / Spaces bar (`04-…webp`, bottom strip)

- Window grid with live previews: F (DWM thumbnails, §6).
- **Per-desktop thumbnails in the Spaces bar: P** — windows on *other* virtual desktops
  are DWM-cloaked, so their live thumbnail is blank. Cache a composite per desktop from
  the last time it was visible, and refresh on switch.
- Drag a window between desktops, "Apps" (App Exposé) button: P, depends on the
  undocumented virtual-desktop shim (§7.5).

### 15.6 Deliberate extras — where we beat macOS on Windows

Asked for: "additional things as well". These are cheap on Windows and are good
differentiators:

- **Per-app volume mixer** in Control Center (`IAudioSessionManager2`) — macOS has no
  built-in equivalent.
- **Mic / camera / location in-use indicators** in the menu bar, per app.
- **Peripheral battery everywhere** (HID mice, keyboards, controllers).
- **Window tiling beyond macOS**: thirds, quarters, custom zones, keyboard-driven.
- **Alt-Tab with live thumbnails** styled like macOS Cmd-Tab (the user already runs
  AltTab on macOS — treat it as a required feature, not a nice-to-have).
- **Clipboard history** surfaced in Spotlight.
- **Hot corners.**
- **Per-app keyboard-shortcut profiles** (opt-in, §7.4).

### 15.7 App zoo for compatibility testing (from the user's own machine)

Chrome, Firefox, Edge, Telegram, WhatsApp, Discord, WPS Office, Microsoft Office,
Adobe Acrobat, Yandex Music, Spotify, Steam + one fullscreen game, VS Code, an Electron
app, a UWP/MSIX app, Windows Terminal/WSL. Plus whatever installs a tray icon with a
custom context menu — that is the class that breaks mirror mode.

---

## 16. Full Shell Mode (opt-in, Phase 9) — the "do it properly" escape hatch

Replacing the Windows shell means setting
`HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell` to `macoz-shell.exe`
instead of `explorer.exe` (per-user, no system-wide change needed). Prior art: Cairo
Shell, bbLean, Emerge Desktop.

What it buys:
- We own `Shell_TrayWnd` → **real tray icons, tooltips and context menus** in the menu
  bar, with no scraping and no version fragility.
- Full control of taskbar space, `TaskbarCreated` semantics, shell hook delivery.
- No more fighting Explorer re-asserting the taskbar.

What it costs — we must then provide, or deliberately delegate:
- Desktop window + wallpaper + desktop icons + right-click menu
- Drag-and-drop between desktop and apps
- Alt-Tab and Win+Tab (Explorer's are gone)
- File dialogs still work (they're `comdlg32`, not Explorer) — verify
- Explorer windows still open for file browsing — verify
- Recovery: if `macoz-shell.exe` fails to start, the user gets a **black screen**.
  Mandatory mitigations: watchdog that restores `explorer.exe` after N failed starts,
  `macoz-restore.exe` runnable from Task Manager → Run new task, and a documented
  Safe Mode path. **Do not ship this without that recovery story tested.**

Decision: default install is **Coexist Mode** (Explorer alive, taskbar auto-hidden).
Full Shell Mode is an advanced, clearly-warned opt-in for users who want perfect
status items.

---

## 17. Capability matrix & runtime gating (across Windows 11 builds)

Windows 11 is not one target. This section is the contract that keeps one binary working
from 21H2 to 24H2 and beyond.

### 17.1 The rule

**No compile-time OS branching. Ever.** No `#[cfg]` per Windows version, no separate
build per release, no "21H2 edition" of the installer. One binary per architecture asks
`caps()` at runtime and adapts.

Version detection uses `RtlGetVersion` (ntdll), **not** `GetVersionEx` or
`VerifyVersionInfo` — those lie to unmanifested processes and report 6.2 forever.
Where possible, prefer **feature probing over version checks**: call the API, check the
`HRESULT`, cache the result. Version numbers are the fallback, not the first choice.

```rust
// macoz-winapi::caps — built once at startup, immutable, queried everywhere
pub struct Caps {
    pub build: u32,              // real build via RtlGetVersion
    pub supported: bool,         // build >= 22000
    pub mica: bool,              // >= 22621, probed
    pub rounded_corners: bool,   // >= 22000, probed
    pub caption_color: bool,     // >= 22000, probed
    pub tray_style: TrayStyle,   // Classic (22000) | Xaml (22621+)
    pub virtual_desktop: VdSupport, // Shim(build) | Unsupported
    pub webview2: bool,          // runtime present (preinstalled on 11, can be removed)
    pub precision_touchpad: bool,
    pub managed_device: bool,    // policy may block us (Pro / Intune / domain)
    pub edition: String,         // DIAGNOSTIC LOGGING ONLY — never branch on it
}
```

Every surface asks `caps` and **removes** unsupported UI. Never grey out, never error.
Below build 22000 the app shows one honest dialog and exits — it does not half-run.

### 17.2 The matrix

| Capability | 21H2 (22000) | 22H2 (22621) | 23H2 (22631) | 24H2 (26100) | Fallback on 21H2 |
|---|---|---|---|---|---|
| Dock, menu bar, appbars (`SHAppBarMessage`) | ✅ | ✅ | ✅ | ✅ | — |
| Shell hook window events | ✅ | ✅ | ✅ | ✅ | — |
| DWM thumbnails (previews, Mission Control) | ✅ | ✅ | ✅ | ✅ | — |
| `UserNotificationListener` (needs MSIX identity) | ✅ | ✅ | ✅ | ✅ | — |
| Media transport controls (Now Playing) | ✅ | ✅ | ✅ | ✅ | — |
| Core Audio volume + per-app mixer | ✅ | ✅ | ✅ | ✅ | — |
| Wi-Fi / Bluetooth / battery / HID + BLE battery | ✅ | ✅ | ✅ | ✅ | — |
| Windows Search (`Search.CollatorDSO`) | ✅ | ✅ | ✅ | ✅ | — |
| Raw-input touchpad gestures | ✅ | ✅ | ✅ | ✅ | — |
| Privacy indicators (ConsentStore registry) | ✅ | ✅ | ✅ | ✅ | — |
| `DWMWA_WINDOW_CORNER_PREFERENCE` | ✅ | ✅ | ✅ | ✅ | — |
| `DWMWA_CAPTION_COLOR` on foreign windows | ✅ | ✅ | ✅ | ✅ | — |
| WebView2 runtime | ✅ preinstalled | ✅ | ✅ | ✅ | installer still probes and chains the bootstrapper |
| **Mica / `DWMWA_SYSTEMBACKDROP_TYPE`** | ❌ | ✅ | ✅ | ✅ | acrylic via `SetWindowCompositionAttribute`, else our own `wgpu` backdrop |
| **Tray mirroring path** | classic `ToolbarWindow32` + `TB_GETBUTTON` | ⚠️ XAML → UI Automation | ⚠️ XAML | ⚠️ XAML | both paths ship; `caps.tray_style` picks |
| Virtual desktops (internal COM) | ⚠️ own CLSIDs | ⚠️ changed | ⚠️ changed | ⚠️ changed | shim table per build; else Spaces UI hidden |

### 17.3 Consequences we accept

- **21H2 loses Mica only.** Our own surfaces already render their own backdrop in
  `wgpu`; the gap is limited to the Tauri panels, which resolve a token value instead.
- **The XAML tray is the common case now** (22621+), so the UI Automation mirroring path
  is the primary implementation and the classic path is the 21H2 fallback — the reverse
  of the earlier Windows 10 plan. Build the XAML path first.
- Virtual-desktop internals still change per build. Unchanged risk, unchanged mitigation:
  a build-keyed shim table and a clean "Spaces unavailable" degradation.
- `tokens.json` carries **one material set** with a `mica`/`acrylic` resolution at
  startup from `caps`.

### 17.4 Policy / managed machines (the real Pro difference)

On domain-joined or Intune-managed Pro machines, Group Policy can block: notification
listener access, registry writes under `HKCU\...\Policies`, startup tasks, shell
replacement (Phase 9) and MSIX sideloading. Detect once at startup (`managed_device`),
log it, and degrade with an honest message — never retry in a loop against a policy that
will keep saying no.

### 17.5 Testing requirement (binding)

CI builds x64 + arm64 from one source tree. Manual verification per release runs on
**snapshotted VMs**: Win11 Home 24H2, Win11 Pro 24H2, Win11 22H2 (the Mica boundary is
*below* it, so it is the oldest common config), and one 21H2 image for the no-Mica +
classic-tray path — plus a domain-joined or Intune-enrolled Pro image for the policy
path. Every phase's exit criteria apply on 21H2 as well as 24H2.

---

## 18. Facts learned on real Windows (first run, 2026-12-01)

Each of these was verified in the test VM (Windows 11 24H2 ARM64). Several overturned what this
file said before. Details and evidence: `docs/phase1-test-report.md`.

**Shell and taskbar**
- The shell-hook registration (`RegisterShellHookWindow`) **survives an Explorer restart**;
  it belongs to the window system. Registering an already-registered window fails. After
  `TaskbarCreated`: deregister, register, and rebuild the registry from enumeration anyway,
  because events can be missed while Explorer is down. Tray icons and taskbar settings, by
  contrast, *are* lost and must be re-applied.
- `ABS_ALWAYSONTOP` has been neither reported by `ABM_GETSTATE` nor honoured by `ABM_SETSTATE`
  since Windows 7. Model auto-hide only.
- Explorer may come back from a restart with auto-hide already on; the ledger must keep the
  first recorded value, and does.
- If the machine loses power while the taskbar is auto-hidden, Windows can drop the unsaved
  setting. The ledger entry then goes stale; restore is idempotent, so that is harmless.
- An auto-hidden taskbar stays visible while the pointer is on the bottom edge.

**Apps and windows**
- AppsFolder IDs come in three shapes: package AUMIDs (`pkg_hash!App`), auto-generated ones
  (`Microsoft.AutoGenerated.{GUID}`), and known-folder paths (`{FOLDERID}\relative\path.exe`).
  Take the ID from `SIGDN_PARENTRELATIVEPARSING`; never split a parsing name on backslashes.
- UWP windows report `ApplicationFrameHost.exe` as their process. Map windows to apps by the
  window's AppUserModelID (property store), not by executable path.
- `IShellItemImageFactory` can return a 44×44 icon for a Store app when 96 is requested.

**Managed-device detection**
- A clean, unjoined install has 18 subkeys under `HKLM\SOFTWARE\Policies\Microsoft\Windows`
  and 32 entries under `HKLM\SOFTWARE\Microsoft\Enrollments`; three of those carry a
  `ProviderID`: `Local Authority`, `Deploy Authority`, `Cloud Authority`.
- Managed means: domain-joined (`NetGetJoinInformation`), Entra-joined
  (`SYSTEM\CurrentControlSet\Control\CloudDomainJoin\JoinInfo` has an entry), or an
  enrollment whose provider is not one of the built-in authorities (Intune's is `MS DM Server`).

**Driving a Windows VM from the Mac** (all in `scripts/vm/`)
- The UTM guest agent runs commands as `NT AUTHORITY\SYSTEM` in session 0, which has no
  desktop. Anything touching the taskbar, tray or windows runs as the user through a one-shot
  interactive scheduled task: `vmrun.sh`.
- Two `cmd` traps: everything after `if exist …` on a line belongs to the `if`; and a `)` in an
  echoed string closes the helper's parenthesised block.
- Programs started with `start` inherit the redirected stdout handle and keep the file open, so
  the helper writes a fresh file per run and refuses to report success without a start marker.
- UTM cannot live-snapshot a VM with an emulated NVMe disk. Shut down cleanly, then snapshot.
- `winget` is absent from an image built from UUP files; install tools from vendor URLs and
  verify signatures or published hashes.

**Dock v1 on Windows (2026-12-02)**
- Window→app matching: own AUMID first; then known hosts (`explorer.exe` → File Explorer, since
  Explorer windows have no AUMID and the File Explorer app's target is a shell folder); then the
  executable against shortcut targets **only when unambiguous**: an SDK shortcut targets
  `explorer.exe` and several VS prompts target `cmd.exe`.
- Explorer saves taskbar state (`StuckRects3`, byte 8, bit 0 = auto-hide) on its own schedule,
  not when `ABM_SETSTATE` changes it. A restore must write the saved bit too, or a later Explorer
  restart or sign-in brings back a stale value.
- **UIPI:** a higher-integrity (elevated) Macoz does not receive Explorer's `TaskbarCreated`
  broadcast or appbar notifications unless each window allows them with
  `ChangeWindowMessageFilterEx`. A window owning a tray icon seems to get `TaskbarCreated` anyway.
- Appbars must follow `ABN_POSCHANGED`: after an Explorer restart the taskbar is briefly visible,
  and a dock that reserves during that moment lands above it and stays there.
- Windows cleans up the appbar of a hard-killed process (Win11 24H2).
- A per-pixel-alpha layered window passes clicks through transparent pixels, so a full-width
  dock window costs nothing outside the slab; the auto-hidden taskbar still reveals over it.
- Idle cost measured: dock 0.00 %, shell 0.10 % of one core over 30 s.

**Following the auto-hidden taskbar (2026-12-02)**
- Auto-hidden, the taskbar rect is the bar moved down to leave a 2 px sliver on screen; revealed,
  it sits fully on screen. `macoz_core::dock::taskbar_lift` turns that into how far to rise.
- `EVENT_OBJECT_LOCATIONCHANGE` from an out-of-context hook on the tray window is **not**
  delivered promptly: a hide arrived 20+ s late (only when something else woke the thread), and
  after an Explorer restart a reveal never arrived. Treat it as a hint and poll as a backstop.
- An appbar that re-sends `ABM_SETPOS` on every `ABN_POSCHANGED` ping-pongs with Windows: after
  an Explorer restart this logged 57 reservations in milliseconds and spiked CPU to 13 %. Send
  `ABM_SETPOS` only when the pinned rect differs from what was last granted.
- Calling `ShowWindow` on every presented frame of a layered appbar window also generates
  position notifications for nothing; show it once.

**Dock input and app lifecycle (2026-12-02)**
- Windows sends a synthetic `WM_MOUSEMOVE` whenever the window under a resting pointer is
  repainted. A surface that repaints in answer to every move renders forever (the dock hit
  39 % CPU with the pointer parked on it). Ignore moves that do not change the position.
- Closing a UWP app (Settings) hides or cloaks its `ApplicationFrameWindow`; no
  `HSHELL_WINDOWDESTROYED` arrives. The registry re-checks tracked windows on every focus
  change and drops those that no longer count as open.
- Explorer destroys a closed folder window a few seconds late; its dock dot lingers that long.
- `ShellExecuteW` on a `shell:AppsFolder\<AUMID>` item blocks until the app has started
  (5–10 s for File Explorer and Settings in the VM). Launch from a short-lived thread with its
  own COM apartment (`apps::launch_detached`).
- `TrackPopupMenu` needs its owner in the foreground to dismiss on an outside click; the dock
  takes the foreground for the menu and hands it back to the previous window afterwards.
- VM harness: UTM input arrives with up to a few seconds of lag and can land after a later
  screenshot; wait 2–3 s after each click before judging, and read the dock log for timing.

**Launch bounce and event-loop hygiene (2026-12-02)**
- A popup menu's modal loop keeps dispatching the frame timer while the dock cannot drain its
  queue. Queued `Frame` events must be coalesced, or closing a menu after a minute replays
  thousands of frames back to back (96 % CPU for a minute). Pointer moves are coalesced too.
- The dock keeps a busy-loop detector (`LoadWatch` in `macoz-dock`): event counts and its own
  handling time per 10 s, logged at debug when busy and as a warning when it looks runaway.
- A debug build spends ~20 ms per dock frame (tiny-skia unoptimised, 1024×136): animations
  run at about half rate. Judge animation smoothness and CPU only on release builds.
- In a **debug** build in the VM, each wake of the dock thread cost ~1 ms inside `GetMessageW`
  while the pointer rested on the dock (thread ~1 % CPU, our code ~0.1 %). A release build
  does not show it (0.05 %, 1.1 M cycles/s vs 17.5 M), so it is a debug-build effect.
- Release dock frames take 0.9–1.9 ms on average, slowest 5.9 ms (VM): inside the 8 ms budget.
  Frames are paced by a 16 ms `SetTimer`, which Windows rounds to its 15.6 ms tick; holding the
  display refresh exactly needs vsync pacing (`DwmFlush` or a composition clock) later.
- VM harness: `vmtype.sh -k escape` types the word; use `-k esc`. The panic-hotkey keystroke
  often also opens Start or Task View in the guest, and a console started by `vmrun.sh` can
  flash its taskbar button, keeping the auto-hidden taskbar up. Reset the desktop and check a
  screenshot before measuring anything that depends on the taskbar or the pointer.

**Trash and drag to reorder (2026-12-02)**
- `SHChangeNotifyRegister` on the Recycle Bin's PIDL (`FOLDERID_RecycleBinFolder`, recursive,
  shell + interrupt level) reports a recycled file within a second; `SHQueryRecycleBinW` then
  gives the count. No polling. Re-register after an Explorer restart.
- The Recycle Bin shell item (`::{645FF040-5081-101B-9F08-00AA002F954E}`) draws whichever icon
  is current, so the dock caches it per state (`recycle-bin:full` / `recycle-bin:empty`).
- `SHEmptyRecycleBinW`'s confirmation dialog belongs to the calling process; the dock showed
  itself as a running app until its own windows were filtered out of the model.
- A layered window gets pointer moves outside itself during a drag only with `SetCapture`;
  `WM_CAPTURECHANGED` arrives for our own `ReleaseCapture` too, so the drop is handled first.
- Drags cannot be drawn outside the dock's window (136 px tall); the dragged icon lifts as far
  as the window allows and a "Remove" label shows when a drop would take it out.
- VM harness: UTM scripting only clicks. Drags are injected in the guest with queued absolute
  `mouse_event` moves (`SetCursorPos` moves can overtake the button events); mid-drag frames are
  captured in the guest (`CopyFromScreen`) because a concurrent UTM screenshot breaks the
  running `vmrun.sh`. The `vmrun.sh` console window also shows up in the dock while it runs.

**Importing taskbar pins and receiving dropped files (2026-12-02)**
- The taskbar's pins are in `HKCU\...\Explorer\Taskband\Favorites` (binary), partly mirrored as
  `.lnk` files in `%APPDATA%\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar`.
  The folder holds only classic apps (File Explorer in the VM); Store apps such as Outlook exist
  only inside the blob, as AppUserModelIDs. The blob has no readable layout, so Macoz finds the
  UTF-16 strings in order (both byte alignments) and keeps those that match an installed app's
  ID or a `.lnk` name that matches an app's display name. Tested on the VM's real blob.
- **UIPI blocks drag and drop** from a medium-integrity Explorer to a high-integrity (elevated)
  window. Macoz allows `WM_DROPFILES` and `WM_COPYGLOBALDATA` through, but that did not help in
  the VM, where the test harness runs everything elevated: drops arrived only after relaunching
  Macoz at medium integrity (`runas /trustlevel:0x20000`), which is how a normal login starts it.
  A user who runs Macoz as administrator cannot drop from Explorer.
- Tests that need a drop: inject the drag in the guest (`drag.ps1`), hide the harness console and
  focus the Explorer window first (the console `vmrun.sh` opens covers it), or post a synthetic
  `WM_DROPFILES` (`postdrop.ps1`: `GlobalAlloc(GMEM_SHARE)` DROPFILES block, `PostMessage`).
- A `.lnk` to a Windows-provided packaged app (Notepad) points at a stub `.exe` with no
  Start-menu target path, so it pins as a `path:` item, not as the packaged app.

**Display changes, full screen, auto-hide, soak (2026-12-02)**
- Resolution and scale changes need no special code beyond `WM_DISPLAYCHANGE` / `WM_DPICHANGED`:
  the dock re-reads its monitor, resizes, re-reserves the edge (80 → 100 px at 125 %) and
  rebuilds scale-dependent icons and labels. Verified 1024×768 ↔ 1280×1024 and 100 % ↔ 125 %.
- `ShowWindow(SW_HIDE)` is not enough to keep an appbar window hidden: any later repaint
  (a new window opening) re-showed it over a full-screen app. `LayeredWindow` now keeps a
  `hidden` flag that `present` respects.
- A layered window passes the pointer through only where alpha is 0, so an almost invisible
  (alpha 1) strip catches it. But the auto-hidden Windows taskbar owns the bottom two screen
  rows and is on top, so the edge strip never gets the pointer there; the dock reveals when the
  taskbar does.
- `Config::load_or_create` moves a malformed file to `config.toml.bad` and writes defaults.
  Correct at start-up, destructive for live reload: `Config::read_existing` never touches the file.
- Soak (VM, 24 cycles, ~5 min): dock private memory 11.9 MB → 14.5 MB at the first app launch
  (icons), then flat at 14.4–14.6 MB; handles 328 → 412 → 404; threads 6–7; shell flat at 6.2 MB.
- VM harness: `ChangeDisplaySettings` with flag 1 (CDS_UPDATEREGISTRY) keeps a resolution; with 0
  it reverts when the calling process exits. The guest has 26 display modes, so resolution
  changes are easy to script, but only one display, so multi-monitor is not.

**Menu bar v1 (2026-12-02)**
- Top appbar: `ABM_SETPOS` on `Edge::Top` works like the bottom one. With the dock the work area
  in the 1024×768 VM is `0,26 1024×662` (26 top + 80 bottom).
- The window must be on its monitor **before** the edge is reserved (Windows reserves on the
  window's monitor): render (which moves it), then `reserve`, as in the dock.
- `GetSystemPowerStatus`: `BatteryFlag` 128 = no battery (item hidden), 255 = unknown; plugged in
  and below 100 % counts as charging. The VM has no battery; `MACOZ_FAKE_BATTERY=78c` (percent,
  `c` = charging) shows one for screenshots.
- 12/24-hour comes from `HKCU\Control Panel\International\iTime`, not the locale name.
- Day and month names are English only until the settings window brings localisation.

**Menu bar popovers and status items (2026-12-02)**
- **Pointer capture does not work for a surface that is never foreground.** `SetCapture` while no
  button is down is honoured only for the foreground window. It worked intermittently (when a
  click was still in flight) and failed otherwise, so a popover could not rely on it to see
  outside clicks. Fix: while the popover is open, a 60 ms timer asks `GetAsyncKeyState` whether a
  button went down outside the bar and popover, or Escape was pressed. The low "pressed since
  last call" bit catches clicks shorter than the interval.
- An `ABM`-style activation event (`Activated`) also fires when the *same* window re-announces
  itself; dismissing a popover on every activation closed it spuriously. Compare with the window
  that was in front when it opened.
- `WM_CAPTURECHANGED` is sent for our own `ReleaseCapture` too (button-up); do not read it as loss.
- Readers: `NetworkInformation::GetInternetConnectionProfile` gives wired / Wi-Fi + `GetSignalBars`
  (0–5); Bluetooth via `Radio::GetRadiosAsync` on a short-lived MTA thread (blocking `.get()` on
  the STA bar thread risks a deadlock); volume via `IAudioEndpointVolume`; layout via
  `GetKeyboardLayout` of the foreground thread (the item shows only with 2+ layouts); Do Not
  Disturb from `Notifications\Settings\NOC_GLOBAL_SETTING_TOASTS_ENABLED` = 0 (the value is
  absent until it has been toggled once, so absent means off). VM readings: wired, no battery, no
  Bluetooth, no audio, one layout, DND off. `MACOZ_FAKE_STATUS` fills in hardware for screenshots.
- Release in the VM: menu bar 0.21 % of one core, dock 0.16 %, shell 0.00 % (total 0.37 %, budget
  0.5 %). The 10 s status refresh (WinRT network read, audio endpoint, a 1.5 s-bounded Bluetooth
  read every 30 s) is the likely cost; event subscriptions are the fix if it must go lower.

**Privacy indicators (2026-12-02)**
- `HKCU\...\CapabilityAccessManager\ConsentStore\<microphone|webcam|location>` has one subkey per
  app: package family names for Store apps, and under `NonPackaged` the executable path with
  `\` written as `#`. Each has `LastUsedTimeStart` and `LastUsedTimeStop` (QWORD FILETIME). In use
  means start set and later than stop (Windows zeroes stop when use begins). Names shown to people
  drop the publisher prefix and hash (`Microsoft.WindowsCamera_8wekyb3d8bbwe` → `WindowsCamera`).
- These records are written by Windows when an app opens the device, so they cover apps Macoz has
  never heard of; a classic app that bypasses the capability broker (rare) would not show.
- A 2 s registry poll (4 key walks) was chosen over `RegNotifyChangeKeyValue`: the notification
  fires on every write under the store and needs a watcher thread per sensor. If the bar's idle
  cost must drop, that is the first thing to change (release in the VM: menu bar 0.16 %, whole
  product 0.37–0.53 % against the 0.5 % budget; the run-to-run spread in the VM is larger than
  the effect of any one timer).
- A window that grows to hold a tooltip keeps working because its extra pixels are fully
  transparent (clicks pass through), and `PointerLeave` is relative to the window, not to the bar.

**Tray mirroring on Windows 11 24H2 (2026-12-02)**
- Explorer's XAML tray is visible to UI Automation under `Shell_TrayWnd`: other apps' icons are
  buttons with `AutomationId = NotifyItemIcon` and the tooltip as `Name` (`OneDrive\nNot signed in`);
  Windows' own (network, volume, clock) are `SystemTrayIcon`. Icons in the overflow are not in
  that tree: the `Show Hidden Icons` button (Invoke) opens a `TopLevelWindowForOverflowXamlIsland`
  window holding them.
- UI Automation gives no icon image and no executable. `NotifyIconSettings` (22H2+) does: per
  icon `ExecutablePath`, `InitialTooltip`, `UID` and `IconSnapshot` (a PNG). It is never cleaned
  up, so an old build or a quit app leaves a key: filter by "a process with that file name is
  running". Windows' own keys use `{KnownFolderGuid}\file.exe` paths.
- A tray button answers `InvokePattern.Invoke` as a left click. There is no right-click pattern:
  focus the button (`SetFocus`) after making the taskbar the foreground window (keys go to the
  foreground window; a console in front received the first attempt), then send the Menu key
  (`VK_APPS`). The app's context menu appears; OneDrive also opened its flyout as a side effect.
- Cost: asking each running process for its path (`OpenProcess` + `QueryFullProcessImageName`,
  ~100 processes every 10 s) raised the menu bar from 0.16 % to 0.52 % of a core. The process
  snapshot already carries file names; comparing by file name costs nothing measurable.
- Not handled: an icon whose app changes it at run time (the snapshot is Windows' last saved
  copy); two apps with the same file name; Windows' own icons are deliberately left out.

**Macoz menu and app menu (2026-12-02)**
- `TrackPopupMenu` with `TPM_TOPALIGN | TPM_LEFTALIGN` at the bar's bottom edge hangs a menu
  under the bar; the menu bar window is never foreground, so `menu::popup_placed` makes it
  foreground for the menu (as the dock's does) and hands focus back.
- The foreground window changes while a menu is open, so the app menu reads the front window
  **before** opening it.
- `MessageBoxW` from a surface that is never in front needs `MB_SETFOREGROUND | MB_TOPMOST` or it
  can open behind the user's windows; `MB_DEFBUTTON2` with `MB_YESNO` makes No the default.
- Quit Macoz posts `WM_APP+3` to the `MacozShellHost` window; the shell treats it as the tray's
  Quit, so the usual order runs (stop dock and bar, release strips, restore the taskbar).
- Hide/Quit act on every window of the program (same executable), not just the front one. Closing
  is `WM_CLOSE`, so an app with unsaved work asks, as its own close button would.
- The Start menu and Search are `StartMenuExperienceHost` / `SearchHost`; closing them announces
  no focus event, so the front-app name is also re-read on the 10 s tick.

**Bar monitor, auto-hide, Escape (2026-12-02)**
- An auto-hide top bar needs nothing from the Windows taskbar (unlike the dock): the window is
  slid up so only `AUTOHIDE_STRIP_PX` rows are on screen, painted alpha 1 so they catch the
  pointer; a 250 ms timer exists only while a hide is pending. It registers no appbar, so windows
  use the full height.
- Escape-to-close was **verified** with a real `keybd_event` sent from a process started *before*
  the popover opened. Starting the key sender from the test harness opens a console and a
  scheduled task, whose own input trips the "button went down outside" check first.
- Empty-after-filter needs an explicit refresh: "the set did not change" compared an empty list
  with an empty list and left the old icon in the status.
- At 125 % the bar is 33 px tall and the work area is `0,26`-style physical rows scaled, the
  calendar and icons scale with it (`docs/phase2/10-…`).

**Phase 3 facts (2026-12-02)**
- `UserNotification.AppInfo()` fails with `E_NOTIMPL` for toasts posted under another app's
  AUMID that has no registered display info; real apps are fine. Test toasts therefore use
  registered test apps (`HKCU\Software\Classes\AppUserModelId\Macoz.Test.*`) or PowerShell's AUMID.
- Flipping `ConsentStore\userNotificationListener` in the registry does **not** deny the listener
  (Windows keeps the real grant elsewhere), so the denied state is host-tested only.
- A never-foreground window gets no keyboard events, so panel keyboard navigation polls
  `GetAsyncKeyState` on the 60 ms dismiss timer and acts only after Tab or an arrow engages it.
  The same keys also reach the app that has focus; that is the cost of not stealing focus.
- The opening click is still "pressed since last call" in `GetAsyncKeyState`: consume it when a
  panel opens and ignore outside clicks for 300 ms, or the panel closes within 110 ms.
- WinRT async calls (`RequestAccessAsync`, `GetNotificationsAsync`, media sessions, radios,
  Bluetooth device queries) block; each runs on a short-lived MTA thread with a time limit.
- `GlobalSystemMediaTransportControlsSessionManager`, radios, `IAudioSessionManager2`, WMI
  brightness, DDC/CI, BLE battery and Geolocator could only be written, not run, in the VM
  (no audio, radio, panel, battery or location hardware). See the Phase 3 report.

---

## 19. HANDOVER — where everything stands (written 2026-12-04 at the end of a long session)

This section is for whoever (a fresh Claude session, or the human) continues next. It is written to
be read first. Everything below was true when the section was written; check `git log` and
`git status` before trusting any "not committed" claim.

### 19.1 Where the code is

| Thing | State |
|---|---|
| Repo | `/Users/jaysindar/something`, GitHub `jaysindarov/macoz.me` (the name does not match the project; the repo is the right one, the human created it) |
| `master` | contains Phases 0–7. The human **pushed and merged PR #1** (`macoz-phases-3-to-7`, merge commit `c9fefeb`). |
| `macoz-phase-8` (current branch, local only) | `5df075b` Phase 8 (bar SDK + automations, committed) and `4608684` Phase 9 work in progress (committed). **Not pushed.** This sandbox's `gh`/git got `403 Permission denied` on push; the human pushes. Ask them to push `macoz-phase-8` and open a PR (title idea: "Phases 8 and 9 (WIP): bar SDK, automations, Full Shell Mode"). |
| Working tree | clean when this was written |
| Host tests | `cargo test -p macoz-core` = **344 pass**; `cargo test -p macoz-sdk` = 3 + 1 doctest |
| Lints | `RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --target {aarch64,x86_64}-pc-windows-msvc` clean; `scripts/check-unsafe-boundary.sh` and `scripts/check-no-os-branching.sh` pass |
| Never done | the code has **never been linked or run on x64**, only aarch64 in the UTM VM |

Standing rules the human set (keep following them): chat replies caveman-terse; code, commits and PR
text normal; commit messages end with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`; PR bodies
end with `🤖 Generated with [Claude Code](https://claude.com/claude-code)`; keep the task list current; confirm
before security-setting changes; never put the user's email in external requests; no Apple assets;
be honest about what the VM cannot verify; never `kill explorer.exe` except in deliberate VM tests.

### 19.2 Phase by phase (what exists, what was proven, what was not)

Reports with evidence: `docs/phase1-test-report.md` (all phases, appended in order) and screenshots under
`docs/phase{1..9}/`. Decisions: §12 table (#1–#45 plus the Phase 9 notes in §19.4). Checklists: `plan.md`
(statuses were kept up to date through Phase 8; Phase 9's block still says "not started", update it).

- **Phases 0–3** (shell host, dock, menu bar, Control/Notification Center, widgets): built; hardware-only parts
  were never run (Wi-Fi, Bluetooth, volume, brightness, Now Playing, batteries, location, denied notification
  access, 125 % and above DPI, second monitor).
- **Phase 4** (Spotlight, Launchpad): built and run. Not verified: 1M-file index latency, uninstall of a real
  removable app, drag-to-page-edge, currency rates (opt-in fetch **not built**), Everything integration (**not
  built**), real shell PDF thumbnails (Windows.Data.Pdf path is used).
- **Phase 5** (snap, switcher, Mission Control, Exposé, Spaces bar, gestures, hot corners, chrome): built.
  Verified: snap hotkeys (letter keys only), drag-to-edge, Mission Control, Exposé, click-to-focus, a hot corner,
  the switcher opening/rendering (log only, never on screen), traffic lights drawn. **Not verified:** the
  switcher on screen, the snap ghost preview on screen, arrow-key hotkeys, touchpad gestures (no touchpad; the
  HID reading code in `macoz-winapi/src/touchpad.rs` has never run), title-bar recolour (no visible effect seen),
  traffic-light button clicks, Mica on foreign windows, Spaces on a multi-desktop 24H2 PC (Spaces turns itself off
  there: Windows 24H2 does not write `VirtualDesktopIDs`), next-monitor, DPI > 100 %, windows run as admin.
- **Phase 6** (settings app, theme/accent, cursors/sounds/wallpaper, onboarding, UIA, reduced motion, Uzbek):
  built and run. Registry diff before apply vs after restore was **identical**. Not verified: Narrator, high
  contrast, the sunset flip at dusk, Mica, the cursor files being used, light-theme settings app, Uzbek beyond the
  settings app (menu bar/dock text are English only; Uzbek strings never reviewed by a native speaker).
- **Phase 7** (installer, uninstall, update rules, scrubbed crash reports, release docs): built; VM
  install/run/uninstall left registry and folders identical. **Not possible from this sandbox:** code-signing
  certificate and signing, SmartScreen/Defender reputation, Velopack (deliberately not adopted, #43), update
  downloader and delta packages, a freshly imaged machine, the real app zoo (Chrome, Office, Spotify, Steam…),
  licensing (undecided), a stranger test.
- **Phase 8** (bar SDK, automations): built and run (approval prompt, item in bar, menu, command delivered,
  hotkey/time/opened automation rules). **Not built:** file manager, calendar/mail integrations, phone pairing,
  Stage Manager layouts, widget host, gallery, plugin `label` drawing, non-Rust SDK bindings. Not verified:
  app-menu path with a real window, two plugins at once, a plugin that stops reading, `appearance`/web-address
  `open` steps, day-of-week limits, a PC sleeping through a timed rule.
- **Phase 9** (Full Shell Mode): **in progress**, see 19.3.

### 19.3 Phase 9 — exactly where it stopped

**Verified in the VM (evidence in `docs/phase9/`, report section still to write):**
1. `macoz-guard` watchdog rules, host-tested (`macoz-core/src/guard.rs`, 7 tests incl. a 20-round simulation).
2. `scripts/vm/guest-guard-test.ps1`: 20 forced start-up failures (exit 2, panic, killed hang, a clean quit as the
   last round) each ended at a running stand-in "Explorer" in 2.2–2.8 s (**20/20**). The stand-in programs are
   `crates/macoz-guard/examples/fake-shell.rs` and `fake-explorer.rs`.
3. A **real** Winlogon test: `macoz-guard --enable --yes`, reboot. Windows honoured the per-user
   `HKCU\...\Winlogon\Shell` value (this VM: Windows 11 build 26300 "26H2", arm64) and started the guard. The first
   run's shell died at once (it could not add its own tray icon without a taskbar); the guard gave up after 3 fast
   failures, removed the registration, started Explorer. No human help. (`01`, `02` screenshots may be missing; `03`
   and `04` exist.)
4. After fixing that (`TrayIcon::detached`), a real sign-in ran **Macoz's menu bar and dock with no Explorer and no
   Windows taskbar** (`docs/phase9/03-full-shell-running.png`), and **Ctrl+Alt+Shift+L** returned to Explorer with
   the wallpaper and desktop icons back (`04`). The shell logged the real `Shell_NotifyIcon` and appbar messages.

**Decoded wire formats (from real traffic, now in `macoz-core/src/fullshell.rs`):**
- Appbar (`WM_COPYDATA` `dwData == 0`, 64 bytes): `APPBARDATA` 40 bytes (cbSize, hWnd (32-bit value), callback,
  edge, 16-byte rect, 64-bit lParam), `dwMessage` at 40, **64-bit shared-memory handle at 48**, **process id at 56**.
  The 4-byte shared-handle offset used in the first draft was wrong; fixed, with a test from a real message
  (ABM_GETSTATE 4, ABM_SETSTATE 10 with lParam 2). **The reply path (`write_appbar_rect` into `SHLockShared`
  memory, rect at offset 16) is still an assumption** — never seen working.
- Notification icon (`dwData == 1`): signature `0x34753423`, message (NIM_*), then `NOTIFYICONDATA` with 32-bit
  handles: cbSize 956, hWnd, uID, uFlags, callback, hIcon at 32.., tip UTF-16 at offset 32, state at 288, version at
  808, guid at 944. Payload len was 1484 (larger than the struct).

**Update (same day, second session): the "never run" pieces now ran in the VM** — full list and screenshots in
`docs/phase1-test-report.md` (Phase 9 section, `docs/phase9/05..12`). Short version:
- **Works:** taskbar window (`Shell_TrayWnd`) with a correct work area (maximized windows start under the bar),
  notification icons mirrored into the bar (OneDrive, Outlook), `macoz-desktop` (wallpaper, icons, menu, New Folder),
  switcher on Win+Tab, File Explorer windows and common file dialogs, packaged apps (after a fix), start-up programs
  (after a fix), Settings page button (code only, not clicked in the VM).
- **Fixed by running it:** timer id 1 clash (desktop died), `shell:AppsFolder` launching without Explorer, no start-up
  programs, own `TaskbarCreated` mistaken for an Explorer restart, `RefCell already borrowed` in the taskbar window's
  handler (work-area change is now posted, re-entrant messages answered "not handled").
- **Still broken or unknown:** **Windows Settings does not open at all** (no window, no error; `ms-settings:` too);
  Spotlight's web result shows a Windows error box partly off-screen (VM has no browser; not diagnosed); clicks on
  mirrored tray icons not confirmed; the appbar reply path (`write_appbar_rect`) not confirmed (the dock and bar
  worked anyway because their rectangles are computed locally); Win+D/Win+R/Win+E and Alt+Tab untested.
- **Harness changes:** the guest agent is dead for good once it says `Port is not connected`; use the keyboard route:
  serve files from the Mac (`python3 -m http.server 8099 --bind 0.0.0.0` in a folder with `src.tar` + `boot.ps1`, and
  an upload server on 8100), type `Win+R`, `cmd`, then `curl -so c:\macoz\boot.ps1 192.168.64.1:8099/boot.ps1` and
  `powershell -ep bypass -f c:\macoz\boot.ps1` with `scripts/vm/vmtype-slow.sh` (small chunks; a busy guest drops or
  repeats keys; clear a stuck Shift with `vmtype.sh -k a shift` twice). `boot.ps1` extracts the tree, renames a running
  `macoz-guard.exe` (it locks the exe), builds, runs `macoz-guard --enable --yes`, reboots, and reports each stage with
  `curl /st/<stage>` so the Mac log shows progress. Inside a Full Shell session, Spotlight `>cmd /k ...` opens a console.
  The helpers are in `scripts/vm/http/` (`serve.sh`, `boot.ps1`, `u.cmd`, `upload-server.py`).

**Known design facts / decisions to confirm:**
- Quitting Macoz in Full Shell Mode **removes the registration** (the shell's normal exit calls `look::revert_all`,
  which also reverts `shell.*`). Result: a plain quit or the panic hotkey means the next sign-in is plain Explorer.
  The guard's "ExplorerThisSession" path therefore rarely leaves the registration in place. Decide whether that is
  wanted (it is the safe choice) and document it in the Settings text.
- Guard rules (`macoz_core::guard`): a run shorter than 20 s ending non-zero is a fast failure; 3 in a row give up;
  a run ≥ 60 s is healthy and resets the count; exit code 0 = "Quit" → Explorer for the session; Safe Mode
  (`SM_CLEANBOOT`) and an empty `%APPDATA%\Macoz\guard.disabled` file go straight to Explorer; the persisted
  count lives in `%APPDATA%\Macoz\guard.json` and is cleared by a 60-second timer thread. The guard must never
  exit (a Windows session ends when its shell exits), so after giving up it supervises Explorer forever.
- `macoz-guard --explorer <path>` exists **for tests only** (runs that program instead of Explorer).

**Still to do for Phase 9 (development):**
1. (Mostly done, see the update above; remaining:) test in a real Full Shell session: appbar replies and work area
   (does a maximized window stop above the dock and below the bar?), notification icons appearing in the bar and
   clicks reaching programs, desktop wallpaper and icons, Win+Tab, Alt+Tab, `explorer.exe` file windows and "Show
   in File Explorer" (does explorer.exe start as a *second shell* when our `Shell_TrayWnd` exists? must not),
   common file dialogs, launching apps by `shell:AppsFolder`, Win+E/Win+R/Win+L/Ctrl+Shift+Esc, Start menu (gone:
   Launchpad/Spotlight replace it), Windows' own tray icons (volume/network come from Explorer's system tray and
   will be missing; Control Center covers some), toasts/Action Center, sign-out/lock/switch-user from the Macoz menu.
2. Verify the appbar reply format (`write_appbar_rect`), or replace it (another approach: the bars compute their own
   rectangles and ignore the reply).
3. Add `macoz-guard` and `macoz-desktop` to: `scripts/package.ps1` program list, `scripts/vm/install-test.sh`
   (EXES list), `macoz-setup`'s `stop_macoz` name list, the installer docs; supervise nothing else.
4. A Settings entry (Restore page or a new "Advanced" page) with a **warning dialog** to turn Full Shell Mode on/off
   (CLI today: `macoz-guard --enable [--yes]`, `--disable`, `--status`), and an onboarding mention (or deliberately none).
5. Desktop polish: remember icon positions, drag, multi-select, rename, This PC / Recycle Bin icons, multi-monitor.
6. Real-session forced-failure tests (the plan's acceptance is "20 forced-failure tests (kill the shell at start-up)
   all recover"): only the stand-in version ran 20×; the real Winlogon path ran once. Repeat with the real
   `macoz-shell.exe`, killing it at sign-in ~20 times (script it; each iteration is a reboot).
7. Safe Mode path, `guard.disabled` path, and `macoz-restore` run from Task Manager "Run new task" during a real
   black screen: never exercised.
8. Documentation: decision **#45** in §12 (Full Shell Mode shape: guard as the registered shell; recovery layers;
   quit removes the registration), a Phase 9 section in `docs/phase1-test-report.md`, a user-facing recovery guide in
   `docs/site/` (Safe Mode, Task Manager, `guard.disabled`, `macoz-restore`), update `plan.md` Phase 9 block and the
   "R/X" line honestly, refresh `README.md` (its Status section still describes Phase 1).

**The plan itself says** Phase 9 "only starts once 1.0 is stable and Coexist Mode is proven". Neither has been
proven on real hardware. Ship nothing of Phase 9 without a physical-PC pass and the recovery story re-tested.

### 19.3b Update: product rename and the first installable build (2026-12-04, third session)

- **The product is now Macoz** (was "Lumen"): crates `macoz-*`, programs `macoz-*.exe`, `%APPDATA%\Macoz`, registry keys,
  window classes, pipe `\\.\pipe\MacozBar`, docs. The VM's Windows user and test folders still say `lumen` (including the
  repo folder `C:\Users\lumen\lumen` and scratch `C:\lumen`). No trademark search yet; the name resembles macOS.
- **A real installer exists and was tested in the VM:** `scripts/vm/http/release.ps1` (keyboard route) builds release,
  packs `Macoz-setup.exe` (24 MB, arm64, unsigned), installs it silently, finds 11 files, 7 programs running and a
  `Macoz` Run key, uninstalls with `--purge` (folder, processes and `%APPDATA%\Macoz` gone, Explorer running). A reboot
  after install started Macoz by itself (`docs/phase9/14`). Copy of the build: `dist/Macoz-0.1.0-arm64.exe` (git-ignored).
- **Bugs found by this test:** the installer's name contains "setup", so Windows asked for administrator rights (UAC)
  and a user dismissing it got nothing: it now embeds an `asInvoker` manifest (`crates/macoz-setup/build.rs`); release
  programs opened a black console window (shell etc. were console programs): now GUI programs in release builds, they
  attach to a parent console for output.
- **x64 and CI:** only arm64 was built (the VM). `.github/workflows/release.yml` now builds x64 and arm64, signing only
  when the certificate secrets exist, and can be run by hand (`workflow_dispatch`); it has **never run**. Nobody has
  run an x64 build of anything.
- **Distribution still missing:** a download host and page on the macoz domain, a signed installer (SmartScreen will
  warn on the unsigned one), licensing (decided: later), a real-PC pass.

### 19.4 Test-harness knowledge (this cost hours; read before touching the VM)

VM: UTM, name `lumen-win11`, Windows 11 Pro arm64 build 26300, local admin `macoz` with no password, auto-logon,
1024×768 single display. Repo is synced to `C:\Users\lumen\lumen`. Scripts: `scripts/vm/*`; `docs/vm-setup.md`,
`docs/testing-on-windows.md`.

- **The guest agent is flaky.** `vmrun.sh` (user session) and `vmrun.sh -s` (SYSTEM) both go through `utmctl exec`.
  After a fresh boot it answers for a few minutes, then often returns `Timed out waiting for RPC` for the rest of
  the session; stopping/starting the VM fixes it. Hammering it with polling loops makes things worse; stale
  background `utmctl` calls clog UTM (`Connection is invalid (-609)`): kill them (`pkill -f "utmctl exec"`).
  **Do all guest work in short bursts right after boot**, or start a *detached* guest pipeline
  (`scripts/vm/guest-deploy-fullshell.ps1`: build, `--enable`, reboot) from `scripts/vm/boot-and-deploy.sh`
  (restart VM → wait for agent → sync → start the pipeline). This script was running when the session ended and was
  killed before it started the pipeline: **the VM was left in Explorer mode with no Macoz registered and no Macoz
  processes running.**
- A forced VM stop (`utmctl stop --force`) triggers Windows Update/recovery and a long boot (10–15 min). Prefer
  `utmctl stop lumen-win11 --request`.
- UTM keystrokes/screenshots (`vmtype.sh`, `vmshot.sh`, `vmclick.sh x y`) work without the guest agent, so they are
  the reliable way to look at and drive a Full Shell session. `vmtype.sh -k l control option shift` = the panic hotkey.
  Special keys: pass the character (`$'\e'`, `$'\t'`, `$'\r'`); arrows cannot be sent.
- **`cargo build --workspace --examples` builds ONLY examples**, not the programs. Use `--bins --examples` (bit us
  three times). `scripts/vm/quick-cycle.sh` and `sdk-test.sh` already do; `spot-cycle.sh` waits for `macoz-panels`
  and hangs when panels are disabled in the config.
- Source sync (`sync-to-vm.sh`) now pushes a uniquely named tar (an interrupted push leaves the old name locked).
  A sync that fails prints nothing useful: check `findstr` on a changed file in the VM.
- `vmrun.sh` quoting: nested quotes break; put logic in a `scripts/vm/guest-*.ps1` file and run it with
  `powershell -ExecutionPolicy Bypass -File ...`. Never `sleep N` followed by more commands in the tool (blocked);
  use a Monitor/until-loop or `run_in_background`.
- The VM's **package-installed `macoz-panels.exe` is an old build**; it rejects newer config sections
  (`deny_unknown_fields`) and rewrites `config.toml` to defaults (moving the old one to `config.toml.bad`). The test
  config has `[panels] enabled = false` for that reason (`scripts/vm/guest-windows-config.ps1 -NoPanels`). Rebuild
  the package (`scripts/windows/macoz-package.ps1 -Install`, which trusts a self-signed cert: a decision for the
  human) before testing panels with the current config.
- Many screenshots show a leftover harness console window and the Settings walkthrough (it opens whenever
  `general.onboarded` is false, which a config reset sets).
- VM leftovers: two extra virtual desktops (from clicking "+"), `C:\lumen\*` test folders (`guardtest`, tars, snaps),
  `C:\Users\lumen\AppData\Roaming\Macoz\{crashes,look,logs,tray.json…}`, Notepad/Explorer windows from tests.
  `config.toml` there has windows features partly enabled (traffic lights, hot corners) from Phase 5 tests.
- Recovery net if the VM ever boots to a black screen: Ctrl+Alt+Shift+L; else wait (guard gives up in ~3 s);
  else `scripts/vm/guest-recover-shell.ps1` as SYSTEM removes the per-user shell value; else
  `macoz-restore.exe`; else create `%APPDATA%\Macoz\guard.disabled`.

### 19.5 What is left, as one list (development)

1. **Phase 9**: everything in 19.3 "Still to do".
2. **Phase 8 gaps** (only if wanted): see 19.2. The biggest are the file manager and Stage Manager layouts; both are
   projects of their own.
3. **Cross-cutting polish noticed along the way:**
   - `label` on SDK plugin items is accepted but not drawn.
   - Spotlight currency conversion rate fetch (opt-in) is not implemented.
   - Menu bar and dock text are English only; only the settings app is translated.
   - High contrast, UIA names and full keyboard navigation cover the settings app only, not the dock/bar/panels.
   - Mica/rounded corners cannot apply to Macoz's own layered windows (documented limitation).
   - `macoz-core` still carries `Caps.webview2` (unused now).
   - Automations: no UI; the file is hand-edited (`docs/automations.md`).
   - The switcher shows captures taken at open, not live thumbnails.
4. **Release engineering** (needs the human): a code-signing certificate, a download host and update feed, a signed
   MSIX for the notification panel, Velopack or a downloader decision (#43), SmartScreen/Defender submissions, a
   publisher identity, a licensing decision, a trademark search for the "Macoz" name (still a placeholder).
5. **Housekeeping:** push `macoz-phase-8`, open the PR; refresh `README.md`; update `plan.md` Phase 9; decide the
   quit-removes-registration behaviour; add decision #45.

### 19.6 What is left (testing)

1. **A real PC pass, ideally two or three machines**, for everything the VM cannot show: Wi-Fi/Bluetooth/volume/
   brightness/battery/Now Playing/location, a precision touchpad (gestures, three different pads is the plan's
   bar), multiple monitors, 125–200 % DPI, laptop vs desktop, x64 (never run), Windows 11 Home, a domain-joined Pro,
   builds 21H2/22H2/23H2 (only 24H2/26300 seen), Narrator, high contrast, a second language reviewed by a native
   speaker, the app zoo (Chrome, Firefox, Edge, Telegram, WhatsApp, Discord, Office, Acrobat, Spotify, Steam + a
   full-screen game, VS Code, an Electron app, a UWP app, Windows Terminal/WSL, anything with a custom tray menu).
2. **Performance budget pass on release builds** (§10): the last measured idle total was 0.47 % with panels off
   (budget 0.5 %); measure again with panels on, with the window manager's hot-corner timer, with the SDK pipe thread,
   in Full Shell Mode (desktop surface + taskbar host), and memory totals; dock frame times (the debug build showed
   ~280 ms frames while busy; the release build was fine earlier).
3. **Phase 9 tests**: 19.3 items 1, 6, 7; plus "stranger test" style: a clean machine, run the installer, enable Full
   Shell Mode, break it on purpose, recover without instructions.
4. **Re-run the install/uninstall registry+folder diff** (`scripts/vm/install-test.sh`) after Phase 9 adds programs.
5. **Unverified items listed per phase in 19.2** (each has a line in `docs/phase1-test-report.md` under "Not
   verified").

### 19.7 Where to start tomorrow (suggested order)

1. `git status`, `git log --oneline -5`; confirm the branch is `macoz-phase-8` and clean. Ask the human whether
   `macoz-phase-8` was pushed/merged (they said they would push). Make a fresh branch from `master` if it was merged.
2. `cargo test -p macoz-core` and both clippy targets (see 19.1) to confirm the green baseline.
3. Bring the VM up cleanly: `utmctl stop lumen-win11 --request`, `utmctl start lumen-win11`; do **not** poll the agent
   in a loop. Run `scripts/vm/boot-and-deploy.sh` (or do the steps by hand in one quick burst). It builds the current
   tree in the VM, runs `macoz-guard --enable --yes`, reboots into Full Shell Mode, and from then on use only
   `vmshot.sh` / `vmtype.sh` / `vmclick.sh`. Keep the recovery net (19.4) in mind.
4. In that session check, in this order, taking a screenshot of each: bar + dock visible; **work area** (open a
   window and maximize it: it must not cover the bar or dock); wallpaper and desktop icons; a tray icon from a
   program that makes one (OneDrive is in the VM's start-up list; or Notepad++-style apps); right-click the desktop;
   Win+Tab; Alt+Tab; open File Explorer through the dock; a file dialog from Notepad (File > Open). Fix what breaks;
   the likeliest first failures are `write_appbar_rect`, `Progman` window class conflicts, and explorer.exe grabbing
   the shell role.
5. Then the packaging/Settings/doc items (19.3 items 3, 4, 8), then the scripted 20× real-session failure test, then
   Safe Mode.
6. Commit in small steps (the Phase 9 test report with screenshots, decision #45, plan block), push, PR.
7. When Phase 9 is honestly done or parked: decide with the human whether to do Phase 8 leftovers, the real-hardware
   pass, or release work (certificate!). Phase 9's own plan text says to wait for a proven 1.0 first, so the real-PC
   pass should probably come **before** shipping Full Shell Mode at all.

### 19.8 Other pointers

- Phase test reports: `docs/phase1-test-report.md` (one long file; Phase N sections in order). Screenshots:
  `docs/phase*/`.
- Design docs: `docs/status-item-plugin-api-sketch.md` (now superseded by `docs/sdk.md`), `docs/widget-sdk-sketch.md`
  (has an "Update" paragraph), `docs/sdk.md`, `docs/automations.md`, `docs/release.md`, `docs/compatibility.md`,
  `docs/site/*` (user-facing pages), `docs/adr/`.
- The human is in Uzbekistan (Tashkent time zone, `huquqchi.brat` Instagram); they test on a Mac with UTM.
- CI/release workflows are in `.github/workflows/` and have **never run**.
