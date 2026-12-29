//! Fixed 10 ms chunks of interleaved stereo PCM16 at 48 kHz. Destinova's
//! loopback_mix.rs accumulator and saturating finish, with per-input gains.
pub mod packets;
pub mod routing;
use crate::studio::Studio;
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs,
    path::Path,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

pub const SAMPLES: usize = 960;

/// Snapshot routes at capture start or when saving input settings. Empty endpoint IDs are Windows Default.
/// None means no monitoring. Never substitute desktop audio for a failed app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routes {
    pub pid: u32,
    pub selected_app: bool,
    desktop_for_window: bool,
    pub routing: routing::Routing,
    pub tracks: Vec<usize>,
    pub desktop: String,
    pub microphone: String,
    pub listen: Option<String>,
}
impl Routes {
    pub fn inputs_changed(old: &Studio, new: &Studio) -> bool {
        old.microphone != new.microphone
            || old.desktop_output != new.desktop_output
            || old.desktop_for_window != new.desktop_for_window
            || old.listen_output != new.listen_output
            || old.routing != new.routing
    }

    /// Changing mic, mix or monitoring must not replace the live app with
    /// another window (or the whole desktop) after a scene switch.
    pub fn needs_new_readers(&mut self, current: &Self) -> bool {
        if self.desktop_for_window == current.desktop_for_window
            && self.routing.apps_only == current.routing.apps_only
        {
            self.pid = current.pid;
            self.selected_app = current.selected_app;
        }
        self.desktop_for_window != current.desktop_for_window
            || self.desktop != current.desktop
            || self.microphone != current.microphone
            || self.listen != current.listen
            || self.routing.apps_only != current.routing.apps_only
            || self.routing.apps.iter().map(|app| &app.path).ne(current
                .routing
                .apps
                .iter()
                .map(|app| &app.path))
    }

    pub fn from_studio(doc: &Studio, window_pid: u32) -> Self {
        Self {
            desktop_for_window: doc.desktop_for_window,
            selected_app: !doc.desktop_for_window
                && !doc.routing.apps_only
                && (window_pid != 0 || doc.app_audio().is_some()),
            routing: doc.routing.clone(),
            tracks: doc.active_audio_tracks().collect(),
            pid: if doc.desktop_for_window || doc.routing.apps_only {
                0
            } else {
                window_pid
            },
            desktop: doc.desktop_output.clone(),
            microphone: doc.microphone.clone(),
            listen: doc.listen_output.clone(),
        }
    }
    pub fn monitor_safe(&self, loopback: Option<&str>, output: &str) -> bool {
        self.listen.is_some() && (self.pid != 0 || loopback != Some(output))
    }
}
pub type Peaks = LevelBank<2>;
pub type AppPeaks = LevelBank<{ routing::MAX_APPS }>;
pub struct LevelBank<const N: usize>([AtomicU32; N]);
impl<const N: usize> Default for LevelBank<N> {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU32::new(0)))
    }
}
impl<const N: usize> LevelBank<N> {
    pub fn add_channel(&self, channel: usize, value: u16) {
        // Reserve zero for a display interval with no new PCM block.
        self.0[channel].fetch_max(u32::from(value) + 1, Relaxed);
    }

    pub fn add(&self, levels: [u16; N]) {
        for (i, value) in levels.into_iter().enumerate() {
            self.add_channel(i, value);
        }
    }
    pub fn read(&self) -> [u16; N] {
        self.read_display(&mut [0; N])
    }

