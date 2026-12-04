# Detached pipeline for the Full Shell test (the guest agent is short-lived around sign-in): build, enable
# Full Shell Mode, reboot. Log in C:\lumen\deploy.log. Start it, then wait for the reboot.
$cmd = 'cd /d C:\Users\lumen\lumen && (cargo build --workspace --bins --examples > C:\lumen\deploy.log 2>&1) && C:\Users\lumen\lumen\target\debug\macoz-guard.exe --enable --yes >> C:\lumen\deploy.log 2>&1 && shutdown /r /t 5'
Start-Process cmd.exe -ArgumentList '/c', $cmd -WindowStyle Hidden
"deploy started"
