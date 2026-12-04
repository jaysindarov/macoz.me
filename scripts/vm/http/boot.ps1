function St($m) { curl.exe -s "http://192.168.64.1:8099/st/$m" | Out-Null }
New-Item -ItemType Directory -Force C:\lumen | Out-Null
St 'start'
Invoke-WebRequest http://192.168.64.1:8099/src.tar -OutFile C:\lumen\src-http.tar
New-Item -ItemType Directory -Force C:\Users\lumen\lumen | Out-Null
tar -xf C:\lumen\src-http.tar -C C:\Users\lumen\lumen
St 'synced'
Set-Location C:\Users\lumen\lumen
# A running guard (it supervises Explorer for the whole session) locks its exe, but a running exe can be renamed.
Get-ChildItem target\debug\macoz-guard-old-* -ErrorAction SilentlyContinue | Remove-Item -ErrorAction SilentlyContinue
Rename-Item target\debug\macoz-guard.exe "macoz-guard-old-$(Get-Random).exe" -ErrorAction SilentlyContinue
cargo build --workspace --bins --examples *> C:\lumen\deploy.log
if ($LASTEXITCODE -ne 0) {
  St 'build-failed'
  curl.exe -s --data-binary '@C:\lumen\deploy.log' http://192.168.64.1:8100/up/deploy.log | Out-Null
  exit 1
}
St 'build-ok'
& C:\Users\lumen\lumen\target\debug\macoz-guard.exe --enable --yes
St 'enabled-rebooting'
shutdown /r /t 5
