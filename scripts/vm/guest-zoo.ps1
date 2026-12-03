# App-zoo smoke test, the part that can run in the VM: start a few ordinary Windows programs with Lumen
# running, give them time, and report whether any Lumen process died or logged a panic.
$before = (Get-Process lumen-* -ErrorAction SilentlyContinue).Name | Sort-Object
$apps = @('notepad.exe', 'mspaint.exe', 'calc.exe', 'explorer.exe', 'cmd.exe', 'powershell.exe', 'msedge.exe', 'wordpad.exe', 'write.exe', 'control.exe', 'taskmgr.exe', 'charmap.exe')
$started = @()
foreach ($a in $apps) {
  try { $p = Start-Process $a -PassThru -ErrorAction Stop; $started += $p; "started $a" } catch { "skipped $a (not available)" }
  Start-Sleep -Milliseconds 800
}
Start-Sleep -Seconds 6
$after = (Get-Process lumen-* -ErrorAction SilentlyContinue).Name | Sort-Object
"lumen processes before: $($before -join ', ')"
"lumen processes after:  $($after -join ', ')"
$lost = $before | Where-Object { $after -notcontains $_ }
if ($lost) { "LOST: $($lost -join ', ')" } else { "none lost" }
$panics = Get-ChildItem "$env:APPDATA\Lumen\logs" -Filter '*.log.*' -ErrorAction SilentlyContinue | Select-String -Pattern 'PANIC' -SimpleMatch -CaseSensitive
"panics in logs: $(@($panics).Count)"
$crashes = Get-ChildItem "$env:APPDATA\Lumen\crashes" -ErrorAction SilentlyContinue
"crash reports: $(@($crashes).Count)"
foreach ($p in $started) { try { $p.CloseMainWindow() | Out-Null } catch {} }
