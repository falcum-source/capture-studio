//! Public chat styling. No chat text or account credentials are serialized.
mod paints;
mod render;
use super::{plain, Line, LineRef};
use crate::draw::{Canvas, Rect};
pub use paints::{Paint, ALL_PAINTS, PAINTS};
pub use render::{font_file, ChatRenderer, HEIGHT, WIDTH};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const MAX_MESSAGES: usize = 16;
pub const SIZES: [u8; 3] = [20, 34, 48];
pub const LIFETIMES: [u64; 7] = [0, 5, 10, 15, 30, 60, 120];
pub const FONTS: [&str; 4] = ["Baloo Tammudu 2", "Segoe UI", "Inter", "Custom"];
pub const WEIGHTS: [&str; 5] = ["Light", "Regular", "Medium", "Default", "Thick"];
pub const SPACING: [&str; 6] = ["Smallest", "Smaller", "Small", "Medium", "Large", "Largest"];
pub const SHADOWS: [&str; 4] = ["Off", "Small", "Medium", "Large"];
pub const STROKES: [&str; 3] = ["Off", "Fine", "Thick"];
pub const INDICATORS: [&str; 3] = ["Off", "Icon", "Dot"];
pub const GLOWS: [&str; 5] = ["Off", "Soft", "Bright", "Pulse", "Sweep"];
pub const EFFECTS: [&str; 5] = [
    "Off",
    "Subs + members",
    "Twitch subs",
    "YouTube members",
    "Everyone",
];
pub const PLATFORMS: [&str; 3] = ["Both", "Twitch", "YouTube"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Author {
    pub colour: Option<u32>,
    pub supporter: bool,
    pub moderator: bool,
    pub owner: bool,
    pub vip: bool,
    pub prime: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageEffect {
    #[default]
    SlideFade,
    Slide,
    Fade,
    Pop,
    Off,
}
impl MessageEffect {
    pub fn slides(self) -> bool {
        matches!(self, Self::SlideFade | Self::Slide)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    Auto,
    Left,
    Right,
    Top,
    Bottom,
}

// V2 appearance preset. Channel names and the command voice in a browser URL
// are independent of appearance. Studio always uses its connected accounts.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ChatStyle {
    pub size: usize,
    pub weight: usize,
    pub font: usize,
    pub custom_font: Option<PathBuf>,
    pub scale: u8,
    pub emote_scale: u16,
    pub spacing: usize,
    pub shadow: usize,
    pub stroke: usize,
    pub indicator: usize,
    pub effect: usize,
    pub paints: u32,
    #[serde(default)]
    pub paint_count: u8,
    pub glow: usize,
    pub shuffle: u32,
    pub speed: u8,
    pub readable: bool,
    pub uniform: bool,
    pub colours: [u32; 5],
    pub opacity: u8,
    pub glass: bool,
    pub glass_opacity: u8,
    pub badges: bool,
    pub names: bool,
    pub colon: bool,
    pub animate: bool,
    pub entrance: MessageEffect,
    pub exit: MessageEffect,
    pub from: Direction,
    pub to: Direction,
    pub centre: bool,
    pub reverse: bool,
    pub messages: usize,
    pub lifetime: usize,
    pub emotes: bool,
    pub commands: bool,
    pub bots: bool,
    pub supporters_only: bool,
    pub platform: usize,
    pub blocked: String,
    pub allowed: String,
}

impl Default for ChatStyle {
    fn default() -> Self {
        Self {
            size: 2,
            weight: 4,
            font: 0,
            custom_font: None,
            scale: 100,
            emote_scale: 100,
            spacing: 0,
            shadow: 1,
            stroke: 0,
            indicator: 0,
            effect: 1,
            paints: ALL_PAINTS,
            paint_count: PAINTS.len() as u8,
            glow: 1,
            shuffle: 0,
            speed: 2,
            readable: true,
            uniform: false,
            colours: [0xffffff, 0x86c8ff, 0x826bff, 0xffffff, 0x16161b],
            opacity: 0,
            glass: false,
            glass_opacity: 100,
            badges: true,
            names: true,
            colon: true,
            animate: true,
            entrance: MessageEffect::default(),
            exit: MessageEffect::default(),
            from: Direction::default(),
            to: Direction::default(),
            centre: false,
            reverse: false,
            messages: 10,
            lifetime: 0,
            emotes: true,
            commands: true,
            bots: false,
            supporters_only: false,
            platform: 0,
            blocked: String::new(),
            allowed: String::new(),
        }
    }
}

impl ChatStyle {
    pub fn clean(&mut self) {
        self.size = self.size.min(SIZES.len() - 1);
        self.weight = self.weight.min(WEIGHTS.len() - 1);
        self.font = self.font.min(FONTS.len() - 1);
        if self.custom_font.is_none() && self.font == 3 {
            self.font = 0;
        }
        self.scale = self.scale.clamp(10, 150);
        self.emote_scale = self.emote_scale.clamp(50, 300);
        self.spacing = self.spacing.min(SPACING.len() - 1);
        self.shadow = self.shadow.min(SHADOWS.len() - 1);
        self.stroke = self.stroke.min(STROKES.len() - 1);
        self.indicator = self.indicator.min(INDICATORS.len() - 1);
        self.effect = self.effect.min(EFFECTS.len() - 1);
        // Only expand a previously full gallery. Keep hand-picked sets,
        // including an intentionally empty set, exactly as they were.
        let previous_count = if self.paint_count == 0 {
            24
        } else {
            self.paint_count
        };
        if previous_count < PAINTS.len() as u8 && self.paints == (1 << previous_count) - 1 {
            self.paints = ALL_PAINTS;
        }
        self.paint_count = PAINTS.len() as u8;
        self.glow = self.glow.min(GLOWS.len() - 1);
        self.speed = self.speed.clamp(1, 4);
        self.opacity = self.opacity.min(100);
        self.glass_opacity = self.glass_opacity.min(100);
        self.messages = self.messages.clamp(1, MAX_MESSAGES);
        self.lifetime = self.lifetime.min(LIFETIMES.len() - 1);
        self.platform = self.platform.min(2);
        for c in &mut self.colours {
            *c &= 0xffffff;
        }
        self.allowed = plain(&self.allowed, 512);
        self.blocked = plain(&self.blocked, 512);
    }

    pub fn animated_name(&self, line: &Line) -> bool {
        self.names
            && self.paints != 0
            && match self.effect {
                1 => line.author.supporter,
                2 => line.author.supporter && line.source == 0,
                3 => line.author.supporter && line.source != 0,
                4 => true,
                _ => false,
            }
    }

    // Expiry is for public messages only. The private chat retains its history.
    pub(super) fn exit_delay(&self, lines: &[LineRef], now: Instant) -> Option<Duration> {
        if !self.animate || self.exit == MessageEffect::Off || self.lifetime == 0 {
            return None;
        }
        let start = Duration::from_secs(LIFETIMES[self.lifetime]) - ENTRY_DURATION;
        lines
            .iter()
            .map(|line| start.saturating_sub(now.saturating_duration_since(line.received)))
            .min()
    }

    pub fn visible(&self, line: &Line, now: Instant) -> bool {
        let seconds = LIFETIMES[self.lifetime];
        let listed = |list: &str| {
            list.split(',').any(|name| {
                name.trim()
                    .trim_start_matches('@')
                    .eq_ignore_ascii_case(line.name.trim_start_matches('@'))
            })
        };
        (seconds == 0
            || now.saturating_duration_since(line.received) < Duration::from_secs(seconds))
            && (self.platform == 0 || (self.platform == 1) == (line.source == 0))
            && (!self.supporters_only || line.author.supporter)
            && (self.commands || !line.text.starts_with(['!', '/']))
            && (self.bots || !listed("streamelements,streamlabs,nightbot,moobot,fossabot"))
            && (self.allowed.is_empty() || listed(&self.allowed))
            && (self.blocked.is_empty() || !listed(&self.blocked))
    }

    pub fn name_colour(&self, line: &Line) -> u32 {
        if self.uniform {
            return self.colours[1];
        }
        const PALETTE: [u32; 12] = [
            0xff766b, 0x55caff, 0x67de9a, 0xffab68, 0xf593df, 0xe06dff, 0xaad84b, 0x6eeddb,
            0xa788ff, 0xff6381, 0x44a5ff, 0xffcf57,
        ];
        let mut colour = line.author.colour.unwrap_or_else(|| {
            let key = if line.user.is_empty() {
                &line.name
            } else {
                &line.user
            };
            let hash = key
                .bytes()
                .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
            PALETTE[hash as usize % PALETTE.len()]
        });
        if self.readable {
            colour = match colour {
                0x8a2be2 => 0xc797f4,
                0x008000 => 0x00ff00,
                0x2420d9 => 0xbcbbfc,
                other => other,
            };
            // WCAG contrast of at least 4.5 on Cyan's dark reference surface.
            let channel = |rgb: u32, shift| {
                let v = ((rgb >> shift) & 255u32) as f32 / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            while 0.2126 * channel(colour, 16)
                + 0.7152 * channel(colour, 8)
                + 0.0722 * channel(colour, 0)
                < 0.217
            {
                colour = crate::draw::mix(colour, 0xffffff, 10);
            }
        }
        colour
    }
}

const CYCLE_US: u32 = 5_000_000;
// Twenty display intervals at 60 Hz, ten at 30 Hz.
pub const ENTRY_DURATION: Duration = Duration::from_micros(333_333);

fn ease(age: Duration) -> f32 {
    let t = (age.as_secs_f32() / ENTRY_DURATION.as_secs_f32()).min(1.);
    // Cubic Hermite with zero velocity at both keyframes.
    t * t * (3. - 2. * t)
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Motion {
    /// Position in the effect loop in microseconds at 1x speed.
    pub phase: u32,
    // Only keep the clock in the comparison while the stack is moving.
    entry: Option<(Duration, Duration)>,
    // Only track the public clock during an active transition.
    expiry: Option<Instant>,
}

impl Motion {
    // Preserve the five-second base loop at every refresh rate. Sample the
    // monotonic clock directly so missed frames never accumulate timing drift.
    fn phase(elapsed: Duration, speed: u8) -> u32 {
        (elapsed.as_micros() * u128::from(speed) % u128::from(CYCLE_US)) as u32
    }
    fn fraction(self) -> f32 {
        self.phase as f32 / CYCLE_US as f32
    }
    pub fn at(style: &ChatStyle, lines: &[LineRef], elapsed: Duration, entering: Duration) -> Self {
        let animated = lines.iter().any(|l| style.animated_name(l));
        Self {
            phase: if animated {
                Self::phase(elapsed, style.speed)
            } else {
                0
            },
            entry: (style.animate
                && (style.entrance != MessageEffect::Off || style.exit != MessageEffect::Off)
                && !lines.is_empty()
                && entering < ENTRY_DURATION)
                .then_some((elapsed, elapsed.saturating_sub(entering))),
            expiry: None,
        }
    }
    pub(super) fn with_expiry(
        mut self,
        style: &ChatStyle,
        lines: &[LineRef],
        now: Instant,
    ) -> Self {
        // During a scroll, a row that was already fading can be in the
        // authorized tail instead of the visible list. Keep its deadline.
        if style.lifetime != 0
            && style.exit != MessageEffect::Off
            && (self.entering() || style.exit_delay(lines, now) == Some(Duration::ZERO))
        {
            self.expiry = Some(now);
        }
        self
    }
    fn leaving(self, style: &ChatStyle, line: &Line) -> f32 {
        self.expiry.map_or(0., |now| {
            let remaining = Duration::from_secs(LIFETIMES[style.lifetime])
                .saturating_sub(now.saturating_duration_since(line.received));
            1. - ease(remaining)
        })
    }
    pub fn entering(self) -> bool {
        self.entry.is_some()
    }
    pub fn active(self, style: &ChatStyle, lines: &[LineRef]) -> bool {
        self.entering() || self.expiry.is_some() || lines.iter().any(|l| style.animated_name(l))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameSetting {
    Effect,
    Speed,
    Glow,
}

impl NameSetting {
    pub fn choices(self) -> &'static [&'static str] {
        match self {
            Self::Effect => &EFFECTS,
            Self::Speed => &["Slow", "Normal", "Fast", "Fastest"],
            Self::Glow => &GLOWS,
        }
    }

    pub fn selected(self, style: &ChatStyle) -> usize {
        match self {
            Self::Effect => style.effect,
            Self::Speed => usize::from(style.speed - 1),
            Self::Glow => style.glow,
        }
    }

    pub(super) fn select(self, style: &mut ChatStyle, index: usize) -> bool {
        if index >= self.choices().len() || index == self.selected(style) {
            return false;
        }
        match self {
            Self::Effect => style.effect = index,
            Self::Speed => style.speed = index as u8 + 1,
            Self::Glow => style.glow = index,
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Size,
    Weight,
    Font,
    Scale,
    EmoteScale,
    Spacing,
    Shadow,
    Stroke,
    Indicator,
    Readable,
    Uniform,
    Opacity,
    Badges,
    Names,
    Colon,
    Animate,
    Glass,
    GlassOpacity,
    Entrance(MessageEffect),
    Exit(MessageEffect),
    From(Direction),
    To(Direction),
    Centre,
    Reverse,
    Messages,
    Lifetime,
    Emotes,
    Commands,
    Bots,
    Supporters,
    Platform,
}
impl ChatStyle {
    pub fn adjust(&mut self, field: Control, delta: i8) {
        use Control::*;
        let cycle =
            |i: usize, n: usize| (i as isize + delta as isize).rem_euclid(n as isize) as usize;
        match field {
            Size => self.size = cycle(self.size, SIZES.len()),
            Weight => self.weight = cycle(self.weight, WEIGHTS.len()),
            Font => self.font = cycle(self.font, if self.custom_font.is_some() { 4 } else { 3 }),
            Scale => self.scale = self.scale.saturating_add_signed(delta * 10),
            EmoteScale => {
                self.emote_scale = self
                    .emote_scale
                    .saturating_add_signed(i16::from(delta) * 25)
            }
            Spacing => self.spacing = cycle(self.spacing, SPACING.len()),
            Shadow => self.shadow = cycle(self.shadow, SHADOWS.len()),
            Stroke => self.stroke = cycle(self.stroke, STROKES.len()),
            Indicator => self.indicator = cycle(self.indicator, INDICATORS.len()),
            Readable => self.readable = !self.readable,
            Uniform => self.uniform = !self.uniform,
            Opacity => self.opacity = self.opacity.saturating_add_signed(delta * 10),
            Badges => self.badges = !self.badges,
            Names => self.names = !self.names,
            Colon => self.colon = !self.colon,
            Animate => self.animate = !self.animate,
            Glass => self.glass = !self.glass,
            GlassOpacity => {
                self.glass_opacity = self.glass_opacity.saturating_add_signed(delta * 10)
            }
            Entrance(effect) => self.entrance = effect,
            Exit(effect) => self.exit = effect,
            From(direction) => self.from = direction,
            To(direction) => self.to = direction,
            Centre => self.centre = !self.centre,
            Reverse => self.reverse = !self.reverse,
            Messages => self.messages = self.messages.saturating_add_signed(delta as isize),
            Lifetime => self.lifetime = cycle(self.lifetime, LIFETIMES.len()),
            Emotes => self.emotes = !self.emotes,
            Commands => self.commands = !self.commands,
            Bots => self.bots = !self.bots,
            Supporters => self.supporters_only = !self.supporters_only,
            Platform => self.platform = cycle(self.platform, PLATFORMS.len()),
        }
        self.clean();
    }

    /// Parse locally. Never visit a pasted link, save it or change accounts.
    pub fn from_cyan(input: &str) -> Result<Self, &'static str> {
        const INVALID: &str = "Paste a Cyan Chat v2 overlay link.";
        let url = url::Url::parse(input.trim()).map_err(|_| INVALID)?;
        if url.scheme() != "https"
            || url.host_str() != Some("chat.johnnycyan.com")
            || url.path().trim_end_matches('/') != "/v2"
            || url.query().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return Err(INVALID);
        }
        let mut style = Self {
            size: 1,
            weight: 3,
            spacing: 3,
            shadow: 0,
            readable: false,
            animate: false,
            ..Default::default()
        };
        for (key, value) in url.query_pairs() {
            let number = || {
                value
                    .parse::<usize>()
                    .map_err(|_| "Check the number settings in the link.")
            };
            let enabled = value.eq_ignore_ascii_case("true");
            let percent = || {
                value
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.)
                    .map(|v| (100. * v).round() as u16)
                    .ok_or("Check the scale in the link.")
            };
            match key.as_ref() {
                "size" => style.size = number()?.saturating_sub(1),
                "height" => style.spacing = number()?,
                "weight" => style.weight = number()?.saturating_sub(1),
                "shadow" => style.shadow = number()?,
                "stroke" => style.stroke = number()?,
                "font" => {
                    style.font = match value.as_ref() {
                        "0" => 0,
                        "1" => 1,
                        _ => return Err(
                            "Use a Baloo or Segoe UI link, or choose a font file under Appearance.",
                        ),
                    }
                }
                "scale" => style.scale = percent()?.min(150) as u8,
                "emoteScale" => style.emote_scale = percent()?,
                "animate" => style.animate = enabled,
                "readable" => style.readable = enabled,
                "hide_badges" => style.badges = !enabled,
                "hide_colon" => style.colon = !enabled,
                "hide_paints" if enabled => style.effect = 0,
                "center" => style.centre = enabled,
                "invert" => style.reverse = enabled,
                "hide_commands" => style.commands = !enabled,
                "bots" => style.bots = enabled,
                "platform_indicator" => {
                    style.indicator = match value.as_ref() {
                        "badge" => 1,
                        "minimal" => 2,
                        _ => 0,
                    }
                }
                _ => {}
            }
        }
        style.clean();
        Ok(style)
    }
}

// Save just the pixels under the animated labels or chat sample, including
// the static checkboxes and hover states, whenever the dialog is repainted.
struct Backdrop {
    area: Rect,
    bounds: [u32; 4],
    pixels: tiny_skia::Pixmap,
    gallery: bool,
}

#[derive(Default)]
pub struct Preview {
    renderer: ChatRenderer,
    underlay: Option<Backdrop>,
    gallery: Option<render::Gallery>,
    started: Option<Instant>,
    lines: Vec<LineRef>,
    replay: Option<(Instant, Vec<LineRef>)>,
}
impl Preview {
    // Post one more sample to the existing stack. Keep the previous rows
    // eligible for the same exit animation as a full live overlay.
    pub(super) fn replay(&mut self, style: &ChatStyle) {
        let Some(start) = self.started else { return };
        let Some(index) = self
            .lines
            .iter()
            .rposition(|line| style.visible(line, start))
        else {
            return;
        };
        let now = Instant::now();
        self.replay = Some((now, self.lines.clone()));
        let mut next = (*self.lines.remove(index)).clone();
        next.received = now;
        self.lines.insert(0, std::sync::Arc::new(next));
    }

    pub(crate) fn paint(&mut self, c: &mut Canvas, area: Rect, style: &ChatStyle, gallery: bool) {
        let bounds @ [l, t, r, b] = c.bounds_px(area.inset(-1.));
        self.underlay = tiny_skia::IntRect::from_ltrb(l as i32, t as i32, r as i32, b as i32)
            .and_then(|rect| c.pixels.clone_rect(rect))
            .map(|pixels| Backdrop {
                area,
                bounds,
                pixels,
                gallery,
            });
        if !self.overlay(c, area, style, gallery) {
            self.underlay = None;
        }
    }

    pub fn animated(&self) -> bool {
        self.underlay.is_some()
    }

    // Only the saved rectangle is written in RGBA. The native window can
    // submit it directly without redrawing the rest of the studio.
    pub fn refresh(&mut self, c: &mut Canvas, style: &ChatStyle) -> Option<[u32; 4]> {
        let layer = self.underlay.as_ref()?;
        let [left, top, right, bottom] = layer.bounds;
        if right > c.pixels.width() || bottom > c.pixels.height() {
            return None;
        }
        let stride = c.pixels.width() as usize * 4;
        let width = (right - left) as usize * 4;
        for (row, src) in layer.pixels.data().chunks_exact(width).enumerate() {
            let at = (top as usize + row) * stride + left as usize * 4;
            c.pixels.data_mut()[at..at + width].copy_from_slice(src);
        }
        let bounds = layer.bounds;
        if !self.overlay(c, layer.area, style, layer.gallery) {
            self.underlay = None;
        }
        Some(bounds)
    }

    fn overlay(&mut self, c: &mut Canvas, area: Rect, style: &ChatStyle, gallery: bool) -> bool {
        if gallery {
            c.image(self.gallery(style), area);
            return true;
        }
        let (image, moving) = self.draw(style);
        let height = image.height() as f32 * area.w / image.width() as f32;
        c.image(
            &image,
            crate::draw::rect(area.x, area.b() - height, area.w, height),
        );
        if image.height() <= 20 {
            c.centre(
                area,
                "No samples match these filters",
                13.,
                false,
                crate::draw::MUTED,
            );
        }
        moving
    }

    fn gallery(&mut self, style: &ChatStyle) -> &tiny_skia::Pixmap {
        let start = *self.started.get_or_insert_with(Instant::now);
        self.gallery.get_or_insert_with(render::Gallery::new).draw(
            style,
            Motion::phase(start.elapsed(), style.speed) as f32 / CYCLE_US as f32,
        )
    }

    fn draw(&mut self, style: &ChatStyle) -> (tiny_skia::Pixmap, bool) {
        let start = *self.started.get_or_insert_with(Instant::now);
        if self.lines.is_empty() {
            self.renderer = ChatRenderer::samples();
            for i in (0..8).rev() {
                let mut l = super::simulation::sample_chat(i, start);
                if i == 6 {
                    l.name = "starbowler99".into();
                    l.text = "Nice play!".into();
                }
                self.lines.push(std::sync::Arc::new(l));
            }
        }
        let lines: Vec<_> = self
            .lines
            .iter()
            .filter(|l| style.visible(l, start))
            .take(style.messages)
            .cloned()
            .collect();
        let now = Instant::now();
        let age = self
            .replay
            .as_ref()
            .map_or(ENTRY_DURATION, |(t, _)| now.duration_since(*t));
        let motion = Motion::at(style, &lines, now.duration_since(start), age);
        if !motion.entering() {
            self.replay = None;
        }
        let tail = self
            .replay
            .as_ref()
            .map_or(&[][..], |(_, lines)| lines.as_slice());
        (
            self.renderer.paint_with_tail(style, &lines, tail, motion),
            motion.active(style, &lines),
        )
    }
}
