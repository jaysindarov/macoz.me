# Everything an install of Macoz could leave behind, as sorted text, for before/after diffs.
#   guest-install-state.ps1 -Out C:\lumen\inst-a.txt
param([string]$Out)
$lines = @()
foreach ($k in @('HKCU\Software\Microsoft\Windows\CurrentVersion\Run', 'HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKCU\Software\Macoz')) {
  $tmp = [IO.Path]::GetTempFileName()
  reg export $k $tmp /y 2>$null | Out-Null
  if (Test-Path $tmp) { $lines += Get-Content $tmp -Encoding Unicode; Remove-Item $tmp -Force }
}
$lines = $lines | Where-Object { $_ -ne '' -and $_ -notmatch '^Windows Registry Editor' }
$files = @("$env:LOCALAPPDATA\Programs", "$env:LOCALAPPDATA\Macoz.previous", "$env:APPDATA\Microsoft\Windows\Start Menu\Programs", "$env:APPDATA\Macoz")
foreach ($f in $files) { if (Test-Path $f) { $lines += Get-ChildItem $f -Recurse -Force -ErrorAction SilentlyContinue | ForEach-Object { "FILE $($_.FullName)" } } }
$lines | Sort-Object | Set-Content $Out -Encoding UTF8
"$($lines.Count) lines -> $Out"
