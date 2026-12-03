//! The dock's model and geometry — pure logic, no Win32, testable anywhere.
//!
//! Three jobs live here:
//!
//! 1. **Which items the dock shows.** Pinned apps in their configured order, then running
//!    apps that are not pinned, then running windows that match no installed app at all.
//! 2. **Which windows belong to which item.** By AppUserModelID first, then by executable
//!    path against the app's shortcut target. Executable alone is not enough: every UWP
//!    window reports `ApplicationFrameHost.exe` (`knowledge.md` §18).
//! 3. **Where everything is drawn.** Rest layout, magnification, and the springs that
//!    animate between them.
//!
//! Every length here is in logical pixels; the surface multiplies by its DPI scale.

/// Shape of the dock, from `config.toml` and the design tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub icon_size: f32,
    pub magnified_size: f32,
    /// How far magnification reaches either side of the pointer, in icon widths.
    pub magnification_range: f32,
    pub item_gap: f32,
    pub padding: f32,
    pub separator_width: f32,
    pub indicator_size: f32,
    pub indicator_gap: f32,
    /// Gap between the slab and the screen edge.
    pub edge_margin: f32,
    /// Hover label: font size, pill height and side padding, gap above the icon, widest
    /// pill before the name is shortened, corner radius.
    pub label_font_size: f32,
    pub label_height: f32,
    pub label_padding_x: f32,
    pub label_gap: f32,
    pub label_max_width: f32,
    pub label_radius: f32,
    /// Launch bounce: how high the icon jumps and how long one jump takes.
    pub bounce_height: f32,
    pub bounce_period: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        // Mirrors design/tokens.json → dock.
        Self {
            icon_size: 48.0,
            magnified_size: 72.0,
            magnification_range: 2.5,
            item_gap: 6.0,
            padding: 8.0,
            separator_width: 1.0,
            indicator_size: 4.0,
            indicator_gap: 4.0,
            edge_margin: 8.0,
            label_font_size: 13.0,
            label_height: 24.0,
            label_padding_x: 10.0,
            label_gap: 8.0,
            label_max_width: 320.0,
            label_radius: 6.0,
            bounce_height: 20.0,
            bounce_period: 0.6,
        }
    }
}

impl Metrics {
    /// Height of the slab itself (what the appbar reserves): icons, padding and the
    /// running indicators below them. Magnification grows *out of* this, upwards.
    pub fn slab_height(&self) -> f32 {
        self.icon_size + 2.0 * self.padding + self.indicator_gap + self.indicator_size
    }

    /// Height the window needs so magnified icons, and the label above them, are not clipped.
    pub fn window_height(&self) -> f32 {
        self.slab_height()
            + (self.magnified_size - self.icon_size)
            + self.edge_margin
            + self.label_gap
            + self.label_height
    }

    /// Screen-edge strip the appbar must reserve so maximized windows stop above the slab.
    pub fn reserved_height(&self) -> f32 {
        self.slab_height() + self.edge_margin
    }
}

// ---------------------------------------------------------------------------------------
// 1 + 2. Items and window matching
// ---------------------------------------------------------------------------------------

/// An installed app as the dock sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRecord {
    /// AppsFolder app ID, also what launches it.
    pub app_id: String,
    pub display_name: String,
    /// Where its shortcut points, for apps that are shortcuts to an `.exe`.
    pub target_path: Option<String>,
}

/// An open window as the dock sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRecord {
    pub id: crate::window::WindowId,
    /// Explicit AppUserModelID from the window's property store, when it has one.
    pub aumid: Option<String>,
    pub executable: Option<String>,
    pub title: String,
    pub minimized: bool,
}

/// Executables whose windows belong to a fixed app, as the Windows taskbar groups them,
/// whatever shortcuts happen to point at them.
const HOST_APPS: [(&str, &str); 1] = [(r"\explorer.exe", "Microsoft.Windows.Explorer")];

/// Which app a window belongs to: index into `apps`, or `None` for an unknown app.
///
/// Rules, in order (each learned from a real Windows 11 install, `knowledge.md` §18):
/// 1. The window's own AppUserModelID, when it has one (UWP and packaged apps).
/// 2. Known hosts: `explorer.exe` windows are File Explorer. Explorer windows carry no
///    AppUserModelID, and the "File Explorer" app's target is a shell folder, not the exe.
/// 3. The executable against shortcut targets, **only when unambiguous**: many shortcuts
///    point at generic hosts (an SDK shortcut targets `explorer.exe`, several VS prompts
///    target `cmd.exe`), and matching the first one mislabelled every such window. With
///    several candidates, a single pinned one wins; otherwise the window is an unknown app.
pub fn match_window(window: &WindowRecord, apps: &[AppRecord], pinned: &[String]) -> Option<usize> {
    let by_id = |id: &str| apps.iter().position(|a| a.app_id.eq_ignore_ascii_case(id));

    if let Some(aumid) = window.aumid.as_deref().filter(|a| !a.is_empty()) {
        if let Some(i) = by_id(aumid) {
            return Some(i);
        }
    }

    let exe = normalize_path(window.executable.as_deref()?);
    for (suffix, app_id) in HOST_APPS {
        if exe.ends_with(suffix) {
            if let Some(i) = by_id(app_id) {
                return Some(i);
            }
        }
    }

    let candidates: Vec<usize> = apps
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.target_path
                .as_deref()
                .is_some_and(|t| normalize_path(t) == exe)
        })
        .map(|(i, _)| i)
        .collect();
    match candidates.as_slice() {
        [only] => Some(*only),
        [] => None,
        many => {
            let is_pinned = |i: &usize| {
                pinned
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&apps[*i].app_id))
            };
            let pinned_matches: Vec<usize> = many.iter().copied().filter(is_pinned).collect();
            match pinned_matches.as_slice() {
                [one] => Some(*one),
                _ => None,
            }
        }
    }
}

pub(crate) fn normalize_path(path: &str) -> String {
    path.trim().replace('/', "\\").to_ascii_lowercase()
}

