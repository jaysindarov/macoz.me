# Build, test and inspect Macoz on Windows. Changes nothing on your system.
# See docs/testing-on-windows.md for the manual checks this cannot do.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

Write-Host "==> toolchain" -ForegroundColor Cyan
rustc --version
cargo --version

# Preflight. "could not compile <crate> (build script)" on serde, proc-macro2, quote and
# friends is never a Macoz bug: those crates build before any Macoz code does. It means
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
    # On an ARM64 machine (a Windows VM on Apple Silicon, say) rustc links with the ARM64
    # tools, not the x64 ones, so the component to look for depends on the host.
    $vcComponent = "Microsoft.VisualStudio.Component.VC.Tools.x86.x64"
    if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { $vcComponent = "Microsoft.VisualStudio.Component.VC.Tools.ARM64" }
    Write-Host "Looking for C++ component: $vcComponent"
    $vc = & $vswhere -latest -products * -requires $vcComponent -property installationPath
    if (-not $vc) {
        $problems += "Build Tools are installed but the C++ tools ($vcComponent) are missing. Open Visual Studio Installer -> Modify -> tick 'Desktop development with C++' (on ARM64 also tick 'MSVC v143 ARM64 build tools')."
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

# Smart App Control blocks every unsigned program Windows has no reputation for, which
# includes the build scripts cargo compiles on the spot (os error 4551). 1 = on, 2 = evaluation.
$sac = (Get-ItemProperty "HKLM:\SYSTEM\CurrentControlSet\Control\CI\Policy" -ErrorAction SilentlyContinue).VerifiedAndReputablePolicyState
if ($sac -eq 1 -or $sac -eq 2) {
    $mode = if ($sac -eq 1) { "ON" } else { "in evaluation mode" }
    $problems += "Smart App Control is $mode. It will block cargo's freshly compiled build scripts with 'An Application Control policy has blocked this file (os error 4551)'. See docs/testing-on-windows.md section 4c before continuing."
}

if ($problems.Count -gt 0) {
    Write-Host ""
    foreach ($p in $problems) { Write-Host "PROBLEM: $p" -ForegroundColor Red }
    Write-Host "`nFix the above, open a NEW terminal, and run this script again." -ForegroundColor Yellow
    exit 1
}
Write-Host "Toolchain looks complete." -ForegroundColor Green

function Step($label, [scriptblock]$run) {
    Write-Host "`n==> $label" -ForegroundColor Cyan
    & $run
    if ($LASTEXITCODE -ne 0) {
        Write-Host "`nFAILED: $label (exit $LASTEXITCODE). Stopping here; later steps would only repeat the same error." -ForegroundColor Red
        exit $LASTEXITCODE
    }
}

Step "formatting" { cargo fmt --all -- --check }

Step "build (the first time this code has ever been linked)" { cargo build --workspace }
Step "tests" { cargo test --workspace }

$dump = Join-Path $env:TEMP "macoz-dump.txt"
Step "read-only inspection" { cargo run --quiet -p macoz-shell -- --dump | Tee-Object -FilePath $dump }

Write-Host "`nSaved to $dump - send this back." -ForegroundColor Green
Write-Host "Nothing on your system has been changed yet."
Write-Host "Next, the parts that need eyes:" -ForegroundColor Yellow
Write-Host "  cargo run -p macoz-shell      # taskbar auto-hides, tray icon appears"
Write-Host "  Ctrl+Alt+Shift+L              # panic exit: taskbar must come straight back"
Write-Host "  cargo run -p macoz-restore    # undo, if anything is left behind"
Write-Host "Then work through the checklist in docs/testing-on-windows.md section 4."
