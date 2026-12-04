//! A stand-in for `explorer.exe` in the watchdog tests: just stays running.

fn main() {
    std::thread::sleep(std::time::Duration::from_secs(300));
}