/// What a dock slot represents.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ItemKey {
    /// An installed app, by app ID.
    App(String),
    /// Windows that match no installed app, grouped by executable path.
    Executable(String),
    /// The Launchpad (app grid) shortcut, just before the Trash.
    Launchpad,
    /// The Recycle Bin, always last, after its own separator (macOS's Trash).
    Trash,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockItem {
    pub key: ItemKey,
    pub label: String,
    pub pinned: bool,
    /// Windows that belong to this item, in registry order.
    pub windows: Vec<crate::window::WindowId>,
}

impl DockItem {
    pub fn is_running(&self) -> bool {
        !self.windows.is_empty()
    }
}

/// A dock row: items with a separator between the pinned and unpinned groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DockModel {
    pub items: Vec<DockItem>,
    /// Indices of items with a separator line before them: the first unpinned app, and
    /// the Trash.
    pub separators: Vec<usize>,
}

/// Label of the Trash item. Windows users know it by this name.
pub const TRASH_LABEL: &str = "Recycle Bin";
/// Label of the Launchpad item.
pub const LAUNCHPAD_LABEL: &str = "Launchpad";

impl DockModel {
    /// Append the Trash item after a separator.
    pub fn with_trash(mut self) -> Self {
        if !self.items.is_empty() {
            self.separators.push(self.items.len());
        }
        self.items.push(DockItem {
            key: ItemKey::Launchpad,
            label: LAUNCHPAD_LABEL.to_string(),
            pinned: false,
            windows: Vec::new(),
        });
        self.items.push(DockItem {
            key: ItemKey::Trash,
            label: TRASH_LABEL.to_string(),
            pinned: false,
            windows: Vec::new(),
        });
        self
    }

    /// How many items at the front are pinned apps (the part drag-to-reorder may change).
    pub fn pinned_count(&self) -> usize {
        self.items.iter().take_while(|i| i.pinned).count()
    }
}

/// Build the row. `pinned` is the configured order of app IDs; IDs that are not installed
/// are skipped rather than shown as broken slots.
pub fn build_model(pinned: &[String], apps: &[AppRecord], windows: &[WindowRecord]) -> DockModel {
    let mut items: Vec<DockItem> = Vec::new();

    for id in pinned {
        if let Some(app) = apps.iter().find(|a| a.app_id.eq_ignore_ascii_case(id)) {
            if !items
                .iter()
                .any(|i| i.key == ItemKey::App(app.app_id.clone()))
            {
                items.push(DockItem {
                    key: ItemKey::App(app.app_id.clone()),
                    label: app.display_name.clone(),
                    pinned: true,
                    windows: Vec::new(),
                });
            }
        }
    }
    let pinned_count = items.len();

    for window in windows {
        let (key, label) = match match_window(window, apps, pinned) {
            Some(i) => (
                ItemKey::App(apps[i].app_id.clone()),
                apps[i].display_name.clone(),
            ),
            None => match window.executable.as_deref() {
                Some(exe) => (
                    ItemKey::Executable(normalize_path(exe)),
                    exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_string(),
                ),
                // Unreadable owner (elevated process): nothing to group by or launch.
                None => continue,
            },
        };
        match items.iter_mut().find(|i| i.key == key) {
            Some(item) => item.windows.push(window.id),
            None => items.push(DockItem {
                key,
                label,
                pinned: false,
                windows: vec![window.id],
            }),
        }
    }

    let separators = (pinned_count > 0 && items.len() > pinned_count)
        .then_some(pinned_count)
        .into_iter()
        .collect();
    DockModel { items, separators }
}

// ---------------------------------------------------------------------------------------
// 3. Geometry and motion
// ---------------------------------------------------------------------------------------

/// Icon size for an item whose rest centre is `distance` away from the pointer.
///
/// A raised-cosine falloff: full size under the pointer, easing smoothly to rest size at
/// `range`, with no kink at either end (a linear falloff makes neighbours visibly snap).
pub fn magnified_size(distance: f32, m: &Metrics) -> f32 {
    let range = m.magnification_range * m.icon_size;
    let d = distance.abs();
    if range <= 0.0 || d >= range {
        return m.icon_size;
    }
    let t = 0.5 * (1.0 + (std::f32::consts::PI * d / range).cos());
    m.icon_size + (m.magnified_size - m.icon_size) * t
}

/// One drawn slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// Horizontal centre, relative to the dock's own centre line.
    pub center_x: f32,
    pub size: f32,
}

/// The row at rest: centres relative to the dock's centre, for an unmagnified dock.
/// Magnification is computed against these, so items do not chase the pointer.
pub fn rest_centers(model: &DockModel, m: &Metrics) -> Vec<f32> {
    let sizes = vec![m.icon_size; model.items.len()];
    layout_with(&sizes, &model.separators, m)
        .slots
        .iter()
        .map(|s| s.center_x)
        .collect()
}

/// Target sizes for every item given the pointer position (relative to the dock centre).
pub fn target_sizes(model: &DockModel, pointer_x: Option<f32>, m: &Metrics) -> Vec<f32> {
    let rest = rest_centers(model, m);
    rest.iter()
        .map(|c| match pointer_x {
            Some(p) => magnified_size(p - c, m),
            None => m.icon_size,
        })
        .collect()
}

/// A laid-out row.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub slots: Vec<Slot>,
    /// Centre of the separator, if any, relative to the dock centre.
    /// Centre of each separator line, relative to the dock centre.
    pub separators_x: Vec<f32>,
    /// Width of the slab, including padding.
    pub slab_width: f32,
}

/// Longest an icon keeps bouncing for an app that never shows a window.
pub const BOUNCE_LIMIT_SECS: f32 = 10.0;

