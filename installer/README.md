# Installer

`crates/lumen-setup` is the installer and uninstaller (one program, two modes); `crates/lumen-pack`
appends the program files to it to make the single-file release. See `docs/release.md` for the
whole release process and what still needs a certificate and a download host.

    scripts\package.ps1 -Arch arm64          # on Windows: build, pack, (sign), write the feed
    Lumen-0.1.0-arm64.exe                    # install for the current user, no administrator rights
    Lumen-0.1.0-arm64.exe --silent           # ask nothing
    %LOCALAPPDATA%\Programs\Lumen\lumen-setup.exe --uninstall [--silent] [--purge]

Tested in the VM with `scripts/vm/install-test.sh` (install, run, uninstall, registry and folder diff).
