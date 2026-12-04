//! The Macoz bar SDK protocol (`plan.md` Phase 8: status-item plugin API and the "Macoz Menu SDK").
//!
//! An app that wants a status item in the menu bar, or wants its own menu shown under its name in
//! the bar, connects to the per-user named pipe [`PIPE_NAME`] and speaks length-prefixed JSON:
//! a `u32` little-endian byte count, then an [`Envelope`]. This module is pure: the message types,
//! the size limits (anything over is truncated, never trusted), the frame codec, and [`Hub`], the
//! state machine the bar drives. Nothing here touches Windows.
//!
//! What a plugin can never do: draw pixels other than the icon PNG, read the screen, run code in
//! the bar, or appear without the person approving it (`Hub::approve`).

use std::collections::HashMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

pub const SCHEMA: u32 = 1;
pub const PIPE_NAME: &str = r"\\.\pipe\MacozBar";

pub const MAX_FRAME: usize = 128 * 1024;
pub const MAX_ICON: usize = 64 * 1024;
pub const MAX_ID: usize = 64;
pub const MAX_NAME: usize = 40;
pub const MAX_LABEL: usize = 16;
pub const MAX_TOOLTIP: usize = 120;
pub const MAX_MENU: usize = 30;
pub const MAX_APP_MENU: usize = 40;
pub const MAX_TEXT: usize = 60;
pub const MAX_COMMAND: usize = 64;
/// Status items the bar will show from plugins, in total.
pub const MAX_ITEMS: usize = 6;
/// Plugin connections at once.
pub const MAX_CONNECTIONS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub schema: u32,
    pub payload: T,
}

/// One line of a plugin's menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MenuEntry {
    Item {
        text: String,
        #[serde(default = "yes")]
        enabled: bool,
        #[serde(default)]
        checked: bool,
        /// Handed back in `MenuCommand`; opaque to the bar.
        command: String,
    },
    Separator,
}

fn yes() -> bool {
    true
}

/// Plugin to bar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToHost {
    /// First message. `id` is a stable reverse-DNS name (`com.example.app`).
    Hello {
        id: String,
        name: String,
    },
    /// Create or update this plugin's one status item. `icon_png` is base64 of a PNG (at 2x).
    SetItem {
        icon_png: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        tooltip: Option<String>,
    },
    /// The menu shown when the item is clicked (a click with no menu is just reported).
    SetMenu {
        items: Vec<MenuEntry>,
    },
    /// The menu shown under this app's name in the bar while one of its windows is in front.
    SetAppMenu {
        items: Vec<MenuEntry>,
    },
    RemoveItem,
}

/// Bar to plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromHost {
    /// Answer to `Hello`. `approved: false` means the person has not allowed this plugin yet: its
    /// item stays hidden until they do, and a later `Approved` follows.
    Welcome {
        approved: bool,
    },
    Approved,
    Refused {
        reason: String,
    },
    Click {
        button: String,
    },
    MenuCommand {
        command: String,
    },
    AppMenuCommand {
        command: String,
    },
}

// ---- framing --------------------------------------------------------------------------------

/// A message as bytes: `u32` length, then the JSON envelope.
pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(&Envelope {
        schema: SCHEMA,
        payload: message,
    })?;
    if body.len() > MAX_FRAME {
        bail!("message too large ({} bytes)", body.len());
    }
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    Ok(out)
}

/// Splits a byte stream into frames and decodes them.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Frame<T> {
    Message(T),
    /// The sender spoke another schema version.
    WrongSchema(u32),
    /// Bytes that are not a valid message; the stream is closed after this.
    Garbage(String),
}

impl Decoder {
    pub fn push<T: for<'de> Deserialize<'de>>(&mut self, bytes: &[u8]) -> Vec<Frame<T>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            if self.buf.len() < 4 {
                break;
            }
            let len =
                u32::from_le_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
            if len > MAX_FRAME {
                out.push(Frame::Garbage(format!(
                    "frame of {len} bytes is over the limit"
                )));
                self.buf.clear();
                break;
            }
            if self.buf.len() < 4 + len {
                break;
            }
            let body: Vec<u8> = self.buf[4..4 + len].to_vec();
            self.buf.drain(..4 + len);
            // Look at the schema first so a newer protocol is refused, not misread.
            match serde_json::from_slice::<serde_json::Value>(&body) {
                Ok(v) => {
                    let schema = v.get("schema").and_then(|s| s.as_u64()).unwrap_or(0) as u32;
                    if schema != SCHEMA {
                        out.push(Frame::WrongSchema(schema));
                        continue;
                    }
                    match serde_json::from_value::<Envelope<T>>(v) {
                        Ok(e) => out.push(Frame::Message(e.payload)),
                        Err(e) => out.push(Frame::Garbage(e.to_string())),
                    }
                }
                Err(e) => out.push(Frame::Garbage(e.to_string())),
            }
        }
        out
    }
}

