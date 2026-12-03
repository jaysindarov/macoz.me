# Forced-failure test of the Full Shell Mode watchdog (Phase 9 acceptance): twenty rounds in which the
# "shell" dies at start-up in different ways, each ending with the stand-in for Explorer running.
#   guest-guard-test.ps1 -Rounds 20
param([int]$Rounds = 20)
$dir = 'C:\lumen\guardtest'
function Mine($name) { Get-Process $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir*" } }
'lumen-guard', 'fake-explorer', 'lumen-shell' | ForEach-Object { Mine $_ | Stop-Process -Force -ErrorAction SilentlyContinue }
Start-Sleep -Milliseconds 500
Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $dir | Out-Null
$t = 'C:\Users\lumen\lumen\target\debug'
Copy-Item "$t\lumen-guard.exe" $dir -Force
Copy-Item "$t\lumen-restore.exe" $dir -Force
Copy-Item "$t\examples\fake-shell.exe" "$dir\lumen-shell.exe" -Force
Copy-Item "$t\examples\fake-explorer.exe" "$dir\fake-explorer.exe" -Force
$modes = @('exit2', 'panic', 'hang', 'exit2', 'panic')
$ok = 0; $times = @()
for ($i = 1; $i -le $Rounds; $i++) {
  $mode = if ($i -eq $Rounds) { 'quit' } else { $modes[($i - 1) % $modes.Count] }
  Set-Content "$dir\fake-shell-mode.txt" $mode
  Remove-Item "$env:APPDATA\Lumen\guard.json" -ErrorAction SilentlyContinue
  Mine 'fake-explorer' | Stop-Process -Force -ErrorAction SilentlyContinue
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $g = Start-Process "$dir\lumen-guard.exe" -ArgumentList '--explorer', "$dir\fake-explorer.exe" -PassThru -WorkingDirectory $dir
  $recovered = $false
  while ($sw.Elapsed.TotalSeconds -lt 25) {
    # A "hang" shell has to be killed by someone, as a crash would.
    if ($mode -eq 'hang') { Mine 'lumen-shell' | Stop-Process -Force -ErrorAction SilentlyContinue }
    if (Mine 'fake-explorer') { $recovered = $true; break }
    Start-Sleep -Milliseconds 100
  }
  $s = [math]::Round($sw.Elapsed.TotalSeconds, 1)
  $state = if (Test-Path "$env:APPDATA\Lumen\guard.json") { Get-Content "$env:APPDATA\Lumen\guard.json" } else { '-' }
  "round $i mode=$mode recovered=$recovered in ${s}s state=$state"
  if ($recovered) { $ok++; $times += $s }
  'fake-explorer', 'lumen-shell' | ForEach-Object { Mine $_ | Stop-Process -Force -ErrorAction SilentlyContinue }
  Stop-Process -Id $g.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep -Milliseconds 300
}
"RESULT: $ok of $Rounds rounds ended at a running desktop; slowest $(($times | Measure-Object -Maximum).Maximum) s"
