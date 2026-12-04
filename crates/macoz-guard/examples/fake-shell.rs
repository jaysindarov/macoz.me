//! A stand-in for `macoz-shell.exe` that fails on purpose, for the watchdog tests
//! (`scripts/vm/guest-guard-test.ps1`). Copy it next to `macoz-guard.exe` as `macoz-shell.exe`.
//! `FAKE_SHELL_MODE`: `exit2` (exit code 2 at once), `panic` (a Rust panic), `hang` (sit for a
//! minute, to be killed by the harness), `quit` (exit code 0, like "Quit Macoz").

fn main() {
    let mode = std::env::var("FAKE_SHELL_MODE")
        .ok()
        .or_else(|| {
            std::fs::read_to_string("fake-shell-mode.txt")
                .ok()
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_else(|| "exit2".into());
    match mode.as_str() {
        "panic" => panic!("fake shell: forced panic"),
        "hang" => std::thread::sleep(std::time::Duration::from_secs(60)),
        "quit" => {}
        _ => std::process::exit(2),
    }
}
