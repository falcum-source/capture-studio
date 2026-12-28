use super::{Line, Options, Settings};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const KINDS: [&str; 10] = [
    "Shared defaults",
    "Twitch follow",
    "Twitch sub",
    "Twitch gift",
    "Twitch cheer",
    "Twitch raid",
    "YouTube subscriber",
    "YouTube member",
    "YouTube gift",
    "Super Chat / tip",
];
pub const SAMPLES: [&str; 10] = [
    "donated $5.00",
    "followed",
    "subscribed",
    "gifted 5 subscriptions",
    "cheered 500 bits",
    "raided with 20 viewers",
    "subscribed",
    "became a member",
    "gifted 5 memberships",
    "sent a $5.00 Super Chat",
];

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Rule {
    pub disabled: bool,
    pub style: Option<usize>,
    pub colours: [Option<u32>; 5],
    pub anchor: Option<usize>,
    pub seconds: Option<u8>,
    pub title: String,
    pub image: Option<PathBuf>,
    pub sound: Option<Sound>,
    pub volume: Option<u8>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Sound {
    #[default]
    Off,
    Chime,
    Wav(PathBuf),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Design {
    pub colours: [u32; 5],
    pub image: Option<PathBuf>,
    pub sound: Sound,
    pub volume: u8,
    pub title: String,
}

impl Rule {
    pub fn clean(&mut self) {
        self.style = self.style.map(|v| v.min(3));
        self.anchor = self.anchor.map(|v| v.min(8));
        self.seconds = self.seconds.map(|v| v.clamp(2, 15));
        self.volume = self.volume.map(|v| v.min(100));
        self.title = super::plain(&self.title, 80);
    }
    pub fn restore(&mut self) {
        let title = std::mem::take(&mut self.title);
        *self = Self {
            disabled: self.disabled,
            title,
            ..Default::default()
        };
    }
}
impl Settings {
    pub fn resolve(&self, n: usize) -> Options {
        let rule = &self.rules[n];
        let mut opts = self.overlay;
        if let Some(style) = rule.style {
            opts.style = style;
        }
        if let Some(anchor) = rule.anchor {
            opts.anchor = anchor;
        }
        if let Some(seconds) = rule.seconds {
            opts.seconds = seconds;
        }
        opts
    }
    pub(crate) fn volume(&self, n: usize) -> u8 {
        self.rules[n].volume.or(self.rules[0].volume).unwrap_or(70)
    }
    pub fn design(&self, n: usize) -> Design {
        let shared = &self.rules[0];
        let rule = &self.rules[n];
        let opts = self.resolve(n);
        let mut values = [super::COLOURS[opts.colour], 0xffffff, 0xe0e2dd, 0x101210, 0];
        for i in 0..5 {
            let follow = i == 4 || i == 1 && matches!(opts.style, 1 | 2);
            values[i] = rule.colours[i].or(shared.colours[i]).unwrap_or(if follow {
                values[0]
            } else {
                values[i]
            });
        }
        Design {
            colours: values,
            title: if rule.title.is_empty() {
                shared.title.clone()
            } else {
                rule.title.clone()
            },
            image: rule.image.clone().or_else(|| shared.image.clone()),
            sound: rule
                .sound
                .clone()
                .or_else(|| shared.sound.clone())
                .unwrap_or_default(),
            volume: self.volume(n),
        }
    }
    pub fn preview(&self, n: usize) -> super::Display {
        let line = Line::sample(n);
        super::Display {
            options: self.resolve(n),
            design: self.design(n),
            alert: Some(std::sync::Arc::new(line)),
            messages: Vec::new(),
            trailing: Vec::new(),
            chat_style: self.chat_style.clone(),
            motion: Default::default(),
            alert_motion: Default::default(),
        }
    }
}
impl Line {
    pub(super) fn sample(n: usize) -> Self {
        let mut line = Self::example();
        line.kind = n;
        line.source = usize::from(n == 0 || n >= 6);
        line.alert = SAMPLES[n].into();
        if !matches!(n, 0 | 2 | 4 | 9) {
            line.text.clear();
        }
        line
    }
    pub fn title(&self, design: &Design) -> String {
        if design.title.is_empty() {
            format!("{} {}", self.name, self.alert)
        } else {
            design
                .title
                .replace("{event}", &self.alert)
                .replace("{name}", &self.name)
                .chars()
                .take(160)
                .collect()
        }
    }
}
