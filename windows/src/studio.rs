mod blur;
mod layout;
use crate::{editor::SourceList, outputs::Outputs};
pub use layout::{Effects, Layout, Row, Scope};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use crate::transition::Transition;

// Site numbers are persisted in settings and Windows credential names.
pub const TIKTOK: usize = 4;
pub const SITES: [&str; 5] = ["Record only", "Twitch", "YouTube", "Custom", "TikTok LIVE"];
pub const TIERS: [&str; 3] = ["Potato", "Normal", "Strong"];
pub const SECONDS: [u32; 8] = [0, 15, 30, 60, 120, 180, 300, 600];
pub const TIMES: [&str; 8] = [
    "Off", "15 s", "30 s", "60 s", "2 min", "3 min", "5 min", "10 min",
];
pub const LIMIT: [usize; 3] = [3, 5, 7];
pub const MAX_SCENES: usize = 48;
pub const MAX_OVERLAYS: usize = 8;
pub const MAX_VIDEOS: usize = 8;
pub const MAX_LAYERS: usize = MAX_OVERLAYS + MAX_VIDEOS;

/// Monitor device names and camera symbolic links are stable across launches.
/// Browser inputs can store a Windows-protected configuration in device.
/// Plain addresses, window handles and titles stay in the current session.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VideoSource {
    pub kind: SourceList,
    pub device: String,
    pub name: String,
    #[serde(skip)]
    pub session: Option<(usize, String)>,
}

impl VideoSource {
    pub fn label(&self) -> &str {
        if let Some((_, name)) = &self.session {
            name
        } else if self.name.is_empty() {
            self.kind.label()
        } else {
            &self.name
        }
    }

    pub fn layer(self, count: usize) -> Layer {
        // Leave the previous picture visible and stagger additional inputs.
        let positions = if count == 0 {
            [Placement::FIT; 2]
        } else {
            let slot = (count - 1) % 4;
            [0.30, 0.48].map(|width| Placement {
                x: if slot.is_multiple_of(2) {
                    0.98 - width
                } else {
                    0.02
                },
                y: if slot < 2 { 0.66 } else { 0.03 },
                width,
                ..Placement::FIT
            })
        };
        Layer {
            layout: Layout::default(),
            effects: Effects::default(),
            group: None,
            source: Source::Video(self),
            visible: true,
            locked: false,
            positions,
        }
    }
}