// ---- base64 (for the icon) --------------------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            break;
        }
        let v = B64.iter().position(|b| *b == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ---- validation -------------------------------------------------------------------------------

fn truncate(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Reverse-DNS-ish: letters, digits, `.`, `-`, `_`; not empty; at most [`MAX_ID`].
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// A menu cut down to the limits: long text shortened, extra lines dropped, a leading, trailing or
/// doubled separator removed.
pub fn clean_menu(items: &[MenuEntry], max: usize) -> Vec<MenuEntry> {
    let mut out: Vec<MenuEntry> = Vec::new();
    for e in items.iter().take(max) {
        match e {
            MenuEntry::Separator => {
                if !matches!(out.last(), None | Some(MenuEntry::Separator)) {
                    out.push(MenuEntry::Separator);
                }
            }
            MenuEntry::Item {
                text,
                enabled,
                checked,
                command,
            } => out.push(MenuEntry::Item {
                text: truncate(text, MAX_TEXT),
                enabled: *enabled,
                checked: *checked,
                command: truncate(command, MAX_COMMAND),
            }),
        }
    }
    while matches!(out.last(), Some(MenuEntry::Separator)) {
        out.pop();
    }
    out
}

// ---- the hub ------------------------------------------------------------------------------------

/// A plugin's status item, as the bar draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub icon_png: Vec<u8>,
    pub label: String,
    pub tooltip: String,
    pub menu: Vec<MenuEntry>,
}

#[derive(Clone, Debug, Default)]
struct Conn {
    id: Option<String>,
    name: String,
    pid: u32,
    exe: String,
    approved: bool,
    item: Option<(Vec<u8>, String, String)>,
    menu: Vec<MenuEntry>,
    app_menu: Vec<MenuEntry>,
}

/// What the bar should do after a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Send this to the plugin.
    Reply(FromHost),
    /// The person must decide about this plugin: ask, then call [`Hub::approve`] or [`Hub::deny`].
    AskApproval {
        conn: u64,
        id: String,
        name: String,
        exe: String,
    },
    /// What the bar shows changed.
    Redraw,
    /// Close the connection.
    Drop,
}

/// The key under which an approval is remembered: the claimed id *and* the program that
/// connected (read from the pipe, not from the plugin), so a different program cannot reuse it.
pub fn approval_key(id: &str, exe: &str) -> String {
    format!("{id}|{}", exe.replace('/', "\\").to_ascii_lowercase())
}

#[derive(Default)]
pub struct Hub {
    conns: HashMap<u64, Conn>,
    approved: Vec<String>,
    denied: Vec<String>,
}

impl Hub {
    pub fn new(approved: Vec<String>) -> Self {
        Self {
            approved,
            ..Self::default()
        }
    }

    /// Approvals to save to the config.
    pub fn approvals(&self) -> &[String] {
        &self.approved
    }

    pub fn connect(&mut self, conn: u64, pid: u32, exe: &str) -> Vec<Effect> {
        if self.conns.len() >= MAX_CONNECTIONS {
            return vec![
                Effect::Reply(FromHost::Refused {
                    reason: "too many plugins are connected".into(),
                }),
                Effect::Drop,
            ];
        }
        self.conns.insert(
            conn,
            Conn {
                pid,
                exe: exe.to_string(),
                ..Conn::default()
            },
        );
        Vec::new()
    }

    pub fn disconnect(&mut self, conn: u64) -> Vec<Effect> {
        match self.conns.remove(&conn) {
            Some(c) if c.item.is_some() || !c.app_menu.is_empty() => vec![Effect::Redraw],
            _ => Vec::new(),
        }
    }