/// How high a launching icon is above its resting place `t` seconds into the bounce, or
/// `None` once the bounce is over. Each jump is a parabola (it falls like a ball), jumps
/// repeat until `stop_at` (the moment the app showed a window, or the time limit), and the
/// current jump always lands first: an icon never snaps down from mid-air.
pub fn bounce_offset(t: f32, stop_at: Option<f32>, m: &Metrics) -> Option<f32> {
    let period = m.bounce_period.max(0.01);
    let stop = stop_at.unwrap_or(BOUNCE_LIMIT_SECS).min(BOUNCE_LIMIT_SECS);
    // Land at the end of the jump in progress when the stop came (at least one jump).
    let end = ((stop / period).ceil().max(1.0)) * period;
    if t < 0.0 || t >= end {
        return None;
    }
    let u = (t / period).fract();
    Some(4.0 * m.bounce_height * u * (1.0 - u))
}

/// What a dock item's right-click menu line does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    /// Bring this window forward.
    Activate(crate::window::WindowId),
    /// Launch the app (it is not running).
    Open,
    /// Add to or remove from the pinned items.
    TogglePin,
    /// Ask every window of the app to close.
    Quit,
    /// Empty the Recycle Bin (Windows asks for confirmation).
    EmptyTrash,
}

/// The Trash item's menu: Open, then Empty Recycle Bin (only when there is something in it).
/// The Launchpad item's menu: just Open.
pub fn launchpad_menu() -> Vec<MenuLine> {
    vec![MenuLine::Command {
        command: MenuCommand::Open,
        text: "Open Launchpad".into(),
        checked: false,
        enabled: true,
    }]
}

pub fn trash_menu(empty: bool) -> Vec<MenuLine> {
    vec![
        MenuLine::Command {
            command: MenuCommand::Open,
            text: "Open".into(),
            checked: false,
            enabled: true,
        },
        MenuLine::Separator,
        MenuLine::Command {
            command: MenuCommand::EmptyTrash,
            text: "Empty Recycle Bin\u{2026}".into(),
            checked: false,
            enabled: !empty,
        },
    ]
}

/// Pointer travel (logical px) before a press on an item becomes a drag rather than a click.
pub const DRAG_THRESHOLD: f32 = 4.0;
/// How far above the slab (logical px) a pinned item must be dropped to leave the dock.
pub const REMOVE_DISTANCE: f32 = 64.0;

/// Where a dragged pinned item belongs: the pinned slot whose centre is nearest the pointer.
/// Only the first `pinned` slots take part; running apps and the Trash keep their places.
pub fn drop_index(layout: &Layout, pinned: usize, x: f32) -> Option<usize> {
    layout
        .slots
        .iter()
        .take(pinned)
        .enumerate()
        .min_by(|a, b| {
            (a.1.center_x - x)
                .abs()
                .total_cmp(&(b.1.center_x - x).abs())
        })
        .map(|(i, _)| i)
}

