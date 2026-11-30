# Testing Lumen on a Windows PC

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

Either push to GitHub and `git clone` it, or — with no remote — move the whole history in
one file. On the Mac:

```bash
git bundle create ~/Desktop/lumen.bundle --all
```

Copy `lumen.bundle` across (USB, AirDrop to a shared folder, anything), then on Windows:

```powershell
git clone lumen.bundle lumen
```

That gives you a normal repository with every commit, no server involved. To send work
back, bundle from the Windows side the same way.

Do **not** copy the `target/` directory. It is large and useless on another machine.

## 3. Run the scripted checks

```powershell
powershell -ExecutionPolicy Bypass -File scripts\windows-check.ps1
```

That builds, runs all 41 tests, and runs `--dump`, which is **read-only** — it changes
nothing on your system except Lumen's own cache folder. Its output is the single most
useful thing to send back.

To do it by hand instead:

```powershell
cargo build --workspace
```

```powershell
cargo test --workspace
```

```powershell
cargo run -p lumen-shell -- --dump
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
cargo run -p lumen-shell
```

This is the first point at which Lumen changes your system. It changes exactly one thing:
**the taskbar is set to auto-hide.** It is recorded in `%APPDATA%\Lumen\restore.json`
before the change is made, and put back when Lumen quits. Explorer is never touched.

Walk through this list and note anything that misbehaves:

| # | Check | Expected |
|---|---|---|
| 1 | Taskbar | slides away; reappears on hover at the screen edge |
| 2 | Tray icon | a Lumen icon in the notification area |
| 3 | Right-click it → About | correct build number, a plausible window count, and the **focused window's title** |
| 4 | Open and close a few apps, then About again | the window count tracks reality |
| 5 | **Ctrl+Alt+Shift+L** | Lumen exits and the taskbar comes straight back |
| 6 | Start it again, then right-click → Quit | same |
| 7 | `%APPDATA%\Lumen\restore.json` after a clean quit | gone or empty — the entry is dropped only once the revert succeeds |

### The Explorer-restart test (the important one)

This is the scenario that makes dock software feel broken, and the one piece of Phase 1
that cannot be tested any other way.

With Lumen running: Task Manager → Details → `explorer.exe` → End task. The desktop and
taskbar vanish. Start it again with File → Run new task → `explorer.exe`.

Expected, without touching Lumen: **the tray icon comes back, the taskbar re-hides, and
About still reports a sane window count.** If the tray icon is gone, or the taskbar
stays visible, the watchdog did not fire — the log will say.

### Multi-monitor and DPI

If you have a second screen, or can set scaling to 150%: check that the window count and
`--dump` still look right, and watch for anything that suggests coordinates are being
scaled behind our back. The dock does not exist yet, so there is nothing to misplace —
this is a dry run of the DPI plumbing.

## 5. If something goes wrong

```powershell
cargo run -p lumen-restore
```

Reverts everything recorded and tells you what it did. Safe to run twice, and it works
even if `lumen-shell` will not start. If even that fails, set the taskbar's auto-hide
setting back by hand: right-click the taskbar → Taskbar settings.

Nothing here survives a reboot except the taskbar's auto-hide setting, and nothing runs
at startup yet.

## 6. What to send back

1. The full `--dump` output.
2. Any compiler or linker errors, verbatim — this code has never been linked, so these
   are expected and are the most valuable thing you can report.
3. `%APPDATA%\Lumen\logs\shell.<date>.log`.
4. Which of the checks in §4 failed, and what happened instead.

## Running in a VM instead

A Windows 11 VM on the Mac works for all of the above. UTM is free; Parallels is faster.
Windows 11 ARM64 runs natively on Apple Silicon — install the arm64 Rust target rather
than x64. **Take a snapshot before step 4**, the first step that changes anything.

A VM cannot tell you about real touchpad gestures (Phase 5) or GPU behaviour, but it is
perfectly good for everything in Phase 1.
