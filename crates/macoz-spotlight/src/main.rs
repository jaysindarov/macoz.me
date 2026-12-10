//! `macoz-spotlight` — search (and, later, the apps grid). **Phase 4** (`plan.md`).
//!
//! One process, one input window. The hotkey (or the bar's magnifier) opens it centred near the
//! top of the screen and gives it the keyboard; losing the foreground closes it. Searching is
//! synchronous for everything held in memory (apps, settings, calculator, clipboard history),
//! so the first keystroke paints a result immediately; files come from Windows Search on a
//! worker thread and are merged in when they arrive.

#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

mod launchpad;
mod pad;
mod pad_view;
mod preview;
mod view;

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use anyhow::Result;
use macoz_core::config::Config;
use macoz_core::ipc::{SPOTLIGHT_OPEN_APPS, SPOTLIGHT_OPEN_SEARCH, SPOTLIGHT_WINDOW_CLASS};
use macoz_core::launchpad::InstalledApp;
use macoz_core::search::{
    files_sql, merge_files, search, Action, AppItem, ClipItem, FileHit, Frecency, Kind,
    SearchResult, Sources,
};
use macoz_core::text::Fonts;
use macoz_core::{keys, logging};
use macoz_winapi::apps::{self, ComApartment};
use macoz_winapi::layered::{self, Button, LayeredWindow, SurfaceEvent};
use macoz_winapi::monitor::{self, Monitor};
use macoz_winapi::search_index::{service_running, IndexQuery};
use macoz_winapi::{clipboard, dpi, tray};
use tiny_skia::Pixmap;
use tracing::{debug, info, warn};

const HOTKEY_ID: i32 = 0x5350; // 'SP'
/// Posted by the app-loading thread so the loop wakes and picks up the result.
const APPS_READY: u32 = 14;
/// Posted by the file-search thread when hits are ready.
const FILES_READY: u32 = 15;
/// Posted when an uninstall finished.
const UNINSTALL_DONE: u32 = 17;
const PAD_HOTKEY_ID: i32 = 0x4C50; // 'LP'
/// Drives toasts and the edge-dwell page turn while Launchpad is open.
const PAD_TIMER: usize = 3;
/// Posted by the preview thread.
const PREVIEW_READY: u32 = 16;
/// How many file rows to ask Windows Search for.
const FILE_LIMIT: usize = 24;
/// Wait this long after the last keystroke before asking Windows Search.
const FILE_DEBOUNCE: Duration = Duration::from_millis(90);
/// Checks that the window really got the keyboard shortly after opening.
const FOCUS_TIMER: usize = 2;
/// Window messages and keys.
const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_TAB: u32 = 0x09;
const VK_V: u32 = 0x56;
const VK_A: u32 = 0x41;
const CLIPBOARD_KEEP: usize = 30;
/// Longest text kept in the clipboard history, in characters.
const CLIPBOARD_MAX_CHARS: usize = 20_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Search,
    Launchpad,
}

pub enum Msg {
    Apps(Vec<AppItem>, Vec<InstalledApp>),
    Uninstalled {
        name: String,
        result: Result<(), String>,
    },
    Preview(view::Preview),
    Files {
        query: String,
        hits: Vec<FileHit>,
        index_ok: bool,
    },
}