/// `items` with the element at `from` moved to `to` (indices into the original order).
pub fn move_item<T: Clone>(items: &[T], from: usize, to: usize) -> Vec<T> {
    let mut out = items.to_vec();
    if from < out.len() && to < out.len() && from != to {
        let it = out.remove(from);
        out.insert(to, it);
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuLine {
    Command {
        command: MenuCommand,
        text: String,
        checked: bool,
        enabled: bool,
    },
    Separator,
}

/// Longest window title shown in the menu before it is shortened.
const MENU_TITLE_CHARS: usize = 60;

fn shorten(title: &str) -> String {
    if title.chars().count() <= MENU_TITLE_CHARS {
        return title.to_string();
    }
    let mut s: String = title.chars().take(MENU_TITLE_CHARS - 1).collect();
    s.push('\u{2026}');
    s
}

/// The right-click menu for `item`: its windows (the one in front checked), Keep in Dock,
/// then Open or Quit. `titles` gives each of the item's windows a title, in item order.
/// Only apps with an app ID can be pinned; a bare executable has nothing to launch it by.
pub fn context_menu(
    item: &DockItem,
    titles: &[(crate::window::WindowId, String)],
    foreground: Option<crate::window::WindowId>,
) -> Vec<MenuLine> {
    let mut lines = Vec::new();
    for (id, title) in titles {
        let text = if title.trim().is_empty() {
            item.label.clone()
        } else {
            shorten(title)
        };
        lines.push(MenuLine::Command {
            command: MenuCommand::Activate(*id),
            text,
            checked: foreground == Some(*id),
            enabled: true,
        });
    }
    if !lines.is_empty() {
        lines.push(MenuLine::Separator);
    }
    lines.push(MenuLine::Command {
        command: MenuCommand::TogglePin,
        text: "Keep in Dock".into(),
        checked: item.pinned,
        enabled: matches!(item.key, ItemKey::App(_)),
    });
    lines.push(MenuLine::Separator);
    let (command, text) = if item.is_running() {
        (MenuCommand::Quit, "Quit")
    } else {
        (MenuCommand::Open, "Open")
    };
    lines.push(MenuLine::Command {
        command,
        text: text.into(),
        checked: false,
        enabled: matches!(item.key, ItemKey::App(_)) || item.is_running(),
    });
    lines
}

/// The pinned list after toggling `app_id`: removed if present, appended if not.
pub fn toggle_pin(pinned: &[String], app_id: &str) -> Vec<String> {
    if pinned.iter().any(|p| p.eq_ignore_ascii_case(app_id)) {
        pinned
            .iter()
            .filter(|p| !p.eq_ignore_ascii_case(app_id))
            .cloned()
            .collect()
    } else {
        let mut out = pinned.to_vec();
        out.push(app_id.to_string());
        out
    }
}

/// A monitor as the dock chooser sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorSpot {
    pub rect: crate::geometry::Rect,
    pub primary: bool,
}

/// Which monitor the dock belongs on. With `follow_focus`, the one holding `focus` (the centre
/// of the window in front); otherwise, or when nothing is in front or the point is off every
/// screen, the primary one, then the first. `None` only when there are no monitors.
pub fn pick_monitor(
    monitors: &[MonitorSpot],
    follow_focus: bool,
    focus: Option<(i32, i32)>,
) -> Option<usize> {
    if follow_focus {
        if let Some((x, y)) = focus {
            let hit = monitors.iter().position(|m| {
                x >= m.rect.left && x < m.rect.right && y >= m.rect.top && y < m.rect.bottom
            });
            if hit.is_some() {
                return hit;
            }
        }
    }
    monitors
        .iter()
        .position(|m| m.primary)
        .or(if monitors.is_empty() { None } else { Some(0) })
}

/// Rows of a hidden auto-hide dock that stay on screen, to catch the pointer at the edge.
pub const AUTOHIDE_STRIP_PX: i32 = 2;
/// How long the pointer may be away from the dock before an auto-hide dock slides down.
pub const AUTOHIDE_DELAY_SECS: f32 = 0.5;

/// How far (physical px) an auto-hidden dock window is pushed below its resting place: all of
/// it but the strip. `window_height` is the dock window's height in physical pixels.
pub fn autohide_offset(window_height: i32, scale: f32) -> i32 {
    (window_height - (AUTOHIDE_STRIP_PX as f32 * scale).ceil() as i32).max(0)
}

/// A hover label's pill, in logical pixels: x relative to the dock's centre line, y in the
/// same space as the `icon_top` it was placed from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelBox {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// The item under the pointer, if any. The dock window only receives the pointer over
/// painted pixels, so horizontal position is enough.
pub fn hovered(layout: &Layout, pointer: Option<f32>, m: &Metrics) -> Option<usize> {
    pointer.and_then(|x| hit_test(layout, x, m))
}

/// Place a hover label: centred over its item, `label_gap` above the icon as currently
/// drawn (so it rides magnification), and kept `edge_margin` inside the window's sides.
pub fn label_box(
    slot: &Slot,
    icon_top: f32,
    text_width: f32,
    half_window: f32,
    m: &Metrics,
) -> LabelBox {
    let width = text_width + 2.0 * m.label_padding_x;
    let lo = -half_window + m.edge_margin;
    let hi = half_window - m.edge_margin - width;
    let left = (slot.center_x - width / 2.0).min(hi).max(lo);
    LabelBox {
        left,
        top: icon_top - m.label_gap - m.label_height,
        width,
        height: m.label_height,
    }
}

/// Lay out items of the given sizes, centred on 0.
pub fn layout_with(sizes: &[f32], separators: &[usize], m: &Metrics) -> Layout {
    let sep_space = m.separator_width + 2.0 * m.item_gap;
    // A separator needs an item on each side; duplicates count once.
    let mut seps: Vec<usize> = separators
        .iter()
        .copied()
        .filter(|&i| i > 0 && i < sizes.len())
        .collect();
    seps.sort_unstable();
    seps.dedup();

    let mut content = sizes.iter().sum::<f32>() + m.item_gap * sizes.len().saturating_sub(1) as f32;
    content += seps.len() as f32 * (sep_space - m.item_gap);

    let mut x = -content / 2.0;
    let mut slots = Vec::with_capacity(sizes.len());
    for (i, size) in sizes.iter().enumerate() {
        if seps.contains(&i) {
            // Replace the normal gap before this item with gap + line + gap.
            x += sep_space - m.item_gap;
        }
        slots.push(Slot {
            center_x: x + size / 2.0,
            size: *size,
        });
        x += size + m.item_gap;
    }
    // Exactly halfway between the two neighbours' edges.
    let separators_x = seps
        .iter()
        .map(|&i| {
            let left_edge = slots[i - 1].center_x + slots[i - 1].size / 2.0;
            let right_edge = slots[i].center_x - slots[i].size / 2.0;
            (left_edge + right_edge) / 2.0
        })
        .collect();
    Layout {
        slots,
        separators_x,
        slab_width: content + 2.0 * m.padding,
    }
}

/// How far, in physical pixels, the dock must rise so the Windows taskbar does not cover it.
///
/// The taskbar stays auto-hidden (Start, clock and tray remain reachable) and slides up when
/// the pointer touches the bottom edge; the dock steps aside instead of being covered. While
/// hidden, a sliver of a couple of pixels stays on screen: that is not a reason to move. A
/// taskbar that is not on the bottom edge, or a nonsensical rectangle, never lifts the dock.
pub fn taskbar_lift(monitor: crate::geometry::Rect, taskbar: Option<crate::geometry::Rect>) -> i32 {
    const SLIVER: i32 = 4;
    let Some(bar) = taskbar else { return 0 };
    let on_bottom_edge = bar.bottom >= monitor.bottom - SLIVER && bar.top > monitor.top;
    let visible = monitor.bottom - bar.top;
    if !on_bottom_edge || visible <= SLIVER || visible > monitor.height() / 3 {
        return 0;
    }
    visible
}

/// Which slot a pointer at `x` (relative to the dock centre) is over. Each slot owns half
/// the gap on either side, so there is no dead zone between icons.
pub fn hit_test(layout: &Layout, x: f32, m: &Metrics) -> Option<usize> {
    layout.slots.iter().position(|slot| {
        let half = slot.size / 2.0 + m.item_gap / 2.0;
        x >= slot.center_x - half && x < slot.center_x + half
    })
}

/// A critically-damped-ish spring for one animated value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
}

/// Spring constants, from `design/tokens.json` → `motion.spring`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringParams {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringParams {
    /// `motion.spring.dockMagnify`.
    pub const DOCK_MAGNIFY: Self = Self {
        stiffness: 420.0,
        damping: 32.0,
    };
}

