//! The bar's side of the SDK pipe (`lumen_core::sdk`): accepts plugin connections, keeps the
//! [`Hub`] state, and wakes the bar when what it shows changes. Plugin code never runs here; the
//! bar receives plain data (an icon PNG, short strings, menu lines) that `sdk` has already limited.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use lumen_core::sdk::{self, Decoder, Effect, Frame, FromHost, Hub, Item, MenuEntry, ToHost};
use lumen_winapi::pipe::{self, Wait, Wake};
use lumen_winapi::{dialog, window_list};
use tracing::{debug, info, warn};

/// `WM_APP + CHANGED` is posted to the bar when plugin state changes.
pub const CHANGED: u32 = 19;

struct Outbox {
    queue: Mutex<VecDeque<Vec<u8>>>,
    wake: Wake,
}

struct Shared {
    hub: Mutex<Hub>,
    boxes: Mutex<HashMap<u64, Arc<Outbox>>>,
    notify: Box<dyn Fn() + Send + Sync>,
}

pub struct Host {
    shared: Arc<Shared>,
    stop: Arc<Wake>,
}

impl Shared {
    fn send(&self, conn: u64, msg: &FromHost) {
        let Ok(bytes) = sdk::encode(msg) else { return };
        if let Some(b) = self.boxes.lock().ok().and_then(|m| m.get(&conn).cloned()) {
            if let Ok(mut q) = b.queue.lock() {
                q.push_back(bytes);
            }
            b.wake.set();
        }
    }

    fn apply(self: &Arc<Self>, conn: u64, effects: Vec<Effect>) -> bool {
        let mut drop_it = false;
        for e in effects {
            match e {
                Effect::Reply(m) => self.send(conn, &m),
                Effect::Redraw => (self.notify)(),
                Effect::Drop => drop_it = true,
                Effect::AskApproval {
                    conn,
                    id,
                    name,
                    exe,
                } => {
                    let shared = self.clone();
                    // A message box blocks, so it gets its own thread.
                    std::thread::spawn(move || {
                        let text = format!(
                            "{name} ({exe}) wants to add an item or a menu to the Lumen menu bar.\n\nAllow it?"
                        );
                        let yes = dialog::confirm("Lumen menu bar", &text);
                        let effects = {
                            let mut hub = shared.hub.lock().expect("hub lock");
                            if yes {
                                let fx = hub.approve(conn);
                                save_approvals(hub.approvals());
                                fx
                            } else {
                                hub.deny(conn);
                                Vec::new()
                            }
                        };
                        info!(%id, yes, "plugin approval answered");
                        shared.apply(conn, effects);
                    });
                }
            }
        }
        drop_it
    }
}

fn save_approvals(list: &[String]) {
    if let Ok(mut c) = lumen_core::Config::load_or_create() {
        c.menubar.approved_plugins = list.to_vec();
        if let Err(err) = c.save() {
            warn!(error = %err, "could not save the plugin approvals");
        }
    }
}

impl Host {
    pub fn start(approved: Vec<String>, notify: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let stop = match Wake::new() {
            Ok(w) => Arc::new(w),
            Err(err) => {
                warn!(error = %err, "plugins: could not create the stop event");
                return None;
            }
        };
        let shared = Arc::new(Shared {
            hub: Mutex::new(Hub::new(approved)),
            boxes: Mutex::new(HashMap::new()),
            notify: Box::new(notify),
        });
        let (s, st) = (shared.clone(), stop.clone());
        if let Err(err) = std::thread::Builder::new()
            .name("lumen-plugins".into())
            .spawn(move || accept_loop(s, st))
        {
            warn!(error = %err, "plugins: could not start the pipe thread");
            return None;
        }
        info!("plugin pipe open");
        Some(Self { shared, stop })
    }

    pub fn items(&self) -> Vec<Item> {
        self.shared
            .hub
            .lock()
            .map(|h| h.items())
            .unwrap_or_default()
    }

    /// Tell the plugin that owns `id` the item was clicked.
    pub fn click(&self, id: &str, button: &str) {
        if let Some(conn) = self.shared.hub.lock().ok().and_then(|h| h.conn_of(id)) {
            self.shared.send(
                conn,
                &FromHost::Click {
                    button: button.into(),
                },
            );
        }
    }

