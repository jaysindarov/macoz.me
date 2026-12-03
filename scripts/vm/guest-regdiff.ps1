# Compare two snapshots from guest-regsnap.ps1; prints differences or "IDENTICAL".
param([string]$A, [string]$B)
$d = Compare-Object (Get-Content $A) (Get-Content $B)
if ($d) { $d | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" } } else { "IDENTICAL" }
