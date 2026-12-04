# Questions and answers

**Does Macoz replace Explorer or the taskbar?** No. Explorer keeps running. Macoz hides the
Windows taskbar while it runs (auto-hide) and puts it back when it quits.

**Does it change Windows settings?** Only what you switch on: dark/light, accent colour, cursors,
sounds, wallpaper. Each is off by default, and each change is written down first so the restore
tool can undo it exactly. The Restore page in Settings has a button for it.

**What if it crashes or I cannot see my taskbar?** Press Ctrl+Alt+Shift+L. If that does not
work, run `macoz-restore.exe` from the install folder (`%LOCALAPPDATA%\Programs\Macoz`), or sign
out and back in: the taskbar's auto-hide is restored on exit and the look changes are plain
registry values.

**Does it send anything anywhere?** No telemetry. Spotlight's currency rates and Weather are
off until you turn them on, and say where they go. Crash reports are written to
`%APPDATA%\Macoz\crashes` with file paths, program names, window titles and your user and PC
names removed, and are never sent by Macoz; you decide whether to attach one to a bug report.

**Does it need administrator rights?** No. Everything is per-user.

**Will my antivirus complain?** It should not, but a new program from a new publisher can be
flagged by Windows SmartScreen until it has a reputation. See `docs/release.md` for how that is
handled.

**Does it work with my game?** Surfaces hide while a full-screen program is in front, and nothing
watches the keyboard unless you turn on Alt+Tab takeover.

**Why is Alt+Tab not the switcher?** See [limits](limits.md), item 4.

**Which languages?** English and Oʻzbekcha for the settings app so far.