    /// A 60 Hz tick can fall between delayed 10 ms blocks. Bridge one such
    /// gap, but show sampled silence immediately and clear stalled inputs.
    pub fn read_display(&self, previous: &mut [u16; N]) -> [u16; N] {
        std::array::from_fn(|i| match self.0[i].swap(0, Relaxed) {
            0 => std::mem::take(&mut previous[i]),
            value => {
                previous[i] = (value - 1) as u16;
                previous[i]
            }
        })
    }
}
pub const MODEL_SIZE: usize = 1_553_664;
pub const MODEL_DIGEST: &str = "69fbd33c10d90e294673427f71fc4a592398d847efb2db19c99484f88b9343e4";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub device: bool,
    pub mic: bool,
    pub clean: bool,
    pub game: bool,
    pub strong: bool,
    pub gains: [u8; 2],
}
impl Settings {
    pub fn from_studio(doc: &Studio) -> Self {
        Self {
            device: doc.device,
            mic: doc.mic,
            clean: doc.clean,
            game: doc.game,
            strong: doc.strong && doc.tier > 0,
            gains: doc.gains,
        }
    }
    pub fn store(self, flags: &AtomicU32) {
        let word = self.device as u32
            | (self.mic as u32) << 1
            | (self.clean as u32) << 2
            | (self.game as u32) << 3
            | (self.strong as u32) << 4
            | (self.gains[0] as u32) << 8
            | (self.gains[1] as u32) << 16;
        flags.store(word, Relaxed);
    }
    pub fn load(flags: &AtomicU32, hot: bool) -> Self {
        let w = flags.load(Relaxed);
        Self {
            device: w & 1 != 0,
            mic: w & 2 != 0,
            clean: w & 4 != 0 && !hot,
            game: w & 8 != 0 && !hot,
            strong: w & 16 != 0 && !hot,
            gains: [(w >> 8) as u8, (w >> 16) as u8],
        }
    }
}

pub struct Pcm {
    data: [i16; SAMPLES * 6],
    start: usize,
    len: usize,
}
impl Default for Pcm {
    fn default() -> Self {
        Self {
            data: [0; SAMPLES * 6],
            start: 0,
            len: 0,
        }
    }
}
impl Pcm {
    /// Discard the oldest data after a device discontinuity. Never let the
    /// audio queue keep growing behind the shared wall clock.
    pub fn push(&mut self, mut input: &[i16]) {
        let cap = self.data.len();
        if input.len() > cap {
            input = &input[input.len() - cap..];
        }
        let at = (self.start + self.len) % cap;
        let n = (cap - at).min(input.len());
        self.data[at..at + n].copy_from_slice(&input[..n]);
        self.data[..input.len() - n].copy_from_slice(&input[n..]);
        self.len += input.len();
        if self.len > cap {
            self.start = (self.start + self.len - cap) % cap;
            self.len = cap;
        }
    }
    pub fn pop(&mut self, out: &mut [i16; SAMPLES]) {
        let n = SAMPLES.min(self.len);
        let first = n.min(self.data.len() - self.start);
        out[..first].copy_from_slice(&self.data[self.start..self.start + first]);
        out[first..n].copy_from_slice(&self.data[..n - first]);
        out[n..].fill(0);
        self.start = (self.start + n) % self.data.len();
        self.len -= n;
    }
}

extern "C" {
    fn cs_noise_create(model: *const u8, size: usize) -> *mut c_void;
    fn cs_noise_free(instance: *mut c_void);
    fn cs_noise_process(instance: *mut c_void, samples: *mut i16, stride: i32);
}
struct Noise(*mut c_void);
impl Noise {
    fn new(model: Option<&[u8]>) -> Option<Self> {
        let (p, n) = model.map_or((std::ptr::null(), 0), |m| (m.as_ptr(), m.len()));
        let filter = unsafe { cs_noise_create(p, n) };
        (!filter.is_null()).then_some(Self(filter))
    }
    fn apply(&mut self, block: &mut [i16; SAMPLES], side: usize) {
        unsafe {
            cs_noise_process(self.0, block[side..].as_mut_ptr(), 2);
        }
    }
}
impl Drop for Noise {
    fn drop(&mut self) {
        unsafe {
            cs_noise_free(self.0);
        }
    }
}

pub fn weights(path: &Path) -> Option<Vec<u8>> {
    if path.metadata().ok()?.len() != MODEL_SIZE as u64 {
        return None;
    }
    let data = fs::read(path).ok()?;
    (format!("{:x}", Sha256::digest(&data)) == MODEL_DIGEST).then_some(data)
}