    pub fn menu_command(&self, id: &str, command: &str) {
        if let Some(conn) = self.shared.hub.lock().ok().and_then(|h| h.conn_of(id)) {
            self.shared.send(
                conn,
                &FromHost::MenuCommand {
                    command: command.into(),
                },
            );
        }
    }

    pub fn app_menu_command(&self, conn: u64, command: &str) {
        self.shared.send(
            conn,
            &FromHost::AppMenuCommand {
                command: command.into(),
            },
        );
    }

    /// The menu an approved plugin published for the program that owns the window in front.
    pub fn app_menu_for_front(&self) -> Option<(u64, Vec<MenuEntry>)> {
        let front = window_list::foreground()?;
        let pid = window_list::info(front)?.pid;
        self.shared.hub.lock().ok()?.app_menu_for_pid(pid)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.set();
    }
}

fn accept_loop(shared: Arc<Shared>, stop: Arc<Wake>) {
    let mut next_id = 1u64;
    loop {
        match pipe::accept(sdk::PIPE_NAME, &stop) {
            Ok(Some(conn)) => {
                let id = next_id;
                next_id += 1;
                let (s, st) = (shared.clone(), stop.clone());
                let _ = std::thread::Builder::new()
                    .name("lumen-plugin".into())
                    .spawn(move || serve(s, conn, id, st));
            }
            Ok(None) => return,
            Err(err) => {
                warn!(error = %err, "plugin pipe failed; plugins are off");
                return;
            }
        }
    }
}

fn serve(shared: Arc<Shared>, mut conn: pipe::Conn, id: u64, _stop: Arc<Wake>) {
    let pid = conn.client_pid();
    let exe = window_list::executable_of(pid).unwrap_or_default();
    let Ok(wake) = Wake::new() else { return };
    let outbox = Arc::new(Outbox {
        queue: Mutex::new(VecDeque::new()),
        wake,
    });
    shared
        .boxes
        .lock()
        .expect("boxes lock")
        .insert(id, outbox.clone());
    let fx = shared.hub.lock().expect("hub lock").connect(id, pid, &exe);
    let mut closing = shared.apply(id, fx);
    let mut decoder = Decoder::default();
    debug!(id, pid, "plugin connected");
    while !closing {
        // Flush what the bar wants to say before waiting again.
        loop {
            let next = outbox.queue.lock().ok().and_then(|mut q| q.pop_front());
            let Some(bytes) = next else { break };
            if conn.send(&bytes).is_err() {
                closing = true;
                break;
            }
        }
        if closing {
            break;
        }
        match conn.wait(&outbox.wake, 3_600_000) {
            Ok(Wait::Data(bytes)) => {
                for frame in decoder.push::<ToHost>(&bytes) {
                    match frame {
                        Frame::Message(msg) => {
                            let fx = shared.hub.lock().expect("hub lock").message(id, msg);
                            closing |= shared.apply(id, fx);
                        }
                        Frame::WrongSchema(v) => {
                            let m = FromHost::Refused {
                                reason: format!("this bar speaks schema {}, not {v}", sdk::SCHEMA),
                            };
                            if let Ok(b) = sdk::encode(&m) {
                                let _ = conn.send(&b);
                            }
                            closing = true;
                        }
                        Frame::Garbage(why) => {
                            debug!(%why, "plugin sent garbage");
                            closing = true;
                        }
                    }
                }
            }
            Ok(Wait::Woken | Wait::Timeout) => {}
            Ok(Wait::Closed) | Err(_) => closing = true,
        }
    }
    // Whatever was queued last (a Refused) still goes out.
    while let Some(bytes) = outbox.queue.lock().ok().and_then(|mut q| q.pop_front()) {
        let _ = conn.send(&bytes);
    }
    shared.boxes.lock().expect("boxes lock").remove(&id);
    let fx = shared.hub.lock().expect("hub lock").disconnect(id);
    shared.apply(id, fx);
    debug!(id, "plugin gone");
}
