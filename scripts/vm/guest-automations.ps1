# Write a test automations.toml: a hotkey rule, a timed rule two minutes from now, and a when_opened rule.
$t = (Get-Date).AddMinutes(2).ToString('HH:mm')
@"
[[rule]]
name = "Hotkey: notepad on the left"
hotkey = "ctrl+alt+9"
do = [ { open = "notepad.exe" }, { wait = 1500 }, { snap = "left_half" } ]

[[rule]]
name = "Timed: search"
at = "$t"
do = [ { show = "search" } ]

[[rule]]
name = "Opened: calc to the right"
when_opened = "notepad.exe"
do = [ { snap = "right_half" } ]
"@ | Set-Content "$env:APPDATA\Lumen\automations.toml" -Encoding UTF8
"timed rule at $t"
