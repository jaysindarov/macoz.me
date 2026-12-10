# Releasing Macoz

This is the plan for the parts of a release that need things this repository does not have yet
(a certificate, a download host). What is built is marked.

## Build and package (built)

`scripts\package.ps1 -Arch arm64|x64 [-Sign] [-Channel stable|beta] [-BaseUrl ...]` builds the
workspace, appends the program files to `macoz-setup.exe` with `macoz-pack`, optionally signs
everything, and writes `dist\Macoz-<version>-<arch>.exe` and `dist\feed-<channel>-<arch>.json` (one feed per architecture, so the two builds never overwrite each other).
`.github/workflows/release.yml` runs the same on tags and publishes the GitHub release (first run:
v0.1.0, unsigned; with the secrets below it signs). `.github/workflows/ci.yml` runs format, lint, tests and the guard scripts.

## Code signing (not done: needs a certificate)

- Buy a standard (OV) or extended-validation (EV) code-signing certificate. An EV certificate
  removes most SmartScreen warnings immediately; an OV one earns reputation over weeks of downloads.
- Sign **every** exe and the installer with SHA-256 and a timestamp (`scripts\package.ps1 -Sign`).
- Keep the key in a hardware token or a cloud signing service, never in the repository; the CI
  workflow expects `CERT_PFX_BASE64` and `CERT_PASSWORD` secrets until a cloud signer replaces it.
- The notification panel needs a **signed MSIX** with the `userNotificationListener` capability
  (`packaging/AppxManifest.xml`). The installer installs `Macoz.Shell.msix` if the payload has one;
  the self-signed test package used in the VM is never shipped (it needs a trust decision on the
  user's PC, which an installer must not make).

## SmartScreen and Defender (plan)

1. Sign everything; use the same publisher name every release (reputation follows the certificate).
2. Submit each release to Microsoft's malware analysis portal as a false-positive check before
   publishing; keep the submission IDs.
3. Publish the SHA-256 on the download page and in the update feed.
4. Avoid what Defender dislikes: no packers or self-modifying code, no injection, no keyboard hook
   by default, and the installer is a plain archive reader.
5. Expect warnings on the first downloads of an OV-signed build, and say so on the download page.

## Updates (built: the rules; not built: the downloader)

`macoz-core::update` decides: channels `stable` and `beta`, never a downgrade, stable never offered
a pre-release, HTTPS and a SHA-256 required, download checked against the feed. The installer keeps
the previous version in `Macoz.previous` so one step back exists. **Not built:** the background
downloader and the delta packages (every update is a full installer for now), and the choice of
Velopack (see `knowledge.md` #43) is open. The feed is one JSON file per channel written by
`macoz-pack feed`.

## Crash reports (built, local only)

Panics write a scrubbed report to `%APPDATA%\Macoz\crashes`. Nothing is uploaded; there is no
server. If one is ever added it must stay opt-in and send only these reports.

## Licensing (decision pending)

Whether Macoz is paid is not decided. If it is: a licence key checked offline against a public key
in the build, a 14-day trial counted from first run, and a plain "unlicensed" state that never
disables Restore, uninstall or the panic hotkey. Nothing of this is built.