struct Spotlight {
    window: LayeredWindow,
    monitor: Monitor,
    /// The window is on screen (so a new backdrop picture must hide it first).
    backdrop_shown: bool,
    scale: f32,
    fonts: Fonts,
    open: bool,
    query: String,
    results: Vec<SearchResult>,
    selected: usize,
    sources: Sources,
    frecency: Frecency,
    icons: HashMap<String, Pixmap>,
    icon_service: Option<macoz_winapi::icons::IconService>,
    config: Config,
    rx: Receiver<Msg>,
    pixels: Vec<u8>,
    opened_at: Instant,
    apps_loaded: Option<Instant>,
    loading_apps: bool,
    tx: Sender<Msg>,
    files_tx: Sender<String>,
    files: Vec<FileHit>,
    files_query: String,
    index_ok: bool,
    /// The user moved the highlight; late results then must not take it away.
    moved: bool,
    preview_tx: Sender<preview::Job>,
    preview: Option<view::Preview>,
    /// The path a preview was last requested for, so arrowing over one row asks once.
    preview_asked: String,
    mode: Mode,
    pad: Option<pad::Pad>,
    pad_icons: HashMap<String, Pixmap>,
    installed: Vec<InstalledApp>,
    /// Testing aid: `MACOZ_NO_AUTOCLOSE` keeps the window open when focus moves away, so scripted
    /// input from another process does not close it.
    keep_open: bool,
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub fn frecency_file() -> Option<std::path::PathBuf> {
    macoz_core::paths::data_dir()
        .ok()
        .map(|d| d.join("frecency.json"))
}

impl Spotlight {
    fn new(window: LayeredWindow, config: Config) -> Result<Self> {
        let (tx, rx) = channel();
        let (files_tx, files_rx) = channel();
        spawn_file_search(files_rx, tx.clone());
        let (preview_tx, preview_rx) = channel();
        preview::spawn(preview_rx, tx.clone(), || {
            layered::post_to_surface(SPOTLIGHT_WINDOW_CLASS, PREVIEW_READY);
        });
        let monitor = monitor::choose(false)?;
        let frecency = if config.spotlight.learn_from_usage {
            frecency_file()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|t| Frecency::parse(&t))
                .unwrap_or_default()
        } else {
            Frecency::default()
        };
        let sources = Sources {
            web_template: config.spotlight.web_search_url.clone(),
            ..Sources::default()
        };
        Ok(Self {
            window,
            scale: monitor.scale(),
            monitor,
            backdrop_shown: false,
            fonts: Fonts::load_system(),
            open: false,
            query: String::new(),
            results: Vec::new(),
            selected: 0,
            sources,
            frecency,
            icons: HashMap::new(),
            icon_service: macoz_winapi::icons::IconService::open().ok(),
            config,
            rx,
            pixels: Vec::new(),
            opened_at: Instant::now(),
            apps_loaded: None,
            loading_apps: false,
            tx,
            files_tx,
            files: Vec::new(),
            files_query: String::new(),
            index_ok: true,
            moved: false,
            preview_tx,
            preview: None,
            preview_asked: String::new(),
            mode: Mode::Search,
            pad: None,
            pad_icons: HashMap::new(),
            installed: Vec::new(),
            keep_open: std::env::var_os("MACOZ_NO_AUTOCLOSE").is_some(),
        })
    }

