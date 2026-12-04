# CPU of macoz-panels over 20 s (run while a panel is open).
$a = (Get-Process macoz-panels).CPU; Start-Sleep -Seconds 20; $b = (Get-Process macoz-panels).CPU
"panels open: {0:N2}% of one core over 20 s" -f (($b-$a)/20*100)
