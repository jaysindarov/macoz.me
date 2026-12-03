# Run one command line as the interactive user in their desktop session, wait, print its output.
#
# Why: the UTM guest agent executes as NT AUTHORITY\SYSTEM in session 0, which has no desktop.
# Anything that touches the taskbar, the tray or other windows (all of Lumen) must run in the
# logged-in user's session. A one-shot scheduled task with an Interactive logon does that.
#
# usage: powershell -File C:\lumen\run-as-user.ps1 -Command "<cmd.exe command line>" [-TimeoutSec 1800]
# exit code = the command's exit code (99 if it never reported one)
param(
    [Parameter(Mandatory = $true)][string]$Command,
    [string]$User = "LUMEN-VM\lumen",
    [int]$TimeoutSec = 1800
)
$ErrorActionPreference = "Stop"
$dir = "C:\lumen\runs"
New-Item -ItemType Directory -Force -Path $dir | Out-Null
# A fresh file per run. Programs started with `start` inherit the redirected stdout handle and
# keep the file open for as long as they live; with one shared output file, every later run
# then silently failed to redirect and reported exit 0 having run nothing.
$id = [guid]::NewGuid().ToString("N")
$out = Join-Path $dir "$id.out.txt"
$code = Join-Path $dir "$id.exit.txt"
$bat = Join-Path $dir "$id.cmd"
$marker = "__LUMEN_RUN_STARTED__"

# Redirection lives INSIDE the batch file. Putting `> out 2>&1` in the task's argument leaves
# cmd.exe with four quote characters, and `cmd /c` then strips the first and last one and
# mangles the path, so the task fails without running anything.
$lines = @(
    "@echo off",
    "(",
    "echo $marker",
    $Command,
    ") > `"$out`" 2>&1",
    "echo %ERRORLEVEL% > `"$code`""
)
Set-Content -Path $bat -Encoding Ascii -Value $lines

$action = New-ScheduledTaskAction -Execute "cmd.exe" -Argument ("/c `"" + $bat + "`"")
$principal = New-ScheduledTaskPrincipal -UserId $User -LogonType Interactive -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Seconds $TimeoutSec)
Register-ScheduledTask -TaskName "LumenRun" -Action $action -Principal $principal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName "LumenRun"

$deadline = (Get-Date).AddSeconds($TimeoutSec + 30)
while ((Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 500
    if ((Test-Path $code) -and ((Get-ScheduledTask -TaskName "LumenRun").State -ne "Running")) { break }
}
# Rust writes UTF-8 when its output is redirected; Windows PowerShell 5.1 would otherwise read
# the file as ANSI and turn every non-ASCII character into mojibake.
$text = if (Test-Path $out) { Get-Content $out -Raw -Encoding UTF8 } else { "" }
if (-not $text -or -not $text.Contains($marker)) {
    # Never report success for a run whose output we did not capture.
    Write-Error "output capture failed: the command did not run or its output was lost"
    exit 98
}
$text.Replace("$marker`r`n", "").Replace($marker, "")
Get-ChildItem $dir -File | Where-Object { $_.LastWriteTime -lt (Get-Date).AddHours(-6) } | Remove-Item -ErrorAction SilentlyContinue
if (Test-Path $code) { exit ([int]((Get-Content $code -Raw).Trim())) }
Write-Error "no exit code recorded: the task did not finish or did not start"
exit 99