    /// Read the installed apps on a worker thread.
    pub fn load_apps(&mut self) {
        if self.loading_apps {
            return;
        }
        self.loading_apps = true;
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("macoz-apps".into())
            .spawn(move || {
                let started = Instant::now();
                let _com = ComApartment::enter();
                let list = apps::list().unwrap_or_default();
                let items: Vec<AppItem> = list
                    .iter()
                    .map(|a| AppItem {
                        aumid: a.aumid.clone(),
                        name: a.display_name.clone(),
                    })
                    .collect();
                let installed: Vec<InstalledApp> = list
                    .into_iter()
                    .map(|a| InstalledApp {
                        aumid: a.aumid,
                        name: a.display_name,
                        path: a.target_path,
                    })
                    .collect();
                info!(ms = started.elapsed().as_millis() as u64, "enumerated apps");
                let _ = tx.send(Msg::Apps(items, installed));
                // Wake the message loop; it is asleep until a window message arrives.
                layered::post_to_surface(SPOTLIGHT_WINDOW_CLASS, APPS_READY);
            });
        if spawned.is_err() {
            self.loading_apps = false;
        }
    }

    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Apps(items, installed) => {
                    info!(apps = items.len(), "app list loaded");
                    self.sources.apps = items;
                    self.installed = installed;
                    self.apps_loaded = Some(Instant::now());
                    self.loading_apps = false;
                    if self.mode == Mode::Launchpad {
                        if let Some(pad) = &mut self.pad {
                            pad.set_apps(self.installed.clone());
                        }
                    } else if self.open {
                        self.refresh(true);
                    }
                    if self.open {
                        self.render();
                    }
                }
                Msg::Uninstalled { name, result } => {
                    self.uninstall_finished(&name, result);
                }
                Msg::Preview(p) => {
                    self.preview = Some(p);
                    if self.open {
                        self.render();
                    }
                }
                Msg::Files {
                    query,
                    hits,
                    index_ok,
                } => {
                    self.index_ok = index_ok;
                    if self.open && query == self.query {
                        self.files = hits;
                        self.files_query = query;
                        self.refresh(true);
                        self.render();
                    }
                }
            }
        }
    }

    fn toggle(&mut self) {
        if self.open && self.mode == Mode::Search {
            self.close();
        } else {
            self.show();
        }
    }

    /// Picture the screen behind Spotlight and Launchpad for their frosted glass. Taken while
    /// the window is hidden (hiding it first when switching between the two).
    pub fn take_backdrop(&mut self) {
        if self.backdrop_shown {
            self.window.set_visible(false);
            std::thread::sleep(Duration::from_millis(40));
        }
        let r = self.monitor.rect;
        let pic = macoz_winapi::capture::screen(
            r,
            (r.width() / 4).max(1) as u32,
            (r.height() / 4).max(1) as u32,
        );
        macoz_ui::glass::set_backdrop(pic.and_then(|p| {
            macoz_ui::glass::Backdrop::from_capture(
                &p.rgba,
                p.width,
                p.height,
                r.left,
                r.top,
                r.width(),
            )
        }));
        self.backdrop_shown = true;
    }

    fn show(&mut self) {
        info!("opening");
        self.mode = Mode::Search;
        self.pad = None;
        self.window.kill_timer(PAD_TIMER);
        self.monitor = monitor::choose(true).unwrap_or(self.monitor);
        self.scale = self.monitor.scale();
        self.query.clear();
        self.results.clear();
        self.files.clear();
        self.files_query.clear();
        self.selected = 0;
        self.open = true;
        self.opened_at = Instant::now();
        // A stale list is refreshed in the background; the old one is used meanwhile.
        if self
            .apps_loaded
            .map_or(true, |t| t.elapsed() > Duration::from_secs(10 * 60))
        {
            self.load_apps();
        }
        self.take_backdrop();
        self.window.unhide();
        self.render();
        self.window.activate();
        self.window.set_timer(FOCUS_TIMER, 200);
        info!(
            ms = self.opened_at.elapsed().as_micros() as u64 / 1000,
            "open took"
        );
    }

    fn close(&mut self) {
        if !self.open {
            return;
        }
        info!("closing");
        self.open = false;
        self.backdrop_shown = false;
        self.pad = None;
        self.window.kill_timer(PAD_TIMER);
        self.window.kill_timer(FOCUS_TIMER);
        self.window.set_visible(false);
        self.query.clear();
        self.results.clear();
        self.preview = None;
        self.preview_asked.clear();
    }

    /// The query changed: search what is in memory now, and ask Windows Search for files.
    fn update_results(&mut self) {
        if files_sql(&self.query, FILE_LIMIT).is_some() {
            let _ = self.files_tx.send(self.query.clone());
        } else {
            self.files.clear();
        }
        self.moved = false;
        self.refresh(false);
    }

    /// Rebuild the list from the in-memory sources plus the latest file hits. `keep` keeps the
    /// highlighted row on the same result (late file hits must not steal the selection).
    fn refresh(&mut self, keep: bool) {
        let previous = (keep && self.moved)
            .then(|| self.results.get(self.selected).map(|r| r.id.clone()))
            .flatten();
        let now = now_unix();
        let mut results = search(&self.query, &self.sources, &self.frecency, now);
        if self.files_query == self.query && !self.files.is_empty() {
            results = merge_files(results, &self.query, &self.files, &self.frecency, now);
        } else if !self.index_ok && files_sql(&self.query, 1).is_some() {
            results.insert(
                results.len().saturating_sub(1),
                SearchResult {
                    id: "notice:indexing".into(),
                    title: "File search is off".into(),
                    subtitle: "Windows Search is not running. Enter opens Indexing Options.".into(),
                    kind: Kind::Setting,
                    action: Action::Run("control.exe srchadmin.dll".into()),
                    score: 0,
                },
            );
            results.truncate(macoz_core::search::MAX_RESULTS);
        }
        self.selected = previous
            .and_then(|id| results.iter().position(|r| r.id == id))
            .unwrap_or(0);
        self.results = results;
        self.load_icons();
        self.request_preview();
    }

    fn wide(&self) -> bool {
        self.results
            .iter()
            .any(|r| matches!(r.kind, Kind::File | Kind::Folder))
    }

    /// Ask for the preview of the highlighted file (once per path).
    fn request_preview(&mut self) {
        let Some(r) = self.results.get(self.selected) else {
            return;
        };
        let is_folder = r.kind == Kind::Folder;
        let (true, Action::OpenPath(path)) =
            (matches!(r.kind, Kind::File | Kind::Folder), &r.action)
        else {
            return;
        };
        if *path == self.preview_asked {
            return;
        }
        self.preview_asked = path.clone();
        let px = (256.0 * self.scale).round() as u32;
        let _ = self.preview_tx.send(preview::Job {
            path: path.clone(),
            is_folder,
            px,
        });
    }

    /// Fetch the shell icons for the rows on screen (from the disk cache after the first time).
    fn load_icons(&mut self) {
        let size = (view::ICON * self.scale).round() as u32;
        let Some(service) = self.icon_service.as_mut() else {
            return;
        };
        for r in &self.results {
            let Some(key) = view::icon_key(r) else {
                continue;
            };
            if self.icons.contains_key(&key) {
                continue;
            }
            let icon = match &r.action {
                Action::Launch(aumid) => service.app(aumid, size, true),
                Action::OpenPath(path) => service.file(path, size, true),
                _ => continue,
            };
            if let Some(pm) = icon.ok().and_then(|i| to_pixmap(&i)) {
                self.icons.insert(key, pm);
            }
        }
        // Keep memory bounded: icons for results no longer shown are not needed for long.
        if self.icons.len() > 200 {
            self.icons.clear();
        }
    }

    fn render(&mut self) {
        if !self.open {
            return;
        }
        if self.mode == Mode::Launchpad {
            self.render_pad();
            return;
        }
        let s = self.scale;
        let rows = self.results.len();
        let hint = self.query.is_empty();
        let wide = self.wide();
        let w = ((view::body_width(wide) + 2.0 * view::SHADOW) * s).ceil() as u32;
        let h = ((view::body_height(rows, hint, wide) + 2.0 * view::SHADOW) * s).ceil() as u32;
        let selected_path = self
            .results
            .get(self.selected)
            .and_then(|r| match &r.action {
                Action::OpenPath(p) => Some(p.as_str()),
                _ => None,
            });
        let Some(mut pm) = Pixmap::new(w, h) else {
            return;
        };
        // Centred horizontally, a fifth of the way down.
        let r = self.monitor.rect;
        let mw = (r.right - r.left) as f32;
        let mh = (r.bottom - r.top) as f32;
        let x = r.left + ((mw - w as f32) / 2.0) as i32;
        let y = r.top + (mh * 0.2 - view::SHADOW * s) as i32;
        macoz_ui::glass::set_surface_origin(x, y);
        let status = if self.sources.apps.is_empty() {
            "Reading your apps\u{2026}"
        } else {
            ""
        };
        let model = view::Model {
            query: &self.query,
            results: &self.results,
            selected: self.selected,
            status,
            icons: &self.icons,
            wide,
            preview: self
                .preview
                .as_ref()
                .filter(|p| Some(p.path.as_str()) == selected_path),
        };
        view::draw(&mut pm, &mut self.fonts, &model, s);
        self.pixels.clear();
        self.pixels.extend_from_slice(pm.data());
        for px in self.pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        if let Err(err) = self.window.present(x, y, w as i32, h as i32, &self.pixels) {
            warn!(error = %err, "could not present Spotlight");
        }
    }

    fn type_char(&mut self, c: char) {
        if self.query.chars().count() < 200 {
            let t = Instant::now();
            self.query.push(c);
            self.update_results();
            self.render();
            info!(
                us = t.elapsed().as_micros() as u64,
                results = self.results.len(),
                "keystroke painted"
            );
        }
    }

    fn key(&mut self, vk: u32, ctrl: bool, shift: bool, alt: bool) {
        match vk {
            VK_ESCAPE => {
                if self.query.is_empty() {
                    self.close();
                } else {
                    self.query.clear();
                    self.update_results();
                    self.render();
                }
            }
            VK_BACK => {
                if ctrl {
                    // Delete back to the previous word.
                    while self.query.ends_with(' ') {
                        self.query.pop();
                    }
                    while self.query.chars().last().is_some_and(|c| c != ' ') {
                        self.query.pop();
                    }
                } else {
                    self.query.pop();
                }
                self.update_results();
                self.render();
            }
            VK_DOWN | VK_TAB if !shift => self.move_selection(1),
            VK_UP | VK_TAB => self.move_selection(-1),
            VK_RETURN => self.run_selected(ctrl, shift),
            VK_V if ctrl => {
                if let Some(text) = clipboard::read_text() {
                    let one_line: String = text
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(200)
                        .collect();
                    self.query.push_str(one_line.trim());
                    self.update_results();
                    self.render();
                }
            }
            VK_A if ctrl => {
                self.query.clear();
                self.update_results();
                self.render();
            }
            // Ctrl+1..9 (or Alt+1..9) runs that row.
            0x31..=0x39 if ctrl || alt => {
                let i = (vk - 0x31) as usize;
                if i < self.results.len() {
                    self.selected = i;
                    self.run_selected(false, false);
                }
            }
            _ => {}
        }
    }

    fn move_selection(&mut self, delta: i32) {
        let n = self.results.len() as i32;
        if n == 0 {
            return;
        }
        self.selected = (self.selected as i32 + delta).rem_euclid(n) as usize;
        self.moved = true;
        self.request_preview();
        self.render();
    }

    /// Enter: do the result's action. Ctrl+Enter reveals a file in Explorer; Shift+Enter copies
    /// its path.
    fn run_selected(&mut self, ctrl: bool, shift: bool) {
        let Some(result) = self.results.get(self.selected).cloned() else {
            return;
        };
        info!(kind = ?result.kind, "running a result");
        if self.config.spotlight.learn_from_usage
            && !matches!(result.kind, Kind::Calc | Kind::Convert | Kind::Web)
        {
            self.frecency.record(&result.id, now_unix());
            self.save_frecency();
        }
        match (&result.action, ctrl, shift) {
            (Action::OpenPath(path), true, _) => {
                // Select the file in its folder.
                reveal_in_explorer(path);
            }
            (Action::OpenPath(path), _, true) => {
                clipboard::write_text(path);
            }
            (Action::Launch(aumid), ..) => apps::launch_detached(aumid),
            (Action::OpenPath(target) | Action::OpenUri(target), ..) => {
                apps::shell_open_detached(target.clone());
            }
            (Action::Copy(text), ..) => {
                clipboard::write_text(text);
            }
            (Action::Run(cmd), ..) => run_command(cmd),
            (Action::Notice(_), ..) => return,
        }
        self.close();
    }

    pub fn save_frecency(&self) {
        let Some(path) = frecency_file() else { return };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, self.frecency.to_json())
            .and_then(|_| std::fs::rename(&tmp, &path))
            .is_err()
        {
            debug!("could not save the usage history");
        }
    }

    fn click(&mut self, x: i32, y: i32) {
        let (bx, by) = (
            x as f32 / self.scale - view::SHADOW,
            y as f32 / self.scale - view::SHADOW,
        );
        if bx < 0.0 || bx >= view::WIDTH {
            return;
        }
        if let Some(i) = view::row_at(by, self.results.len()) {
            self.selected = i;
            self.run_selected(false, false);
        }
    }

    fn clipboard_changed(&mut self) {
        if !self.config.spotlight.clipboard_history {
            return;
        }
        let Some(text) = clipboard::read_text() else {
            return;
        };
        if text.chars().count() > CLIPBOARD_MAX_CHARS {
            return;
        }
        if self
            .sources
            .clipboard
            .first()
            .is_some_and(|c| c.text == text)
        {
            return;
        }
        self.sources.clipboard.retain(|c| c.text != text);
        self.sources.clipboard.insert(
            0,
            ClipItem {
                text,
                time: now_unix(),
            },
        );
        self.sources.clipboard.truncate(CLIPBOARD_KEEP);
    }
}

