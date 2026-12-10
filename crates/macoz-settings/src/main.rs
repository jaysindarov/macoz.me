//! `macoz-settings` — the settings app (`plan.md` Phase 6).
//!
//! A native window drawn like the rest of Macoz (software renderer, no web view): a sidebar of
//! pages, rows of controls over `config.toml`, a visible "Restore Windows defaults" button, and a
//! short first-run walkthrough (`--onboarding`). Every change is written to the config at once, so
//! the dock and the other surfaces that watch the file show it live.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod view;

use anyhow::Result;
use macoz_core::config::{Appearance, Config};
use macoz_core::i18n::{self, Lang};
use macoz_core::settings_model::{self, Kind, Page, Setting};
use macoz_core::settings_ui::{self as model, Action, Block};
use macoz_core::{keys, logging};
use macoz_winapi::layered::{self, LayeredWindow, SurfaceEvent};
use macoz_winapi::monitor;
use macoz_winapi::{access, dialog, dpi, look, pointer, tray};
use tracing::{info, warn};

pub const WINDOW_CLASS: &str = "MacozSettings";
// Timer id 1 belongs to the frame timer of `LayeredWindow`.
const TOAST_TIMER: usize = 2;

pub enum Mode {
    Settings,
    Onboarding(usize),
}

/// A text box being typed into.
pub struct Editing {
    pub field: usize,
    pub text: String,
}

pub struct App {
    pub window: LayeredWindow,
    pub fonts: macoz_core::text::Fonts,
    pub config: Config,
    pub lang: Lang,
    pub mode: Mode,
    pub page: Page,
    /// Index into the page's focus order.
    pub focus: usize,
    pub editing: Option<Editing>,
    pub scroll: f32,
    pub toast: Option<String>,
    pub scale: f32,
    pub pos: (i32, i32),
    pub palette: view::Palette,
    pub hits: Vec<view::Hit>,
    pub pixels: Vec<u8>,
    drag: Option<(i32, i32, (i32, i32), bool)>,
    /// What screen readers see (UI Automation); refreshed after every repaint.
    pub ui: macoz_winapi::uia::SharedTree,
}

impl App {
    fn new(onboarding: bool) -> Result<Self> {
        let mut config = Config::load_or_create()?;
        // The machine holds the folder icon state (another administrator may have changed it).
        let machine = macoz_winapi::folder_icons::is_on();
        if config.general.folder_icons_everywhere != machine {
            config.general.folder_icons_everywhere = machine;
            let _ = config.save();
        }
        let window = LayeredWindow::create_input(WINDOW_CLASS, "Macoz Settings")?;
        window.set_visible(false);
        let mon = monitor::primary()?;
        let scale = mon.scale();
        let (w, h) = view::window_size(scale, &mon);
        let pos = (
            mon.rect.left + (mon.rect.width() - w) / 2,
            mon.rect.top + (mon.rect.height() - h) / 2,
        );
        let lang = Lang::pick(&config.general.language, &look::locale_name());
        let mut app = Self {
            window,
            fonts: macoz_core::text::Fonts::load_system(),
            config,
            lang,
            mode: if onboarding {
                Mode::Onboarding(0)
            } else {
                Mode::Settings
            },
            page: Page::General,
            focus: 0,
            editing: None,
            scroll: 0.0,
            toast: None,
            scale,
            pos,
            palette: view::Palette::dark(),
            hits: Vec::new(),
            pixels: Vec::new(),
            drag: None,
            ui: Default::default(),
        };
        app.window.set_accessibility(app.ui.clone());
        app.refresh_palette();
        Ok(app)
    }