impl Spring {
    pub fn at(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    /// Advance by `dt` seconds towards `target`. Sub-steps keep it stable when a frame is
    /// late, which on Windows happens whenever the message loop is briefly busy.
    pub fn step(&mut self, target: f32, p: SpringParams, dt: f32) {
        let steps = (dt / 0.004).ceil().max(1.0) as usize;
        let h = dt / steps as f32;
        for _ in 0..steps {
            let accel = p.stiffness * (target - self.value) - p.damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
    }

    pub fn is_settled(&self, target: f32) -> bool {
        (self.value - target).abs() < 0.05 && self.velocity.abs() < 0.5
    }
}

#[cfg(test)]
mod monitor_tests {
    use super::*;
    use crate::geometry::Rect;

    fn two() -> Vec<MonitorSpot> {
        vec![
            MonitorSpot {
                rect: Rect::new(-1920, 0, 0, 1080),
                primary: false,
            },
            MonitorSpot {
                rect: Rect::new(0, 0, 2560, 1440),
                primary: true,
            },
        ]
    }

    #[test]
    fn primary_mode_ignores_focus() {
        assert_eq!(pick_monitor(&two(), false, Some((-500, 500))), Some(1));
    }

    #[test]
    fn follow_focus_picks_the_monitor_under_the_window() {
        assert_eq!(pick_monitor(&two(), true, Some((-500, 500))), Some(0));
        assert_eq!(pick_monitor(&two(), true, Some((100, 100))), Some(1));
    }

    #[test]
    fn follow_focus_falls_back_to_primary() {
        assert_eq!(pick_monitor(&two(), true, None), Some(1));
        assert_eq!(pick_monitor(&two(), true, Some((9999, 9999))), Some(1));
        // The right and bottom edges belong to the next monitor / no monitor.
        assert_eq!(pick_monitor(&two(), true, Some((0, 0))), Some(1));
    }

    #[test]
    fn no_primary_flag_uses_the_first_and_no_monitors_gives_none() {
        let mut m = two();
        m[1].primary = false;
        assert_eq!(pick_monitor(&m, false, None), Some(0));
        assert_eq!(pick_monitor(&[], true, Some((0, 0))), None);
    }

    #[test]
    fn a_hidden_dock_leaves_only_the_strip_on_screen() {
        assert_eq!(autohide_offset(136, 1.0), 136 - AUTOHIDE_STRIP_PX);
        assert_eq!(autohide_offset(170, 1.25), 170 - 3);
        assert_eq!(autohide_offset(1, 1.0), 0);
    }
}

#[cfg(test)]
mod trash_and_drag_tests {
    use super::*;

    fn app(id: &str) -> AppRecord {
        AppRecord {
            app_id: id.into(),
            display_name: id.into(),
            target_path: None,
        }
    }

    #[test]
    fn trash_goes_last_after_its_own_separator() {
        let apps = vec![app("A"), app("B")];
        let model = build_model(&["A".into(), "B".into()], &apps, &[]).with_trash();
        assert_eq!(model.items.last().unwrap().key, ItemKey::Trash);
        assert_eq!(model.items[model.items.len() - 2].key, ItemKey::Launchpad);
        assert_eq!(model.separators, [2]);
        assert_eq!(model.pinned_count(), 2);
    }

    #[test]
    fn an_empty_dock_still_has_the_trash_and_no_separator() {
        let model = build_model(&[], &[], &[]).with_trash();
        assert_eq!(model.items.len(), 2);
        assert!(model.separators.is_empty());
    }

    #[test]
    fn two_separators_lay_out_symmetrically() {
        let m = Metrics::default();
        let layout = layout_with(&[48.0; 4], &[1, 3], &m);
        assert_eq!(layout.separators_x.len(), 2);
        let first = layout.slots[0].center_x;
        let last = layout.slots[3].center_x;
        assert!((first + last).abs() < 1e-3, "centred: {first} {last}");
        assert!(layout.separators_x[0] < layout.slots[1].center_x);
        assert!(layout.separators_x[1] > layout.slots[2].center_x);
    }

    #[test]
    fn trash_menu_greys_out_empty_when_nothing_is_in_it() {
        let lines = trash_menu(true);
        assert!(matches!(
            lines.last(),
            Some(MenuLine::Command {
                command: MenuCommand::EmptyTrash,
                enabled: false,
                ..
            })
        ));
        assert!(matches!(
            trash_menu(false).last(),
            Some(MenuLine::Command { enabled: true, .. })
        ));
    }

    #[test]
    fn drop_index_picks_the_nearest_pinned_slot_only() {
        let m = Metrics::default();
        let layout = layout_with(&[48.0; 5], &[3], &m);
        let c = |i: usize| layout.slots[i].center_x;
        assert_eq!(drop_index(&layout, 3, c(0) - 100.0), Some(0));
        assert_eq!(drop_index(&layout, 3, c(1) + 5.0), Some(1));
        // Past the last pinned slot it stays the last pinned slot.
        assert_eq!(drop_index(&layout, 3, c(4)), Some(2));
        assert_eq!(drop_index(&layout, 0, 0.0), None);
    }

    #[test]
    fn move_item_reorders_and_ignores_bad_indices() {
        let v = ["a", "b", "c", "d"];
        assert_eq!(move_item(&v, 0, 2), ["b", "c", "a", "d"]);
        assert_eq!(move_item(&v, 3, 0), ["d", "a", "b", "c"]);
        assert_eq!(move_item(&v, 1, 9), v);
    }
}

#[cfg(test)]
mod bounce_tests {
    use super::*;

    #[test]
    fn jumps_peak_mid_period_and_touch_down_between() {
        let m = Metrics::default();
        let p = m.bounce_period;
        assert_eq!(bounce_offset(0.0, None, &m), Some(0.0));
        let peak = bounce_offset(p / 2.0, None, &m).unwrap();
        assert!((peak - m.bounce_height).abs() < 1e-3);
        let low = bounce_offset(p * 3.0 + 0.001, None, &m).unwrap();
        assert!(low < 0.5);
    }

    #[test]
    fn a_stop_mid_jump_lets_that_jump_land() {
        let m = Metrics::default();
        let p = m.bounce_period;
        let stop = Some(p * 1.25);
        assert!(bounce_offset(p * 1.9, stop, &m).unwrap() > 0.0);
        assert_eq!(bounce_offset(p * 2.0, stop, &m), None);
    }

    #[test]
    fn an_immediate_stop_still_bounces_once() {
        let m = Metrics::default();
        assert!(bounce_offset(m.bounce_period / 2.0, Some(0.0), &m).is_some());
        assert_eq!(bounce_offset(m.bounce_period, Some(0.0), &m), None);
    }

    #[test]
    fn bouncing_gives_up_after_the_limit() {
        let m = Metrics::default();
        assert!(bounce_offset(BOUNCE_LIMIT_SECS - 0.1, None, &m).is_some());
        assert_eq!(
            bounce_offset(BOUNCE_LIMIT_SECS + m.bounce_period, None, &m),
            None
        );
    }

    #[test]
    fn the_window_has_room_for_a_magnified_icon_to_bounce() {
        let m = Metrics::default();
        assert!(m.bounce_height <= m.label_gap + m.label_height);
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;
    use crate::window::WindowId;

    fn item(key: ItemKey, pinned: bool, windows: &[isize]) -> DockItem {
        DockItem {
            key,
            label: "Notepad".into(),
            pinned,
            windows: windows.iter().map(|&w| WindowId(w)).collect(),
        }
    }

    fn texts(lines: &[MenuLine]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                MenuLine::Command {
                    text,
                    checked,
                    enabled,
                    ..
                } => format!(
                    "{}{}{}",
                    if *checked { "*" } else { "" },
                    text,
                    if *enabled { "" } else { " (off)" }
                ),
                MenuLine::Separator => "-".into(),
            })
            .collect()
    }

    #[test]
    fn running_app_lists_windows_then_pin_then_quit() {
        let it = item(ItemKey::App("Notepad".into()), true, &[1, 2]);
        let titles = vec![
            (WindowId(1), "a.txt - Notepad".to_string()),
            (WindowId(2), "".to_string()),
        ];
        let lines = context_menu(&it, &titles, Some(WindowId(2)));
        assert_eq!(
            texts(&lines),
            [
                "a.txt - Notepad",
                "*Notepad",
                "-",
                "*Keep in Dock",
                "-",
                "Quit"
            ]
        );
        assert!(matches!(
            &lines[0],
            MenuLine::Command {
                command: MenuCommand::Activate(WindowId(1)),
                ..
            }
        ));
    }

    #[test]
    fn pinned_app_not_running_offers_open() {
        let it = item(ItemKey::App("Notepad".into()), true, &[]);
        assert_eq!(
            texts(&context_menu(&it, &[], None)),
            ["*Keep in Dock", "-", "Open"]
        );
    }

    #[test]
    fn bare_executables_cannot_be_pinned() {
        let it = item(ItemKey::Executable("c:\\x\\tool.exe".into()), false, &[7]);
        let lines = context_menu(&it, &[(WindowId(7), "Tool".into())], None);
        assert_eq!(
            texts(&lines),
            ["Tool", "-", "Keep in Dock (off)", "-", "Quit"]
        );
    }

    #[test]
    fn long_titles_are_shortened() {
        let it = item(ItemKey::App("Notepad".into()), false, &[1]);
        let long = "x".repeat(200);
        let lines = context_menu(&it, &[(WindowId(1), long)], None);
        let MenuLine::Command { text, .. } = &lines[0] else {
            panic!()
        };
        assert_eq!(text.chars().count(), MENU_TITLE_CHARS);
        assert!(text.ends_with('\u{2026}'));
    }

    #[test]
    fn toggle_pin_adds_and_removes() {
        let pins = vec!["A".to_string(), "B".to_string()];
        assert_eq!(toggle_pin(&pins, "C"), ["A", "B", "C"]);
        assert_eq!(toggle_pin(&pins, "a"), ["B"]);
    }
}

#[cfg(test)]
mod label_tests {
    use super::*;

