//! Live audience data is separate from the stream keys and the media pipes.
//! Only the newest messages and alerts stay in memory, never in the settings.
pub mod chat;
use chat::{Author, ChatStyle, Motion};
pub mod controls;
mod desk;
mod stats;
pub use stats::Stats;
mod preview;
mod routing;
pub use routing::{OverlayRenderer, OverlayRouting, StreamTiles};
mod simulation;
pub use desk::{Command, Desk, Tab};
pub use simulation::Simulation;
mod design;
pub mod sound;
pub use design::{Design, Rule, Sound, KINDS};
mod events;
pub(crate) mod glass;
pub mod network;
mod paint;
pub use events::{subscriptions, twitch, youtube, youtube_streams, Page, Video};
pub use paint::{paint, paint_with, to_bgra, AlertRenderer, Tile, Tiles};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const TIKTOK_CHAT: usize = 3;
pub const ORIGINS: [&str; 4] = ["Twitch", "YouTube 1", "YouTube 2", "TikTok"];
pub const STYLES: [&str; 4] = ["Glass", "Classic", "Neon", "Minimal"];
pub const COLOURS: [u32; 5] = [0xc9f569, 0x92adff, 0xfb96c8, 0xffcb78, 0x64d9ac];
const HISTORY: usize = 200;
const SEEN: usize = 1024;
const WAITING: usize = 8;
pub const ROWS: usize = 5;

/// Choose exactly one source to avoid duplicate TikTok messages.
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum TikTokChat {
    #[default]
    Off,
    Username(String),
    TikFinity,
}

impl TikTokChat {
    pub fn from_username(text: &str) -> Result<Self, &'static str> {
        let input = text.trim();
        let name = input.strip_prefix('@').unwrap_or(input);
        if name.is_empty()
            || name.len() > 24
            || name.ends_with('.')
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
        {
            return Err("Enter a TikTok username, such as @yourchannel.");
        }
        Ok(Self::Username(name.to_owned()))
    }
    pub fn enabled(&self) -> bool {
        !matches!(self, Self::Off)
    }
    pub fn username(&self) -> Option<&str> {
        if let Self::Username(name) = self {
            Some(name)
        } else {
            None
        }
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    // Streamer.bot takes precedence over saved direct accounts. All secrets
    // (including the WebSocket password) belong to the OS vault.
    pub streamerbot: Option<network::StreamerBot>,
    pub tiktok: TikTokChat,
    pub videos: Vec<String>,
    pub twitch: bool,
    pub subscribers: [bool; 2],
    pub overlay: Options,
    pub chat_style: ChatStyle,
    pub rules: [Rule; 10],
}
impl Settings {
    pub fn clean(&mut self) {
        if self.streamerbot.as_ref().is_some_and(|bot| !bot.valid()) {
            self.streamerbot = None;
        }
        if let Some(name) = self.tiktok.username() {
            self.tiktok = TikTokChat::from_username(name).unwrap_or_default();
        }
        self.videos.retain(|v| valid_id(v));
        self.videos.truncate(2);
        self.videos.dedup();
        self.overlay.clean();
        self.chat_style.clean();
        for r in &mut self.rules {
            r.clean();
        }
    }
    pub fn configured(&self) -> bool {
        self.tiktok.enabled() || self.streamerbot.is_some() || self.direct_accounts()
    }
    pub fn direct_accounts(&self) -> bool {
        self.twitch || !self.videos.is_empty() || self.subscribers.contains(&true)
    }
    pub fn includes_twitch(&self) -> bool {
        self.twitch || self.streamerbot.is_some()
    }
}

#[derive(Copy, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Options {
    pub chat: bool,
    pub alerts: bool,
    pub simulcast: bool,
    pub style: usize,
    pub colour: usize,
    pub anchor: usize,
    pub seconds: u8,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            chat: false,
            alerts: false,
            simulcast: false,
            style: 0,
            colour: 0,
            anchor: 1,
            seconds: 6,
        }
    }
}
impl Options {
    pub fn permitted(&self, twitch_simulcast: bool) -> bool {
        (self.chat || self.alerts) && (!twitch_simulcast || self.simulcast)
    }
    pub fn clean(&mut self) {
        self.style = self.style.min(STYLES.len() - 1);
        self.colour = self.colour.min(COLOURS.len() - 1);
        self.anchor = self.anchor.min(8);
        self.seconds = self.seconds.clamp(2, 15);
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
pub fn video_ids(input: &str) -> Result<Vec<String>, &'static str> {
    const MSG: &str = "Enter one or two YouTube video IDs or watch links.";
    let mut ids = Vec::new();
    for token in input
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
    {
        let id = if valid_id(token) {
            token.to_owned()
        } else {
            let url = url::Url::parse(token).map_err(|_| MSG)?;
            if url.scheme() != "https"
                || url.port().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(MSG);
            }
            let path = url.path().trim_end_matches('/');
            match url.host_str().ok_or(MSG)? {
                "youtu.be" => path.strip_prefix('/').map(str::to_owned),
                "youtube.com" | "www.youtube.com" | "m.youtube.com" => match path {
                    "/watch" => url
                        .query_pairs()
                        .find(|(k, _)| k == "v")
                        .map(|(_, v)| v.into_owned()),
                    _ => path
                        .strip_prefix("/live/")
                        .or_else(|| path.strip_prefix("/shorts/"))
                        .or_else(|| path.strip_prefix("/embed/"))
                        .map(str::to_owned),
                },
                _ => None,
            }
            .filter(|s| valid_id(s))
            .ok_or(MSG)?
        };
        if !ids.contains(&id) {
            ids.push(id)
        }
        if ids.len() > 2 {
            return Err(MSG);
        }
    }
    Ok(ids)
}

