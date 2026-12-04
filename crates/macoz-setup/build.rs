//! The installer's name contains "setup", so Windows' installer-detection would ask for administrator rights
//! (a UAC prompt) for a program with no manifest. Macoz installs per user and needs none: say so.

fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.ends_with("windows-msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:\"level='asInvoker' uiAccess='false'\"");
    }
}