    pub fn message(&mut self, conn: u64, msg: ToHost) -> Vec<Effect> {
        let Some(c) = self.conns.get_mut(&conn) else {
            return vec![Effect::Drop];
        };
        match msg {
            ToHost::Hello { id, name } => {
                if c.id.is_some() {
                    return vec![
                        Effect::Reply(FromHost::Refused {
                            reason: "already said hello".into(),
                        }),
                        Effect::Drop,
                    ];
                }
                if !valid_id(&id) {
                    return vec![
                        Effect::Reply(FromHost::Refused {
                            reason: "the id must be letters, digits, '.', '-' or '_' (64 at most)"
                                .into(),
                        }),
                        Effect::Drop,
                    ];
                }
                let taken = self
                    .conns
                    .iter()
                    .any(|(k, o)| *k != conn && o.id.as_deref() == Some(id.as_str()));
                if taken {
                    return vec![
                        Effect::Reply(FromHost::Refused {
                            reason: "that id is already connected".into(),
                        }),
                        Effect::Drop,
                    ];
                }
                let c = self.conns.get_mut(&conn).expect("checked above");
                let key = approval_key(&id, &c.exe);
                c.id = Some(id.clone());
                c.name = truncate(&name, MAX_NAME);
                c.approved = self.approved.contains(&key);
                let mut out = vec![Effect::Reply(FromHost::Welcome {
                    approved: c.approved,
                })];
                if !c.approved && !self.denied.contains(&key) {
                    out.push(Effect::AskApproval {
                        conn,
                        id,
                        name: c.name.clone(),
                        exe: c.exe.clone(),
                    });
                }
                out
            }
            _ if c.id.is_none() => vec![
                Effect::Reply(FromHost::Refused {
                    reason: "say hello first".into(),
                }),
                Effect::Drop,
            ],
            ToHost::SetItem {
                icon_png,
                label,
                tooltip,
            } => {
                let Some(png) = base64_decode(&icon_png)
                    .filter(|p| p.len() <= MAX_ICON && p.starts_with(&[0x89, b'P', b'N', b'G']))
                else {
                    return vec![Effect::Reply(FromHost::Refused {
                        reason: "the icon must be a PNG of at most 64 KB, base64-encoded".into(),
                    })];
                };
                c.item = Some((
                    png,
                    truncate(&label.unwrap_or_default(), MAX_LABEL),
                    truncate(&tooltip.unwrap_or_default(), MAX_TOOLTIP),
                ));
                vec![Effect::Redraw]
            }
            ToHost::SetMenu { items } => {
                c.menu = clean_menu(&items, MAX_MENU);
                vec![Effect::Redraw]
            }
            ToHost::SetAppMenu { items } => {
                c.app_menu = clean_menu(&items, MAX_APP_MENU);
                vec![Effect::Redraw]
            }
            ToHost::RemoveItem => {
                c.item = None;
                c.menu.clear();
                vec![Effect::Redraw]
            }
        }
    }

    /// The person said yes.
    pub fn approve(&mut self, conn: u64) -> Vec<Effect> {
        let Some(c) = self.conns.get_mut(&conn) else {
            return Vec::new();
        };
        let Some(id) = c.id.clone() else {
            return Vec::new();
        };
        c.approved = true;
        let key = approval_key(&id, &c.exe);
        if !self.approved.contains(&key) {
            self.approved.push(key);
        }
        vec![Effect::Reply(FromHost::Approved), Effect::Redraw]
    }

    /// The person said no; not asked again this session.
    pub fn deny(&mut self, conn: u64) {
        if let Some(c) = self.conns.get(&conn) {
            if let Some(id) = &c.id {
                self.denied.push(approval_key(id, &c.exe));
            }
        }
    }

    /// Items to draw: approved plugins that set one, in the order they connected (by id, stable),
    /// at most [`MAX_ITEMS`].
    pub fn items(&self) -> Vec<Item> {
        let mut v: Vec<Item> = self
            .conns
            .values()
            .filter(|c| c.approved)
            .filter_map(|c| {
                let (icon, label, tooltip) = c.item.clone()?;
                Some(Item {
                    id: c.id.clone()?,
                    name: c.name.clone(),
                    icon_png: icon,
                    label,
                    tooltip,
                    menu: c.menu.clone(),
                })
            })
            .collect();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v.truncate(MAX_ITEMS);
        v
    }

    /// The connection that owns the item with this id.
    pub fn conn_of(&self, id: &str) -> Option<u64> {
        self.conns
            .iter()
            .find(|(_, c)| c.id.as_deref() == Some(id))
            .map(|(k, _)| *k)
    }

