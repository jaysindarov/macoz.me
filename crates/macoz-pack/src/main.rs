//! `macoz-pack` — build the single-file installer (runs on the build machine, any OS).
//!
//!   macoz-pack setup --setup macoz-setup.exe --out Macoz-0.1.0-x64.exe FILE [FILE ...]
//!   macoz-pack feed  --version 0.1.0 --url https://.../Macoz-0.1.0-x64.exe --package PATH
//!                    [--channel stable|beta] [--notes TEXT]
//!
//! `setup` appends the files to the installer program so the result is one `.exe`. `feed` prints
//! the release-feed JSON entry (with the package's SHA-256 and size) for the update channel;
//! `scripts/package.ps1` saves it per architecture (`update::feed_file`).

#![forbid(unsafe_code)]

use anyhow::{bail, Context, Result};
use macoz_core::{bundle, sha256};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("setup") => {
            let setup = arg(&args, "--setup").context("--setup <macoz-setup.exe> is required")?;
            let out = arg(&args, "--out").context("--out <file> is required")?;
            // Positional files: everything that is not a flag or a flag's value.
            let mut files = Vec::new();
            let mut skip = false;
            for a in args.iter().skip(1) {
                if skip {
                    skip = false;
                } else if a.starts_with("--") {
                    skip = true;
                } else {
                    let name = std::path::Path::new(a)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .context("bad file name")?
                        .to_string();
                    files.push((
                        name,
                        std::fs::read(a).with_context(|| format!("reading {a}"))?,
                    ));
                }
            }
            if files.is_empty() {
                bail!("no files to pack");
            }
            let exe = std::fs::read(&setup).with_context(|| format!("reading {setup}"))?;
            let packed = bundle::append(&exe, &bundle::pack(&files));
            std::fs::write(&out, &packed)?;
            println!(
                "{out}: {} files, {} bytes, sha256 {}",
                files.len(),
                packed.len(),
                sha256::hex(&packed)
            );
        }
        Some("feed") => {
            let package = arg(&args, "--package").context("--package <file> is required")?;
            let bytes = std::fs::read(&package)?;
            let entry = serde_json::json!({
                "version": arg(&args, "--version").context("--version is required")?,
                "url": arg(&args, "--url").context("--url is required")?,
                "sha256": sha256::hex(&bytes),
                "size": bytes.len(),
                "notes": arg(&args, "--notes").unwrap_or_default(),
            });
            let channel = arg(&args, "--channel").unwrap_or_else(|| "stable".into());
            let feed = serde_json::json!({ "schema": 1, channel: entry });
            println!("{}", serde_json::to_string_pretty(&feed)?);
        }
        _ => bail!("usage: macoz-pack setup|feed ... (see the top of src/main.rs)"),
    }
    Ok(())
}
