//! Settings are independent of credentials and the lifetime of an encoder.
use crate::codec::Codec;
use crate::sound::routing::TRACKS;
use crate::studio::{Quality, Studio, SITES, TIKTOK};
use serde::{Deserialize, Serialize};

pub const SLOTS: usize = 3;
pub const RECORDING: usize = SLOTS;
pub const MAX_FILES: usize = SLOTS + 1;
pub const MAX_DELAY_SECONDS: u32 = 600;
pub const RESOLUTIONS: [u32; 4] = [720, 936, 1080, 1440];

// Capture Studio's conservative video limits for these two presets.
pub fn limited_profile(site: usize) -> bool {
    matches!(site, 1 | TIKTOK)
}

/// High-motion 1440p60 presets. Keep saved manual rates and custom server
/// budgets intact. Network presets are applied only on explicit selection.
pub fn recommended_1440_kbps(site: usize, codec: Codec) -> u32 {
    match (site, codec) {
        (0, _) => 32_000,
        (2, Codec::H264) => 24_000,
        (2, _) => 18_000,
        (1, _) => 6_000,
        _ => 12_000,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingSet {
    #[default]
    Single,
    BothCanvases,
    EachFormat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub lines: u32,
    pub fps: u32,
    pub kbps: u32,
    pub vertical: bool,
    pub automatic: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self::suggest(0, 0)
    }
}

impl Profile {
    /// Keep 30 fps for screen shares so fine lines, slides and UI text get
    /// the entire Twitch budget without doubling the pixel rate.
    pub fn twitch_detail(tier: usize, vertical: bool) -> Self {
        Self {
            lines: if tier == 0 { 720 } else { 1080 },
            fps: 30,
            kbps: 6000,
            vertical,
            automatic: false,
        }
    }

    /// Explicit video-only budgets for YouTube. Keep edited rates unchanged
    /// when a user changes frame rate, canvas or codec.
    pub fn youtube_kbps(self, codec: Codec) -> u32 {
        let (avc, efficient) = match (self.lines, self.fps) {
            (720, 30) => (4000, 3000),
            (720, _) => (6000, 5000),
            (936, 30) => (8000, 6000),
            (936, _) => (10_000, 8000),
            (1080, 30) => (10_000, 8000),
            (1080, _) => (12_000, 10_000),
            (1440, 30) => (15_000, 12_000),
            (1440, _) => return recommended_1440_kbps(2, codec),
            _ => return self.kbps,
        };
        if codec == Codec::H264 {
            avc
        } else {
            efficient
        }
    }

    /// Keep a full 60 Hz timeline on capable PCs. At Twitch's 6 Mbps
    /// ceiling, 1664x936 gives each pixel ~33% more bits than 1920x1080.
    pub fn twitch_motion(tier: usize, vertical: bool) -> Self {
        let (lines, fps, kbps) = match tier {
            0 => (720, 30, 4000),
            1 => (720, 60, 6000),
            _ => (936, 60, 6000),
        };
        Self {
            lines,
            fps,
            kbps,
            vertical,
            automatic: false,
        }
    }

    pub fn suggest(site: usize, tier: usize) -> Self {
        let (lines, fps, kbps) = match (site, tier) {
            (0, 0) => (720, 30, 4000),
            (0, 1) => (1080, 30, 8000),
            (0, _) => (1440, 60, recommended_1440_kbps(0, Codec::H264)),
            (_, 0) => (720, 30, 2500),
            // Keep TikTok light even when a game or a second canvas uses the GPU.
            (TIKTOK, _) => (720, 30, 3000),
            (_, 1) => (1080, 30, 6000),
            (1, _) => {
                return Self {
                    automatic: true,
                    ..Self::twitch_motion(tier, false)
                }
            }
            _ => (1080, 60, 12000),
        };
        Self {
            lines,
            fps,
            kbps,
            vertical: false,
            automatic: true,
        }
    }
    pub fn normalise(&mut self, site: usize, tier: usize) {
        if self.automatic {
            *self = Self {
                vertical: self.vertical,
                ..Self::suggest(site, tier)
            };
        }
        if !RESOLUTIONS.contains(&self.lines) {
            self.lines = 720;
        }
        if limited_profile(site) {
            self.lines = self.lines.min(1080);
        }
        self.kbps = self
            .kbps
            .clamp(500, if limited_profile(site) { 6000 } else { 50000 });
        if self.fps != 60 {
            self.fps = 30;
        }
    }

    pub fn quality(self, tier: usize) -> Quality {
        let long = self.lines * 16 / 9;
        let (width, height) = if self.vertical {
            (self.lines, long)
        } else {
            (long, self.lines)
        };
        Quality {
            width,
            height,
            fps: self.fps,
            bitrate: self.kbps * 1000,
            audio: if tier == 0 { 96_000 } else { 160_000 },
        }
    }

    pub fn label(self) -> String {
        format!(
            "{} · {}p{} · {} Mbps",
            if self.vertical { "9:16" } else { "16:9" },
            self.lines,
            self.fps,
            self.kbps as f32 / 1000.
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Destination {
    pub codec: Codec,
    pub site: usize,
    pub paused: bool,
    /// Applied after encoding, independently of other outputs and local files.
    pub delay_seconds: u32,
    // Existing slots keep their Credential Manager entry. Reusing an empty
    // slot creates a new identity so a removed channel can never go live.
    pub key_id: Option<u64>,
    pub server: String,
    pub profile: Profile,
    pub track: usize,
    pub vod: Option<usize>,
}
impl Destination {
    pub fn needs_server(&self) -> bool {
        matches!(self.site, 3 | TIKTOK)
    }

    /// Only write this blob to Credential Manager. A user-entered address
    /// must match exactly before the publisher can reuse the saved key.
    pub fn credential_blob(&self, key: &str) -> Vec<u8> {
        if self.needs_server() {
            format!("{}\n{key}", self.server).into_bytes()
        } else {
            key.as_bytes().to_vec()
        }
    }

    pub fn video_codec(&self) -> Codec {
        if self.site == 2 {
            self.codec
        } else {
            Codec::H264
        }
    }

    pub fn vod_track(&self) -> Option<usize> {
        self.vod
            .filter(|&t| self.site == 1 && t < TRACKS && t != self.track)
    }
    pub fn enabled(&self) -> bool {
        self.site != 0 && !self.paused
    }
    pub fn credential(&self, slot: usize) -> String {
        // Keep the first slot's identifier compatible with the original build.
        if let Some(id) = self.key_id {
            format!("app.capturestudio/output/{slot}/{}/{id:016x}", self.site)
        } else if slot == 0 {
            format!("app.capturestudio/stream/{}", self.site)
        } else {
            format!("app.capturestudio/output/{slot}/{}", self.site)
        }
    }
    pub fn address(&self) -> &str {
        match self.site {
            1 => "rtmps://ingest.global-contribute.live-video.net/app",
            2 => "rtmps://a.rtmps.youtube.com:443/live2",
            _ if self.needs_server() => &self.server,
            _ => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outputs {
    pub streams: [Destination; SLOTS],
    pub record: Profile,
    /// Custom recording codec. Following an output resolves its codec at
    /// capture time without changing this saved preference.
    pub record_codec: Codec,
    pub record_track: usize,
    pub files: RecordingSet,
    // Local capture resolves profiles before removing every network route.
    #[serde(skip)]
    local_formats: Vec<(Profile, Codec)>,
    /// None selects a separate profile. The sentinel SLOTS follows the first active output.
    pub follow: Option<usize>,
}
impl Default for Outputs {
    fn default() -> Self {
        Self {
            streams: Default::default(),
            record: Profile::default(),
            record_codec: Codec::H264,
            record_track: 0,
            files: RecordingSet::Single,
            local_formats: Vec::new(),
            follow: Some(SLOTS),
        }
    }
}

impl Outputs {
    /// An older automatic Twitch profile may already share its encoder
    /// with a manually matched stream or custom recording. Keep that pair
    /// together on upgrade until the owner selects a new preset.
    pub(crate) fn keep_shared_twitch_format(&mut self) {
        let mut matched = [false; 2];
        let mut check = |p: Profile, codec: Codec| {
            if codec == Codec::H264 && !p.automatic && (p.lines, p.fps, p.kbps) == (1080, 60, 6000)
            {
                matched[p.vertical as usize] = true;
            }
        };
        for (_, d) in self.active() {
            check(d.profile, d.video_codec());
        }
        if self.followed().is_none() {
            check(self.record, self.record_codec);
        }
        for d in &mut self.streams {
            let p = &mut d.profile;
            if d.site == 1
                && matched[p.vertical as usize]
                && (p.lines, p.fps, p.kbps) == (1080, 60, 6000)
            {
                p.automatic = false;
            }
        }
    }

    pub fn active(&self) -> impl Iterator<Item = (usize, &Destination)> {
        self.streams.iter().enumerate().filter(|(_, d)| d.enabled())
    }
    pub fn on_canvas(&self, vertical: bool) -> impl Iterator<Item = (usize, &Destination)> {
        self.streams
            .iter()
            .enumerate()
            .filter(move |(_, d)| d.site != 0 && d.profile.vertical == vertical)
    }
    pub fn free_slot(&self) -> Option<usize> {
        self.streams.iter().position(|d| d.site == 0)
    }
    pub fn followed(&self) -> Option<usize> {
        let follow = self.follow?;
        if follow < SLOTS && self.streams[follow].enabled() {
            return Some(follow);
        }
        self.active().next().map(|(i, _)| i)
    }
    /// Freeze the local encoders independently of a followed destination.
    /// Settings can change while their files and replay ring are still open.
    pub(crate) fn pin_local(&mut self, current: &Self, files_open: bool) {
        // With only replay open, pin file zero and allow a new recording
        // to resolve any additional formats from the saved preferences.
        (self.record, self.record_codec) = current.local_format();
        self.follow = None;
        if files_open {
            self.local_formats = current.recording_formats();
        }
        self.record_track = current.record_track;
    }
    fn local_format(&self) -> (Profile, Codec) {
        if let Some(format) = self.local_formats.first() {
            return *format;
        }
        self.followed()
            .map_or((self.record, self.record_codec), |i| {
                let d = &self.streams[i];
                (d.profile, d.video_codec())
            })
    }
    pub fn local(&self) -> Profile {
        self.local_format().0
    }
    pub fn local_codec(&self) -> Codec {
        self.local_format().1
    }
    pub fn recordings(&self) -> Vec<Profile> {
        self.recording_formats()
            .into_iter()
            .map(|(p, _)| p)
            .collect()
    }
    /// File zero owns replay. Resolve codec and quality before detaching
    /// network routes so local-only starts use exactly the same video.
    pub fn recording_formats(&self) -> Vec<(Profile, Codec)> {
        if !self.local_formats.is_empty() {
            return self.local_formats.clone();
        }
        let (primary, codec) = self.local_format();
        let mut files = vec![(primary, codec)];
        match self.files {
            RecordingSet::Single => {}
            RecordingSet::BothCanvases => {
                let opposite = self
                    .active()
                    .find(|(_, d)| d.profile.vertical != primary.vertical)
                    .map(|(_, d)| (d.profile, d.video_codec()))
                    .unwrap_or((
                        Profile {
                            vertical: !primary.vertical,
                            ..primary
                        },
                        codec,
                    ));
                files.push(opposite);
            }
            RecordingSet::EachFormat => {
                for (_, d) in self.active() {
                    let codec = d.video_codec();
                    if !files
                        .iter()
                        .any(|(p, c)| *c == codec && p.quality(0) == d.profile.quality(0))
                    {
                        files.push((d.profile, codec));
                    }
                }
            }
        }
        files
    }
    pub(crate) fn detach_streams(&mut self, full: bool) {
        let formats = if full {
            self.recording_formats()
        } else {
            vec![self.local_format()]
        };
        (self.record, self.record_codec) = formats[0];
        self.local_formats = formats;
        self.streams = Default::default();
        self.follow = None;
    }
    pub fn recording_mb_per_minute(&self, tier: usize) -> u32 {
        let kbps: u32 = self
            .recording_formats()
            .iter()
            .map(|(p, _)| p.kbps + p.quality(tier).audio / 1000)
            .sum();
        (kbps * 60).div_ceil(8000)
    }
    pub fn get(&self, index: usize) -> Profile {
        self.streams
            .get(index)
            .map(|d| d.profile)
            .unwrap_or_else(|| self.local())
    }
    pub fn edit(&mut self, index: usize) -> &mut Profile {
        if index == RECORDING {
            if self.followed().is_some() {
                (self.record, self.record_codec) = self.local_format();
            }
            self.follow = None;
            &mut self.record
        } else {
            &mut self.streams[index].profile
        }
    }
    pub fn normalise(&mut self, tier: usize) {
        for d in &mut self.streams {
            if d.site >= SITES.len() {
                d.site = 0;
            }
            d.codec = d.video_codec();
            d.delay_seconds = d.delay_seconds.min(MAX_DELAY_SECONDS);
            if d.track >= TRACKS {
                d.track = 0;
            }
            d.vod = d.vod_track();
            d.profile.normalise(d.site, tier);
            if !d.needs_server() {
                d.server.clear();
            }
        }
        if self.record_track >= TRACKS {
            self.record_track = 0;
        }
        self.record.normalise(0, tier);
        if self
            .follow
            .is_some_and(|i| i > SLOTS || (i < SLOTS && self.streams[i].site == 0))
        {
            self.follow = Some(SLOTS);
        }
    }
    pub fn has_vertical(&self) -> bool {
        self.files == RecordingSet::BothCanvases
            || self.active().any(|(_, d)| d.profile.vertical)
            || self.local().vertical
    }
    pub fn wide_only(&mut self) {
        if self.files == RecordingSet::BothCanvases {
            self.files = RecordingSet::Single;
        }
        for d in &mut self.streams {
            d.profile.vertical = false;
        }
        self.record.vertical = false;
    }
    pub fn example(&mut self) {
        for (i, (site, lines, kbps)) in [
            (2, 1440, recommended_1440_kbps(2, Codec::H264)),
            (1, 1080, 6000),
            (2, 1080, 9000),
        ]
        .into_iter()
        .enumerate()
        {
            self.streams[i] = Destination {
                codec: Codec::H264,
                site,
                paused: false,
                delay_seconds: 0,
                track: 0,
                vod: None,
                key_id: None,
                server: String::new(),
                profile: Profile {
                    lines,
                    fps: 60,
                    kbps,
                    vertical: i == 2,
                    automatic: false,
                },
            };
        }
        self.follow = Some(0);
    }
    pub fn summary(&self) -> String {
        match self.active().count() {
            0 => SITES[0].into(),
            1 => SITES[self.active().next().unwrap().1.site].into(),
            count => format!("{count} stream outputs"),
        }
    }
}

/// Each distinct format has exactly one encoder. Its packets fan out to all consumers.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub codec: Codec,
    pub quality: Quality,
    pub slots: Vec<usize>,
    /// Zero is the primary recording or replay buffer.
    pub recording: Option<usize>,
}
impl Group {
    pub fn same_encoder(&self, other: &Self) -> bool {
        self.codec == other.codec && self.quality == other.quality
    }

    /// Attaching a file writer to existing encoders needs no new artwork.
    /// Keep stream visibility and group order intact, including during a fade.
    pub fn same_video_outputs(current: &[Self], next: &[Self]) -> bool {
        current.len() == next.len()
            && current
                .iter()
                .zip(next)
                .all(|(a, b)| a.same_encoder(b) && a.slots == b.slots)
    }
}
impl Studio {
    /// Merge profiles on the same canvas without increasing bitrate, size
    /// or frame rate for any destination. Only used on the settings draft.
    pub fn match_output_quality(&mut self) {
        let include_main = self.full || self.replay != 0;
        let out = &mut self.outputs;
        let (main, main_codec) = out.local_format();
        for vertical in [false, true] {
            for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
                let include_main = include_main && codec == main_codec;
                let mut profiles = out
                    .active()
                    .filter(|(_, d)| d.video_codec() == codec)
                    .map(|(_, d)| d.profile)
                    .chain(include_main.then_some(main))
                    .filter(|p| p.vertical == vertical);
                let Some(first) = profiles.next() else {
                    continue;
                };
                let common = profiles.fold(first, |a, b| Profile {
                    vertical,
                    automatic: false,
                    lines: a.lines.min(b.lines),
                    fps: a.fps.min(b.fps),
                    kbps: a.kbps.min(b.kbps),
                });
                let apply = |p: &mut Profile| {
                    if p.vertical == vertical && p.quality(self.tier) != common.quality(self.tier) {
                        *p = common;
                    }
                };
                if include_main && out.followed().is_none() {
                    apply(&mut out.record);
                }
                for d in &mut out.streams {
                    if d.enabled() && d.video_codec() == codec {
                        apply(&mut d.profile);
                    }
                }
            }
        }
    }

    pub fn groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = vec![];
        let mut attach =
            |(p, codec): (Profile, Codec), slot: Option<usize>, recording: Option<usize>| {
                let quality = p.quality(self.tier);
                let j = groups
                    .iter()
                    .position(|g| g.quality == quality && g.codec == codec)
                    .unwrap_or_else(|| {
                        groups.push(Group {
                            codec,
                            quality,
                            slots: vec![],
                            recording: None,
                        });
                        groups.len() - 1
                    });
                if let Some(i) = slot {
                    groups[j].slots.push(i);
                } else {
                    groups[j].recording = recording;
                }
            };
        for (i, d) in self.outputs.active() {
            attach((d.profile, d.video_codec()), Some(i), None);
        }
        // With every destination paused, the PC check still tests local recording.
        if self.full || (self.outputs.active().next().is_none() && self.replay == 0) {
            for (i, format) in self.outputs.recording_formats().into_iter().enumerate() {
                attach(format, None, Some(i));
            }
        } else if self.replay != 0 {
            attach(self.outputs.local_format(), None, Some(0));
        }
        groups
    }
    pub fn upload_kbps(&self) -> u32 {
        self.outputs
            .active()
            .map(|(_, d)| {
                let mixes = 1 + u32::from(d.vod_track().is_some());
                d.profile.kbps + mixes * (d.profile.quality(self.tier).audio / 1000)
            })
            .sum()
    }
    pub fn quality(&self) -> Quality {
        self.outputs
            .active()
            .map(|(_, d)| d.profile)
            .find(|p| !p.vertical)
            .unwrap_or_else(|| self.outputs.local())
            .quality(self.tier)
    }
}