    #[test]
    fn label_sits_centred_above_the_icon() {
        let m = Metrics::default();
        let slot = Slot {
            center_x: 40.0,
            size: 72.0,
        };
        let b = label_box(&slot, 100.0, 60.0, 512.0, &m);
        assert_eq!(b.width, 60.0 + 2.0 * m.label_padding_x);
        assert_eq!(b.left + b.width / 2.0, 40.0);
        assert_eq!(b.top + b.height + m.label_gap, 100.0);
    }

    #[test]
    fn label_is_kept_inside_the_window() {
        let m = Metrics::default();
        let near_left = Slot {
            center_x: -500.0,
            size: 48.0,
        };
        let b = label_box(&near_left, 100.0, 100.0, 512.0, &m);
        assert_eq!(b.left, -512.0 + m.edge_margin);
        let near_right = Slot {
            center_x: 500.0,
            size: 48.0,
        };
        let b = label_box(&near_right, 100.0, 100.0, 512.0, &m);
        assert_eq!(b.left + b.width, 512.0 - m.edge_margin);
    }

    #[test]
    fn hovered_needs_a_pointer_over_an_item() {
        let m = Metrics::default();
        let layout = layout_with(&[48.0, 48.0, 48.0], &[], &m);
        assert_eq!(hovered(&layout, None, &m), None);
        assert_eq!(hovered(&layout, Some(0.0), &m), Some(1));
        assert_eq!(hovered(&layout, Some(400.0), &m), None);
    }