    pub fn t(&self, key: &'static str) -> &'static str {
        i18n::tr(self.lang, key)
    }

    fn refresh_palette(&mut self) {
        self.palette = if access::high_contrast() {
            view::Palette::high_contrast()
        } else {
            let dark = match self.config.general.appearance {
                Appearance::Light => false,
                Appearance::Dark => true,
                _ => look::system_is_dark(),
            };
            if dark {
                view::Palette::dark()
            } else {
                view::Palette::light()
            }
        };
    }

    pub fn blocks(&self) -> Vec<Block> {
        match self.mode {
            Mode::Settings => model::page_blocks(self.page),
            Mode::Onboarding(step) => model::onboarding_blocks(step),
        }
    }

    fn show(&mut self) {
        self.window.unhide();
        self.render();
        self.window.activate();
    }

    pub fn render(&mut self) {
        view::render(self);
    }

    fn toast(&mut self, text: String) {
        self.toast = Some(text);
        self.window.set_timer(TOAST_TIMER, 2500);
    }

    /// Write one setting to the file and apply what needs applying.
    fn change(&mut self, path: &str, value: Setting) {
        // Start from what is on disk: the dock saves its pins into the same file.
        let mut config = match Config::load_or_create() {
            Ok(c) => c,
            Err(err) => return self.toast(format!("{}: {err}", self.t("ui.invalid"))),
        };
        if let Err(err) = settings_model::set(&mut config, path, value) {
            self.toast(format!("{}: {err}", self.t("ui.invalid")));
            return;
        }
        if let Err(err) = config.save() {
            self.toast(format!("{}: {err}", self.t("ui.invalid")));
            return;
        }
        self.config = config;
        self.lang = Lang::pick(&self.config.general.language, &look::locale_name());
        if path.starts_with("general.") {
            if let Err(err) = look::sync(&self.config) {
                warn!(error = %err, "could not apply the Windows look");
                self.toast(format!("{err}"));
            }
            self.refresh_palette();
        }
        info!(path, "setting changed");
    }

    fn activate_field(&mut self, index: usize, sub: u8) {
        let fld = model::field(index);
        let current = settings_model::get(&self.config, fld.path);
        match fld.kind {
            Kind::Toggle if fld.path == FOLDER_ICONS => {
                let on = matches!(current, Setting::Bool(true));
                self.switch_folder_icons(!on);
            }
            Kind::Toggle => {
                let on = matches!(current, Setting::Bool(true));
                self.change(fld.path, Setting::Bool(!on));
            }
            Kind::Choice(options) => {
                let cur = match &current {
                    Setting::Text(t) => t.as_str(),
                    _ => "",
                };
                if let Some(next) = model::next_choice(options, cur, sub == 1) {
                    self.change(fld.path, Setting::Text(next.to_string()));
                }
            }
            Kind::Number { min, max, step } => {
                let v = if let Setting::Int(i) = current {
                    i
                } else {
                    min
                };
                self.change(
                    fld.path,
                    Setting::Int(model::step_number(v, step, min, max, sub != 1)),
                );
            }
            Kind::Text | Kind::OptionalDecimal => {
                let text = match current {
                    Setting::Text(t) => t,
                    _ => String::new(),
                };
                self.editing = Some(Editing { field: index, text });
            }
        }
    }

    fn commit_edit(&mut self) {
        if let Some(e) = self.editing.take() {
            let fld = model::field(e.field);
            self.change(fld.path, Setting::Text(e.text));
        }
    }

    fn run(&mut self, action: Action, sub: u8) {
        match action {
            Action::Go(page) => {
                self.commit_edit();
                self.page = page;
                self.focus = 0;
                self.scroll = 0.0;
            }
            Action::Field(i) => self.activate_field(i, sub),
            Action::ResetPage => {
                let mut config = Config::load_or_create().unwrap_or_else(|_| self.config.clone());
                settings_model::reset_page(&mut config, self.page);
                if config.save().is_ok() {
                    self.config = config;
                    let _ = look::sync(&self.config);
                    self.refresh_palette();
                }
            }
            Action::Restore => self.restore_windows(),
            Action::FullShell => self.toggle_full_shell(),
            Action::Close => self.close(),
            Action::Next => {
                if let Mode::Onboarding(s) = &mut self.mode {
                    *s = (*s + 1).min(model::ONBOARDING_STEPS - 1);
                    self.focus = 0;
                }
            }
            Action::Back => {
                if let Mode::Onboarding(s) = &mut self.mode {
                    *s = s.saturating_sub(1);
                    self.focus = 0;
                }
            }
            Action::Finish => self.close(),
            Action::OpenNotifications => {
                macoz_winapi::apps::shell_open_detached("ms-settings:notifications".to_string());
            }
        }
    }

    /// Machine-wide folder icons: Windows' administrator prompt first, then the setting, then
    /// an Explorer restart so they show. A declined prompt leaves everything as it was.
    fn switch_folder_icons(&mut self, on: bool) {
        use macoz_winapi::folder_icons::{self, Outcome};
        match folder_icons::request(on) {
            Ok(Outcome::Declined) => {
                let text = self.t("folders.declined").to_string();
                self.toast(text);
                return;
            }
            Ok(Outcome::AlreadySo) => {}
            Ok(Outcome::Changed) => {
                dialog::info(self.t("app.title"), self.t("folders.restart"));
                if let Err(err) = folder_icons::restart_explorer() {
                    warn!(error = %err, "could not restart File Explorer");
                    self.toast(format!("{err}"));
                }
            }
            Err(err) => {
                warn!(error = %format!("{err:#}"), "folder icons were not switched");
                dialog::error(self.t("app.title"), &format!("{err:#}"));
                return;
            }
        }
        self.change(FOLDER_ICONS, Setting::Bool(on));
    }

    /// Ask the watchdog program to switch Full Shell Mode: it shows its own warning before turning it on.
    fn toggle_full_shell(&mut self) {
        let Some(guard) = macoz_core::paths::sibling_exe("macoz-guard.exe") else {
            dialog::error(self.t("restore.title"), "macoz-guard.exe is missing.");
            return;
        };
        let flag = if macoz_winapi::shellreg::is_enabled() {
            "--disable"
        } else {
            "--enable"
        };
        let ran = std::process::Command::new(guard).arg(flag).status().ok();
        info!(?ran, flag, "full shell mode switched from settings");
    }

    fn restore_windows(&mut self) {
        if !dialog::confirm(self.t("restore.title"), self.t("restore.confirm")) {
            return;
        }
        // Switch Macoz's look off first, or the shell would put it straight back.
        if let Ok(mut c) = Config::load_or_create() {
            c.general.apply_to_windows = false;
            c.general.system_cursors = false;
            c.general.system_sounds = false;
            c.general.wallpaper = false;
            let _ = c.save();
            self.config = c;
        }
        if macoz_core::paths::sibling_exe("macoz-restore.exe").is_none() {
            dialog::error(self.t("restore.title"), "macoz-restore.exe is missing.");
            return;
        }
        let ran = macoz_core::paths::sibling_exe("macoz-restore.exe")
            .and_then(|p| std::process::Command::new(p).status().ok());
        // The restore tool may have put Windows' folder icon back.
        let machine = macoz_winapi::folder_icons::is_on();
        if self.config.general.folder_icons_everywhere != machine {
            self.config.general.folder_icons_everywhere = machine;
            let _ = self.config.save();
        }
        self.refresh_palette();
        info!(?ran, "restore run from settings");
    }

    fn close(&mut self) {
        if matches!(self.mode, Mode::Onboarding(_)) {
            if let Ok(mut c) = Config::load_or_create() {
                c.general.onboarded = true;
                let _ = c.save();
            }
        }
        self.window.set_visible(false);
        std::process::exit(0);
    }

    // ---- input ---------------------------------------------------------------------------

    fn key(&mut self, vk: u32, shift: bool) {
        if self.editing.is_some() {
            match vk {
                0x0D | 0x09 => self.commit_edit(),
                0x1B => self.editing = None,
                0x08 => {
                    if let Some(e) = self.editing.as_mut() {
                        e.text.pop();
                    }
                }
                _ => {}
            }
            return;
        }
        let blocks = self.blocks();
        let order = model::focus_order(&blocks);
        match vk {
            0x1B => self.close(),
            0x09 | 0x28 | 0x26 => {
                let back = (vk == 0x09 && shift) || vk == 0x26;
                self.focus = model::move_focus(
                    self.focus.min(order.len().saturating_sub(1)),
                    order.len(),
                    back,
                );
                self.scroll_to_focus(&blocks, &order);
            }
            0x21 | 0x22 => {
                if let Mode::Settings = self.mode {
                    let pages = Page::ALL;
                    let at = pages.iter().position(|p| *p == self.page).unwrap_or(0);
                    let next = if vk == 0x21 {
                        (at + pages.len() - 1) % pages.len()
                    } else {
                        (at + 1) % pages.len()
                    };
                    self.run(Action::Go(pages[next]), 0);
                }
            }
            0x20 | 0x0D | 0x25 | 0x27 => {
                let Some(&bi) = order.get(self.focus.min(order.len().saturating_sub(1))) else {
                    return;
                };
                match blocks[bi] {
                    Block::Field(i) => self.activate_field(i, if vk == 0x25 { 1 } else { 2 }),
                    Block::Button(a, _) if vk != 0x25 && vk != 0x27 => self.run(a, 0),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn scroll_to_focus(&mut self, blocks: &[Block], order: &[usize]) {
        let Some(&bi) = order.get(self.focus) else {
            return;
        };
        let (top, h) = view::block_top(self, blocks, bi);
        let view_h = view::content_height(self);
        if top < self.scroll {
            self.scroll = top;
        } else if top + h > self.scroll + view_h {
            self.scroll = top + h - view_h;
        }
    }

    fn pointer_down(&mut self, x: i32, y: i32) {
        let title_h = (view::TITLE_BAR * self.scale) as i32;
        let in_close = self
            .hits
            .iter()
            .any(|h| h.action == Action::Close && h.contains(x as f32, y as f32));
        if y < title_h && !in_close {
            if let Some(cursor) = pointer::cursor() {
                self.drag = Some((cursor.0, cursor.1, self.pos, false));
            }
        }
    }

    fn pointer_move(&mut self) {
        let Some((sx, sy, origin, moved)) = self.drag else {
            return;
        };
        let Some((cx, cy)) = pointer::cursor() else {
            return;
        };
        let (dx, dy) = (cx - sx, cy - sy);
        if !moved && dx.abs() + dy.abs() < 4 {
            return;
        }
        self.pos = (origin.0 + dx, origin.1 + dy);
        self.drag = Some((sx, sy, origin, true));
        self.render();
    }

    fn click(&mut self, x: i32, y: i32) {
        if matches!(self.drag, Some((_, _, _, true))) {
            self.drag = None;
            return;
        }
        self.drag = None;
        let (fx, fy) = (x as f32, y as f32);
        // A click anywhere finishes a text edit first.
        let was_editing = self.editing.is_some();
        let hit = self.hits.iter().rev().find(|h| h.contains(fx, fy)).copied();
        if was_editing {
            self.commit_edit();
        }
        if let Some(h) = hit {
            // Keep keyboard focus where the user clicked.
            let blocks = self.blocks();
            let order = model::focus_order(&blocks);
            if let Some(bi) = h.block {
                if let Some(p) = order.iter().position(|&o| o == bi) {
                    self.focus = p;
                }
            }
            self.run(h.action, h.sub);
        }
    }

    fn wheel(&mut self, delta: i32) {
        let max = view::max_scroll(self);
        self.scroll = (self.scroll - delta as f32 / 120.0 * 48.0).clamp(0.0, max);
    }
}

/// The machine-wide folder icon setting, handled by [`App::switch_folder_icons`].
const FOLDER_ICONS: &str = "general.folder_icons_everywhere";

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("settings")?;
    // The elevated half of the folder icon switch: do it and exit.
    if let Some(code) = macoz_winapi::folder_icons::run_elevated_from_args() {
        std::process::exit(code);
    }
    let onboarding = std::env::args().any(|a| a == "--onboarding");
    // `--crash-test`: panic on purpose, to see the scrubbed report it leaves in the crashes folder.
    if std::env::args().any(|a| a == "--crash-test") {
        panic!(
            r#"test panic while opening C:\Users\someone\Documents\secret plan.docx in chrome.exe, title: "Bank statement""#
        );
    }
    // `--sync`: apply the Windows look the config asks for, then exit (for scripts and tests).
    if std::env::args().any(|a| a == "--sync") {
        return look::sync(&Config::load_or_create()?);
    }
    // One settings window at a time: a second launch just ends.
    if macoz_winapi::wm::find_by_class(WINDOW_CLASS).is_some() {
        info!("settings are already open");
        return Ok(());
    }
    let mut app = App::new(onboarding)?;
    app.show();
    info!(onboarding, "settings open");

    while tray::pump_one() {
        let mut dirty = false;
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::Key { vk, shift, .. } => {
                    app.key(vk, shift);
                    dirty = true;
                }
                SurfaceEvent::Char(c) => {
                    if let Some(e) = app.editing.as_mut() {
                        if e.text.chars().count() < 200 {
                            e.text.push(c);
                            dirty = true;
                        }
                    }
                }
                SurfaceEvent::PointerDown { x, y } => app.pointer_down(x, y),
                SurfaceEvent::PointerMove { .. } => app.pointer_move(),
                SurfaceEvent::CaptureLost => app.drag = None,
                SurfaceEvent::Click { x, y, .. } => {
                    app.click(x, y);
                    dirty = true;
                }
                SurfaceEvent::Wheel { delta, .. } => {
                    app.wheel(delta);
                    dirty = true;
                }
                SurfaceEvent::Timer(TOAST_TIMER) => {
                    app.window.kill_timer(TOAST_TIMER);
                    app.toast = None;
                    dirty = true;
                }
                SurfaceEvent::CloseRequested => app.close(),
                _ => {}
            }
        }
        if dirty {
            app.render();
        }
    }
    let _ = keys::MOD_ALT;
    Ok(())
}