fn primary_display() -> Layer {
    VideoSource {
        kind: SourceList::Displays,
        name: "Primary display".into(),
        device: String::new(),
        session: None,
    }
    .layer(0)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Source {
    Video(VideoSource),
    Text(String),
    Picture(PathBuf),
    Audience(Feed),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Feed {
    Chat,
    Alerts,
}
impl Feed {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat overlay",
            Self::Alerts => "Alert overlay",
        }
    }
    pub fn aspect(self) -> f32 {
        // Reserve a fixed chat box so wrapped messages grow upwards.
        match self {
            Self::Chat => {
                crate::audience::chat::WIDTH as f32 / crate::audience::chat::HEIGHT as f32
            }
            Self::Alerts => 600. / 80.,
        }
    }
    pub fn layer(self, anchor: usize) -> Layer {
        let positions = [(0.41, 16. / 9.), (0.9, 9. / 16.)].map(|(width, ratio)| {
            let x = match anchor % 3 {
                0 => 0.025,
                2 => 0.975 - width,
                _ => (1. - width) / 2.,
            };
            let h = width * ratio / self.aspect();
            let y = match anchor / 3 {
                0 => 0.04,
                1 => (1. - h) / 2.,
                _ => 0.96 - h,
            };
            Placement {
                x,
                y,
                width,
                ..Placement::FIT
            }
        });
        Layer {
            layout: Layout::default(),
            effects: Effects::default(),
            group: None,
            source: Source::Audience(self),
            visible: true,
            locked: false,
            positions,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Layer {
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub effects: Effects,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u8>,
    pub source: Source,
    pub visible: bool,
    pub locked: bool,
    // Separate normalised positions, one shared source. The wide layout is always present.
    pub positions: [Placement; 2],
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Placement {
    // Position of the visible top left and width of the uncropped source.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// Zero follows the natural aspect ratio. A stretch sets both dimensions.
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub orientation: crate::transform::Orientation,
    #[serde(default)]
    pub crop: Crop,
}

/// Fractions of the original source, independent of preview and output resolution.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}
impl Layer {
    pub fn id(&self, index: usize) -> crate::transform::SourceId {
        use crate::transform::SourceId;
        if self.video().is_some() {
            SourceId::Video(index)
        } else {
            SourceId::Layer(index)
        }
    }
    pub fn video(&self) -> Option<&VideoSource> {
        if let Source::Video(input) = &self.source {
            Some(input)
        } else {
            None
        }
    }

    pub fn name(&self) -> &str {
        match &self.source {
            Source::Video(input) => input.label(),
            Source::Text(text) => text,
            Source::Audience(feed) => feed.label(),
            Source::Picture(path) => path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("Picture"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs: Option<crate::obs::Link>,
    #[serde(default)]
    pub shortcut: Option<crate::keys::Binding>,
    #[serde(default)]
    pub icon: usize,
    pub name: String,
    // Read the old, implicit display transform only during migration.
    #[serde(default, rename = "capture", skip_serializing)]
    legacy_capture: [Option<Placement>; 2],
    /// Frontmost first, including live video inputs.
    pub layers: Vec<Layer>,
}
impl Scene {
    pub fn videos(&self) -> impl DoubleEndedIterator<Item = (usize, &VideoSource)> {
        self.layers
            .iter()
            .enumerate()
            .filter_map(|(i, l)| l.video().map(|v| (i, v)))
    }
    pub fn overlay_room(&self) -> bool {
        self.layers.len() - self.videos().count() < MAX_OVERLAYS
    }
    pub fn has_feed_on(&self, feed: Feed, side: usize) -> bool {
        self.layers
            .iter()
            .any(|layer| layer.on(side) && layer.source == Source::Audience(feed))
    }
    pub fn has_feed(&self, feed: Feed) -> bool {
        self.layers
            .iter()
            .any(|layer| layer.source == Source::Audience(feed))
    }
    pub fn add_feed(&mut self, feed: Feed, anchor: usize) -> bool {
        if !self.overlay_room() || self.has_feed(feed) {
            return false;
        }
        self.layers.insert(0, feed.layer(anchor));
        true
    }
    pub fn new(name: String) -> Self {
        Self {
            name,
            obs: None,
            shortcut: None,
            icon: 0,
            legacy_capture: [None; 2],
            layers: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub audio: u32,
}
impl Quality {
    pub fn rate(&self) -> String {
        format!("{} Mbps", self.bitrate as f32 / 1e6)
    }
}

pub const ACCENTS: [u32; 6] = [0xc9f569, 0x70e2c2, 0x88d7ff, 0xc3acff, 0xff9fbb, 0xffc478];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub accent: usize,
    pub font: usize,
    pub scale: u8,
    pub darkness: u8,
    #[serde(alias = "glass")]
    pub transparency: u8,
    pub frosted: bool,
    // Legacy "rounded" was on even for untouched profiles. Start the new
    // desktop controls square on upgrade, including those profiles.
    pub rounded_controls: bool,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            accent: 0,
            font: 0,
            scale: 100,
            darkness: 0,
            transparency: 0,
            frosted: false,
            rounded_controls: false,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Backdrop {
    #[default]
    Opaque,
    Clear,
    Acrylic,
}
impl Appearance {
    pub fn backdrop(&self) -> Backdrop {
        match (self.transparency, self.frosted) {
            (0, _) => Backdrop::Opaque,
            (_, false) => Backdrop::Clear,
            (_, true) => Backdrop::Acrylic,
        }
    }
    pub fn normalise(&mut self) {
        self.accent = self.accent.min(ACCENTS.len() - 1);
        self.font = self.font.min(2);
        self.scale = self.scale.clamp(80, 140);
        self.darkness = self.darkness.min(100);
        self.transparency = self.transparency.min(100);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Studio {
    pub appearance: Appearance,
    pub plugins: crate::obs::Plugins,
    pub outputs: Outputs,
    pub audience: crate::audience::Settings,
    pub shortcuts: crate::keys::Shortcuts,
    #[serde(skip_serializing)]
    site: usize,
    pub tier: usize,
    pub replay: usize,
    /// Settings and PC check model simultaneous outputs. Only the explicit
    /// Record action may enable full files in an actual session plan.
    #[serde(skip)]
    pub full: bool,
    pub device: bool,
    pub mic: bool,
    pub clean: bool,
    pub game: bool,
    pub strong: bool,
    pub gains: [u8; 2],
    pub vertical: bool,
    pub preview: bool,
    pub preview_lines: u32,
    pub microphone: String,
    pub desktop_output: String,
    pub desktop_for_window: bool,
    pub routing: crate::sound::routing::Routing,
    pub listen_output: Option<String>,
    pub hide_on_primary: bool,
    pub cursor: bool,
    #[serde(skip_serializing)]
    server: String,
    // Distinguish legacy overlay-only saves from intentionally empty scenes.
    #[serde(default)]
    layered_video: bool,
    #[serde(default)]
    wrapped_chat: bool,
    #[serde(default, deserialize_with = "crate::panels::Layout::read")]
    pub panels: crate::panels::Layout,
    pub transition: Transition,
    pub scenes: Vec<Scene>,
    pub active: usize,
}
impl Default for Studio {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            plugins: Default::default(),
            outputs: Default::default(),
            audience: Default::default(),
            shortcuts: Default::default(),
            site: 0,
            tier: 0,
            replay: 0,
            full: true,
            device: true,
            mic: false,
            clean: false,
            game: false,
            strong: false,
            gains: [100, 100],
            vertical: false,
            preview: true,
            preview_lines: 0,
            microphone: String::new(),
            desktop_output: String::new(),
            desktop_for_window: false,
            routing: Default::default(),
            listen_output: None,
            hide_on_primary: false,
            cursor: true,
            server: String::new(),
            layered_video: true,
            wrapped_chat: true,
            panels: Default::default(),
            transition: Transition::default(),
            scenes: vec![Scene {
                layers: vec![primary_display()],
                ..Scene::new("Scene 1".into())
            }],
            active: 0,
        }
    }
}
impl Studio {
    pub fn read(data: &str, suggest: impl FnOnce() -> usize) -> Self {
        let mut s = if let Ok(saved) = serde_json::from_str::<Self>(data) {
            saved
        } else {
            // Migrate the first Win32 build. Keys remain in Credential Manager.
            let mut lines = data.lines();
            let mut fields = lines
                .next()
                .unwrap_or("")
                .split_whitespace()
                .map(|s| s.parse::<usize>().ok());
            let site = fields.next().flatten().unwrap_or(0);
            let tier = fields.next().flatten().unwrap_or_else(suggest);
            let replay = fields.next().flatten().unwrap_or(0);
            let flags = fields
                .next()
                .flatten()
                .unwrap_or(if tier == 0 { 3 } else { 19 });
            Self {
                site,
                tier,
                replay,
                device: flags & 2 != 0,
                game: flags & 4 != 0,
                mic: flags & 8 != 0,
                clean: flags & 16 != 0,
                strong: flags & 32 != 0,
                server: lines.next().unwrap_or("").into(),
                ..Self::default()
            }
        };
        if s.site != 0 {
            s.outputs.streams[0].site = s.site;
            s.outputs.streams[0].server = std::mem::take(&mut s.server);
            s.site = 0;
        }
        if !s.layered_video {
            for scene in &mut s.scenes {
                if scene.videos().next().is_none() {
                    let mut display = primary_display();
                    display.positions = scene.legacy_capture.map(|p| p.unwrap_or(Placement::FIT));
                    scene.layers.push(display);
                }
            }
            s.layered_video = true;
        }
        if !s.wrapped_chat {
            // Preserve the lower edge of existing bottom-aligned chat sources.
            for layer in s.scenes.iter_mut().flat_map(|scene| &mut scene.layers) {
                if layer.source == Source::Audience(Feed::Chat) {
                    for (p, ratio) in layer.positions.iter_mut().zip([16. / 9., 9. / 16.]) {
                        let growth = p.width * ratio * (1. / Feed::Chat.aspect() - 0.2);
                        p.y = (p.y - growth * (1. - p.crop.top - p.crop.bottom)).max(0.);
                    }
                }
            }
            s.wrapped_chat = true;
        }
        if s.tier == 2 {
            s.outputs.keep_shared_twitch_format();
        }
        s.normalise();
        // Earlier versions enabled overlays for every scene. Convert once, never
        // displacing an existing layer or reviving a removed source on restart.
        let chat = std::mem::take(&mut s.audience.overlay.chat);
        let alerts = std::mem::take(&mut s.audience.overlay.alerts);
        let anchor = s.audience.overlay.anchor;
        for scene in &mut s.scenes {
            if alerts {
                scene.add_feed(Feed::Alerts, anchor);
            }
            if chat {
                scene.add_feed(Feed::Chat, if alerts { (anchor + 6) % 9 } else { anchor });
            }
        }
        s
    }
    pub fn visible_videos(&self) -> impl DoubleEndedIterator<Item = (usize, &VideoSource)> {
        self.videos_for_layout(self.vertical)
    }
    pub fn videos_for_layout(
        &self,
        vertical: bool,
    ) -> impl DoubleEndedIterator<Item = (usize, &VideoSource)> {
        // Preserve the horizontal Selected app when a vertical-only window
        // is added. Include each linked source only once for capture.
        let scene = self.scene();
        scene
            .order(0)
            .filter(|&i| scene.layers[i].shown(0))
            .chain(scene.order(1).filter(move |&i| {
                vertical && scene.layers[i].shown(1) && !scene.layers[i].shown(0)
            }))
            .filter_map(|i| scene.layers[i].video().map(|v| (i, v)))
    }

    pub fn app_audio(&self) -> Option<&VideoSource> {
        self.visible_videos()
            .map(|(_, v)| v)
            .find(|v| v.kind.app_audio())
    }

    pub fn audience_options(&self) -> crate::audience::Options {
        self.overlay_for_layout(self.vertical)
    }
    fn overlay_for_layout(&self, vertical: bool) -> crate::audience::Options {
        let mut options = self.audience.overlay;
        let visible = |feed| {
            self.scene().layers.iter().any(|layer| {
                (layer.shown(0) || (vertical && layer.shown(1)))
                    && layer.source == Source::Audience(feed)
            })
        };
        options.chat = visible(Feed::Chat);
        options.alerts = visible(Feed::Alerts);
        options
    }
    pub fn audience_settings(&self) -> crate::audience::Settings {
        self.audience_for_layout(self.vertical)
    }
    pub fn audience_for_layout(&self, vertical: bool) -> crate::audience::Settings {
        let mut settings = self.audience.clone();
        settings.overlay = self.overlay_for_layout(vertical);
        settings
    }
    pub fn normalise(&mut self) {
        self.appearance.normalise();
        self.panels.normalise();
        if !matches!(self.preview_lines, 0 | 540 | 720 | 1080) {
            self.preview_lines = 0;
        }
        if self.microphone.len() > 2048 || self.microphone.contains('\0') {
            self.microphone.clear();
        }
        if self.desktop_output.len() > 2048 || self.desktop_output.contains('\0') {
            self.desktop_output.clear();
            self.device = false;
        }
        if self
            .listen_output
            .as_ref()
            .is_some_and(|id| id.len() > 2048 || id.contains('\0'))
        {
            self.listen_output = None;
        }
        self.audience.clean();
        self.tier = self.tier.min(TIERS.len() - 1);
        self.replay = self.replay.min(LIMIT[self.tier]);
        if self.tier == 0 || !self.clean {
            self.strong = false;
        }
        self.routing.normalise();
        self.outputs.normalise(self.tier);
        self.vertical |= self.outputs.has_vertical();
        for gain in &mut self.gains {
            *gain = (*gain).min(100);
        }
        if self.scenes.is_empty() {
            self.scenes = Self::default().scenes;
        }
        self.scenes.truncate(MAX_SCENES);
        self.plugins.modules.truncate(crate::obs::MAX_MODULES);
        self.active = self.active.min(self.scenes.len() - 1);
        for scene in &mut self.scenes {
            scene.icon = scene.icon.min(crate::keys::ICONS.len() - 1);
            let (mut video, mut overlays) = (0, 0);
            scene.layers.retain(|l| {
                if l.video().is_some() {
                    video += 1;
                    video <= MAX_VIDEOS
                } else {
                    overlays += 1;
                    overlays <= MAX_OVERLAYS
                }
            });
            scene.prune_groups();
            for layer in &mut scene.layers {
                layer.effects = layer.effects.bounded();
                let video = layer.video().is_some();
                for item in &mut layer.positions {
                    if !video || *item != Placement::FIT {
                        item.normalise(video);
                    }
                }
            }
        }
    }
    pub fn scene(&self) -> &Scene {
        &self.scenes[self.active]
    }
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scenes[self.active]
    }
    pub fn add_layer(&mut self, source: Source) {
        self.insert_layer(source, Scope::Linked);
    }

    pub fn insert_layer(&mut self, source: Source, scope: Scope) {
        let scene = self.scene_mut();
        let included =
            |layer: &Layer| scope == Scope::Linked || layer.linked() || layer.layout.scope == scope;
        if let Source::Video(v) = source {
            if scene.videos().count() < MAX_VIDEOS {
                let count = scene
                    .videos()
                    .filter(|(i, _)| included(&scene.layers[*i]))
                    .count();
                let mut layer = v.layer(count);
                layer.layout.scope = scope;
                scene.layers.insert(0, layer);
            }
            return;
        }
        if !scene.overlay_room() {
            return;
        }
        let overlay = scene
            .layers
            .iter()
            .filter(|l| l.video().is_none() && included(l))
            .count();
        scene.layers.insert(
            0,
            Layer {
                layout: Layout::default(),
                effects: Effects::default(),
                group: None,
                source,
                visible: true,
                locked: false,
                positions: Placement::overlay(overlay),
            },
        );
        scene.layers[0].layout.scope = scope;
    }
}
impl Placement {
    pub(crate) fn overlay(index: usize) -> [Placement; 2] {
        let y = 0.07 + index as f32 * 0.06;
        [
            Placement {
                x: 0.05,
                y,
                width: 0.32,
                ..Placement::FIT
            },
            Placement {
                x: 0.1,
                y,
                width: 0.80,
                ..Placement::FIT
            },
        ]
    }
}
pub fn valid_server(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("rtmp://")
        .or_else(|| url.strip_prefix("rtmps://"))
    else {
        return false;
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (domain, port) = if host.starts_with('[') {
        let Some((address, port)) = host.split_once(']') else {
            return false;
        };
        if address[1..].parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        if port.is_empty() {
            (address, None)
        } else if let Some(p) = port.strip_prefix(':') {
            (address, Some(p))
        } else {
            return false;
        }
    } else {
        let mut parts = host.splitn(2, ':');
        let domain = parts.next().unwrap_or("");
        if !domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        {
            return false;
        }
        (domain, parts.next())
    };
    !domain.is_empty()
        && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|v| v > 0))
        && !path.trim_matches('/').is_empty()
        && !url.contains(['?', '#', '@', '\\'])
        && !url.contains(char::is_whitespace)
        && !url.contains(char::is_control)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upgrades_prefs_and_caps_twitch() {
        let mut s = Studio::read("1 2 7 59\nrtmps://studio.test/live", || panic!());
        assert_eq!(s.quality().bitrate, 6_000_000);
        assert!(s.strong && s.full && s.mic && s.device);
        s.tier = 0;
        s.normalise();
        assert_eq!(SECONDS[s.replay], 60);
        assert!(!s.strong);
        s.vertical = true;
        assert_eq!(s.quality().height, 720);
    }
    #[test]
    fn validates_servers() {
        for u in [
            "rtmp://127.0.0.1:1935/live",
            "rtmps://[::1]:443/live",
            "rtmps://example.com/app",
        ] {
            assert!(valid_server(u))
        }
        for u in [
            "http://studio/live",
            "rtmp://:1234/app",
            "rtmp://a:0/app",
            "rtmps://a/live?token=key",
            "rtmp://user:pass@studio/live",
            "rtmp://bad host/live",
        ] {
            assert!(!valid_server(u))
        }
    }
}
