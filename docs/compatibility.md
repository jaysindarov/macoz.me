# Compatibility matrix

Every row must be green before a release (`plan.md` Phase 7). **Today only one row has been run.**
"Run" means a real person or the VM harness looked at it; "written" means the code exists and passes
`cargo clippy` for both targets but nothing ran it there.

| Row | Status | Notes |
|---|---|---|
| Windows 11 Pro 24H2, arm64 (UTM VM) | **run** — everything since Phase 0 | the only machine used so far |
| Windows 11 Pro 24H2, x64 | written | both targets compile and lint; never linked or run |
| Windows 11 Home 24H2 | not run | Home lacks Group Policy and domain join; Lumen needs neither (`knowledge.md` §2) |
| Windows 11 Pro 24H2, domain-joined | not run | Group Policy can block notification access and start-up entries (`knowledge.md` §17.4) |
| Windows 11 23H2 | not run | Spaces uses the registry list older builds write; expected to work |
| Windows 11 22H2 | not run | Mica and the modern backdrops start here (`Caps::mica`) |
| Windows 11 21H2 (build 22000) | not run | oldest supported build; no Mica, so foreign-window backdrops are skipped |
| 100 % DPI, one monitor | **run** | |
| 125 % DPI | partly | menu bar and calendar checked at 125 % in Phase 2; later surfaces not |
| 150 %, 175 %, 200 % DPI | not run | all surfaces scale from the monitor's DPI; untested above 125 % |
| 2 and 3 monitors | not run | the VM has one display; every per-monitor path is written, none run |
| Laptop (battery, brightness, Wi-Fi, Bluetooth) | not run | the VM has none of that hardware |
| Desktop PC | partly | what the VM covers |
| With a precision touchpad | not run | gesture code written, never fed real reports |
| Without a precision touchpad | **run** | gestures switch themselves off and say so |
| WebView2 removed | **not applicable** | Lumen no longer uses WebView2 (`knowledge.md` #36, #42) |
| Clean-machine install and uninstall | see `docs/phase1-test-report.md`, Phase 7 | |
