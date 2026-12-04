# Keyboard-route release test: build the release installer in the VM, send it to the Mac, install it
# silently, check what runs, uninstall with --purge, check what is left. Progress goes to the Mac
# as GET /st/<text>; the installer and logs are uploaded to :8100.
function St($m) { curl.exe -s ("http://192.168.64.1:8099/st/" + [uri]::EscapeDataString($m)) | Out-Null }
function Up($file, $name) { curl.exe -s --data-binary "@$file" "http://192.168.64.1:8100/up/$name" | Out-Null }
$repo = 'C:\Users\lumen\lumen'
New-Item -ItemType Directory -Force C:\lumen | Out-Null
St 'start'
Invoke-WebRequest http://192.168.64.1:8099/src.tar -OutFile C:\lumen\src-http.tar
Remove-Item "$repo\crates" -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $repo | Out-Null
tar -xf C:\lumen\src-http.tar -C $repo
St 'synced'
Set-Location $repo
cargo build --release --workspace *> C:\lumen\release.log
if ($LASTEXITCODE -ne 0) { St 'build-failed'; Up C:\lumen\release.log release.log; exit 1 }
St 'build-ok'
$exes = 'shell','dock','menubar','panels','spotlight','missioncontrol','settings','restore','guard','desktop' | ForEach-Object { "target\release\macoz-$_.exe" }
& target\release\macoz-pack.exe setup --setup target\release\macoz-setup.exe --out C:\lumen\Macoz-setup.exe @exes
$size = (Get-Item C:\lumen\Macoz-setup.exe).Length
St "installer-built-$size-bytes"
Up C:\lumen\Macoz-setup.exe Macoz-setup-arm64.exe
St 'installer-uploaded'
# install
Remove-Item "$env:APPDATA\Macoz" -Recurse -Force -ErrorAction SilentlyContinue
Start-Process C:\lumen\Macoz-setup.exe -ArgumentList '--silent'   # no -Wait: it waits for Macoz itself, which the installer starts
Start-Sleep 15
$dir = "$env:LOCALAPPDATA\Programs\Macoz"
St ("installed-files-" + (Get-ChildItem $dir -ErrorAction SilentlyContinue | Measure-Object).Count)
St ("running-" + ((Get-Process | Where-Object { $_.Name -like 'macoz*' } | ForEach-Object { $_.Name }) -join ','))
St ("run-key-" + ((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue).PSObject.Properties.Name -join ','))
# uninstall
Start-Process "$dir\macoz-setup.exe" -ArgumentList '--uninstall','--silent','--purge'
Start-Sleep 20
St ("after-uninstall-dir-exists-" + (Test-Path $dir))
St ("after-uninstall-running-" + ((Get-Process | Where-Object { $_.Name -like 'macoz*' } | ForEach-Object { $_.Name }) -join ','))
St ("after-uninstall-appdata-" + (Test-Path "$env:APPDATA\Macoz"))
St ("after-uninstall-explorer-" + ((Get-Process explorer -ErrorAction SilentlyContinue | Measure-Object).Count))
St 'done'
