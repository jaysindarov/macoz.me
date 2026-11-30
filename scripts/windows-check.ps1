# Build, test and inspect Lumen on Windows. Changes nothing on your system.
# See docs/testing-on-windows.md for the manual checks this cannot do.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

Write-Host "==> toolchain" -ForegroundColor Cyan
rustc --version
cargo --version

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
