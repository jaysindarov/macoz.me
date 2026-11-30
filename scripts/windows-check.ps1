# Build, test and inspect Lumen on Windows. Changes nothing on your system.
# See docs/testing-on-windows.md for the manual checks this cannot do.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

Write-Host "==> toolchain" -ForegroundColor Cyan
rustc --version
cargo --version

# Preflight. "could not compile <crate> (build script)" on serde, proc-macro2, quote and
# friends is never a Lumen bug: those crates build before any Lumen code does. It means
# rustc cannot link, which is a toolchain problem, and these checks name which one.
Write-Host "`n==> preflight: can rustc link?" -ForegroundColor Cyan
$problems = @()

$hostLine = (rustc -vV | Select-String '^host:').ToString().Trim()
Write-Host $hostLine
if ($hostLine -notmatch 'msvc') {
    $problems += "Rust host is not MSVC ($hostLine). Fix: rustup default stable-x86_64-pc-windows-msvc"
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) {
    $problems += "Visual Studio Build Tools are not installed (no vswhere.exe)."
} else {
    $vc = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vc) {
        $problems += "Build Tools are installed but the C++ tools are missing. Open Visual Studio Installer -> Modify -> tick 'Desktop development with C++'."
    } else {
        Write-Host "MSVC tools: $vc"
    }
}

$sdk = Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots" -ErrorAction SilentlyContinue
if (-not $sdk -or -not $sdk.KitsRoot10) {
    $problems += "Windows SDK not found. Visual Studio Installer -> Modify -> tick a 'Windows 11 SDK' under the C++ workload."
} else {
    Write-Host "Windows SDK: $($sdk.KitsRoot10)"
}

# Git for Windows ships a Unix link.exe that shadows the real linker in Git Bash.
$link = Get-Command link.exe -ErrorAction SilentlyContinue
if ($link -and $link.Source -match 'Git') {
    $problems += "link.exe resolves to Git's copy ($($link.Source)). Use PowerShell or 'x64 Native Tools Command Prompt', not Git Bash."
}

if ($problems.Count -gt 0) {
    Write-Host ""
    foreach ($p in $problems) { Write-Host "PROBLEM: $p" -ForegroundColor Red }
    Write-Host "`nFix the above, open a NEW terminal, and run this script again." -ForegroundColor Yellow
    exit 1
}
Write-Host "Toolchain looks complete." -ForegroundColor Green

Write-Host "`n==> formatting" -ForegroundColor Cyan
cargo fmt --all -- --check

Write-Host "`n==> build (this is the first time this code has ever been linked)" -ForegroundColor Cyan
cargo build --workspace

Write-Host "`n==> tests" -ForegroundColor Cyan
cargo test --workspace

Write-Host "`n==> read-only inspection" -ForegroundColor Cyan
$dump = Join-Path $env:TEMP "lumen-dump.txt"
cargo run --quiet -p lumen-shell -- --dump | Tee-Object -FilePath $dump

Write-Host "`nSaved to $dump — send this back." -ForegroundColor Green
Write-Host "Nothing on your system has been changed yet."
Write-Host "Next, the parts that need eyes:" -ForegroundColor Yellow
Write-Host "  cargo run -p lumen-shell      # taskbar auto-hides, tray icon appears"
Write-Host "  Ctrl+Alt+Shift+L              # panic exit: taskbar must come straight back"
Write-Host "  cargo run -p lumen-restore    # undo, if anything is left behind"
Write-Host "Then work through the checklist in docs/testing-on-windows.md section 4."