/// Strip controls, directional overrides and extra whitespace from public text.
pub(crate) fn plain(s: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    for ch in s.chars().take(limit) {
        if ch.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if ch.is_control()
            || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200e}'|'\u{200f}')
        {
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(ch);
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    payment: Option<stats::Payment>,
    pub author: Author,
    pub emotes: Vec<(String, String)>,
    pub(super) received: Instant,
    pub kind: usize,
    pub source: usize,
    pub name: String,
    pub text: String,
    pub alert: String,
    id: String,
    user: String,
    // History and read-only TikTok comments stay off public overlays.
    recent: bool,
}
impl Line {
    pub fn example() -> Self {
        Self {
            payment: None,
            author: Author::default(),
            emotes: Vec::new(),
            received: Instant::now(),
            source: 1,
            kind: 9,
            name: "Nova".into(),
            alert: "sent a $5.00 Super Chat".into(),
            text: "Love the stream!".into(),
            user: String::new(),
            id: "example".into(),
            recent: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Message(Line),
    Remove(usize, String),
    Ban(usize, String),
    Clear(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Channel {
    pub count: Option<u64>,
    pub status: &'static str,
}

#[derive(Default)]
pub struct Board {
    history: stats::History,
    pub(super) destinations: [String; 3],
    pub(super) owners: [String; 2],
    pub revision: u64,
    pub subscriber_status: [&'static str; 2],
    pub channels: [Channel; ORIGINS.len()],
    pub chat: VecDeque<Arc<Line>>,
    pub alerts: VecDeque<Arc<Line>>,
    clock: Option<Instant>,
    newest: Option<(LineRef, Instant)>,
    ids: HashSet<(usize, String)>,
    order: VecDeque<(usize, String)>,
    queue: VecDeque<Arc<Line>>,
    showing: Option<(Arc<Line>, Instant)>,
}

pub type LineRef = Arc<Line>;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub subscriber_status: [&'static str; 2],
    pub channels: [Channel; ORIGINS.len()],
    pub lines: Vec<LineRef>,
    pub total: usize,
}
impl Snapshot {
    pub fn viewers(&self) -> Option<u64> {
        self.channels
            .iter()
            .filter_map(|s| s.count)
            .reduce(u64::saturating_add)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    pub design: Design,
    pub options: Options,
    pub alert: Option<LineRef>,
    pub messages: Vec<LineRef>,
    // Only an already displayed, still permitted line can scroll out.
    pub(crate) trailing: Vec<LineRef>,
    pub chat_style: ChatStyle,
    pub motion: Motion,
    alert_motion: paint::AlertMotion,
}
impl Board {
    pub fn page(&self, alerts: bool, offset: usize) -> Snapshot {
        let lines = if alerts { &self.alerts } else { &self.chat };
        Snapshot {
            channels: self.channels,
            subscriber_status: self.subscriber_status,
            lines: lines
                .iter()
                .rev()
                .skip(offset)
                .take(ROWS)
                .cloned()
                .collect(),
            total: lines.len(),
        }
    }
    pub fn offline(&mut self) {
        for channel in self.channels.iter_mut().filter(|c| !c.status.is_empty()) {
            *channel = Channel {
                count: None,
                status: "Ended",
            };
        }
        self.subscriber_status = [""; 2];
        self.destinations = Default::default();
        self.queue.clear();
        self.showing = None;
    }
    pub fn apply(&mut self, event: Event) {
        self.revision = self.revision.wrapping_add(1);
        match event {
            Event::Message(line) => {
                if line.source >= ORIGINS.len() || line.id.is_empty() || line.id.len() > 512 {
                    return;
                }
                // Both YouTube broadcasts share a message ID namespace.
                let platform = if line.source == 2 { 1 } else { line.source };
                let key = (platform, line.id.clone());
                if !self.ids.insert(key.clone()) {
                    return;
                }
                self.order.push_back(key);
                if self.order.len() > SEEN {
                    if let Some(id) = self.order.pop_front() {
                        self.ids.remove(&id);
                    }
                }
                if let Some(payment) = line.payment.filter(|_| line.recent) {
                    self.history.credit(line.source, payment);
                }
                let line = Arc::new(line);
                if line.alert.is_empty() || !line.text.is_empty() {
                    self.chat.push_back(line.clone());
                    if self.chat.len() > HISTORY {
                        self.chat.pop_front();
                    }
                }
                if !line.alert.is_empty() {
                    self.alerts.push_back(line.clone());
                    if self.alerts.len() > HISTORY {
                        self.alerts.pop_front();
                    }
                    if line.recent {
                        self.queue.push_back(line);
                        if self.queue.len() > WAITING {
                            self.queue.pop_front();
                        }
                    }
                }
            }
            Event::Remove(source, id) => self.remove(|line| line.source == source && line.id == id),
            Event::Ban(source, user) => {
                self.remove(|line| line.source == source && line.user == user)
            }
            Event::Clear(source) => self.remove(|line| line.source == source),
        }
    }
    fn remove(&mut self, matches: impl Fn(&Line) -> bool) {
        self.chat.retain(|l| !matches(l));
        self.alerts.retain(|l| !matches(l));
        self.queue.retain(|l| !matches(l));
        if self.showing.as_ref().is_some_and(|(l, _)| matches(l)) {
            self.showing = None;
        }
    }
    pub fn display(&mut self, options: Options, simulcast: bool, now: Instant) -> Option<Display> {
        self.configured_display(
            &Settings {
                overlay: options,
                ..Default::default()
            },
            simulcast,
            now,
        )
    }
    pub fn configured_display(
        &mut self,
        settings: &Settings,
        simulcast: bool,
        now: Instant,
    ) -> Option<Display> {
        self.overlay_display(settings, simulcast, false, now)
    }

    /// Render chat for the preview or an independent YouTube output without
    /// enabling alerts and their audio on protected simulcasts.
    pub fn overlay_display(
        &mut self,
        settings: &Settings,
        simulcast: bool,
        need_chat: bool,
        now: Instant,
    ) -> Option<Display> {
        let options = settings.overlay;
        let allowed = options.permitted(simulcast);
        if !allowed || !options.alerts {
            self.queue.clear();
            self.showing = None;
        } else if self.showing.as_ref().is_none_or(|(line, start)| {
            settings.rules[line.kind].disabled
                || now.saturating_duration_since(*start)
                    >= Duration::from_secs(settings.resolve(line.kind).seconds as u64)
        }) {
            self.showing = None;
            while let Some(line) = self.queue.pop_front() {
                if !settings.rules[line.kind].disabled {
                    self.showing = Some((line, now));
                    break;
                }
            }
        }
        let style = &settings.chat_style;
        let mut messages = Vec::new();
        let mut visible = self
            .chat
            .iter()
            .rev()
            .filter(|l| l.recent && style.visible(l, now));
        if (allowed || need_chat) && options.chat {
            messages.extend(visible.by_ref().take(style.messages).cloned());
        }
        if self.showing.is_none() && messages.is_empty() {
            self.newest = None;
            return None;
        }
        let elapsed = now.saturating_duration_since(*self.clock.get_or_insert(now));
        let entering = if let Some(first) = messages.first() {
            if self
                .newest
                .as_ref()
                .is_none_or(|(line, _)| !Arc::ptr_eq(line, first))
            {
                // Removing or filtering the newest message reveals an older
                // one. It should not animate as a fresh arrival.
                let older = self
                    .newest
                    .as_ref()
                    .is_some_and(|(line, _)| first.received < line.received);
                let start = if older {
                    now.checked_sub(chat::ENTRY_DURATION).unwrap_or(now)
                } else {
                    now
                };
                self.newest = Some((first.clone(), start));
            }
            now.saturating_duration_since(self.newest.as_ref().unwrap().1)
        } else {
            self.newest = None;
            Duration::ZERO
        };
        let motion =
            Motion::at(style, &messages, elapsed, entering).with_expiry(style, &messages, now);
        let mut trailing = Vec::new();
        if motion.entering() {
            trailing.extend(visible.take(style.messages).cloned());
        }
        let n = self.showing.as_ref().map_or(0, |(l, _)| l.kind);
        let options = settings.resolve(n);
        Some(Display {
            options,
            alert_motion: self
                .showing
                .as_ref()
                .map_or(paint::AlertMotion::Still, |(_, start)| {
                    paint::AlertMotion::at(*start, now, Duration::from_secs(options.seconds as u64))
                }),
            design: settings.design(n),
            alert: self.showing.as_ref().map(|v| v.0.clone()),
            messages,
            trailing,
            chat_style: style.clone(),
            motion,
        })
    }
}

pub fn simulcast(doc: &crate::studio::Studio) -> bool {
    // Audience credentials describe where messages come from. Only active
    // publishing destinations tell us whether this is a Twitch simulcast.
    doc.outputs.active().count() > 1
        && doc.outputs.active().any(|(_, dest)| {
            dest.site == 1
                || (dest.needs_server()
                    && url::Url::parse(&dest.server).is_ok_and(|url| {
                        let Some(host) = url.host_str() else {
                            return false;
                        };
                        let host = host.trim_end_matches('.').to_ascii_lowercase();
                        ["twitch.tv", "live-video.net"].iter().any(|domain| {
                            host == *domain
                                || host.strip_suffix(domain).is_some_and(|s| s.ends_with('.'))
                        })
                    }))
        })
}