#[derive(Default)]
pub struct Mixer {
    single: Option<routing::Mixes>,
    microphone: Option<Noise>,
    strong: Option<Noise>,
    game: [Option<Noise>; 2],
    pub peaks: [u16; 2],
}
impl Mixer {
    /// Prepare filters on settings changes, outside steady-state processing.
    pub fn configure(&mut self, s: Settings, path: &Path) -> bool {
        if s.game && s.device {
            for f in &mut self.game {
                if f.is_none() {
                    *f = Noise::new(None);
                }
            }
        } else {
            self.game = [None, None];
        }
        if s.mic && s.clean {
            if s.strong && self.strong.is_none() {
                self.strong = weights(path).and_then(|w| Noise::new(Some(&w)));
            }
            if !s.strong {
                self.strong = None;
            }
            if self.strong.is_none() && self.microphone.is_none() {
                self.microphone = Noise::new(None);
            }
        } else {
            self.strong = None;
            self.microphone = None;
        }
        !s.mic || !s.clean || !s.strong || self.strong.is_some()
    }
    fn filter_device(&mut self, device: &mut [i16; SAMPLES], s: Settings) {
        if s.device && s.game {
            for (side, f) in self.game.iter_mut().enumerate() {
                if let Some(f) = f {
                    f.apply(device, side);
                }
            }
        }
    }
    fn filter_mic(&mut self, mic: &mut [i16; SAMPLES], s: Settings) {
        if s.mic && s.clean {
            // Voice is mono. Process it once, then route it to both sides.
            for pair in mic.as_chunks_mut::<2>().0 {
                pair[0] = ((pair[0] as i32 + pair[1] as i32) / 2) as i16;
            }
            if let Some(f) = self.strong.as_mut().or(self.microphone.as_mut()) {
                f.apply(mic, 0);
            }
            for pair in mic.as_chunks_mut::<2>().0 {
                pair[1] = pair[0];
            }
        }
    }
    /// An idle meter has no encoder clock. Drain a burst in one poll, keeping
    /// its loudest sample. Only the filters need complete 10 ms blocks.
    pub fn meter_input(&mut self, i: usize, queue: &mut Pcm, s: Settings, levels: &Peaks) {
        self.meter_source(i, queue, s, levels, 100);
    }
    pub fn meter_source(
        &mut self,
        i: usize,
        queue: &mut Pcm,
        s: Settings,
        levels: &Peaks,
        trim: u8,
    ) -> Option<u16> {
        if ![s.device, s.mic][i] {
            levels.add_channel(i, 0);
            return Some(0);
        }
        let filtered = if i == 0 { s.game } else { s.clean };
        let minimum = if filtered { SAMPLES } else { 1 };
        if queue.len < minimum {
            return None;
        }
        let mut block = [0; SAMPLES];
        let mut peak = 0;
        while queue.len >= minimum {
            queue.pop(&mut block);
            if i == 0 {
                self.filter_device(&mut block, s);
            } else {
                self.filter_mic(&mut block, s);
            }
            for sample in block {
                peak = peak.max(sample.unsigned_abs());
            }
        }
        // Applying gain once to the largest magnitude gives the same peak as capture.
        let value = scaled_peak(peak, s.gains[i], trim);
        levels.add_channel(i, value);
        Some(value)
    }
    pub fn route_device(
        &mut self,
        block: [i16; SAMPLES],
        s: Settings,
        mask: u8,
        mixes: &mut routing::Mixes,
    ) -> u16 {
        self.route_app(block, s, mask, mixes, 100)
    }
    pub fn route_app(
        &mut self,
        mut block: [i16; SAMPLES],
        s: Settings,
        mask: u8,
        mixes: &mut routing::Mixes,
        trim: u8,
    ) -> u16 {
        if !s.device {
            return 0;
        }
        self.filter_device(&mut block, s);
        let peak = block.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        if peak != 0 {
            mixes.add_scaled(mask, &block, s.gains[0], trim);
        }
        scaled_peak(peak, s.gains[0], trim)
    }
    pub fn route_mic(
        &mut self,
        mut mic: [i16; SAMPLES],
        s: Settings,
        mask: u8,
        mixes: &mut routing::Mixes,
        monitor: impl FnOnce(&[i16; SAMPLES]),
    ) -> u16 {
        if !s.mic {
            return 0;
        }
        self.filter_mic(&mut mic, s);
        mixes.add(mask, &mic, s.gains[1]);
        let mut peak = 0;
        for v in &mut mic {
            *v = (i32::from(*v) * i32::from(s.gains[1]) / 100) as i16;
            peak = peak.max(v.unsigned_abs());
        }
        monitor(&mic);
        peak
    }
    pub fn mix(
        &mut self,
        device: [i16; SAMPLES],
        mic: [i16; SAMPLES],
        s: Settings,
    ) -> [i16; SAMPLES] {
        self.mix_with_monitor(device, mic, s, |_| {})
    }
    pub fn mix_with_monitor(
        &mut self,
        device: [i16; SAMPLES],
        mic: [i16; SAMPLES],
        s: Settings,
        monitor: impl FnOnce(&[i16; SAMPLES]),
    ) -> [i16; SAMPLES] {
        let mut mixes = self
            .single
            .take()
            .unwrap_or_else(|| routing::Mixes::new(&[0]));
        self.peaks[0] = self.route_device(device, s, 1, &mut mixes);
        self.peaks[1] = self.route_mic(mic, s, 1, &mut mixes, monitor);
        let (_, block) = mixes.drain().next().unwrap();
        self.single = Some(mixes);
        block
    }
}
fn scaled_peak(peak: u16, gain: u8, trim: u8) -> u16 {
    (u32::from(peak) * u32::from(gain) * u32::from(trim) / 10_000) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn levels_and_mute() {
        let mut m = Mixer::default();
        let mut s = Settings {
            device: true,
            mic: true,
            gains: [100, 100],
            ..Default::default()
        };
        assert_eq!(m.mix([32000; 960], [5000; 960], s), [32767; 960]);
        s.mic = false;
        s.gains[0] = 50;
        assert_eq!(m.mix([-20000; 960], [10000; 960], s), [-10000; 960]);
        s.clean = true;
        s.game = true;
        s.strong = true;
        s.mic = true;
        let flags = AtomicU32::new(0);
        s.store(&flags);
        assert_eq!(s, Settings::load(&flags, false));
        let hot = Settings::load(&flags, true);
        assert!(!hot.clean && !hot.game && !hot.strong && hot.mic);
        assert!(!m.configure(s, Path::new("missing-model")));
        m.mix([0; 960], [70; 960], s);
    }
    #[test]
    fn queue_is_bounded_and_fills_gaps() {
        let mut queue = Pcm::default();
        let mut out = [0; 960];
        queue.push(&[7; 12]);
        queue.pop(&mut out);
        assert_eq!(out[11], 7);
        assert_eq!(out[12], 0);
        for i in 1..=12 {
            queue.push(&[i; 960]);
        }
        for i in 7..=12 {
            queue.pop(&mut out);
            assert_eq!(out, [i; 960]);
        }
        queue.pop(&mut out);
        assert_eq!(out, [0; 960]);
    }
}

