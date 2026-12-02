<#
  Records Lumen's CPU, memory, handles and threads once a minute, for a soak test.

    powershell -ExecutionPolicy Bypass -File collect-lumen-stats.ps1 -Hours 24

  Leave Lumen running while you use the PC normally, then send back
  %USERPROFILE%\lumen-stats.csv. Read-only: it only looks at processes whose name starts with
  "lumen" and changes nothing. Stop it any time with Ctrl+C.

  What to look for: dock_private_mb and handles should stay flat after the first hour. A
  steady climb is a leak. cpu_s should rise by well under 1 s per minute at rest.
#>
param([double]$Hours = 24, [int]$EverySeconds = 60)
$csv = Join-Path $env:USERPROFILE "lumen-stats.csv"
"time,process,private_mb,working_set_mb,handles,threads,cpu_s" | Set-Content $csv
$end = (Get-Date).AddHours($Hours)
while ((Get-Date) -lt $end) {
  foreach ($p in Get-Process -Name "lumen*" -ErrorAction SilentlyContinue) {
    "{0},{1},{2:N1},{3:N1},{4},{5},{6:N1}" -f (Get-Date -Format "yyyy-MM-dd HH:mm:ss"), $p.ProcessName,
      ($p.PrivateMemorySize64 / 1MB), ($p.WorkingSet64 / 1MB), $p.HandleCount, $p.Threads.Count, $p.CPU |
      Add-Content $csv
  }
  Start-Sleep -Seconds $EverySeconds
}
"Wrote $csv"
