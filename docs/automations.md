# Automations

Small "when this happens, do that" rules in `%APPDATA%\Macoz\automations.toml`. Macoz reads the
file at start and once a minute (a file with a mistake is refused, the reason is in the log, and the
earlier rules keep running).

```toml
[[rule]]
name = "Work layout"
hotkey = "ctrl+alt+9"
do = [ { open = "notepad.exe" }, { wait = 1500 }, { snap = "left_half" } ]

[[rule]]
name = "Dark at night"
at = "20:30"                      # every day; add  days = ["mon", "fri"]  to limit it
do = [ { appearance = "dark" } ]

[[rule]]
name = "Tidy Slack"
when_opened = "slack.exe"         # each new window of that program
do = [ { snap = "right_third" } ]
```

One trigger per rule: `hotkey`, `at` (24-hour `HH:MM`, optional `days`), or `when_opened`.
Steps run in order; each step is exactly one of:

| step | does |
|---|---|
| `open = "..."` | a file, program or web address, opened as a double-click would |
| `snap = "left_half"` | snaps the window in front (`left_half right_half top_half bottom_half top_left top_right bottom_left bottom_right left_third center_third right_third left_two_thirds right_two_thirds center maximize`) |
| `appearance = "dark"` or `"light"` | sets Appearance in Settings (it reaches Windows only if "Apply to Windows too" is on) |
| `show = "mission_control"` | `mission_control`, `expose`, `launchpad` or `search` |
| `wait = 500` | pause, up to 10 000 ms |

## Limits

- 50 rules, 20 steps each. There is **no "run a command line" step**: `open` can start a program but
  cannot pass shell syntax.
- A timed rule that was due while the PC slept runs once when it wakes the same day.
- A rule does not start again within 5 seconds of its last start (a program opening several windows
  at once runs it once).
- A rule that is still running is not interrupted; the next one queues behind it.
- The window manager (`macoz-missioncontrol`) must be running, and `windows.enabled` on.