/// Straight-alpha RGBA to the premultiplied pixmap tiny-skia wants.
pub fn to_pixmap(icon: &macoz_core::CachedIcon) -> Option<Pixmap> {
    let mut pm = Pixmap::new(icon.width, icon.height)?;
    for (dst, src) in pm
        .data_mut()
        .chunks_exact_mut(4)
        .zip(icon.rgba.chunks_exact(4))
    {
        let a = u32::from(src[3]);
        dst[0] = (u32::from(src[0]) * a / 255) as u8;
        dst[1] = (u32::from(src[1]) * a / 255) as u8;
        dst[2] = (u32::from(src[2]) * a / 255) as u8;
        dst[3] = src[3];
    }
    Some(pm)
}

/// The thread that talks to Windows Search. It keeps one session open, waits out typing bursts,
/// and only ever answers for the newest query.
fn spawn_file_search(rx: Receiver<String>, tx: Sender<Msg>) {
    let spawned = std::thread::Builder::new()
        .name("macoz-files".into())
        .spawn(move || {
            let Ok(_com) = ComApartment::enter() else {
                return;
            };
            let mut index: Option<IndexQuery> = None;
            let mut last_try: Option<Instant> = None;
            while let Ok(mut query) = rx.recv() {
                // Typing bursts: keep only the newest.
                while let Ok(newer) = rx.recv_timeout(FILE_DEBOUNCE) {
                    query = newer;
                }
                if index.is_none()
                    && last_try.map_or(true, |t| t.elapsed() > Duration::from_secs(5))
                {
                    last_try = Some(Instant::now());
                    match IndexQuery::open() {
                        Ok(i) => index = Some(i),
                        Err(err) => warn!(error = %err, "Windows Search is not available"),
                    }
                }
                let started = Instant::now();
                let (hits, ok) = match (&index, files_sql(&query, FILE_LIMIT)) {
                    (Some(i), Some(sql)) => match i.run(&sql, FILE_LIMIT) {
                        Ok(rows) => (
                            rows.into_iter()
                                .map(|(path, kind)| FileHit {
                                    is_folder: kind.eq_ignore_ascii_case("directory"),
                                    path,
                                })
                                .collect(),
                            true,
                        ),
                        Err(err) => {
                            warn!(error = %err, "file search failed");
                            index = None;
                            (Vec::new(), false)
                        }
                    },
                    (None, _) => (Vec::new(), service_running()),
                    (_, None) => (Vec::new(), true),
                };
                info!(
                    ms = started.elapsed().as_millis() as u64,
                    hits = hits.len(),
                    "file search"
                );
                let _ = tx.send(Msg::Files {
                    query,
                    hits,
                    index_ok: ok,
                });
                layered::post_to_surface(SPOTLIGHT_WINDOW_CLASS, FILES_READY);
            }
        });
    if let Err(err) = spawned {
        warn!(error = %err, "could not start the file search thread");
    }
}

