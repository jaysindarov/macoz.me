# CPU of every Lumen process over 30 s with no panel open, and their memory.
$names = 'lumen-shell','lumen-dock','lumen-menubar','lumen-panels','lumen-spotlight','lumen-missioncontrol'
$a = @{}; foreach ($n in $names) { $a[$n] = (Get-Process $n -ErrorAction SilentlyContinue).CPU }
Start-Sleep -Seconds 30
$sum = 0
foreach ($n in $names) {
  $p = Get-Process $n -ErrorAction SilentlyContinue
  if (-not $p) { "$n not running"; continue }
  $pct = ($p.CPU - $a[$n]) / 30 * 100; $sum += $pct
  "{0,-14} {1,6:N2}% of one core   private {2,6:N1} MB" -f $n, $pct, ($p.PrivateMemorySize64/1MB)
}
"{0,-14} {1,6:N2}%" -f 'total', $sum
