//! Panels (Control Center, Notification Center): their layout, hit-testing and the actions a
//! click means. Pure logic; `lumen-panels` draws it and talks to Windows (`knowledge.md` #36).

/// A rectangle in logical pixels, relative to the panel's top-left.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Box2 {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// Which panel a message from the bar asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    ControlCenter,
    NotificationCenter,
}

impl PanelKind {
    /// The `WM_APP`-relative code the bar posts to the panels window.
    pub fn code(self) -> u32 {
        match self {
            PanelKind::ControlCenter => 10,
            PanelKind::NotificationCenter => 11,
        }
    }
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            10 => Some(PanelKind::ControlCenter),
            11 => Some(PanelKind::NotificationCenter),
            _ => None,
        }
    }
}

/// Metrics shared by both panels (logical pixels).
pub const PANEL_WIDTH: f32 = 336.0;
pub const PANEL_PADDING: f32 = 12.0;
pub const PANEL_GAP: f32 = 8.0;
pub const PANEL_RADIUS: f32 = 16.0;
pub const TILE_HEIGHT: f32 = 62.0;
pub const SLIDER_HEIGHT: f32 = 52.0;
pub const ROW_HEIGHT: f32 = 40.0;
pub const NOW_PLAYING_HEIGHT: f32 = 76.0;

/// Radios and similar things that can be on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Wifi,
    Bluetooth,
    DarkMode,
    Focus,
}

/// A part of the Control Center that opens into a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Wifi,
    Bluetooth,
    Sound,
}

/// What a click or drag in the Control Center means.
#[derive(Clone, Debug, PartialEq)]
pub enum CcAction {
    Toggle(Toggle),
    /// Open or close a section's list (the chevron on a tile).
    Expand(Section),
    SetVolume(f32),
    ToggleMute,
    SetBrightness(f32),
    SetAppVolume {
        index: usize,
        value: f32,
    },
    PickOutput(usize),
    PlayPause,
    Previous,
    Next,
    /// Open this Windows settings page (connecting to a network or pairing needs Windows' UI).
    OpenSettings(&'static str),
}

/// The media session shown in the Now Playing tile.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// One entry of an expanded section's list.
#[derive(Clone, Debug, PartialEq)]
pub struct ListEntry {
    pub title: String,
    pub subtitle: String,
    pub selected: bool,
    /// For per-app volume rows: 0.0–1.0; `None` for plain rows.
    pub level: Option<f32>,
}

/// Everything the Control Center shows. `None` means "this PC cannot do that": the control is
/// left out, not greyed (`plan.md` Phase 3: hide what does not work).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ControlCenterModel {
    pub wifi: Option<bool>,
    pub wifi_name: Option<String>,
    pub bluetooth: Option<bool>,
    pub dark_mode: bool,
    pub focus: bool,
    /// Master volume 0.0–1.0 and mute.
    pub volume: Option<(f32, bool)>,
    pub output_name: Option<String>,
    pub brightness: Option<f32>,
    pub now_playing: Option<NowPlaying>,
    pub expanded: Option<Section>,
    pub networks: Vec<ListEntry>,
    pub devices: Vec<ListEntry>,
    pub outputs: Vec<ListEntry>,
    pub app_volumes: Vec<ListEntry>,
}