    #[test]
    fn window_has_room_for_the_label() {
        let m = Metrics::default();
        let icon_top = m.window_height() - m.edge_margin - m.slab_height() + m.padding
            - (m.magnified_size - m.icon_size);
        assert!(icon_top - m.label_gap - m.label_height >= 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::WindowId;

    fn app(id: &str, name: &str, target: Option<&str>) -> AppRecord {
        AppRecord {
            app_id: id.into(),
            display_name: name.into(),
            target_path: target.map(Into::into),
        }
    }

    fn win(id: isize, aumid: Option<&str>, exe: Option<&str>) -> WindowRecord {
        WindowRecord {
            id: WindowId(id),
            aumid: aumid.map(Into::into),
            executable: exe.map(Into::into),
            title: format!("window {id}"),
            minimized: false,
        }
    }

    fn apps() -> Vec<AppRecord> {
        vec![
            app("Microsoft.Windows.Explorer", "File Explorer", Some(r"C:\Windows\explorer.exe")),
            app(
                "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
                "Settings",
                None,
            ),
            app(
                "Microsoft.AutoGenerated.{923DD477-5846-686B-A659-0FCCD73851A8}",
                "Task Manager",
                Some(r"C:\Windows\System32\Taskmgr.exe"),
            ),
        ]
    }

    // --- matching ---------------------------------------------------------------------

    #[test]
    fn a_uwp_window_matches_by_aumid_not_by_its_host_process() {
        let w = win(
            1,
            Some("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"),
            Some(r"C:\Windows\System32\ApplicationFrameHost.exe"),
        );
        assert_eq!(match_window(&w, &apps(), &[]), Some(1));
    }

    #[test]
    fn a_classic_window_matches_its_shortcut_target_ignoring_case() {
        let w = win(2, None, Some(r"c:\windows\system32\taskmgr.exe"));
        assert_eq!(match_window(&w, &apps(), &[]), Some(2));
    }

    #[test]
    fn an_unknown_aumid_still_falls_back_to_the_executable() {
        let w = win(3, Some("Some.Other.Id"), Some(r"C:\Windows\explorer.exe"));
        assert_eq!(match_window(&w, &apps(), &[]), Some(0));
    }

    #[test]
    fn a_window_with_no_known_app_matches_nothing() {
        assert_eq!(
            match_window(&win(4, None, Some(r"C:\tools\thing.exe")), &apps(), &[]),
            None
        );
    }

    /// The app list as a real Windows 11 install reports it: File Explorer's target is a
    /// shell folder, and unrelated shortcuts point at explorer.exe and cmd.exe.
    fn real_world_apps() -> Vec<AppRecord> {
        vec![
            app(
                "Microsoft.Windows.Explorer",
                "File Explorer",
                Some("::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}"),
            ),
            app(
                "Microsoft.AutoGenerated.{3B6E7DF3-19A3-70DB-96F6-86E65A17E61C}",
                "Windows Software Development Kit",
                Some(r"C:\WINDOWS\explorer.exe"),
            ),
            app(
                "Microsoft.AutoGenerated.{0B62964F-8E39-52B4-D1C2-94F8278FD830}",
                "x86 Native Tools Command Prompt for VS 2022",
                Some(r"C:\WINDOWS\system32\cmd.exe"),
            ),
            app(
                "Microsoft.AutoGenerated.{40811653-B1E1-D2FC-1404-AFC04D45190E}",
                "Developer Command Prompt for VS 2022",
                Some(r"C:\WINDOWS\system32\cmd.exe"),
            ),
        ]
    }

    #[test]
    fn explorer_windows_belong_to_file_explorer_not_to_a_shortcut_that_targets_explorer() {
        let w = win(1, None, Some(r"C:\Windows\explorer.exe"));
        assert_eq!(match_window(&w, &real_world_apps(), &[]), Some(0));
    }

    #[test]
    fn a_console_shared_by_several_shortcuts_is_not_given_one_of_their_names() {
        let w = win(2, None, Some(r"C:\WINDOWS\system32\cmd.exe"));
        assert_eq!(match_window(&w, &real_world_apps(), &[]), None);
    }

    #[test]
    fn among_several_candidates_the_single_pinned_one_wins() {
        let w = win(3, None, Some(r"C:\WINDOWS\system32\cmd.exe"));
        let pinned =
            vec!["Microsoft.AutoGenerated.{40811653-B1E1-D2FC-1404-AFC04D45190E}".to_string()];
        assert_eq!(match_window(&w, &real_world_apps(), &pinned), Some(3));
    }

    #[test]
    fn a_running_explorer_lights_the_pinned_file_explorer_item() {
        let pinned = vec!["Microsoft.Windows.Explorer".to_string()];
        let windows = vec![
            win(10, None, Some(r"C:\Windows\explorer.exe")),
            win(11, None, Some(r"C:\WINDOWS\system32\cmd.exe")),
        ];
        let model = build_model(&pinned, &real_world_apps(), &windows);
        assert_eq!(model.items[0].label, "File Explorer");
        assert_eq!(model.items[0].windows, vec![WindowId(10)]);
        assert_eq!(
            model.items[1].key,
            ItemKey::Executable(r"c:\windows\system32\cmd.exe".into())
        );
        assert_eq!(model.items.len(), 2, "no SDK or VS-prompt item invented");
    }

    // --- model ------------------------------------------------------------------------

    #[test]
    fn pinned_come_first_in_configured_order_and_missing_pins_are_skipped() {
        let pinned = vec![
            "Microsoft.AutoGenerated.{923DD477-5846-686B-A659-0FCCD73851A8}".to_string(),
            "Not.Installed".to_string(),
            "Microsoft.Windows.Explorer".to_string(),
        ];
        let model = build_model(&pinned, &apps(), &[]);
        let labels: Vec<_> = model.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Task Manager", "File Explorer"]);
        assert!(model.separators.is_empty());
    }

    #[test]
    fn running_windows_mark_pinned_items_and_add_unpinned_ones_after_a_separator() {
        let pinned = vec!["Microsoft.Windows.Explorer".to_string()];
        let windows = vec![
            win(10, None, Some(r"C:\Windows\explorer.exe")),
            win(11, None, Some(r"C:\Windows\explorer.exe")),
            win(12, None, Some(r"C:\Windows\System32\Taskmgr.exe")),
            win(13, None, Some(r"C:\tools\thing.exe")),
            win(14, None, None),
        ];
        let model = build_model(&pinned, &apps(), &windows);
        assert_eq!(
            model.items.len(),
            3,
            "explorer, task manager, thing.exe; unreadable skipped"
        );
        assert_eq!(model.items[0].windows, vec![WindowId(10), WindowId(11)]);
        assert!(model.items[0].pinned && model.items[0].is_running());
        assert_eq!(model.items[1].label, "Task Manager");
        assert!(!model.items[1].pinned);
        assert_eq!(
            model.items[2].key,
            ItemKey::Executable(r"c:\tools\thing.exe".into())
        );
        assert_eq!(model.items[2].label, "thing.exe");
        assert_eq!(model.separators, [1]);
    }

    #[test]
    fn a_pin_listed_twice_appears_once() {
        let pinned = vec![
            "Microsoft.Windows.Explorer".into(),
            "microsoft.windows.explorer".into(),
        ];
        assert_eq!(build_model(&pinned, &apps(), &[]).items.len(), 1);
    }

    #[test]
    fn with_nothing_pinned_there_is_no_separator() {
        let windows = vec![win(1, None, Some(r"C:\Windows\explorer.exe"))];
        assert!(build_model(&[], &apps(), &windows).separators.is_empty());
    }

    // --- geometry ---------------------------------------------------------------------

    #[test]
    fn magnification_peaks_under_the_pointer_and_fades_to_rest() {
        let m = Metrics::default();
        assert_eq!(magnified_size(0.0, &m), m.magnified_size);
        assert_eq!(
            magnified_size(m.magnification_range * m.icon_size, &m),
            m.icon_size
        );
        assert_eq!(magnified_size(10_000.0, &m), m.icon_size);
        let near = magnified_size(20.0, &m);
        let far = magnified_size(60.0, &m);
        assert!(m.icon_size < far && far < near && near < m.magnified_size);
        assert_eq!(magnified_size(-20.0, &m), near, "symmetric");
    }

    #[test]
    fn the_row_is_centred_and_spaced_by_the_gap() {
        let m = Metrics::default();
        let layout = layout_with(&[48.0, 48.0, 48.0], &[], &m);
        assert!(
            (layout.slots[1].center_x).abs() < 1e-4,
            "middle item sits on the centre line"
        );
        assert!(
            (layout.slots[2].center_x - layout.slots[1].center_x - (48.0 + m.item_gap)).abs()
                < 1e-4
        );
        assert!(
            (layout.slab_width - (3.0 * 48.0 + 2.0 * m.item_gap + 2.0 * m.padding)).abs() < 1e-4
        );
    }

    #[test]
    fn the_separator_sits_exactly_between_its_neighbours() {
        let m = Metrics::default();
        let layout = layout_with(&[48.0, 48.0, 48.0], &[2], &m);
        let left = layout.slots[1].center_x + 24.0;
        let right = layout.slots[2].center_x - 24.0;
        let sep = layout.separators_x[0];
        assert!((sep - (left + right) / 2.0).abs() < 1e-4);
        assert!(right - left > m.item_gap, "separator adds space");
    }

    #[test]
    fn magnification_is_measured_against_rest_positions() {
        let m = Metrics::default();
        let model = DockModel {
            items: (0..5)
                .map(|i| DockItem {
                    key: ItemKey::App(format!("app{i}")),
                    label: format!("App {i}"),
                    pinned: true,
                    windows: vec![],
                })
                .collect(),
            separators: Vec::new(),
        };
        let rest = rest_centers(&model, &m);
        let sizes = target_sizes(&model, Some(rest[2]), &m);
        assert_eq!(sizes[2], m.magnified_size);
        assert!(sizes[1] > m.icon_size && sizes[3] > m.icon_size);
        assert!(
            (sizes[1] - sizes[3]).abs() < 1e-3,
            "symmetric around the pointer"
        );
        assert_eq!(target_sizes(&model, None, &m), vec![m.icon_size; 5]);
    }

    #[test]
    fn the_dock_rises_by_whatever_part_of_the_taskbar_is_on_screen() {
        use crate::geometry::Rect;
        let monitor = Rect::new(0, 0, 1024, 768);
        let bar = |top| Some(Rect::new(0, top, 1024, top + 48));
        assert_eq!(
            taskbar_lift(monitor, bar(766)),
            0,
            "auto-hidden: 2 px sliver"
        );
        assert_eq!(taskbar_lift(monitor, bar(720)), 48, "fully revealed");
        assert_eq!(
            taskbar_lift(monitor, Some(Rect::new(0, 748, 1024, 768))),
            20,
            "mid-slide"
        );
        assert_eq!(taskbar_lift(monitor, None), 0, "Explorer not running");
        assert_eq!(
            taskbar_lift(monitor, Some(Rect::new(0, 0, 1024, 48))),
            0,
            "taskbar on top edge"
        );
        assert_eq!(
            taskbar_lift(monitor, Some(Rect::new(0, 100, 1024, 768))),
            0,
            "nonsense"
        );
    }

    #[test]
    fn hit_testing_covers_icons_and_the_gaps_between_them() {
        let m = Metrics::default();
        let layout = layout_with(&[48.0, 48.0, 48.0], &[], &m);
        let c1 = layout.slots[1].center_x;
        assert_eq!(hit_test(&layout, c1, &m), Some(1));
        assert_eq!(
            hit_test(&layout, c1 + 24.0 + m.item_gap / 2.0 - 0.1, &m),
            Some(1)
        );
        assert_eq!(
            hit_test(&layout, c1 + 24.0 + m.item_gap / 2.0 + 0.1, &m),
            Some(2)
        );
        assert_eq!(hit_test(&layout, 10_000.0, &m), None);
    }

    #[test]
    fn the_spring_settles_on_its_target_without_overshooting_much() {
        let mut s = Spring::at(48.0);
        let mut peak = s.value;
        for _ in 0..120 {
            s.step(72.0, SpringParams::DOCK_MAGNIFY, 1.0 / 60.0);
            peak = peak.max(s.value);
        }
        assert!(s.is_settled(72.0), "settled within two seconds: {s:?}");
        assert!(peak < 72.0 + 3.0, "overshoot under 3px, was {peak}");
    }

    #[test]
    fn a_long_frame_does_not_blow_the_spring_up() {
        let mut s = Spring::at(48.0);
        s.step(72.0, SpringParams::DOCK_MAGNIFY, 0.5);
        assert!(
            s.value.is_finite() && s.value < 80.0 && s.value > 40.0,
            "{s:?}"
        );
    }

    #[test]
    fn the_window_is_tall_enough_for_magnified_icons() {
        let m = Metrics::default();
        assert!(m.window_height() >= m.slab_height() + (m.magnified_size - m.icon_size));
        assert!(
            m.reserved_height() < m.window_height(),
            "magnification overlaps apps, as on macOS"
        );
    }
}
