$dir='C:\lumen\guardtest'
Set-Content "$dir\fake-shell-mode.txt" exit2
Remove-Item "$env:APPDATA\Lumen\guard.json" -ErrorAction SilentlyContinue
$g = Start-Process "$dir\lumen-guard.exe" -ArgumentList '--explorer', "$dir\fake-explorer.exe" -PassThru -WorkingDirectory $dir
Start-Sleep 6
Get-Process | Where-Object { $_.Path -like "$dir*" } | ForEach-Object { "$($_.Name) $($_.Id) $($_.Path)" }
"guard alive: $(-not $g.HasExited)"
Get-Content "$env:APPDATA\Lumen\logs\guard.log.2026-12-03" | Select-Object -Last 6
Get-Process | Where-Object { $_.Path -like "$dir*" } | Stop-Process -Force