/// What a placed element draws as.
#[derive(Clone, Debug, PartialEq)]
pub enum CcShape {
    Tile {
        toggle: Toggle,
        title: String,
        subtitle: String,
        on: bool,
    },
    /// The small chevron at a tile's right edge.
    Chevron(Section),
    Slider {
        label: &'static str,
        value: f32,
        kind: SliderKind,
        muted: bool,
    },
    SectionTitle(String),
    Row {
        title: String,
        subtitle: String,
        selected: bool,
        level: Option<f32>,
    },
    NowPlaying(NowPlaying),
    Transport {
        playing: bool,
    },
    Hint(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKind {
    Volume,
    Brightness,
    App(usize),
}

/// One laid-out element: where it is, what it draws, and what clicking it does.
#[derive(Clone, Debug, PartialEq)]
pub struct CcElement {
    pub bounds: Box2,
    pub shape: CcShape,
    pub action: Option<CcAction>,
}

/// The slider's track inside its bounds: inset from the sides, centred in the lower half.
pub fn slider_track(b: Box2) -> Box2 {
    Box2::new(b.x + 14.0, b.y + b.h - 22.0, b.w - 28.0, 8.0)
}

/// 0.0–1.0 for an x position along a slider's track, clamped.
pub fn slider_value(b: Box2, x: f32) -> f32 {
    let t = slider_track(b);
    ((x - t.x) / t.w).clamp(0.0, 1.0)
}

/// How a list row maps to its action and slider kind.
type PickFn = dyn Fn(usize, &ListEntry) -> (Option<CcAction>, SliderKind);

/// Lay the Control Center out top to bottom. Returns the elements and the panel's height.
pub fn layout_control_center(m: &ControlCenterModel) -> (Vec<CcElement>, f32) {
    let inner = PANEL_WIDTH - 2.0 * PANEL_PADDING;
    let half = (inner - PANEL_GAP) / 2.0;
    let mut out = Vec::new();
    let mut y = PANEL_PADDING;
    let mut tiles: Vec<(Toggle, String, String, bool, Option<Section>)> = Vec::new();
    if let Some(on) = m.wifi {
        let sub = if on {
            m.wifi_name.clone().unwrap_or_else(|| "On".into())
        } else {
            "Off".into()
        };
        tiles.push((Toggle::Wifi, "Wi-Fi".into(), sub, on, Some(Section::Wifi)));
    }
    if let Some(on) = m.bluetooth {
        tiles.push((
            Toggle::Bluetooth,
            "Bluetooth".into(),
            if on { "On" } else { "Off" }.into(),
            on,
            Some(Section::Bluetooth),
        ));
    }
    tiles.push((
        Toggle::Focus,
        "Focus".into(),
        if m.focus { "On" } else { "Off" }.into(),
        m.focus,
        None,
    ));
    tiles.push((
        Toggle::DarkMode,
        "Appearance".into(),
        if m.dark_mode { "Dark" } else { "Light" }.into(),
        m.dark_mode,
        None,
    ));
    for (i, (toggle, title, subtitle, on, section)) in tiles.iter().enumerate() {
        let (col, row) = (i % 2, i / 2);
        let bounds = Box2::new(
            PANEL_PADDING + col as f32 * (half + PANEL_GAP),
            y + row as f32 * (TILE_HEIGHT + PANEL_GAP),
            half,
            TILE_HEIGHT,
        );
        out.push(CcElement {
            bounds,
            shape: CcShape::Tile {
                toggle: *toggle,
                title: title.clone(),
                subtitle: subtitle.clone(),
                on: *on,
            },
            action: Some(CcAction::Toggle(*toggle)),
        });
        if let Some(section) = section {
            let chev = Box2::new(bounds.x + bounds.w - 30.0, bounds.y, 30.0, bounds.h);
            out.push(CcElement {
                bounds: chev,
                shape: CcShape::Chevron(*section),
                action: Some(CcAction::Expand(*section)),
            });
        }
    }
    y += tiles.len().div_ceil(2) as f32 * (TILE_HEIGHT + PANEL_GAP);

    let list = |out: &mut Vec<CcElement>,
                y: &mut f32,
                title: &str,
                entries: &[ListEntry],
                pick: &PickFn,
                hint: &str| {
        out.push(CcElement {
            bounds: Box2::new(PANEL_PADDING, *y, inner, 24.0),
            shape: CcShape::SectionTitle(title.into()),
            action: None,
        });
        *y += 26.0;
        if entries.is_empty() {
            out.push(CcElement {
                bounds: Box2::new(PANEL_PADDING, *y, inner, ROW_HEIGHT),
                shape: CcShape::Hint(hint.into()),
                action: None,
            });
            *y += ROW_HEIGHT;
        }
        for (i, e) in entries.iter().enumerate() {
            let (action, kind) = pick(i, e);
            let height = if e.level.is_some() {
                SLIDER_HEIGHT
            } else {
                ROW_HEIGHT
            };
            let bounds = Box2::new(PANEL_PADDING, *y, inner, height);
            let shape = match e.level {
                Some(v) => CcShape::Slider {
                    label: "",
                    value: v,
                    kind,
                    muted: false,
                },
                None => CcShape::Row {
                    title: e.title.clone(),
                    subtitle: e.subtitle.clone(),
                    selected: e.selected,
                    level: None,
                },
            };
            out.push(CcElement {
                bounds,
                shape,
                action,
            });
            *y += height;
        }
        *y += PANEL_GAP;
    };

    if m.expanded == Some(Section::Wifi) {
        list(
            &mut out,
            &mut y,
            "Wi-Fi networks",
            &m.networks,
            &|_, _| {
                (
                    Some(CcAction::OpenSettings("ms-settings:network-wifi")),
                    SliderKind::Volume,
                )
            },
            "No networks in range",
        );
    }
    if m.expanded == Some(Section::Bluetooth) {
        list(
            &mut out,
            &mut y,
            "Bluetooth devices",
            &m.devices,
            &|_, _| {
                (
                    Some(CcAction::OpenSettings("ms-settings:bluetooth")),
                    SliderKind::Volume,
                )
            },
            "No paired devices",
        );
    }

    if let Some(b) = m.brightness {
        out.push(CcElement {
            bounds: Box2::new(PANEL_PADDING, y, inner, SLIDER_HEIGHT),
            shape: CcShape::Slider {
                label: "Display",
                value: b,
                kind: SliderKind::Brightness,
                muted: false,
            },
            action: Some(CcAction::SetBrightness(b)),
        });
        y += SLIDER_HEIGHT + PANEL_GAP;
    }
    if let Some((v, muted)) = m.volume {
        out.push(CcElement {
            bounds: Box2::new(PANEL_PADDING, y, inner, SLIDER_HEIGHT),
            shape: CcShape::Slider {
                label: "Sound",
                value: v,
                kind: SliderKind::Volume,
                muted,
            },
            action: Some(CcAction::SetVolume(v)),
        });
        let chev = Box2::new(PANEL_PADDING + inner - 30.0, y, 30.0, 26.0);
        out.push(CcElement {
            bounds: chev,
            shape: CcShape::Chevron(Section::Sound),
            action: Some(CcAction::Expand(Section::Sound)),
        });
        y += SLIDER_HEIGHT + PANEL_GAP;
        if m.expanded == Some(Section::Sound) {
            list(
                &mut out,
                &mut y,
                "Output",
                &m.outputs,
                &|i, _| (Some(CcAction::PickOutput(i)), SliderKind::Volume),
                "No other outputs",
            );
            list(
                &mut out,
                &mut y,
                "App volume",
                &m.app_volumes,
                &|i, _| {
                    (
                        Some(CcAction::SetAppVolume {
                            index: i,
                            value: 0.0,
                        }),
                        SliderKind::App(i),
                    )
                },
                "No app is playing sound",
            );
        }
    }
    if let Some(np) = &m.now_playing {
        out.push(CcElement {
            bounds: Box2::new(PANEL_PADDING, y, inner, NOW_PLAYING_HEIGHT),
            shape: CcShape::NowPlaying(np.clone()),
            action: None,
        });
        // Previous, play/pause, next across the tile's lower edge.
        let b = Box2::new(PANEL_PADDING, y + NOW_PLAYING_HEIGHT - 34.0, inner, 30.0);
        let third = inner / 3.0;
        for (i, action) in [CcAction::Previous, CcAction::PlayPause, CcAction::Next]
            .into_iter()
            .enumerate()
        {
            out.push(CcElement {
                bounds: Box2::new(b.x + i as f32 * third, b.y, third, b.h),
                shape: CcShape::Transport {
                    playing: np.playing,
                },
                action: Some(action),
            });
        }
        y += NOW_PLAYING_HEIGHT + PANEL_GAP;
    }
    (out, y - PANEL_GAP + PANEL_PADDING)
}

/// The action for a press at (`x`, `y`): sliders turn the position into their value. A chevron
/// wins over the tile beneath it.
pub fn cc_hit(elements: &[CcElement], x: f32, y: f32) -> Option<CcAction> {
    let el = elements
        .iter()
        .rev()
        .find(|e| e.bounds.contains(x, y) && e.action.is_some())?;
    Some(match (&el.shape, el.action.clone()?) {
        // The speaker at the left end mutes, as on the Mac.
        (
            CcShape::Slider {
                kind: SliderKind::Volume,
                ..
            },
            _,
        ) if x < el.bounds.x + 26.0 && y < el.bounds.y + el.bounds.h - 24.0 => CcAction::ToggleMute,
        (
            CcShape::Slider {
                kind: SliderKind::Volume,
                ..
            },
            _,
        ) => CcAction::SetVolume(slider_value(el.bounds, x)),
        (
            CcShape::Slider {
                kind: SliderKind::Brightness,
                ..
            },
            _,
        ) => CcAction::SetBrightness(slider_value(el.bounds, x)),
        (
            CcShape::Slider {
                kind: SliderKind::App(i),
                ..
            },
            _,
        ) => CcAction::SetAppVolume {
            index: *i,
            value: slider_value(el.bounds, x),
        },
        (_, action) => action,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> ControlCenterModel {
        ControlCenterModel {
            wifi: Some(true),
            wifi_name: Some("Home".into()),
            bluetooth: Some(false),
            dark_mode: true,
            volume: Some((0.5, false)),
            brightness: Some(0.8),
            now_playing: Some(NowPlaying {
                title: "Song".into(),
                artist: "Band".into(),
                playing: true,
            }),
            ..ControlCenterModel::default()
        }
    }

    #[test]
    fn a_pc_without_radios_brightness_or_audio_shows_only_what_it_can() {
        let (els, h) = layout_control_center(&ControlCenterModel::default());
        let tiles: Vec<_> = els
            .iter()
            .filter(|e| matches!(e.shape, CcShape::Tile { .. }))
            .collect();
        assert_eq!(tiles.len(), 2, "Focus and Appearance always work");
        assert!(!els
            .iter()
            .any(|e| matches!(e.shape, CcShape::Slider { .. } | CcShape::NowPlaying(_))));
        assert!(h < 160.0);
    }

    #[test]
    fn a_full_laptop_lays_out_without_overlap_inside_the_panel() {
        let (els, h) = layout_control_center(&full());
        for e in &els {
            assert!(
                e.bounds.x >= 0.0 && e.bounds.x + e.bounds.w <= PANEL_WIDTH + 0.01,
                "{:?}",
                e.shape
            );
            assert!(e.bounds.bottom() <= h + 0.01, "{:?}", e.shape);
        }
        let tiles: Vec<_> = els
            .iter()
            .filter(|e| matches!(e.shape, CcShape::Tile { .. }))
            .map(|e| e.bounds)
            .collect();
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                assert!(
                    a.x + a.w <= b.x + 0.01
                        || b.x + b.w <= a.x + 0.01
                        || a.bottom() <= b.y + 0.01
                        || b.bottom() <= a.y + 0.01
                );
            }
        }
    }

    #[test]
    fn tiles_toggle_and_chevrons_expand() {
        let (els, _) = layout_control_center(&full());
        let wifi = els
            .iter()
            .find(|e| {
                matches!(
                    e.shape,
                    CcShape::Tile {
                        toggle: Toggle::Wifi,
                        ..
                    }
                )
            })
            .unwrap();
        assert_eq!(
            cc_hit(&els, wifi.bounds.x + 10.0, wifi.bounds.y + 10.0),
            Some(CcAction::Toggle(Toggle::Wifi))
        );
        let chev = els
            .iter()
            .find(|e| matches!(e.shape, CcShape::Chevron(Section::Wifi)))
            .unwrap();
        assert_eq!(
            cc_hit(&els, chev.bounds.x + 5.0, chev.bounds.y + 5.0),
            Some(CcAction::Expand(Section::Wifi))
        );
    }

    #[test]
    fn a_slider_press_gives_its_position_as_the_value() {
        let (els, _) = layout_control_center(&full());
        let vol = els
            .iter()
            .find(|e| {
                matches!(
                    e.shape,
                    CcShape::Slider {
                        kind: SliderKind::Volume,
                        ..
                    }
                )
            })
            .unwrap();
        let t = slider_track(vol.bounds);
        match cc_hit(&els, t.x + t.w * 0.25, t.y) {
            Some(CcAction::SetVolume(v)) => assert!((v - 0.25).abs() < 0.01),
            other => panic!("{other:?}"),
        }
        match cc_hit(&els, vol.bounds.x, t.y) {
            Some(CcAction::SetVolume(v)) => assert_eq!(v, 0.0),
            other => panic!("{other:?}"),
        }
        assert_eq!(slider_value(vol.bounds, 10_000.0), 1.0);
    }

    #[test]
    fn the_speaker_mutes() {
        let (els, _) = layout_control_center(&full());
        let vol = els
            .iter()
            .find(|e| {
                matches!(
                    e.shape,
                    CcShape::Slider {
                        kind: SliderKind::Volume,
                        ..
                    }
                )
            })
            .unwrap();
        assert_eq!(
            cc_hit(&els, vol.bounds.x + 10.0, vol.bounds.y + 8.0),
            Some(CcAction::ToggleMute)
        );
        assert!(matches!(
            cc_hit(
                &els,
                vol.bounds.x + 10.0,
                vol.bounds.y + vol.bounds.h - 18.0
            ),
            Some(CcAction::SetVolume(_))
        ));
    }

    #[test]
    fn transport_buttons_and_expansion_lists() {
        let mut m = full();
        m.expanded = Some(Section::Sound);
        m.outputs = vec![ListEntry {
            title: "Speakers".into(),
            subtitle: String::new(),
            selected: true,
            level: None,
        }];
        m.app_volumes = vec![ListEntry {
            title: "Edge".into(),
            subtitle: String::new(),
            selected: false,
            level: Some(0.3),
        }];
        let (els, _) = layout_control_center(&m);
        assert!(els
            .iter()
            .any(|e| e.action == Some(CcAction::PickOutput(0))));
        let app = els
            .iter()
            .find(|e| {
                matches!(
                    e.shape,
                    CcShape::Slider {
                        kind: SliderKind::App(0),
                        ..
                    }
                )
            })
            .unwrap();
        assert!(matches!(
            cc_hit(
                &els,
                app.bounds.x + 20.0,
                app.bounds.y + app.bounds.h - 18.0
            ),
            Some(CcAction::SetAppVolume { index: 0, .. })
        ));
        let actions: Vec<_> = els.iter().filter_map(|e| e.action.clone()).collect();
        for want in [CcAction::Previous, CcAction::PlayPause, CcAction::Next] {
            assert!(actions.contains(&want));
        }
    }

    #[test]
    fn panel_codes_round_trip() {
        for k in [PanelKind::ControlCenter, PanelKind::NotificationCenter] {
            assert_eq!(PanelKind::from_code(k.code()), Some(k));
        }
        assert_eq!(PanelKind::from_code(3), None);
    }
}
