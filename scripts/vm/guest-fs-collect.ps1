# Collect Full Shell Mode evidence in one go (the guest agent can be short-lived after sign-in).
$l = "$env:APPDATA\Lumen\logs"
"registered shell: $((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon' -ErrorAction SilentlyContinue).Shell)"
"guard.json: $(Get-Content "$env:APPDATA\Lumen\guard.json" -ErrorAction SilentlyContinue)"
"processes: $((Get-Process lumen-*, explorer -ErrorAction SilentlyContinue | ForEach-Object { $_.Name }) -join ', ')"
foreach ($n in 'guard','shell','menubar','dock') { "--- $n"; Get-ChildItem $l -Filter "$n.log.*" | Sort-Object LastWriteTime | Select-Object -Last 1 | ForEach-Object { Get-Content $_.FullName | Where-Object { $_ -notmatch 'space reserved' } | Select-Object -Last 14 } }
