# The Full Shell taskbar messages the shell logged (first and last), for decoding wire formats.
Get-ChildItem "$env:APPDATA\Macoz\logs" -Filter 'shell.log.*' | ForEach-Object {
  Select-String -Path $_.FullName -Pattern 'taskbar message' | ForEach-Object { $_.Line -replace '^.*taskbar message ', '' }
}
