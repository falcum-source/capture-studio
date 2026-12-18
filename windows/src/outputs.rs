//! Settings are independent of credentials and the lifetime of an encoder.
use crate::studio::{Quality, Studio, SITES};
use serde::{Deserialize, Serialize};

pub const SLOTS: usize = 3;
pub const RECORDING: usize = SLOTS;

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
    pub fn suggest(site: usize, tier: usize) -> Self {
        let (lines, fps, kbps) = match (site, tier) {
            (0, 0) => (720, 30, 4000),
            (0, 1) => (1080, 30, 8000),
            (0, _) => (1440, 60, 16000),
            (_, 0) => (720, 30, 2500),
            (_, 1) => (1080, 30, 6000),
            (1, _) => (1080, 60, 6000),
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
        if !matches!(self.lines, 720 | 1080 | 1440) {
            self.lines = 720;
        }
        if site == 1 {
            self.lines = self.lines.min(1080);
        }
        self.kbps = self.kbps.clamp(500, if site == 1 { 6000 } else { 50000 });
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
    pub site: usize,
    pub server: String,
    pub profile: Profile,
}
impl Destination {
    pub fn credential(&self, slot: usize) -> String {
        // Keep the first slot's identifier compatible with the original build.
        if slot == 0 {
            format!("app.capturestudio/stream/{}", self.site)
        } else {
            format!("app.capturestudio/output/{slot}/{}", self.site)
        }
    }
    pub fn address(&self) -> &str {
        match self.site {
            1 => "rtmps://live.twitch.tv:443/app",
            2 => "rtmps://a.rtmps.youtube.com:443/live2",
            3 => &self.server,
            _ => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outputs {
    pub streams: [Destination; SLOTS],
    pub record: Profile,
    /// None selects a separate profile. The sentinel SLOTS follows the first active output.
    pub follow: Option<usize>,
}
impl Default for Outputs {
    fn default() -> Self {
        Self {
            streams: Default::default(),
            record: Profile::default(),
            follow: Some(SLOTS),
        }
    }
}

impl Outputs {
    pub fn active(&self) -> impl Iterator<Item = (usize, &Destination)> {
        self.streams.iter().enumerate().filter(|(_, d)| d.site != 0)
    }
    pub fn followed(&self) -> Option<usize> {
        let follow = self.follow?;
        if follow < SLOTS && self.streams[follow].site != 0 {
            return Some(follow);
        }
        self.active().next().map(|(i, _)| i)
    }
    pub fn local(&self) -> Profile {
        self.followed()
            .map(|i| self.streams[i].profile)
            .unwrap_or(self.record)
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
                self.record = self.local();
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
            d.profile.normalise(d.site, tier);
            if d.site != 3 {
                d.server.clear();
            }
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
        self.active().any(|(_, d)| d.profile.vertical) || self.local().vertical
    }
    pub fn wide_only(&mut self) {
        for d in &mut self.streams {
            d.profile.vertical = false;
        }
        self.record.vertical = false;
    }
    pub fn example(&mut self) {
        for (i, (site, lines, kbps)) in [(2, 1440, 16000), (1, 1080, 6000), (2, 1080, 9000)]
            .into_iter()
            .enumerate()
        {
            self.streams[i] = Destination {
                site,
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
    pub quality: Quality,
    pub slots: Vec<usize>,
    pub record: bool,
}
impl Studio {
    pub fn groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = vec![];
        let mut attach = |p: Profile, id: Option<usize>| {
            let q = p.quality(self.tier);
            let j = groups
                .iter()
                .position(|g| g.quality == q)
                .unwrap_or_else(|| {
                    groups.push(Group {
                        quality: q,
                        slots: vec![],
                        record: false,
                    });
                    groups.len() - 1
                });
            if let Some(i) = id {
                groups[j].slots.push(i);
            } else {
                groups[j].record = true;
            }
        };
        for (i, d) in self.outputs.active() {
            attach(d.profile, Some(i));
        }
        if self.full || self.replay != 0 {
            attach(self.outputs.local(), None);
        }
        groups
    }
    pub fn upload_kbps(&self) -> u32 {
        self.outputs
            .active()
            .map(|(_, d)| d.profile.kbps + if self.tier == 0 { 96 } else { 160 })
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
