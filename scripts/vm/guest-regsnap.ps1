# Snapshot the registry keys Lumen's look touches into one sorted text file, for before/after diffs:
#   guest-regsnap.ps1 -Out C:\lumen\snap-a.txt
param([string]$Out, [string[]]$Keys = @())
$keys = if ($Keys.Count -gt 0) { $Keys } else { @(
  'HKCU\Control Panel\Cursors',
  'HKCU\Control Panel\Desktop',
  'HKCU\AppEvents\Schemes\Apps\.Default',
  'HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize',
  'HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent',
  'HKCU\Software\Microsoft\Windows\DWM'
) }
$all = foreach ($k in $keys) {
  $tmp = [IO.Path]::GetTempFileName()
  reg export $k $tmp /y | Out-Null
  Get-Content $tmp -Encoding Unicode
  Remove-Item $tmp -Force
}
$all | Where-Object { $_ -ne '' } | Sort-Object | Set-Content $Out -Encoding UTF8
"$((Get-Content $Out).Count) lines -> $Out"