    /// The menu an approved plugin published for the program with this process id.
    pub fn app_menu_for_pid(&self, pid: u32) -> Option<(u64, Vec<MenuEntry>)> {
        self.conns
            .iter()
            .find(|(_, c)| c.approved && c.pid == pid && !c.app_menu.is_empty())
            .map(|(k, c)| (*k, c.app_menu.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> String {
        base64_encode(&[0x89, b'P', b'N', b'G', 1, 2, 3])
    }

    fn hub_with(approved: &[&str]) -> Hub {
        Hub::new(approved.iter().map(|s| s.to_string()).collect())
    }

    fn hello(h: &mut Hub, conn: u64, id: &str) -> Vec<Effect> {
        h.connect(conn, 100 + conn as u32, r"C:\Apps\Demo.exe");
        h.message(
            conn,
            ToHost::Hello {
                id: id.into(),
                name: "Demo".into(),
            },
        )
    }

    #[test]
    fn base64_round_trips() {
        for data in [
            &b""[..],
            b"a",
            b"ab",
            b"abc",
            b"abcd",
            &[0u8, 255, 128, 7, 9][..],
        ] {
            assert_eq!(base64_decode(&base64_encode(data)).unwrap(), data);
        }
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert!(base64_decode("not base64!!").is_none());
    }

    #[test]
    fn frames_survive_being_cut_anywhere() {
        let a = encode(&ToHost::Hello {
            id: "a.b".into(),
            name: "A".into(),
        })
        .unwrap();
        let b = encode(&ToHost::RemoveItem).unwrap();
        let all: Vec<u8> = a.iter().chain(&b).copied().collect();
        for cut in 0..all.len() {
            let mut d = Decoder::default();
            let mut got: Vec<Frame<ToHost>> = d.push(&all[..cut]);
            got.extend(d.push(&all[cut..]));
            assert_eq!(got.len(), 2, "cut at {cut}");
            assert!(matches!(&got[1], Frame::Message(ToHost::RemoveItem)));
        }
    }

    #[test]
    fn oversized_and_wrong_schema_and_garbage_are_refused() {
        let mut d = Decoder::default();
        let big = (MAX_FRAME as u32 + 1).to_le_bytes();
        assert!(matches!(d.push::<ToHost>(&big)[0], Frame::Garbage(_)));
        let mut d = Decoder::default();
        let body = br#"{"schema":99,"payload":{"type":"remove_item"}}"#;
        let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
        bytes.extend(body);
        assert_eq!(d.push::<ToHost>(&bytes), vec![Frame::WrongSchema(99)]);
        let mut d = Decoder::default();
        let body = b"{nonsense";
        let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
        bytes.extend(body);
        assert!(matches!(d.push::<ToHost>(&bytes)[0], Frame::Garbage(_)));
    }

    #[test]
    fn a_new_plugin_must_be_approved_before_it_shows() {
        let mut h = hub_with(&[]);
        let fx = hello(&mut h, 1, "com.example.demo");
        assert!(fx.contains(&Effect::Reply(FromHost::Welcome { approved: false })));
        assert!(fx.iter().any(|e| matches!(e, Effect::AskApproval { .. })));
        h.message(
            1,
            ToHost::SetItem {
                icon_png: png(),
                label: Some("hi".into()),
                tooltip: None,
            },
        );
        assert!(h.items().is_empty(), "hidden until approved");
        let fx = h.approve(1);
        assert!(fx.contains(&Effect::Reply(FromHost::Approved)));
        assert_eq!(h.items().len(), 1);
        assert_eq!(
            h.approvals(),
            &[approval_key("com.example.demo", r"C:\Apps\Demo.exe")]
        );
    }

    #[test]
    fn an_approval_belongs_to_the_program_not_just_the_id() {
        let key = approval_key("com.example.demo", r"C:\Apps\Demo.exe");
        let mut h = hub_with(&[&key]);
        let fx = hello(&mut h, 1, "com.example.demo");
        assert!(fx.contains(&Effect::Reply(FromHost::Welcome { approved: true })));
        // The same id from another program is a stranger.
        let mut h = hub_with(&[&key]);
        h.connect(2, 9, r"C:\Temp\evil.exe");
        let fx = h.message(
            2,
            ToHost::Hello {
                id: "com.example.demo".into(),
                name: "x".into(),
            },
        );
        assert!(fx.contains(&Effect::Reply(FromHost::Welcome { approved: false })));
    }

    #[test]
    fn a_denied_plugin_is_not_asked_again() {
        let mut h = hub_with(&[]);
        hello(&mut h, 1, "a.b");
        h.deny(1);
        h.disconnect(1);
        let fx = hello(&mut h, 2, "a.b");
        assert!(!fx.iter().any(|e| matches!(e, Effect::AskApproval { .. })));
    }

    #[test]
    fn rules_are_enforced() {
        let mut h = hub_with(&[]);
        h.connect(1, 1, "x.exe");
        // Nothing before hello.
        assert!(h.message(1, ToHost::RemoveItem).contains(&Effect::Drop));
        // Bad id.
        h.connect(2, 2, "x.exe");
        assert!(h
            .message(
                2,
                ToHost::Hello {
                    id: "has space".into(),
                    name: "n".into()
                }
            )
            .contains(&Effect::Drop));
        // Duplicate id.
        hello(&mut h, 3, "dup.id");
        let fx = hello(&mut h, 4, "dup.id");
        assert!(fx.contains(&Effect::Drop));
        // Not a PNG.
        let fx = h.message(
            3,
            ToHost::SetItem {
                icon_png: base64_encode(b"GIF89a"),
                label: None,
                tooltip: None,
            },
        );
        assert!(matches!(&fx[0], Effect::Reply(FromHost::Refused { .. })));
        // Second hello.
        assert!(h
            .message(
                3,
                ToHost::Hello {
                    id: "dup.id".into(),
                    name: "n".into()
                }
            )
            .contains(&Effect::Drop));
    }

    #[test]
    fn limits_truncate_instead_of_trusting() {
        let mut h = hub_with(&[]);
        hello(&mut h, 1, "a.b");
        h.approve(1);
        let long = "x".repeat(500);
        h.message(
            1,
            ToHost::SetItem {
                icon_png: png(),
                label: Some(long.clone()),
                tooltip: Some(long.clone()),
            },
        );
        let items: Vec<MenuEntry> = (0..100)
            .map(|i| MenuEntry::Item {
                text: long.clone(),
                enabled: true,
                checked: false,
                command: format!("c{i}"),
            })
            .collect();
        h.message(1, ToHost::SetMenu { items });
        let it = &h.items()[0];
        assert_eq!(it.label.chars().count(), MAX_LABEL);
        assert_eq!(it.tooltip.chars().count(), MAX_TOOLTIP);
        assert_eq!(it.menu.len(), MAX_MENU);
        assert!(
            matches!(&it.menu[0], MenuEntry::Item { text, .. } if text.chars().count() == MAX_TEXT)
        );
    }

    #[test]
    fn menus_lose_stray_separators() {
        let item = |t: &str| MenuEntry::Item {
            text: t.into(),
            enabled: true,
            checked: false,
            command: t.into(),
        };
        let cleaned = clean_menu(
            &[
                MenuEntry::Separator,
                item("a"),
                MenuEntry::Separator,
                MenuEntry::Separator,
                item("b"),
                MenuEntry::Separator,
            ],
            10,
        );
        assert_eq!(cleaned, vec![item("a"), MenuEntry::Separator, item("b")]);
    }

    #[test]
    fn the_bar_shows_at_most_six_items_sorted_by_id() {
        let mut h = hub_with(&[]);
        for i in 0..9u64 {
            h.connect(i, i as u32, "x.exe");
            h.message(
                i,
                ToHost::Hello {
                    id: format!("p.{}", 9 - i),
                    name: "n".into(),
                },
            );
            h.approve(i);
            h.message(
                i,
                ToHost::SetItem {
                    icon_png: png(),
                    label: None,
                    tooltip: None,
                },
            );
        }
        let ids: Vec<_> = h.items().into_iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), MAX_ITEMS);
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn disconnecting_removes_the_item_and_asks_for_a_redraw() {
        let mut h = hub_with(&[]);
        hello(&mut h, 1, "a.b");
        h.approve(1);
        h.message(
            1,
            ToHost::SetItem {
                icon_png: png(),
                label: None,
                tooltip: None,
            },
        );
        assert_eq!(h.disconnect(1), vec![Effect::Redraw]);
        assert!(h.items().is_empty());
    }

    #[test]
    fn an_app_menu_is_found_by_process_id_and_only_when_approved() {
        let mut h = hub_with(&[]);
        hello(&mut h, 1, "a.b");
        let menu = vec![MenuEntry::Item {
            text: "New".into(),
            enabled: true,
            checked: false,
            command: "new".into(),
        }];
        h.message(
            1,
            ToHost::SetAppMenu {
                items: menu.clone(),
            },
        );
        assert!(h.app_menu_for_pid(101).is_none(), "not approved yet");
        h.approve(1);
        assert_eq!(h.app_menu_for_pid(101), Some((1, menu)));
        assert!(h.app_menu_for_pid(5).is_none());
    }

    #[test]
    fn too_many_connections_are_refused() {
        let mut h = hub_with(&[]);
        for i in 0..MAX_CONNECTIONS as u64 {
            assert!(h.connect(i, 1, "x").is_empty());
        }
        assert!(h.connect(99, 1, "x").contains(&Effect::Drop));
    }
}
