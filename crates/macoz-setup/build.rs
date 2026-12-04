//! The installer's name contains "setup", so Windows' installer detection would ask for administrator rights
//! (a UAC prompt) for a program with no manifest. Macoz installs per user and needs none: say so.

fn main() {
    println!("cargo:rerun-if-changed=macoz-setup.manifest");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.ends_with("windows-msvc") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\macoz-setup.manifest");
    }
}
