//! Track numbers are zero-based internally. A source may be present in several
//! mixes. A destination gets one mix and, on Twitch only, an optional second.
use crate::studio::Studio;
use serde::{Deserialize, Serialize};

pub const TRACKS: usize = 6;
pub const MAX_APPS: usize = 6;
const _: () = assert!(MAX_APPS <= std::mem::size_of::<u64>());
const MASK: u8 = (1 << TRACKS) - 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Application {
    /// Resolve this image again on each capture. Never persist or reuse a PID.
    pub path: String,
    pub tracks: u8,
    #[serde(default = "unity")]
    pub gain: u8,
    #[serde(default)]
    pub muted: bool,
}

fn unity() -> u8 {
    100
}

impl Application {
    pub fn new(path: String) -> Self {
        Self {
            path,
            tracks: 1,
            gain: unity(),
            muted: false,
        }
    }

    pub fn level(&self) -> u8 {
        if self.muted {
            0
        } else {
            self.gain.min(100)
        }
    }
}

/// One lock-free snapshot per PCM block, shared by every process tree of an
/// app. Input changes replace the list on the sound thread.
#[derive(Default)]
pub struct AppLevels(std::sync::atomic::AtomicU64);

impl AppLevels {
    pub fn store(&self, routing: &Routing) {
        let mut bytes = [0; 8];
        for (byte, app) in bytes.iter_mut().zip(&routing.apps) {
            *byte = app.level();
        }
        self.0.store(
            u64::from_le_bytes(bytes),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    pub fn load(&self) -> [u8; MAX_APPS] {
        let bytes = self
            .0
            .load(std::sync::atomic::Ordering::Relaxed)
            .to_le_bytes();
        std::array::from_fn(|i| bytes[i])
    }
}

pub fn app_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routing {
    // An empty app list must never switch capture back to the desktop.
    pub apps_only: bool,
    pub apps: Vec<Application>,
    pub device: u8,
    pub microphone: u8,
    pub alerts: u8,
}
impl Default for Routing {
    fn default() -> Self {
        Self {
            apps_only: false,
            apps: vec![],
            device: 1,
            microphone: 1,
            alerts: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Device,
    Microphone,
    Alerts,
    App(usize),
}

impl Routing {
    pub fn normalise(&mut self) {
        self.device &= MASK;
        self.microphone &= MASK;
        self.alerts &= MASK;
        let mut seen = std::collections::HashSet::new();
        self.apps.retain_mut(|a| {
            a.tracks &= MASK;
            a.gain = a.gain.min(100);
            !a.path.is_empty()
                && a.path.len() <= 32768
                && !a.path.contains(char::is_control)
                && seen.insert(a.path.to_lowercase())
        });
        self.apps.truncate(MAX_APPS);
    }

    pub fn toggle(&mut self, input: Input, track: usize) {
        if track >= TRACKS {
            return;
        }
        let tracks = match input {
            Input::Device if !self.apps_only => &mut self.device,
            Input::Microphone => &mut self.microphone,
            Input::Alerts => &mut self.alerts,
            Input::App(i) if self.apps_only && i < self.apps.len() => &mut self.apps[i].tracks,
            _ => return,
        };
        *tracks ^= 1 << track;
    }

    pub fn assigned(&self) -> u8 {
        self.microphone
            | self.alerts
            | if self.apps_only {
                self.apps.iter().fold(0, |mask, a| mask | a.tracks)
            } else {
                self.device
            }
    }
}

impl Studio {
    /// Commit the new subscription set atomically when an output is attached
    /// or detached. The microphone, app capture and retained AAC clocks continue.
    pub fn audio_track_mask(&self) -> u32 {
        self.active_audio_tracks()
            .fold(0, |mask, track| mask | (1 << track))
    }
    /// Local modes have already detached network destinations and VOD tracks.
    pub fn active_audio_tracks(&self) -> impl Iterator<Item = usize> {
        let mut used = [false; TRACKS];
        if self.full || self.replay != 0 || self.outputs.active().next().is_none() {
            used[self.outputs.record_track] = true;
        }
        for (_, d) in self.outputs.active() {
            used[d.track] = true;
            if let Some(track) = d.vod_track() {
                used[track] = true;
            }
        }
        (0..TRACKS).filter(move |&i| used[i])
    }
}

use super::SAMPLES;

/// Allocate accumulators only when the subscribed tracks change. Keep the
/// gain products wide until all sources have contributed, then saturate once.
pub struct Mixes(Vec<TrackMix>);

struct TrackMix {
    track: usize,
    total_gain: i32,
    sum: [i32; SAMPLES],
    wide: [i64; SAMPLES],
}

const UNITY: i32 = 100 * 100;
// A signed 16-bit sample can be scaled by 65536 exactly in i32. The
// nonnegative sum of the two-percentage products bounds every sample.
const I32_GAIN_LIMIT: i32 = 1 << 16;

impl TrackMix {
    fn add(&mut self, pcm: &[i16; SAMPLES], factor: i32) {
        // A single product is at most 255 * 255. Overwrite the first
        // contribution after draining so we never have to clear either block.
        let next = self.total_gain.saturating_add(factor);
        if next <= I32_GAIN_LIMIT {
            if self.total_gain == 0 {
                for (sum, &v) in self.sum.iter_mut().zip(pcm) {
                    *sum = i32::from(v) * factor;
                }
            } else {
                for (sum, &v) in self.sum.iter_mut().zip(pcm) {
                    *sum += i32::from(v) * factor;
                }
            }
        } else if self.total_gain <= I32_GAIN_LIMIT {
            // Move to the wider buffer once for large mixes, before any
            // overflow. Round and clip only when every source has contributed.
            for ((wide, &sum), &v) in self.wide.iter_mut().zip(&self.sum).zip(pcm) {
                *wide = i64::from(sum) + i64::from(i32::from(v) * factor);
            }
        } else {
            for (sum, &v) in self.wide.iter_mut().zip(pcm) {
                *sum += i64::from(i32::from(v) * factor);
            }
        }
        self.total_gain = next;
    }

    fn drain(&mut self) -> (usize, [i16; SAMPLES]) {
        let block = match std::mem::take(&mut self.total_gain) {
            0 => [0; SAMPLES],
            1..=I32_GAIN_LIMIT => {
                std::array::from_fn(|i| (self.sum[i] / UNITY).clamp(-32768, 32767) as i16)
            }
            _ => std::array::from_fn(|i| {
                (self.wide[i] / i64::from(UNITY)).clamp(-32768, 32767) as i16
            }),
        };
        (self.track, block)
    }
}

impl Mixes {
    pub fn new(tracks: &[usize]) -> Self {
        Self(
            tracks
                .iter()
                .map(|&track| TrackMix {
                    track,
                    sum: [0; SAMPLES],
                    total_gain: 0,
                    wide: [0; SAMPLES],
                })
                .collect(),
        )
    }

    pub fn add(&mut self, mask: u8, pcm: &[i16; SAMPLES], gain: u8) {
        self.add_scaled(mask, pcm, gain, 100);
    }

    // Keep both percentages at full resolution until the final sum. Up to
    // four process trees per app can contribute to the same stereo track.
    pub(super) fn add_scaled(&mut self, mask: u8, pcm: &[i16; SAMPLES], gain: u8, trim: u8) {
        let factor = i32::from(gain) * i32::from(trim);
        if factor == 0 || mask == 0 {
            return;
        }
        for mix in &mut self.0 {
            if mask & (1 << mix.track) != 0 {
                mix.add(pcm, factor);
            }
        }
    }

    pub fn drain(&mut self) -> impl Iterator<Item = (usize, [i16; SAMPLES])> + '_ {
        self.0.iter_mut().map(TrackMix::drain)
    }
}

#[test]
fn silent_unity_and_weighted_tracks_match_the_full_precision_mix_across_ticks() {
    let tracks = [0, 1, 5];
    let mut mixes = Mixes::new(&tracks);
    for tick in 0..96 {
        let mut reference = [[0i64; SAMPLES]; 3];
        for source in 0..(tick % 30) {
            let mask = [0x03, 0x21, 0x23, 0x20, 0x01][source % 5];
            let (gain, trim) = match (tick + source) % 5 {
                0 => (37, 91),
                1 => (0, 100),
                _ => (100, 100),
            };
            let pcm = std::array::from_fn(|i| (i * 197 + tick * 773 + source * 8191) as i16);
            mixes.add_scaled(mask, &pcm, gain, trim);
            for (&track, sums) in tracks.iter().zip(&mut reference) {
                if mask & (1 << track) != 0 {
                    for (sum, &sample) in sums.iter_mut().zip(&pcm) {
                        *sum += i64::from(sample) * i64::from(gain) * i64::from(trim);
                    }
                }
            }
        }
        for ((track, pcm), (want, sums)) in mixes.drain().zip(tracks.into_iter().zip(reference)) {
            assert_eq!(track, want);
            assert_eq!(pcm, sums.map(|v| (v / 10_000).clamp(-32768, 32767) as i16));
        }
    }
}

#[test]
fn full_scale_sources_cancel_exactly_across_the_wide_accumulator_boundary() {
    let mut mixes = Mixes::new(&[0]);
    for sources in [4, 8, 0, 4] {
        for i in 0..sources {
            let sample = if i < 4 { i16::MIN } else { i16::MAX };
            mixes.add_scaled(1, &[sample; SAMPLES], 128, 128);
        }
        let expected = match sources {
            4 => i16::MIN, // 4 * 128 * 128 is the exact i32 boundary.
            8 => -6,       // (-32768 + 32767) * 65536 / 10000.
            _ => 0,
        };
        assert_eq!(mixes.drain().next().unwrap().1, [expected; SAMPLES]);
    }
    mixes.add_scaled(1, &[i16::MIN; SAMPLES], 255, 255);
    mixes.add_scaled(1, &[i16::MAX; SAMPLES], 255, 255);
    assert_eq!(mixes.drain().next().unwrap().1, [-6; SAMPLES]);
}

/// Process loopback includes descendants. Collapse browser helpers under
/// their root. When a launcher contains a separately routed application,
/// leave the launcher out so the child cannot bleed into a different mix.
#[derive(Default)]
pub struct ProcessTree(std::collections::BTreeMap<u32, (u32, Option<usize>)>);

impl ProcessTree {
    pub fn insert(&mut self, pid: u32, parent: u32, app: Option<usize>) {
        self.0.insert(pid, (parent, app));
    }

    pub fn roots(&self, studio: u32) -> Vec<(usize, u32)> {
        let ancestors = |pid| {
            std::iter::successors(Some(pid), |p| self.0.get(p).map(|v| v.0))
                .skip(1)
                .take_while(move |&p| p != 0 && p != pid)
                .take(64)
        };
        let selected = self
            .0
            .iter()
            .filter_map(|(&pid, &(_, app))| Some((app?, pid)));
        let mut exclude = std::collections::BTreeSet::from([studio]);
        exclude.extend(ancestors(studio));
        for (app, pid) in selected.clone() {
            for up in ancestors(pid) {
                if self
                    .0
                    .get(&up)
                    .is_some_and(|&(_, i)| i.is_some() && i != Some(app))
                {
                    exclude.insert(up);
                }
            }
        }
        selected
            .filter(|&(app, pid)| {
                !exclude.contains(&pid)
                    && !ancestors(pid).any(|p| {
                        !exclude.contains(&p)
                            && self.0.get(&p).is_some_and(|&(_, i)| i == Some(app))
                    })
            })
            .collect()
    }
}