#[cfg(test)]
mod routing_tests {
    use super::*;
    #[test]
    fn loopback_and_listen_are_independent_and_default_app_capture_is_private() {
        let mut doc = Studio::default();
        assert_eq!(Routes::from_studio(&doc, 48).pid, 48);
        assert_eq!(Routes::from_studio(&doc, 0).pid, 0);
        doc.desktop_output = "wave-stream".into();
        doc.microphone = "wave-mic".into();
        doc.listen_output = Some("headphones".into());
        let app = Routes::from_studio(&doc, 48);
        assert_eq!(app.pid, 48);
        doc.desktop_for_window = true;
        let desktop = Routes::from_studio(&doc, 48);
        assert_eq!(desktop.pid, 0);
        assert_eq!(desktop.desktop, "wave-stream");
        assert_eq!(desktop.microphone, "wave-mic");
        assert!(!desktop.monitor_safe(Some("headphones"), "headphones"));
        assert!(desktop.monitor_safe(Some("wave-stream"), "headphones"));
        let saved = Studio::read(&serde_json::to_string(&doc).unwrap(), || 0);
        assert_eq!(Routes::from_studio(&saved, 48), desktop);
    }
    #[test]
    fn idle_meters_drain_bursts_without_dropping_transients_or_inventing_silence() {
        let mut mixer = Mixer::default();
        let s = Settings {
            device: true,
            mic: true,
            gains: [50, 25],
            ..Default::default()
        };
        let levels = Peaks::default();
        let mut queue = Pcm::default();
        let mut previous = [0; 2];
        for sample in [0, 1, i16::MIN, 600, 42, 0] {
            queue.push(&[sample; SAMPLES]);
        }
        mixer.meter_input(0, &mut queue, s, &levels);
        assert_eq!(queue.len, 0);
        queue.push(&[-4000, 2000]);
        mixer.meter_input(1, &mut queue, s, &levels);
        assert_eq!(levels.read_display(&mut previous), [16384, 1000]);

        mixer.meter_input(0, &mut queue, s, &levels);
        queue.push(&[0; SAMPLES]);
        mixer.meter_input(1, &mut queue, s, &levels);
        assert_eq!(levels.read_display(&mut previous), [16384, 0]);
        assert_eq!(levels.read_display(&mut previous), [0; 2]);
    }

