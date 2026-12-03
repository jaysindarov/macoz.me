//! IPC schema between `lumen-shell` and the surfaces.
//!
//! Phase 0 defines the schema and versions it; the named-pipe transport lands with the
//! first surface in Phase 1. Every message carries `schema` so a surface built against
//! an older shell refuses to talk rather than misbehaving (`knowledge.md` §5).

use serde::{Deserialize, Serialize};

/// Bumped on any incompatible change to the messages below.
pub const SCHEMA: u32 = 1;

/// Window class of the dock's surface. The shell finds it by this name to ask it to close.
pub const DOCK_WINDOW_CLASS: &str = "LumenDock";

/// Window class of the shell's host window: the menu bar asks it to quit Lumen.
pub const SHELL_WINDOW_CLASS: &str = "LumenShellHost";

/// Window class of the panels process (Control Center, Notification Center).
pub const PANELS_WINDOW_CLASS: &str = "LumenPanels";

/// Window class of the search / apps-view process.
pub const SPOTLIGHT_WINDOW_CLASS: &str = "LumenSpotlight";

/// Messages the menu bar and dock send the Spotlight process (`WM_APP + code`).
pub const SPOTLIGHT_OPEN_SEARCH: u32 = 12;
pub const SPOTLIGHT_OPEN_APPS: u32 = 13;

/// Window class of the desktop surface (Full Shell Mode). Programs look for `Progman`.
pub const DESKTOP_WINDOW_CLASS: &str = "Progman";

/// Window class of the window-manager process (snapping, switcher, Mission Control).
pub const WINDOWS_WINDOW_CLASS: &str = "LumenWindows";

/// Window class of the menu bar's surface, found the same way.
pub const MENUBAR_WINDOW_CLASS: &str = "LumenMenuBar";

/// Named-pipe address. One pipe per user session.
pub const PIPE_NAME: &str = r"\\.\pipe\lumen-shell";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub schema: u32,
    pub payload: T,
}

impl<T> Envelope<T> {
    pub fn new(payload: T) -> Self {
        Self {
            schema: SCHEMA,
            payload,
        }
    }

    pub fn is_compatible(&self) -> bool {
        self.schema == SCHEMA
    }
}

/// Surface → shell.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToShell {
    /// Sent on connect so the shell can supervise and restart the surface.
    Hello { surface: String, pid: u32 },
    /// Heartbeat; a surface that stops sending these is restarted.
    Ping,
    /// User asked to quit everything.
    RequestQuit,
}

/// Shell → surface.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToSurface {
    /// `config.toml` changed on disk.
    ConfigChanged,
    /// Shut down cleanly; the shell is restoring Windows state.
    Shutdown,
    Pong,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelopes_carry_the_schema_version() {
        let envelope = Envelope::new(ToShell::Ping);
        assert_eq!(envelope.schema, SCHEMA);
        assert!(envelope.is_compatible());
    }

    #[test]
    fn a_future_schema_is_refused_rather_than_guessed_at() {
        let text = r#"{"schema":999,"payload":{"type":"ping"}}"#;
        let envelope: Envelope<ToShell> = serde_json::from_str(text).unwrap();
        assert!(!envelope.is_compatible());
    }
}
