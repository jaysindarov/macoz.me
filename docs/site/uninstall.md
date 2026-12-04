# Uninstalling, and getting Windows back

## The normal way

*Settings > Apps > Installed apps > Lumen > Uninstall.* Lumen will:

1. quit all of its programs,
2. run the restore tool, which puts back the taskbar, the theme, accent colour, cursors, sounds
   and wallpaper to what they were before Lumen changed them,
3. remove its files, its Start menu shortcut, its sign-in entry and its Apps & features entry,
4. ask whether to delete your Lumen settings too (the answer is *no* unless you say yes).

## Without the uninstaller

- **Ctrl+Alt+Shift+L** quits Lumen and restores the taskbar.
- **Settings > Restore Windows** in Lumen has a *Restore Windows defaults* button.
- **`lumen-restore.exe`** (in `%LOCALAPPDATA%\Programs\Lumen`) does the same with nothing else
  running. It is safe to run twice.
- The list of everything Lumen has changed is `%APPDATA%\Lumen\restore.json`.

## What stays

Your files are never touched. Lumen's settings and logs stay in `%APPDATA%\Lumen` unless you ask
for them to be deleted. Nothing is left running and nothing starts at sign-in.

## If you turned on Full Shell Mode

Full Shell Mode replaces Explorer with Lumen at sign-in. If the screen is ever black or stuck, try these in
order. Each one is enough on its own:

1. **Wait a few seconds.** A watchdog starts Explorer again if Lumen cannot start.
2. **Ctrl+Alt+Shift+L** quits Lumen, turns the mode off, and starts Explorer.
3. **Ctrl+Shift+Esc** opens Task Manager. *Run new task*, then type `explorer.exe` for a taskbar, or
   `lumen-restore.exe` (in `%LOCALAPPDATA%\Programs\Lumen`) to undo everything Lumen changed.
4. **Safe Mode** ignores a custom shell. Hold Shift while choosing Restart, then Troubleshoot > Startup
   Settings > Safe Mode.
5. **Create an empty file** named `guard.disabled` in `%APPDATA%\Lumen` (from any other account, a recovery
   command prompt, or another computer). The watchdog then always starts Explorer.

To turn it off normally: *Lumen Settings > Restore*, the Full Shell Mode button, or run
`lumen-guard.exe --disable`.
