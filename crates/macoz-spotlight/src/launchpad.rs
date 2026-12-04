//! Launchpad inside the Spotlight process: opening the full-screen grid, feeding it events, and
//! carrying out what it asks for (launch, save, uninstall).

use std::time::Duration;

use macoz_core::launchpad::{Arrangement, InstalledApp};
use macoz_winapi::layered::{Button, SurfaceEvent};
use macoz_winapi::{apps, monitor, uninstall};
use tiny_skia::Pixmap;
use tracing::{info, warn};

use crate::pad::{Out, Pad};
use crate::pad_view;
use crate::{
    frecency_file, now_unix, Mode, Msg, Spotlight, FOCUS_TIMER, PAD_TIMER, UNINSTALL_DONE,
};

const ICON_LOGICAL: f32 = 80.0;

fn arrangement_file() -> Option<std::path::PathBuf> {
    frecency_file().map(|p| p.with_file_name("launchpad.json"))
}

impl Spotlight {
    pub fn toggle_pad(&mut self) {
        if self.open && self.mode == Mode::Launchpad {
            self.close();
        } else {
            self.show_pad();
        }
    }

    fn show_pad(&mut self) {
        info!("opening Launchpad");
        let started = std::time::Instant::now();
        self.monitor = monitor::choose(true).unwrap_or(self.monitor);
        self.scale = self.monitor.scale();
        self.mode = Mode::Launchpad;
        self.query.clear();
        self.results.clear();
        let arr = arrangement_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Arrangement::parse(&t))
            .unwrap_or_default();
        let r = self.monitor.rect;
        let (w, h) = (
            (r.right - r.left) as f32 / self.scale,
            (r.bottom - r.top) as f32 / self.scale,
        );
        self.pad = Some(Pad::new(self.installed.clone(), arr, w, h));
        self.open = true;
        self.opened_at = std::time::Instant::now();
        if self
            .apps_loaded
            .map_or(true, |t| t.elapsed() > Duration::from_secs(10 * 60))
        {
            self.load_apps();
        }
        self.window.unhide();
        self.render_pad();
        self.window.activate();
        // The first render is slower than Spotlight's; the guard against the deactivation that
        // comes with showing the window must start now, not when the open began.
        self.opened_at = std::time::Instant::now();
        self.window.set_timer(FOCUS_TIMER, 200);
        self.window.set_timer(PAD_TIMER, 150);
        info!(
            ms = started.elapsed().as_millis() as u64,
            "Launchpad open took"
        );
    }

    pub fn render_pad(&mut self) {
        let s = self.scale;
        let r = self.monitor.rect;
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        // Icons for what is on screen.
        self.load_pad_icons();
        let Some(pad) = self.pad.as_mut() else { return };
        let Some(mut pm) = Pixmap::new(w, h) else {
            return;
        };
        pad_view::draw(&mut pm, &mut self.fonts, pad, &self.pad_icons, s);
        self.pixels.clear();
        self.pixels.extend_from_slice(pm.data());
        for px in self.pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        if let Err(err) = self
            .window
            .present(r.left, r.top, w as i32, h as i32, &self.pixels)
        {
            warn!(error = %err, "could not present Launchpad");
        }
    }

    fn load_pad_icons(&mut self) {
        let Some(pad) = self.pad.as_ref() else { return };
        let Some(service) = self.icon_service.as_mut() else {
            return;
        };
        let size = (ICON_LOGICAL * self.scale).round() as u32;
        for aumid in pad.visible_aumids() {
            let key = pad_view::icon_key(&aumid);
            if self.pad_icons.contains_key(&key) {
                continue;
            }
            if let Some(pm) = service
                .app(&aumid, size, true)
                .ok()
                .and_then(|i| crate::to_pixmap(&i))
            {
                self.pad_icons.insert(key, pm);
            }
        }
    }

    /// Route one event to the grid. Returns whether it was consumed.
    pub fn pad_event(&mut self, event: SurfaceEvent) -> bool {
        let s = self.scale;
        let Some(pad) = self.pad.as_mut() else {
            return false;
        };
        let out = match event {
            SurfaceEvent::Char(c) => pad.char(c),
            SurfaceEvent::Key { vk, shift, .. } => pad.key(vk, shift),
            SurfaceEvent::PointerDown { x, y } => pad.down(x as f32 / s, y as f32 / s),
            SurfaceEvent::PointerMove { x, y } => pad.moved(x as f32 / s, y as f32 / s),
            SurfaceEvent::CaptureLost => pad.capture_lost(),
            SurfaceEvent::Click {
                x,
                y,
                button: Button::Left,
            } => pad.up(x as f32 / s, y as f32 / s),
            SurfaceEvent::Click {
                x,
                y,
                button: Button::Right,
            } => pad.right_click(x as f32 / s, y as f32 / s),
            SurfaceEvent::Wheel { delta, .. } => {
                let pages = pad.pages();
                let next = if delta > 0 {
                    pad.page.saturating_sub(1)
                } else {
                    (pad.page + 1).min(pages - 1)
                };
                if next != pad.page {
                    pad.page = next;
                    Out {
                        redraw: true,
                        ..Out::default()
                    }
                } else {
                    Out::default()
                }
            }
            SurfaceEvent::Timer(PAD_TIMER) => pad.tick(),
            _ => return false,
        };
        self.apply(out);
        true
    }

    fn apply(&mut self, out: Out) {
        if out.save {
            self.save_arrangement();
        }
        if let Some(aumid) = out.launch {
            if self.config.spotlight.learn_from_usage {
                self.frecency.record(&format!("app:{aumid}"), now_unix());
                self.save_frecency();
            }
            apps::launch_detached(&aumid);
        }
        if let Some(app) = out.uninstall {
            self.start_uninstall(app);
        }
        if out.close {
            self.close();
        } else if out.redraw {
            self.render_pad();
        }
    }

    fn save_arrangement(&self) {
        let (Some(pad), Some(path)) = (&self.pad, arrangement_file()) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, pad.arr.to_json())
            .and_then(|_| std::fs::rename(&tmp, &path))
            .is_err()
        {
            warn!("could not save the Launchpad layout");
        }
    }

    fn start_uninstall(&mut self, app: InstalledApp) {
        let plan = uninstall::plan_for(&app.aumid, &app.name);
        info!(plan = ?plan, "uninstalling");
        match plan {
            uninstall::Plan::None => {
                if let Some(pad) = &mut self.pad {
                    pad.say(format!(
                        "Windows has no uninstaller for {}. Use Settings > Apps.",
                        app.name
                    ));
                }
            }
            uninstall::Plan::Command { .. } => {
                // The program's own uninstaller shows its own window; get out of its way.
                match uninstall::run(&plan) {
                    Ok(()) => self.close(),
                    Err(err) => {
                        if let Some(pad) = &mut self.pad {
                            pad.say(format!("Could not start the uninstaller: {err}"));
                        }
                    }
                }
            }
            uninstall::Plan::Package { .. } => {
                if let Some(pad) = &mut self.pad {
                    pad.say(format!("Removing {}\u{2026}", app.name));
                }
                let tx = self.tx.clone();
                let name = app.name.clone();
                let spawned = std::thread::Builder::new()
                    .name("macoz-uninstall".into())
                    .spawn(move || {
                        let result = uninstall::run(&plan).map_err(|e| format!("{e:#}"));
                        let _ = tx.send(Msg::Uninstalled { name, result });
                        macoz_winapi::layered::post_to_surface(
                            macoz_core::ipc::SPOTLIGHT_WINDOW_CLASS,
                            UNINSTALL_DONE,
                        );
                    });
                if spawned.is_err() {
                    warn!("could not start the uninstall thread");
                }
            }
        }
    }

    pub fn uninstall_finished(&mut self, name: &str, result: Result<(), String>) {
        match result {
            Ok(()) => {
                info!(name, "uninstalled");
                if let Some(pad) = &mut self.pad {
                    pad.say(format!("{name} was removed"));
                }
                // Re-read the list; the grid drops the app when it arrives.
                self.apps_loaded = None;
                self.load_apps();
            }
            Err(err) => {
                warn!(name, error = %err, "uninstall failed");
                if let Some(pad) = &mut self.pad {
                    pad.say(format!("Could not remove {name}: {}", short(&err)));
                }
            }
        }
        if self.open && self.mode == Mode::Launchpad {
            self.render_pad();
        }
    }
}

fn short(err: &str) -> String {
    if err.contains("part of Windows") {
        return "it is part of Windows".to_string();
    }
    if err.contains("0x80073D02") || err.contains("in use") {
        return "close it first, then try again".to_string();
    }
    let first = err.lines().next().unwrap_or(err);
    first.chars().take(90).collect()
}
