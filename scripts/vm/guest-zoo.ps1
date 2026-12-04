# App-zoo smoke test, the part that can run in the VM: start a few ordinary Windows programs with Macoz
# running, give them time, and report whether any Macoz process died or logged a panic.
$before = (Get-Process macoz-* -ErrorAction SilentlyContinue).Name | Sort-Object
$apps = @('notepad.exe', 'mspaint.exe', 'calc.exe', 'explorer.exe', 'cmd.exe', 'powershell.exe', 'msedge.exe', 'wordpad.exe', 'write.exe', 'control.exe', 'taskmgr.exe', 'charmap.exe')
$started = @()
foreach ($a in $apps) {
  try { $p = Start-Process $a -PassThru -ErrorAction Stop; $started += $p; "started $a" } catch { "skipped $a (not available)" }
  Start-Sleep -Milliseconds 800
}
Start-Sleep -Seconds 6
$after = (Get-Process macoz-* -ErrorAction SilentlyContinue).Name | Sort-Object
"macoz processes before: $($before -join ', ')"
"macoz processes after:  $($after -join ', ')"
$lost = $before | Where-Object { $after -notcontains $_ }
if ($lost) { "LOST: $($lost -join ', ')" } else { "none lost" }
$panics = Get-ChildItem "$env:APPDATA\Macoz\logs" -Filter '*.log.*' -ErrorAction SilentlyContinue | Select-String -Pattern 'PANIC' -SimpleMatch -CaseSensitive
"panics in logs: $(@($panics).Count)"
$crashes = Get-ChildItem "$env:APPDATA\Macoz\crashes" -ErrorAction SilentlyContinue
"crash reports: $(@($crashes).Count)"
foreach ($p in $started) { try { $p.CloseMainWindow() | Out-Null } catch {} }
