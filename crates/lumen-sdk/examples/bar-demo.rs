//! A tiny plugin: puts a blue dot in the Lumen menu bar with a menu, and prints what happens.
//!
//!     cargo run -p lumen-sdk --example bar-demo
//!
//! The first run asks you to allow it. Choose "Say hello" in its menu to see the message here.

use anyhow::Result;
use lumen_sdk::{item, separator, Client, Event};

/// A 44x44 blue disc on a transparent background, as PNG bytes.
fn dot() -> Vec<u8> {
    let n = 44usize;
    let mut rgba = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (
                x as f32 + 0.5 - n as f32 / 2.0,
                y as f32 + 0.5 - n as f32 / 2.0,
            );
            let d = (dx * dx + dy * dy).sqrt();
            let a = ((n as f32 / 2.0 - 3.0 - d).clamp(0.0, 1.0) * 255.0) as u8;
            let o = (y * n + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[10, 132, 255, a]);
        }
    }
    lumen_core::look::encode_png(&rgba, n as u32, n as u32)
}

fn main() -> Result<()> {
    let mut bar = Client::connect("com.lumen.bar-demo", "Lumen bar demo")?;
    bar.set_item(&dot(), None, Some("Lumen bar demo"))?;
    bar.set_menu(vec![
        item("Say hello", "hello"),
        item("Say goodbye", "bye"),
        separator(),
        item("Quit the demo", "quit"),
    ])?;
    bar.set_app_menu(vec![item("Demo action", "demo-action")])?;
    println!("connected; waiting for events");
    loop {
        match bar.next_event()? {
            Event::MenuCommand(cmd) if cmd == "quit" => {
                println!("quit");
                return Ok(());
            }
            other => println!("{other:?}"),
        }
    }
}
