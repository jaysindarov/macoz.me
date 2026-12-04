# Packaging (Phase 3)

`UserNotificationListener` works only for a process with **package identity**, so
`macoz-panels.exe` is shipped in an MSIX package. The rest of Macoz (shell, dock, menu bar) stays
unpackaged: they need no identity, and an unpackaged shell can be stopped, replaced and debugged
without Windows' package machinery.

## Pieces

| File | Role |
|---|---|
| `packaging/AppxManifest.xml` | Identity `Macoz.Shell`, publisher `CN=Macoz Test`, `runFullTrust`, `uap3:Capability userNotificationListener`, one app `MacozPanels` running `macoz-panels.exe`. `@ARCH@` is filled in by the script |
| `packaging/Assets/*.png` | Generated placeholder logos (no third-party artwork) |
| `scripts/windows/macoz-package.ps1` | `-Install -ExePath <macoz-panels.exe> -Arch arm64|x64` and `-Remove` |

`-Install` stages the exe and manifest, runs `makeappx pack`, creates (or reuses) a self-signed
certificate, **trusts it in `LocalMachine\TrustedPeople`**, signs with `signtool`, and runs
`Add-AppxPackage`. Trusting a certificate is a security-setting change: it is for test machines
only, was approved by the user for the VM, and `-Remove` removes the package (the certificate can be
deleted with `certmgr`). A released build is signed with a real code-signing certificate and needs
none of this.

The manifest turns file-system and registry virtualisation **off** (`unvirtualizedResources`, `runFullTrust`):
the panels process must write `%APPDATA%\Macoz\badges.json` and `widgets.json` for real, where the
dock reads them.

## How it is launched

The shell asks `package::installed_family_name()` for the family name; if the package is installed
it starts `shell:AppsFolder\<family>!MacozPanels` (a packaged app cannot be started by path) and
judges it alive by its window class (`MacozPanels`), restarting it with the same crash back-off
as the dock and bar. If it is not installed, the shell logs that and the menu bar falls back to
opening Windows' own Settings pages. The Notification Center explains, in words, that it needs
the package.

## Not done

- A signed release package, an installer that does the install, and Store/winget distribution
  (Phase 10).
- An upgrade path: the version in the manifest is fixed at `0.1.0.0`.
