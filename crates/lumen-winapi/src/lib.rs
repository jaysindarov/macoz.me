//! `lumen-winapi` — the **only** crate in the workspace allowed to use `unsafe`.
//!
//! Everything that touches Win32, COM or WinRT lives here and is re-exported as a safe
//! API. Every other crate is `#![forbid(unsafe_code)]`. See `knowledge.md` §4.
//!
//! Phase 0 scope: OS capability detection, registry helpers, tray icon, global hotkey.
//! Phase 1 adds taskbar coexistence, the window list and the app inventory.
//! COM/WinRT (`windows` crate) is added in Phase 3 when the notification listener lands;
//! until then the raw `windows-sys` bindings keep the surface small and predictable.

pub mod appbar;
pub mod apps;
pub mod caps;
pub mod dialog;
pub mod dpi;
pub mod hotkey;
pub mod icons;
pub mod registry;
pub mod taskbar;
pub mod tray;
pub mod wide;
pub mod window_list;

pub use caps::{Caps, TrayStyle, VdSupport, MIN_SUPPORTED_BUILD};
