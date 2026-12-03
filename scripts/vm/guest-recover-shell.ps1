# Last-resort recovery from outside the user session (run as SYSTEM): remove the per-user Winlogon shell
# value for the test user so the next sign-in starts Explorer. Normally lumen-guard / lumen-restore do this.
$sid = (Get-CimInstance Win32_UserAccount -Filter "Name='lumen'").SID
$key = "Registry::HKEY_USERS\$sid\Software\Microsoft\Windows NT\CurrentVersion\Winlogon"
if (Test-Path $key) { Remove-ItemProperty -Path $key -Name Shell -ErrorAction SilentlyContinue; "removed Shell for $sid" } else { "hive not loaded; user is signed out: load NTUSER.DAT first" }
