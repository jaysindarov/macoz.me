//! Runs automations (`macoz_core::automation`): loads the rules, registers their hotkeys, and
//! feeds steps to the window manager one at a time, honouring waits without blocking it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use macoz_core::automation::{self, Action, Rule, Trigger};
use macoz_winapi::layered::LayeredWindow;
use tracing::{info, warn};

pub const HOTKEY_BASE: i32 = 100;
pub const CHECK_TIMER: usize = 5;
pub const STEP_TIMER: usize = 6;

#[derive(Default)]
pub struct Runner {
    rules: Vec<Rule>,
    mtime: Option<std::time::SystemTime>,
    registered: Vec<i32>,
    last_check: Option<(u8, u32)>,
    queue: VecDeque<Action>,
    resume_at: Option<Instant>,
    /// When each rule last ran, so a burst of window events does not run it many times.
    recent: Vec<(String, Instant)>,
}

fn file() -> Option<std::path::PathBuf> {
    Some(macoz_core::paths::data_dir().ok()?.join("automations.toml"))
}

impl Runner {
    /// Read `automations.toml` if it changed. A file with a mistake is refused and the rules that
    /// were running keep running.
    pub fn reload(&mut self, host: &LayeredWindow) {
        let Some(path) = file() else { return };
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime == self.mtime {
            return;
        }
        self.mtime = mtime;
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match automation::parse(&text) {
            Ok(rules) => {
                for id in self.registered.drain(..) {
                    host.unregister_hotkey(id);
                }
                for (i, r) in rules.iter().enumerate() {
                    if let Trigger::Hotkey(key) = &r.trigger {
                        let id = HOTKEY_BASE + i as i32;
                        if let Some((mods, vk)) = macoz_core::keys::parse_hotkey(key) {
                            match host.register_hotkey(id, mods, vk) {
                                Ok(()) => self.registered.push(id),
                                Err(err) => {
                                    warn!(rule = %r.name, error = %err, "automation hotkey is taken")
                                }
                            }
                        }
                    }
                }
                info!(rules = rules.len(), "automations loaded");
                self.rules = rules;
            }
            Err(why) => warn!(%why, "automations.toml has a mistake; keeping the earlier rules"),
        }
    }

    pub fn by_hotkey(&self, id: i32) -> Option<Rule> {
        self.rules.get((id - HOTKEY_BASE) as usize).cloned()
    }

    pub fn opened(&self, program: &str) -> Vec<Rule> {
        automation::opened(&self.rules, program)
            .into_iter()
            .cloned()
            .collect()
    }

    /// Timed rules that are due now.
    pub fn due_now(&mut self) -> Vec<Rule> {
        let t = macoz_winapi::clock_power::local_now();
        let minutes = u32::from(t.hour) * 60 + u32::from(t.minute);
        // Monday = 0; Windows reports Sunday = 0.
        let weekday = (t.weekday + 6) % 7;
        let due = automation::due(&self.rules, minutes, weekday, self.last_check)
            .into_iter()
            .cloned()
            .collect();
        self.last_check = Some((weekday, minutes));
        due
    }

    pub fn start(&mut self, rule: Rule) {
        let now = Instant::now();
        self.recent
            .retain(|(_, at)| now.duration_since(*at) < Duration::from_secs(5));
        if self.recent.iter().any(|(n, _)| *n == rule.name) {
            return;
        }
        info!(rule = %rule.name, "automation started");
        self.recent.push((rule.name.clone(), now));
        // A rule already running is not interrupted; the new one queues behind it.
        self.queue.extend(rule.actions);
    }

    pub fn busy(&self) -> bool {
        !self.queue.is_empty() || self.resume_at.is_some_and(|t| t > Instant::now())
    }

    pub fn wait(&mut self, ms: u32) {
        self.resume_at = Some(Instant::now() + Duration::from_millis(u64::from(ms)));
    }

    /// The next step, unless a wait is still running.
    pub fn next_action(&mut self) -> Option<Action> {
        if self.resume_at.is_some_and(|t| t > Instant::now()) {
            return None;
        }
        self.resume_at = None;
        self.queue.pop_front()
    }
}