fn reveal_in_explorer(path: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let explorer = std::path::Path::new(&windir).join("explorer.exe");
    let _ = std::process::Command::new(explorer)
        .raw_arg(format!("/select,\"{path}\""))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// `> command`: run it the way the Run box does, in its own window if it is a console program.
fn run_command(cmd: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let cmd_exe = std::path::Path::new(&windir)
        .join("System32")
        .join("cmd.exe");
    if let Err(err) = std::process::Command::new(cmd_exe)
        .raw_arg(format!("/c start \"\" {cmd}"))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        warn!(error = %err, "could not run the command");
    }
}

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("spotlight")?;
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "PANIC in macoz-spotlight");
        default_hook(info);
    }));
    let _com = ComApartment::enter()?;
    let config = Config::load_or_create()?;
    let window = LayeredWindow::create_input(SPOTLIGHT_WINDOW_CLASS, "Macoz Search")?;
    window.set_visible(false);
    match keys::parse_hotkey(&config.spotlight.hotkey) {
        Some((mods, vk)) => {
            if let Err(err) = window.register_hotkey(HOTKEY_ID, mods, vk) {
                warn!(error = %err, hotkey = %config.spotlight.hotkey, "the search hotkey is not available; the menu bar magnifier still opens search");
            } else {
                info!(hotkey = %config.spotlight.hotkey, "search hotkey registered");
            }
        }
        None => {
            warn!(hotkey = %config.spotlight.hotkey, "not a valid hotkey; use something like ctrl+space")
        }
    }
    match keys::parse_hotkey(&config.spotlight.launchpad_hotkey) {
        Some((mods, vk)) => {
            if let Err(err) = window.register_hotkey(PAD_HOTKEY_ID, mods, vk) {
                warn!(error = %err, hotkey = %config.spotlight.launchpad_hotkey, "the Launchpad hotkey is not available");
            }
        }
        None if config.spotlight.launchpad_hotkey.is_empty() => {}
        None => warn!(hotkey = %config.spotlight.launchpad_hotkey, "not a valid hotkey"),
    }
    if config.spotlight.clipboard_history && !window.watch_clipboard() {
        warn!("could not watch the clipboard");
    }
    let mut spot = Spotlight::new(window, config)?;
    spot.load_apps();
    info!("search ready");

    let started = Instant::now();
    'run: while tray::pump_one() {
        spot.drain();
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::Hotkey(HOTKEY_ID) => spot.toggle(),
                SurfaceEvent::Hotkey(PAD_HOTKEY_ID) => spot.toggle_pad(),
                SurfaceEvent::AppMessage(code) if code == SPOTLIGHT_OPEN_SEARCH => spot.toggle(),
                SurfaceEvent::AppMessage(code) if code == SPOTLIGHT_OPEN_APPS => spot.toggle_pad(),
                e if spot.open && spot.mode == Mode::Launchpad && spot.pad_event(e) => {}
                SurfaceEvent::Char(c) if spot.open => spot.type_char(c),
                SurfaceEvent::Key {
                    vk,
                    ctrl,
                    shift,
                    alt,
                } if spot.open => spot.key(vk, ctrl, shift, alt),
                SurfaceEvent::Click {
                    x,
                    y,
                    button: Button::Left,
                } if spot.open => spot.click(x, y),
                SurfaceEvent::Deactivated => {
                    // Ignore the deactivation that comes with showing the window.
                    if spot.open
                        && !spot.keep_open
                        && spot.opened_at.elapsed() > Duration::from_millis(250)
                    {
                        spot.close();
                    }
                }
                SurfaceEvent::Timer(FOCUS_TIMER) => {
                    spot.window.kill_timer(FOCUS_TIMER);
                    if spot.open && !spot.window.is_foreground() {
                        warn!("Windows did not give search the keyboard; closing");
                        spot.close();
                    }
                }
                SurfaceEvent::ClipboardChanged => spot.clipboard_changed(),
                SurfaceEvent::DpiChanged(_) | SurfaceEvent::DisplayChanged => spot.close(),
                SurfaceEvent::CloseRequested => {
                    info!(uptime_s = started.elapsed().as_secs(), "close requested");
                    break 'run;
                }
                _ => {}
            }
        }
    }
    info!("search exited cleanly");
    Ok(())
}
