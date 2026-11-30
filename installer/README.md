# Installer

Nothing here yet. Phase 0 task list (`plan.md`):

- MSIX packaging with package identity — **required** for the
  `userNotificationListener` capability in Phase 3, so the manifest lands before then.
- A single `.exe` bootstrapper that chains the **WebView2 Evergreen** installer when the
  runtime is absent. Preinstalled on Windows 11, but users and enterprise images remove
  it, and every Tauri surface depends on it.
- Code signing (Phase 7) — unsigned shell software trips SmartScreen and Defender.
- The uninstaller must run `lumen-restore.exe` and leave the machine at Windows defaults.
