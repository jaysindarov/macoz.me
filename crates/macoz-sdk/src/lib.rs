//! Talk to the Macoz menu bar from your own program (`plan.md` Phase 8).
//!
//! ```no_run
//! # fn main() -> anyhow::Result<()> {
//! let mut bar = macoz_sdk::Client::connect("com.example.app", "Example")?;
//! // `icon.png`: a PNG, 64 KB at most (draw it at 2x: 44 px tall for the bar).
//! # let png: Vec<u8> = Vec::new();
//! bar.set_item(&png, Some("Ex"), Some("Example is running"))?;
//! bar.set_menu(vec![
//!     macoz_sdk::item("Open", "open"),
//!     macoz_sdk::separator(),
//!     macoz_sdk::item("Quit", "quit"),
//! ])?;
//! loop {
//!     match bar.next_event()? {
//!         macoz_sdk::Event::MenuCommand(cmd) if cmd == "quit" => break,
//!         _ => {}
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! The first time a program connects, Macoz asks the person whether to allow it; until they say
//! yes the item is hidden ([`Event::Welcome`] says which). The bar draws everything: you send an
//! icon and short strings, never pixels of your own.

#![forbid(unsafe_code)]

use std::io::{Read, Write};

use anyhow::{bail, Context, Result};
pub use macoz_core::sdk::MenuEntry;
use macoz_core::sdk::{self, Decoder, Frame, FromHost, ToHost};

/// What the bar tells a plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The bar accepted the connection; `approved` is whether the person has allowed this program.
    Welcome { approved: bool },
    /// The person just allowed this program.
    Approved,
    /// Your status item was clicked (and has no menu).
    Click { button: String },
    /// A line of your status item's menu was chosen.
    MenuCommand(String),
    /// A line of your app menu (under your app's name in the bar) was chosen.
    AppMenuCommand(String),
}

/// A connection to the bar over any byte stream (a named pipe in practice).
pub struct Client<S: Read + Write> {
    stream: S,
    decoder: Decoder,
    pending: std::collections::VecDeque<FromHost>,
}

/// A menu line that runs `command` when chosen.
pub fn item(text: &str, command: &str) -> MenuEntry {
    MenuEntry::Item {
        text: text.into(),
        enabled: true,
        checked: false,
        command: command.into(),
    }
}

pub fn separator() -> MenuEntry {
    MenuEntry::Separator
}

impl Client<std::fs::File> {
    /// Connect to the running bar and say hello (Windows only; elsewhere it fails to open the pipe). `id` is a stable reverse-DNS name; `name` is what
    /// the approval question calls your program.
    pub fn connect(id: &str, name: &str) -> Result<Self> {
        let pipe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(sdk::PIPE_NAME)
            .with_context(|| "Macoz's menu bar is not running (or plugins are turned off)")?;
        Self::over(pipe, id, name)
    }
}

impl<S: Read + Write> Client<S> {
    /// Use an already open stream (for tests and unusual setups).
    pub fn over(stream: S, id: &str, name: &str) -> Result<Self> {
        let mut c = Self {
            stream,
            decoder: Decoder::default(),
            pending: Default::default(),
        };
        c.send(&ToHost::Hello {
            id: id.into(),
            name: name.into(),
        })?;
        Ok(c)
    }

    fn send(&mut self, msg: &ToHost) -> Result<()> {
        let bytes = sdk::encode(msg)?;
        self.stream.write_all(&bytes)?;
        self.stream.flush()?;
        Ok(())
    }

    /// Show a status item: `icon_png` is a PNG (64 KB at most); `label` is a few characters.
    pub fn set_item(
        &mut self,
        icon_png: &[u8],
        label: Option<&str>,
        tooltip: Option<&str>,
    ) -> Result<()> {
        self.send(&ToHost::SetItem {
            icon_png: sdk::base64_encode(icon_png),
            label: label.map(String::from),
            tooltip: tooltip.map(String::from),
        })
    }

    /// The menu that opens when the item is clicked.
    pub fn set_menu(&mut self, items: Vec<MenuEntry>) -> Result<()> {
        self.send(&ToHost::SetMenu { items })
    }

    /// The menu shown under your app's name in the bar while one of your windows is in front.
    pub fn set_app_menu(&mut self, items: Vec<MenuEntry>) -> Result<()> {
        self.send(&ToHost::SetAppMenu { items })
    }

