# Testing Macoz on a Windows PC

Everything in `./scripts/dev-check.sh` already passes on macOS. This document covers the
part that cannot: **does it link, does it run, and does Windows actually do what we told
it to.** Phase 1's code has never been executed anywhere, so expect to find something.

Target: Windows 11, build 22000 or newer, Home or Pro, x64 or arm64.

---

## 1. Install the toolchain (once, ~10 minutes)

Two things, in this order.

**Visual Studio Build Tools** — Rust on Windows needs the MSVC linker and the Windows
SDK. Download "Build Tools for Visual Studio" from Microsoft and select the
**"Desktop development with C++"** workload. Nothing else. This is the piece macOS cannot
provide, and the reason the code has never been linked.

**Rust:**

```powershell
winget install Rustlang.Rustup
```

Then restart the terminal and confirm both are in place:

```powershell
rustc --version; cargo --version
```

## 2. Get the code onto the machine

**First check whether you already have it.** If you copied the project folder across with
its hidden `.git` directory intact, you are done — there is nothing to transfer. In the
folder on Windows:

```powershell
git log --oneline -1
```

If that prints a commit, skip to step 3. A bundle is only for when the folder is *not*
already there.

### Transferring with a bundle

One file holds the entire history. **On the Mac**, in the project folder:

```bash
git bundle create "$HOME/Desktop/macoz.bundle" --all
```

Copy that file to the Windows machine, then clone it — **with a full path**, because the
argument is a file, and Git resolves it relative to wherever you are standing:

```powershell
git clone C:\Users\<you>\Desktop\macoz.bundle macoz
```

Two things that bite here:

- **`~` does not expand** when you pass it to Git from PowerShell or `cmd`. Git receives
  the literal `~` and tries to create `.\~\Desktop\...`, which fails with
  *"Unable to create … lock: No such file or directory"*. Use `$HOME\Desktop\...` in
  PowerShell, or type the full path.
- `git clone macoz.bundle macoz` only works if `macoz.bundle` is in the **current**
  directory. Otherwise you get *"repository 'macoz.bundle' does not exist"*, which is
  Git saying it cannot find that file, not that the bundle is broken.

To send work back, bundle from the Windows side the same way and copy it the other way.

Do **not** copy the `target/` directory. It is large and useless on another machine.

## 3. Run the scripted checks

```powershell
powershell -ExecutionPolicy Bypass -File scripts\windows-check.ps1
```

That builds, runs all 41 tests, and runs `--dump`, which is **read-only** — it changes
nothing on your system except Macoz's own cache folder. Its output is the single most
useful thing to send back.

To do it by hand instead:

```powershell
cargo build --workspace
```

```powershell
cargo test --workspace
```

```powershell
cargo run -p macoz-shell -- --dump
```

### What good `--dump` output looks like

- `build` matches your real Windows build, and `mica`, `tray` and `webview2` match it
- `taskbar: present=true`
- **open windows** are the windows you actually have open — no duplicates, no blank
  titles, and **no entries for apps you closed** (those would be DWM-cloaked ghosts
  getting through the filter)
- **installed apps** is in the hundreds and includes Store apps, not only `.exe`s
- **icon extraction** prints sizes, typically `96×96`, for the first five apps

Things that are normal, not bugs: `<unreadable>` for elevated processes, a handful of
apps whose icons fail, an app count that differs from what the Start menu shows.

## 4. Run it for real

```powershell
cargo run -p macoz-shell
```

This is the first point at which Macoz changes your system. It changes exactly one thing:
**the taskbar is set to auto-hide.** It is recorded in `%APPDATA%\Macoz\restore.json`
before the change is made, and put back when Macoz quits. Explorer is never touched.

Walk through this list and note anything that misbehaves:

| # | Check | Expected |
|---|---|---|
| 1 | Taskbar | slides away; reappears on hover at the screen edge |
| 2 | Tray icon | a Macoz icon in the notification area |
| 3 | Right-click it → About | correct build number, a plausible window count, and the **focused window's title** |
| 4 | Open and close a few apps, then About again | the window count tracks reality |
| 5 | **Ctrl+Alt+Shift+L** | Macoz exits and the taskbar comes straight back |
| 6 | Start it again, then right-click → Quit | same |
| 7 | `%APPDATA%\Macoz\restore.json` after a clean quit | gone or empty — the entry is dropped only once the revert succeeds |

### The Explorer-restart test (the important one)

This is the scenario that makes dock software feel broken, and the one piece of Phase 1
that cannot be tested any other way.

With Macoz running: Task Manager → Details → `explorer.exe` → End task. The desktop and
taskbar vanish. Start it again with File → Run new task → `explorer.exe`.

Expected, without touching Macoz: **the tray icon comes back, the taskbar re-hides, and
About still reports a sane window count.** If the tray icon is gone, or the taskbar
stays visible, the watchdog did not fire — the log will say.

### Multi-monitor and DPI

If you have a second screen, or can set scaling to 150%: check that the window count and
`--dump` still look right, and watch for anything that suggests coordinates are being
scaled behind our back. The dock does not exist yet, so there is nothing to misplace —
this is a dry run of the DPI plumbing.

## 4b. If the build dies on `serde`, `proc-macro2`, `quote`, `windows_x86_64_msvc`…

Errors like `could not compile serde (build script)` on third-party crates are **not a
Macoz bug** — those crates build before any Macoz code is touched. It means rustc cannot
link, i.e. the toolchain is incomplete. Almost always one of:

1. **C++ build tools not installed.** Build Tools are present but "Desktop development
   with C++" was not ticked. Visual Studio Installer → Modify → tick it.
2. **Windows SDK missing.** Same installer, same workload — make sure a Windows 11 SDK is
   ticked on the right-hand side.
3. **Installed during the session.** Open a *new* terminal; the old one has a stale PATH.
4. **Git Bash.** Its Unix `link.exe` shadows the real one. Use PowerShell.

`scripts\windows-check.ps1` now runs a preflight that names which one. To see the real
message yourself, read the **first** error, not the list at the end:

```powershell
cargo build -p macoz-core 2>&1 | Select-Object -First 25
```

## 4c. "An Application Control policy has blocked this file (os error 4551)"

The linker works (that was the previous error), but Windows refuses to *run* what it just
built. Cargo compiles a small program for every dependency's build script and runs it
immediately; none of them are signed, and none have any reputation.

Two possible sources, and the message is identical for both:

- **Smart App Control** (Windows 11 consumer feature, common on fresh installs). Check:
  Windows Security -> App & browser control -> Smart App Control settings.
  `scripts\windows-check.ps1` also reads this.
- **A managed-device policy** (work or school PC, WDAC / App Control for Business). Nothing
  on the machine can change that. Use a different machine.

If it is Smart App Control you have three options, and none is free:

1. **Turn it off on this PC.** Quick, but it is a real security downgrade, and Microsoft
   has historically made it irreversible short of resetting Windows. Read the text on
   the settings page; newer builds may differ. Your decision, made by you in Settings.
2. **Build inside a Windows 11 VM** where it is off. Keeps the real PC protected. Step
   by step in [`vm-setup.md`](vm-setup.md).
3. **Build in CI** (GitHub Actions `windows-latest`). Compiles, links and runs every test
   on real Windows, with no Smart App Control in the way. It cannot show you the taskbar
   or tray icon, because a CI runner has no desktop.

Cargo's `target` folder location does not matter: Smart App Control judges the file, not
the path.

## 5. If something goes wrong

```powershell
cargo run -p macoz-restore
```

Reverts everything recorded and tells you what it did. Safe to run twice, and it works
even if `macoz-shell` will not start. If even that fails, set the taskbar's auto-hide
setting back by hand: right-click the taskbar → Taskbar settings.

Nothing here survives a reboot except the taskbar's auto-hide setting, and nothing runs
at startup yet.

## 6. What to send back

1. The full `--dump` output.
2. Any compiler or linker errors, verbatim — this code has never been linked, so these
   are expected and are the most valuable thing you can report.
3. `%APPDATA%\Macoz\logs\shell.<date>.log`.
4. Which of the checks in §4 failed, and what happened instead.

## Running in a VM instead

Full walkthrough, including Hyper-V, VirtualBox and UTM: [`vm-setup.md`](vm-setup.md).

A Windows 11 VM on the Mac works for all of the above. UTM is free; Parallels is faster.
Windows 11 ARM64 runs natively on Apple Silicon — install the arm64 Rust target rather
than x64. **Take a snapshot before step 4**, the first step that changes anything.

A VM cannot tell you about real touchpad gestures (Phase 5) or GPU behaviour, but it is
perfectly good for everything in Phase 1.

---

## 7. Phase 1 exit checks only a real PC (or another Windows build) can do

The VM covers everything below except these. Each is a short test with a clear pass/fail.
Results go in `docs/phase1-test-report.md`.

**A. Second monitor** (the VM has one display)
1. Plug in or enable a second monitor. The dock stays on the primary monitor, is the right
   size, and the work area on *both* monitors is correct (nothing hides under the dock).
2. In `%APPDATA%\Macoz\config.toml` set `monitor = "focused"` (it applies within a second).
   Click a window on the other monitor: the dock moves there, icons rescale if the DPI is
   different, and the old monitor gets its space back.
3. Unplug the monitor with a window on it. The dock returns to the remaining monitor and
   nothing is stuck off-screen. Plug it back in.
4. Set the two monitors to different scaling (100 % and 150 %). Move the dock between them.

**B. Windows 11 21H2 (build 22000)** — the oldest supported build. No Mica there.
1. Install Macoz, start `macoz-shell.exe`. Compare the dock side by side with 24H2: same shape,
   same colours, same animation. Take a screenshot of each.
2. `macoz-shell --dump` should report `mica=false` and no errors.
3. Run sections 4–6 above.

**C. Real hardware, 24 hours** (also the oldest PC you have)
1. Start `scripts/windows/collect-macoz-stats.ps1 -Hours 24` in a PowerShell window.
2. Use the PC normally: sleep and wake it once, lock and unlock, log off and on, restart
   Explorer once (Task Manager → Windows Explorer → Restart), play a full-screen game or video.
3. Pass when: the dock is still there and correct; `dock_private_mb`, `handles` and `threads`
   are flat after the first hour; idle CPU is under 0.5 % in total; after quitting Macoz from
   the tray the taskbar is back exactly as it was.

**D. A real mouse**
Drag to reorder, drag out to remove, and drop a program from Explorer onto the dock. The VM
tests inject these; a real mouse is the final check.

**E. Running as administrator**
Start Macoz from an elevated prompt. Everything works except dropping files from a normal
Explorer window (Windows blocks that; see `knowledge.md` §18).