    #[test]
    fn filtered_idle_meters_match_capture_across_split_packets() {
        let s = Settings {
            device: true,
            mic: true,
            game: true,
            clean: true,
            gains: [75, 38],
            ..Default::default()
        };
        let mut capture = Mixer::default();
        let mut idle = Mixer::default();
        for mixer in [&mut capture, &mut idle] {
            mixer.configure(s, Path::new("missing-model"));
        }
        let levels = Peaks::default();
        let mut queues = [Pcm::default(), Pcm::default()];
        for n in 0..4 {
            let block = std::array::from_fn(|i| (i * 177 + n * 341) as i16);
            capture.mix(block, block, s);
            for (i, queue) in queues.iter_mut().enumerate() {
                queue.push(&block[..240]);
                idle.meter_input(i, queue, s, &levels);
                assert_eq!(queue.len, 240);
                queue.push(&block[240..]);
                idle.meter_input(i, queue, s, &levels);
            }
            assert_eq!(levels.read(), capture.peaks);
        }
    }

    #[test]
    fn meter_bridges_one_late_block_but_displays_actual_silence_immediately() {
        let levels = Peaks::default();
        let mut previous = [0; 2];
        let active = [32768, 9600];
        levels.add(active);
        levels.add([1, 0]);
        assert_eq!(levels.read_display(&mut previous), active);
        assert_eq!(levels.read_display(&mut previous), active);
        assert_eq!(levels.read_display(&mut previous), [0, 0]);
        levels.add(active);
        assert_eq!(levels.read_display(&mut previous), active);
        levels.add([0, 0]);
        assert_eq!(levels.read_display(&mut previous), [0, 0]);
    }

    #[test]
    fn monitor_is_post_gain_mic_only_and_meters_hold_then_reset() {
        let mut m = Mixer::default();
        let mut s = Settings {
            device: true,
            mic: true,
            gains: [100, 50],
            ..Default::default()
        };
        let levels = Peaks::default();
        let output = m.mix_with_monitor([3000; SAMPLES], [-2000; SAMPLES], s, |v| {
            assert_eq!(v, &[-1000; SAMPLES])
        });
        assert_eq!(output, [2000; SAMPLES]);
        levels.add(m.peaks);
        s.mic = false;
        m.mix_with_monitor([i16::MIN; SAMPLES], [500; SAMPLES], s, |_| {
            panic!("muted microphone played")
        });
        levels.add(m.peaks);
        assert_eq!(levels.read(), [32768, 1000]);
        assert_eq!(levels.read(), [0, 0]);
        assert_eq!(m.peaks[1], 0);
    }
}