    pub fn remove_item(&mut self) -> Result<()> {
        self.send(&ToHost::RemoveItem)
    }

    /// Wait for the next message from the bar.
    pub fn next_event(&mut self) -> Result<Event> {
        loop {
            if let Some(m) = self.pending.pop_front() {
                return match m {
                    FromHost::Welcome { approved } => Ok(Event::Welcome { approved }),
                    FromHost::Approved => Ok(Event::Approved),
                    FromHost::Click { button } => Ok(Event::Click { button }),
                    FromHost::MenuCommand { command } => Ok(Event::MenuCommand(command)),
                    FromHost::AppMenuCommand { command } => Ok(Event::AppMenuCommand(command)),
                    FromHost::Refused { reason } => bail!("the bar refused: {reason}"),
                };
            }
            let mut buf = [0u8; 4096];
            let n = self.stream.read(&mut buf)?;
            if n == 0 {
                bail!("the bar closed the connection");
            }
            for frame in self.decoder.push::<FromHost>(&buf[..n]) {
                match frame {
                    Frame::Message(m) => self.pending.push_back(m),
                    Frame::WrongSchema(v) => {
                        bail!("the bar speaks schema {v}; this SDK speaks {}", sdk::SCHEMA)
                    }
                    Frame::Garbage(why) => bail!("the bar sent something unreadable: {why}"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A stream that records what is written and replays canned replies.
    struct Fake {
        written: Vec<u8>,
        replies: Cursor<Vec<u8>>,
    }
    impl Read for Fake {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            self.replies.read(b)
        }
    }
    impl Write for Fake {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.written.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn replies(msgs: &[FromHost]) -> Vec<u8> {
        msgs.iter().flat_map(|m| sdk::encode(m).unwrap()).collect()
    }

    #[test]
    fn hello_goes_out_first_and_events_come_back_in_order() {
        let fake = Fake {
            written: Vec::new(),
            replies: Cursor::new(replies(&[
                FromHost::Welcome { approved: false },
                FromHost::Approved,
                FromHost::MenuCommand {
                    command: "quit".into(),
                },
            ])),
        };
        let mut c = Client::over(fake, "com.example.x", "X").unwrap();
        let mut d = Decoder::default();
        let sent: Vec<Frame<ToHost>> = d.push(&c.stream.written);
        assert_eq!(
            sent,
            vec![Frame::Message(ToHost::Hello {
                id: "com.example.x".into(),
                name: "X".into()
            })]
        );
        assert_eq!(c.next_event().unwrap(), Event::Welcome { approved: false });
        assert_eq!(c.next_event().unwrap(), Event::Approved);
        assert_eq!(c.next_event().unwrap(), Event::MenuCommand("quit".into()));
        assert!(c.next_event().is_err(), "the stream ended");
    }

    #[test]
    fn a_refusal_is_an_error_with_the_reason() {
        let fake = Fake {
            written: Vec::new(),
            replies: Cursor::new(replies(&[FromHost::Refused {
                reason: "no".into(),
            }])),
        };
        let mut c = Client::over(fake, "a.b", "A").unwrap();
        assert!(c.next_event().unwrap_err().to_string().contains("no"));
    }

    #[test]
    fn item_and_menu_messages_carry_the_icon_as_base64() {
        let fake = Fake {
            written: Vec::new(),
            replies: Cursor::new(Vec::new()),
        };
        let mut c = Client::over(fake, "a.b", "A").unwrap();
        c.set_item(&[0x89, b'P', b'N', b'G'], Some("lbl"), None)
            .unwrap();
        c.set_menu(vec![item("Open", "open"), separator()]).unwrap();
        let mut d = Decoder::default();
        let sent: Vec<Frame<ToHost>> = d.push(&c.stream.written);
        assert_eq!(sent.len(), 3);
        match &sent[1] {
            Frame::Message(ToHost::SetItem {
                icon_png, label, ..
            }) => {
                assert_eq!(
                    sdk::base64_decode(icon_png).unwrap(),
                    vec![0x89, b'P', b'N', b'G']
                );
                assert_eq!(label.as_deref(), Some("lbl"));
            }
            other => panic!("{other:?}"),
        }
    }
}
