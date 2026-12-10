//! `macoz-winapi` — the **only** crate in the workspace allowed to use `unsafe`.
//!
//! Everything that touches Win32, COM or WinRT lives here and is re-exported as a safe
//! API. Every other crate is `#![forbid(unsafe_code)]`. See `knowledge.md` §4.
//!
//! Plain Win32 goes through `windows-sys` (raw, predictable signatures); COM and the shell
//! namespace go through the `windows` crate (`knowledge.md` decision #18).

pub mod access;
pub mod appbar;
pub mod apps;
pub mod caps;
pub mod capture;
pub mod clipboard;
pub mod clock_power;
pub mod console;
pub mod controls;
pub mod desktops;
pub mod dialog;
pub mod dpi;
pub mod finder_host;
pub mod folder_icons;
pub mod handle;
pub mod hotkey;
pub mod icons;
pub mod install;
pub mod layered;
pub mod look;
pub mod media;
pub mod menu;
pub mod monitor;
pub mod notifications;
pub mod package;
pub mod pdf;
pub mod pipe;
pub mod pointer;
pub mod power;
pub mod recycle_bin;
pub mod registry;
pub mod search_index;
pub mod shellreg;
pub mod startup;
pub mod status;
pub mod taskbar;
pub mod taskbar_watch;
pub mod touchpad;
pub mod tray;
pub mod tray_mirror;
pub mod trayhost;
pub mod uia;
pub mod uninstall;
pub mod wide;
pub mod window_anim;
pub mod window_list;
pub mod wm;

pub use caps::{Caps, TrayStyle, VdSupport, MIN_SUPPORTED_BUILD};
