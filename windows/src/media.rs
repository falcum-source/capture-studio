//! Encoded packets only. A producer can never block the encoder on a slow
//! disk or network destination. One reusable payload per encoded sample, independent queue budgets per sink.
use crossbeam_channel::{bounded, Receiver, Sender};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Config,
    Key,
    Video,
    Audio,
}
pub struct Packet {
    pub kind: Kind,
    pub(crate) vod: bool,
    pub us: u64,
    pub duration: u32,
    pub(crate) data: Arc<Vec<u8>>,
    outstanding: Arc<AtomicUsize>,
}
impl Drop for Packet {
    fn drop(&mut self) {
        self.outstanding.fetch_sub(1, Relaxed);
    }
}
#[derive(Default)]
pub struct Counters {
    pub frames: AtomicU64,
    pub keyframes: AtomicU64,
    pub upload_budget: AtomicU64,
    pub requested_bps: AtomicU64,
    pub repeated: AtomicU64,
    pub encoder_late: AtomicU64,
    pub encoder_limited: AtomicU64,
    pub encoder_busy: AtomicU64,
    pub encoder_invalid: AtomicU64,
    pub dropped: AtomicU64,
    pub audio_dropped: AtomicU64,
    pub sent: AtomicU64,
    pub pressure: AtomicBool,
    /// One throughput sample from a growing TCP send queue. Zero when idle.
    pub congested_bps: AtomicU64,
    /// Unsent bytes at the last socket sample. MAX disables quicker recovery
    /// if the platform cannot report the size of its send queue.
    pub tcp_unsent: AtomicU64,
    pub request_key: AtomicBool,
    pub save: AtomicBool,
    pub buffered: AtomicU64,
    pub replay_seconds: AtomicU64,
    pub replay_failed: AtomicBool,
    pub exporting: AtomicBool,
    pub live: AtomicBool,
    pub delay_left: AtomicU64,
    pub failed: AtomicBool,
    pub rate_refusals: AtomicU64,
}
// A producer keeps one strong reference. A slot can only be reused once
// every consumer has finished with it. Separate size classes prevent a
// single large keyframe from inflating every ordinary frame or audio slot.
#[derive(Default)]
pub(crate) struct Pool(Vec<Arc<Vec<u8>>>);
impl Pool {
    fn copy(&mut self, data: &[u8]) -> Arc<Vec<u8>> {
        self.try_copy(data, usize::MAX).unwrap()
    }
    pub(crate) fn try_copy(&mut self, data: &[u8], limit: usize) -> Option<Arc<Vec<u8>>> {
        let index = match self.0.iter().position(|v| Arc::strong_count(v) == 1) {
            Some(i) => i,
            None if self.0.len() >= limit => return None,
            None => {
                self.0.push(Arc::new(Vec::new()));
                self.0.len() - 1
            }
        };
        let slot = &mut self.0[index];
        // No weak references are handed to consumers. Only this producer
        // can share the next copy of a slot.
        let bytes = Arc::get_mut(slot).unwrap();
        bytes.clear();
        if bytes.capacity() < data.len() {
            bytes.reserve_exact(data.len().next_power_of_two());
        }
        bytes.extend_from_slice(data);
        Some(slot.clone())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Writer {
    Disk,
    Delay,
    Upload,
}

// Half a second of video at 60 fps. Keep signalling pressure at
// 50 small packets. Allow two seconds of AAC per mix plus half a
// second for the network writer to absorb a burst during catch-up.
const UPLOAD_VIDEO: usize = 30;
const UPLOAD_RESUME: usize = 18;
const AUDIO_PRESSURE: usize = 50;
pub(crate) const AUDIO_PACKETS: usize = 96;
const UPLOAD_AUDIO: usize = AUDIO_PACKETS + 24;
const MIN_UPLOAD_BPS: u32 = 450_000;

impl Writer {
    fn limits(self) -> (usize, usize) {
        match self {
            Writer::Upload => (UPLOAD_VIDEO, UPLOAD_AUDIO),
            Writer::Disk | Writer::Delay => (12, AUDIO_PACKETS),
        }
    }
}

struct Backlog {
    since: u64,
    pending: usize,
    large_in_flight: bool,
}

// Compare completed socket writes with the current video budget. Two
// checkpoints give a moving 150–300 ms window without retaining packets.
#[derive(Default)]
struct Delivery {
    previous: Option<(u64, u64)>,
    recent: Option<(u64, u64)>,
    pressure: Option<(u64, u64)>,
    settle_until: u64,
}

impl Delivery {
    fn slow(bps: u64, budget: u32) -> bool {
        // Include audio and framing. A trickle of headers alone cannot
        // establish the capacity of an upload.
        bps >= 200_000 && bps.saturating_mul(100) < u64::from(budget) * 85
    }

    fn slow_rate(&mut self, us: u64, sent: u64, busy: bool, budget: u32) -> Option<u32> {
        let (at, bytes) = *self.recent.get_or_insert((us, sent));
        if us < at || us - at > 300_000 || sent < bytes {
            *self = Self::default();
            return None;
        }
        if us - at >= 150_000 {
            self.previous = self.recent;
            self.recent = Some((us, sent));
        }
        if !busy || us < self.settle_until {
            self.pressure = None;
            return None;
        }
        // Isolated pressure signals, a stalled encoder and the initial
        // wait for a keyframe are not reliable capacity measurements.
        let (start, last) = self.pressure.get_or_insert((us, us));
        if us.saturating_sub(*last) > 100_000 {
            *start = us;
        }
        *last = us;
        if us.saturating_sub(*start) < 100_000 {
            return None;
        }
        let (then, before) = self.previous?;
        let elapsed = us - then;
        let bps = (sent - before).saturating_mul(8_000_000) / elapsed;
        Self::slow(bps, budget).then_some(bps as u32)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VideoState {
    AwaitingKey,
    Playing,
    // Audio is independent of the lost video prediction chain.
    Recovering,
}

/// When streams share an encoder, the least certain observation wins.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum UploadFlow {
    #[default]
    Unknown,
    Queued,
    Writing,
    Clear,
}

struct Sink {
    track: usize,
    vod: Option<usize>,
    audio_from: [u64; 2],
    tx: Sender<Packet>,
    stats: Arc<Counters>,
    outstanding: [Arc<AtomicUsize>; 3],
    writer: Writer,
    backlog: Option<Backlog>,
    delivery: Delivery,
    video: VideoState,
    config_failed: bool,
}

impl Sink {
    fn wait_for_key(&mut self) {
        // A new connection, recording or spool must still start on a key.
        // Only an established live upload can continue with audio alone.
        self.video = if self.writer == Writer::Upload && self.video != VideoState::AwaitingKey {
            VideoState::Recovering
        } else {
            VideoState::AwaitingKey
        };
        self.stats.request_key.store(true, Relaxed);
    }

    fn feedback(&self) -> (bool, bool, u64) {
        if self.stats.failed.load(Relaxed) {
            return (false, false, 0);
        }
        let bps = self.stats.congested_bps.swap(0, Relaxed);
        let busy = self.stats.pressure.swap(false, Relaxed) || bps != 0;
        // Defer a new key until there's room for the key and at least
        // 200 ms of following video at 60 fps. Count in-flight video,
        // including a blocked socket write, without waiting for AAC.
        let ready = match self.video {
            VideoState::Playing => true,
            VideoState::AwaitingKey => self.tx.len() < 6,
            VideoState::Recovering => {
                self.outstanding[1].load(Relaxed) < UPLOAD_RESUME
                    && self.outstanding[2].load(Relaxed) < 2
            }
        };
        let key = ready && self.stats.request_key.swap(false, Relaxed);
        (busy, key, bps)
    }

    fn upload_flow(&self, us: u64, sent: u64, budget: u32, large: bool) -> UploadFlow {
        let unsent = self.stats.tcp_unsent.load(Relaxed);
        // The delivery checkpoints normally span 150–300 ms. An empty
        // queue during an encoder stall or reconnect says little about
        // capacity. Require fresh progress since the older checkpoint.
        if self.video != VideoState::Playing
            || unsent == u64::MAX
            || !self.delivery.previous.is_some_and(|(at, bytes)| {
                (at..at.saturating_add(400_000)).contains(&us) && sent > bytes
            })
        {
            return UploadFlow::Unknown;
        }
        // Allow about 1/12 second of video in TCP, with room for one
        // 16 KiB TLS record. A blocked application write still counts.
        let frames = self.outstanding[1].load(Relaxed);
        if large || frames > 1 || unsent >= u64::from((budget / 96).max(16 * 1024)) {
            UploadFlow::Queued
        } else if frames == 1 {
            UploadFlow::Writing
        } else {
            UploadFlow::Clear
        }
    }

    fn observe_upload(&mut self, us: u64, duration: u32) {
        // Count only video. A large IDR can hold up the next 200–350 ms
        // of motion even on a healthy link. After it clears, judge whether
        // the queue is actually shrinking. Do not extend the grace period
        // near the half-second queue limit, or after an actual loss.
        let pending = self.outstanding[1].load(Relaxed);
        let threshold = if duration >= 30_000 { 6 } else { 12 };
        if pending < threshold {
            self.backlog = None;
            return;
        }
        let large_in_flight = self.outstanding[2].load(Relaxed) != 0;
        let window = self.backlog.get_or_insert(Backlog {
            since: us,
            pending,
            large_in_flight,
        });
        if pending >= threshold * 2 {
            self.stats.pressure.store(true, Relaxed);
        } else if (window.large_in_flight && !large_in_flight) || pending < window.pending {
            window.since = us;
            window.pending = pending;
            window.large_in_flight = large_in_flight;
        } else if us.saturating_sub(window.since) >= 200_000 {
            self.stats.pressure.store(true, Relaxed);
        }
    }

    fn missed(&mut self, kind: Kind) {
        if self.writer == Writer::Upload {
            self.stats.pressure.store(true, Relaxed);
        }
        if kind == Kind::Audio {
            self.stats.audio_dropped.fetch_add(1, Relaxed);
        } else {
            self.stats.dropped.fetch_add(1, Relaxed);
            self.wait_for_key();
        }
    }
}

/// One per encoder. The outstanding counts include the packet being
/// written, so a stopped reader cannot pin an unbounded number of buffers.
pub struct Fanout {
    sinks: Vec<Sink>,
    pools: [Pool; 3],
    limits: [usize; 3],
    submitted: [u64; 6],
    last_output: u64,
}
impl Fanout {
    pub fn new(bitrate: u32) -> Self {
        Self {
            sinks: Vec::new(),
            pools: Default::default(),
            submitted: [0; 6],
            last_output: 0,
            limits: [
                8192,
                (bitrate as usize / 8 / 12).clamp(128 * 1024, 512 * 1024),
                (bitrate as usize / 8).clamp(1024 * 1024, 8 * 1024 * 1024),
            ],
        }
    }
    pub fn add(&mut self, stats: Arc<Counters>) -> Receiver<Packet> {
        self.add_routed(stats, 0, None)
    }
    pub fn add_routed(
        &mut self,
        stats: Arc<Counters>,
        track: usize,
        vod: Option<usize>,
    ) -> Receiver<Packet> {
        self.subscribe(stats, track, vod, false)
    }
    pub fn add_disk(&mut self, stats: Arc<Counters>, track: usize) -> Receiver<Packet> {
        self.add_writer(stats, track, None, Writer::Disk)
    }
    /// A delayed input starts collecting before RTMP connects, and continues
    /// through reconnects. Only the downstream socket queue waits for live.
    pub fn subscribe(
        &mut self,
        stats: Arc<Counters>,
        track: usize,
        vod: Option<usize>,
        spooling: bool,
    ) -> Receiver<Packet> {
        self.add_writer(
            stats,
            track,
            vod,
            if spooling {
                Writer::Delay
            } else {
                Writer::Upload
            },
        )
    }
    fn add_writer(
        &mut self,
        stats: Arc<Counters>,
        track: usize,
        vod: Option<usize>,
        writer: Writer,
    ) -> Receiver<Packet> {
        let (video, audio) = writer.limits();
        // A live or delayed stream can gain a VOD mix in place. Reserve
        // two more pairs of slots for configuration and keyframes.
        let tracks = if writer == Writer::Disk { 1 } else { 2 };
        let (tx, rx) = bounded(video + audio * tracks + 4);
        self.sinks.push(Sink {
            track,
            vod,
            audio_from: [0; 2],
            tx,
            stats,
            outstanding: Default::default(),
            writer,
            backlog: None,
            delivery: Delivery::default(),
            video: VideoState::AwaitingKey,
            config_failed: false,
        });
        rx
    }
    /// Move staged subscriptions onto an existing encoder after preflight.
    pub fn attach(&mut self, mut staged: Self) {
        self.sinks.append(&mut staged.sinks);
    }
    /// A new destination must not receive audio captured before it joined.
    pub fn attach_at(&mut self, mut staged: Self, us: u64) {
        for sink in &mut staged.sinks {
            sink.audio_from = [us; 2];
        }
        self.attach(staged);
    }
    /// Closing a single queue lets that writer finish already accepted
    /// packets, without interrupting other consumers of the same encoder.
    pub fn remove(&mut self, stats: &Arc<Counters>) {
        self.sinks.retain(|s| !Arc::ptr_eq(&s.stats, stats));
    }
    pub fn route(&mut self, stats: &Arc<Counters>, track: usize, vod: Option<usize>) {
        self.route_at(stats, track, vod, 0);
    }

    /// Never replay buffered audio from a different mix into a new route.
    /// An unchanged live or VOD mix keeps its original timeline.
    pub fn route_at(&mut self, stats: &Arc<Counters>, track: usize, vod: Option<usize>, us: u64) {
        if let Some(sink) = self.sinks.iter_mut().find(|s| Arc::ptr_eq(&s.stats, stats)) {
            if sink.track != track {
                sink.audio_from[0] = us;
            }
            if sink.vod != vod {
                sink.audio_from[1] = us;
            }
            sink.track = track;
            sink.vod = vod;
        }
    }

    pub fn all_failed(&self) -> bool {
        self.sinks.iter().all(|s| s.stats.failed.load(Relaxed))
    }
    pub fn wait_for_key(&mut self) {
        for s in &mut self.sinks {
            s.wait_for_key();
        }
    }
    pub fn feedback(&self) -> (bool, bool) {
        self.sinks
            .iter()
            .map(Sink::feedback)
            .fold((false, false), |(busy, key), (blocked, request, _)| {
                (busy || blocked, key || request)
            })
    }

    /// Drain feedback once per encoder tick. Only a persistently backed-up
    /// live socket can accelerate a cut. Disk and time-shift queues do not
    /// measure how quickly new encoder output is reaching the network.
    pub fn update_upload(&mut self, us: u64, hot: bool, rate: &mut Bandwidth) -> (u32, bool) {
        let (mut busy, mut key, mut slow) = (false, false, false);
        let budget = rate.upload_budget();
        let mut ceiling = budget;
        let mut flow: Option<UploadFlow> = None;
        for sink in &mut self.sinks {
            let (blocked, request, bps) = sink.feedback();
            busy |= blocked;
            key |= request;
            if sink.writer == Writer::Upload {
                if sink.stats.live.load(Relaxed) && !sink.stats.failed.load(Relaxed) {
                    let large = sink.outstanding[2].load(Relaxed) != 0;
                    let sent = sink.stats.sent.load(Relaxed);
                    if budget < rate.target && !hot {
                        let sample = sink.upload_flow(us, sent, budget, large);
                        flow = Some(flow.map_or(sample, |prior| prior.min(sample)));
                    }
                    if !large && us >= sink.delivery.settle_until && Delivery::slow(bps, budget) {
                        // Only the socket can distinguish new writes from
                        // bytes still buffered by the operating system.
                        ceiling = ceiling.min(bps as u32);
                        slow = true;
                    }
                    // Skipping an input leaves a tick with no new packet to
                    // refresh pressure. Continue a measured slowdown only
                    // while the publisher still holds a deep video queue.
                    let deep = sink.outstanding[1].load(Relaxed) >= UPLOAD_RESUME;
                    let continuing = deep && !large && sink.delivery.pressure.is_some();
                    busy |= continuing;
                    if let Some(sent_bps) =
                        sink.delivery
                            .slow_rate(us, sent, (blocked || continuing) && !large, budget)
                    {
                        slow = true;
                        if deep {
                            ceiling = ceiling.min(sent_bps);
                        }
                    }
                } else {
                    sink.delivery = Delivery::default();
                }
            }
        }
        (
            rate.update_measured(
                us,
                busy,
                hot,
                slow.then_some(ceiling),
                flow.unwrap_or_default(),
            ),
            key,
        )
    }
    /// Keep a small window of accepted driver inputs. Comparing timestamps
    /// also retires an input when the encoder silently drops it.
    pub fn video_submitted(&mut self, us: u64) {
        self.submitted.rotate_right(1);
        self.submitted[0] = us;
    }

    /// Omit a predicted frame before it becomes a reference if every
    /// destination is running out of video slots. Keyframes and their
    /// configuration have separate slots. Never delay their schedule.
    pub fn defer_video(&self, key_due: bool) -> bool {
        if key_due || self.sinks.is_empty() {
            return false;
        }
        let pending = self
            .submitted
            .iter()
            .take_while(|&&t| t > self.last_output)
            .count();
        if self.sinks.iter().any(|sink| {
            sink.writer != Writer::Upload
                || sink.video != VideoState::Playing
                || sink.outstanding[1].load(Relaxed) < UPLOAD_VIDEO - pending
                || !sink.stats.live.load(Relaxed)
                || sink.stats.failed.load(Relaxed)
        }) {
            return false;
        }
        for sink in &self.sinks {
            sink.stats.pressure.store(true, Relaxed);
        }
        true
    }

    pub fn send(&mut self, kind: Kind, us: u64, duration: u32, bytes: &[u8]) -> usize {
        if matches!(kind, Kind::Key | Kind::Video) {
            self.last_output = us;
        }
        self.distribute(kind, us, duration, bytes, 0)
    }
    pub fn audio_backlog(&self) -> bool {
        self.sinks
            .iter()
            .any(|s| s.outstanding[0].load(Relaxed) >= 8)
    }
    pub fn audio(&mut self, track: usize, us: u64, bytes: &[u8]) -> usize {
        self.distribute(Kind::Audio, us, 21_333, bytes, track)
    }
    fn distribute(
        &mut self,
        kind: Kind,
        us: u64,
        duration: u32,
        bytes: &[u8],
        track: usize,
    ) -> usize {
        let sync = matches!(kind, Kind::Config | Kind::Key);
        let class = if matches!(kind, Kind::Audio | Kind::Config) {
            0
        } else if kind != Kind::Key && bytes.len() <= self.limits[1] {
            1
        } else {
            2
        };
        let mut shared = None;
        let mut sent = 0;
        for s in &mut self.sinks {
            if (s.writer != Writer::Delay && !s.stats.live.load(Relaxed))
                || s.stats.failed.load(Relaxed)
            {
                continue;
            }
            // The very same AAC packet may be live on one connection,
            // VOD on another and entirely absent from the MP4.
            let vod = kind == Kind::Audio && s.track != track;
            if vod && s.vod != Some(track) {
                continue;
            }
            if kind == Kind::Audio && us < s.audio_from[usize::from(vod)] {
                continue;
            }
            if s.writer == Writer::Upload && matches!(kind, Kind::Video | Kind::Key) {
                s.observe_upload(us, duration);
                // A large frame can occupy the half-second queue by itself.
                // Keep the normal cut schedule until it has had time to
                // drain and we can observe fresh, ordinary socket writes.
                if bytes.len() > self.limits[1] {
                    s.delivery.settle_until = us.saturating_add(750_000);
                }
            }
            if s.video != VideoState::Playing && !sync {
                if kind == Kind::Video {
                    s.stats.dropped.fetch_add(1, Relaxed);
                    continue;
                }
                if s.video == VideoState::AwaitingKey {
                    continue;
                }
            }
            if kind == Kind::Key && s.config_failed {
                continue;
            }
            // Keep space for a fresh configuration and key even under load.
            let count = &s.outstanding[class];
            let pending = count.load(Relaxed);
            if s.writer == Writer::Upload && kind == Kind::Audio && pending >= AUDIO_PRESSURE {
                s.stats.pressure.store(true, Relaxed);
            }
            let (video, packets) = s.writer.limits();
            let audio = packets * (1 + usize::from(s.vod.is_some()));
            let small = audio + if sync { 4 } else { 2 };
            let backlog = audio + video;
            let max = [small, video, if sync { 2 } else { 1 }][class];
            let ok = bytes.len() <= self.limits[class]
                && (sync || s.tx.len() < backlog)
                && pending < max
                && {
                    let data = shared.get_or_insert_with(|| self.pools[class].copy(bytes));
                    count.fetch_add(1, Relaxed);
                    s.tx.try_send(Packet {
                        vod,
                        kind,
                        us,
                        duration,
                        data: data.clone(),
                        outstanding: count.clone(),
                    })
                    .is_ok()
                };
            if kind == Kind::Config {
                s.config_failed = !ok;
            }
            if ok {
                if kind == Kind::Key {
                    s.video = VideoState::Playing;
                }
                sent += 1;
            } else {
                s.missed(kind);
            }
        }
        sent
    }
}

/// Convert Annex B and length-prefixed Media Foundation output to four-byte
/// AVC lengths, excluding parameter sets from access units. Reuse scratch space.
pub struct Avc {
    pub config: Vec<u8>,
    pub sample: Vec<u8>,
    sps: Vec<u8>,
    pps: Vec<u8>,
    pub key: bool,
}
impl Default for Avc {
    fn default() -> Self {
        Self {
            config: Vec::with_capacity(8192),
            sample: Vec::with_capacity(128 * 1024),
            sps: Vec::with_capacity(4096),
            pps: Vec::with_capacity(2048),
            key: false,
        }
    }
}

fn start_code(data: &[u8], start: usize) -> Option<(usize, usize)> {
    let mut i = start + 2;
    while i < data.len() {
        if data[i] == 1 && data[i - 1] == 0 && data[i - 2] == 0 {
            let before = if i >= start + 3 && data[i - 3] == 0 {
                i - 3
            } else {
                i - 2
            };
            return Some((before, i + 1));
        }
        i += if data[i] > 1 { 3 } else { 1 };
    }
    None
}

impl Avc {
    pub fn sequence(&mut self, data: &[u8]) -> bool {
        if data.len() > 6 && data[0] == 1 && data[4] & 3 == 3 && data.len() <= 8192 {
            self.config.clear();
            self.config.extend_from_slice(data);
            true
        } else {
            self.parse(data) && !self.config.is_empty()
        }
    }
    fn nal(&mut self, unit: &[u8]) -> bool {
        if unit.is_empty() {
            return true;
        }
        match unit[0] & 31 {
            7 | 8 => {
                let dest = if unit[0] & 31 == 7 {
                    &mut self.sps
                } else {
                    &mut self.pps
                };
                if unit.len() > dest.capacity() {
                    return false;
                }
                dest.clear();
                dest.extend_from_slice(unit);
                if self.sps.len() >= 4 && !self.pps.is_empty() {
                    let c = &mut self.config;
                    c.clear();
                    c.extend_from_slice(&[1, self.sps[1], self.sps[2], self.sps[3], 0xff, 0xe1]);
                    c.extend_from_slice(&(self.sps.len() as u16).to_be_bytes());
                    c.extend_from_slice(&self.sps);
                    c.push(1);
                    c.extend_from_slice(&(self.pps.len() as u16).to_be_bytes());
                    c.extend_from_slice(&self.pps);
                }
            }
            9 | 12 => {}
            ty => {
                self.key |= ty == 5;
                if self.sample.len() + 4 + unit.len() > 8 * 1024 * 1024 {
                    return false;
                }
                self.sample
                    .extend_from_slice(&(unit.len() as u32).to_be_bytes());
                self.sample.extend_from_slice(unit);
            }
        }
        true
    }
    pub fn parse(&mut self, data: &[u8]) -> bool {
        self.key = false;
        self.sample.clear();
        visit_nals(data, |unit| self.nal(unit))
    }
}

pub(crate) fn visit_nals<'a>(data: &'a [u8], mut visit: impl FnMut(&'a [u8]) -> bool) -> bool {
    // Prefer valid length-prefixed packets when both formats start with
    // 00 00 01 xx. Validate the entire chain before consuming it.
    let mut i = 0;
    while i + 4 <= data.len() {
        let n = u32::from_be_bytes(data[i..i + 4].try_into().unwrap()) as usize;
        if n == 0 || n > data.len() - i - 4 {
            break;
        }
        i += n + 4;
    }
    if i == data.len() && i > 0 {
        i = 0;
        while i < data.len() {
            let n = u32::from_be_bytes(data[i..i + 4].try_into().unwrap()) as usize;
            if !visit(&data[i + 4..i + 4 + n]) {
                return false;
            }
            i += n + 4;
        }
        return true;
    }
    let Some((prefix, mut offset)) = start_code(data, 0) else {
        return false;
    };
    if prefix > 3 {
        return false;
    }
    while let Some((end, next)) = start_code(data, offset) {
        if !visit(&data[offset..end]) {
            return false;
        }
        offset = next;
    }
    visit(&data[offset..])
}

/// Destinova's upload cap (wmf_rate_cap.h). Applied before the hardware
/// encoder, so an omitted frame can't break a decoder's reference chain.
#[derive(Default)]
pub struct RateCap {
    level: u64,
    pressure: u64,
    last: u64,
    step: usize,
    stepped: u64,
    last_low: u64,
    interval_bits: u64,
    burst_ticks: u8,
    trimming: bool,
    limit: u32,
    local: bool,
}
impl RateCap {
    const STEP_US: u64 = 250_000;

    /// Uploads retain the strict half-second burst budget. A local-only
    /// encoder need not shed frames over a single large IDR. Allow up to
    /// two seconds of headroom while still bounding sustained overshoot.
    pub fn new(streaming: bool) -> Self {
        Self {
            local: !streaming,
            ..Self::default()
        }
    }

    pub fn allow(&mut self, now_us: u64, limit: u32) -> bool {
        let changed = self.limit != limit;
        self.limit = limit;
        let drained = now_us.saturating_sub(self.last).min(60_000_000) * limit as u64 / 1_000_000;
        self.last = now_us;
        self.level = self.level.saturating_sub(drained);
        self.pressure = self.pressure.saturating_sub(drained);
        let room = self.room();
        let percent = self.pressure * 100 / room;
        let mut want = match percent {
            100.. => 3,
            75.. => 2,
            50.. => 1,
            _ => 0,
        };
        // A hardware rate change can take several more frames to appear.
        // If non-key data has run over twice the budget for three consecutive
        // input ticks, ask for the emergency rate with half the queue left.
        // A batch counts once. A keyframe or a changed budget resets the run.
        if !self.local && !changed && drained != 0 && self.interval_bits > drained * 2 {
            self.burst_ticks = self.burst_ticks.saturating_add(1);
            if self.burst_ticks >= 3 && self.level >= room / 2 {
                want = want.max(3);
            }
        } else {
            self.burst_ticks = 0;
        }
        self.interval_bits = 0;
        if percent >= 100 && self.step >= 3 && now_us.saturating_sub(self.stepped) >= Self::STEP_US
        {
            want = (self.step + 1).min(5);
        }
        if want > self.step {
            self.step = want;
            self.stepped = now_us;
        } else if percent < 25 && want == 0 {
            self.step = 0;
        }
        // A driver running a few percent high can build up real debt over
        // several GOPs, even if every keyframe qualifies for a discount.
        // Ease it down before either a 30% cut or a missed frame. Wait for
        // sustained occupancy so an isolated keyframe can drain normally.
        if changed || self.step != 0 || self.level * 100 < room * 15 {
            self.last_low = now_us;
            self.trimming = false;
        } else if !self.local
            && self.level * 100 >= room * 35
            && now_us.saturating_sub(self.last_low) >= 1_500_000
        {
            self.trimming = true;
        }
        self.level <= room
    }
    fn room(&self) -> u64 {
        let bps = self.limit as u64;
        (if self.local { bps * 2 } else { bps / 2 }).max(200000)
    }
    pub fn sent(&mut self, size: usize, key: bool) {
        let bits = size as u64 * 8;
        self.level += bits;
        if key {
            self.interval_bits = 0;
            self.burst_ticks = 0;
        } else {
            self.interval_bits += bits;
        }
        self.pressure += if key && self.pressure < self.room() / 10 {
            bits.min(self.room() * 4 / 10)
        } else {
            bits
        };
    }
    pub fn ceiling(&self, target: u32) -> u32 {
        // Percentages of the configured target and current upload budget.
        let (target_pct, budget_pct) = if self.trimming {
            (90, 95)
        } else {
            [(100, 100), (70, 95), (50, 85), (35, 65), (25, 50), (15, 35)][self.step]
        };
        let request = self
            .limit
            .min((u64::from(target) * target_pct / 100) as u32);
        if self.local || self.limit >= target || budget_pct == 100 {
            return request;
        }
        // At 3 Mbps on a 6 Mbps profile, the first two burst ceilings
        // would still ask for all 3 Mbps. Leave a little room to drain the
        // excess while the driver catches up. Take the lower ceiling once.
        // If the second step persists, allow one more correction before
        // the hard cap has to start skipping input frames.
        let budget_pct =
            if self.step == 2 && self.last.saturating_sub(self.stepped) >= Self::STEP_US {
                65
            } else {
                budget_pct
            };
        let reduced = (u64::from(self.limit) * budget_pct / 100) as u32;
        request.min(reduced.max(MIN_UPLOAD_BPS))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn h264_conversion() {
        let mut a = Avc::default();
        assert!(a.parse(&[0, 0, 0, 1, 0x67, 100, 0, 41, 0, 0, 1, 0x68, 10, 0, 0, 1, 0x65, 1, 2]));
        assert!(a.key);
        assert_eq!(a.sample, [0, 0, 0, 3, 101, 1, 2]);
        assert_eq!(
            a.config,
            [1, 100, 0, 41, 255, 225, 0, 4, 103, 100, 0, 41, 1, 0, 2, 104, 10]
        );
        assert!(a.parse(&[0, 0, 0, 2, 0x41, 0]));
        assert!(!a.key);
        assert!(!a.parse(&[0, 0, 0, 4, 0x41]));
    }
    #[test]
    fn no_partial_chain_after_a_drop() {
        let mut tx = Fanout::new(4_000_000);
        let stats = Arc::<Counters>::default();
        stats.live.store(true, Relaxed);
        let rx = tx.add(stats.clone());
        assert_eq!(tx.send(Kind::Video, 0, 1, &[3]), 0);
        assert_eq!(tx.send(Kind::Key, 0, 1, &[3]), 1);
        for i in 1..50 {
            tx.send(Kind::Video, i, 1, &[3]);
        }
        assert_eq!(rx.len(), UPLOAD_VIDEO + 1);
        assert!(stats.pressure.load(Relaxed));
        while rx.try_recv().is_ok() {}
        assert_eq!(tx.send(Kind::Video, 51, 1, &[3]), 0);
        assert_eq!(tx.send(Kind::Key, 52, 1, &[3]), 1);
        assert_eq!(tx.send(Kind::Video, 53, 1, &[3]), 1);
    }

    #[test]
    fn a_full_video_queue_keeps_both_audio_tracks_without_delaying_the_next_key() {
        let mut tx = Fanout::new(6_000_000);
        let stats = Arc::<Counters>::default();
        stats.live.store(true, Relaxed);
        let rx = tx.add_routed(stats.clone(), 2, Some(4));
        assert_eq!(tx.audio(2, 0, &[1]), 0);
        assert_eq!(tx.send(Kind::Key, 0, 1, &[1]), 1);
        drop(rx.try_recv().unwrap());
        for i in 1..=UPLOAD_VIDEO {
            assert_eq!(tx.send(Kind::Video, i as u64, 1, &[2]), 1);
        }
        assert_eq!(tx.send(Kind::Video, 31, 1, &[3]), 0);
        for us in 32..40 {
            assert_eq!(tx.audio(2, us, &[5]), 1);
            assert_eq!(tx.audio(4, us, &[7]), 1);
            assert_eq!(tx.audio(3, us, &[8]), 0);
        }
        for _ in 0..UPLOAD_VIDEO - UPLOAD_RESUME {
            assert_eq!(rx.try_recv().unwrap().kind, Kind::Video);
        }
        assert_eq!(tx.feedback(), (true, false));
        let writing = rx.try_recv().unwrap();
        assert_eq!(tx.feedback(), (false, false));
        drop(writing);
        assert_eq!(tx.feedback(), (false, true));
        assert_eq!(tx.send(Kind::Video, 40, 1, &[3]), 0);
        assert_eq!(tx.send(Kind::Config, 41, 0, &[4]), 1);
        assert_eq!(tx.send(Kind::Key, 41, 1, &[1]), 1);
        assert_eq!(tx.send(Kind::Video, 42, 1, &[2]), 1);
        for _ in 0..UPLOAD_RESUME - 1 {
            assert_eq!(rx.try_recv().unwrap().kind, Kind::Video);
        }
        for us in 32..40 {
            for (vod, sample) in [(false, 5), (true, 7)] {
                let p = rx.try_recv().unwrap();
                assert_eq!(
                    (p.kind, p.us, p.vod, p.data[0]),
                    (Kind::Audio, us, vod, sample)
                );
            }
        }
        assert_eq!(
            rx.try_iter().map(|p| p.kind).collect::<Vec<_>>(),
            [Kind::Config, Kind::Key, Kind::Video]
        );
        assert_eq!(stats.audio_dropped.load(Relaxed), 0);
        assert_eq!(stats.dropped.load(Relaxed), 2);
    }

    #[test]
    fn recovery_audio_is_bounded_and_cannot_take_the_decoder_header_slot() {
        let mut tx = Fanout::new(4_000_000);
        let stats = Arc::<Counters>::default();
        stats.live.store(true, Relaxed);
        let rx = tx.add(stats.clone());
        tx.send(Kind::Key, 0, 1, &[1]);
        drop(rx.try_recv().unwrap());
        tx.wait_for_key();
        for i in 1..=UPLOAD_AUDIO + 2 {
            assert_eq!(tx.audio(0, i as u64, &[3]), 1);
            if i == AUDIO_PRESSURE {
                assert!(!stats.pressure.load(Relaxed));
            } else if i == AUDIO_PRESSURE + 1 {
                assert!(stats.pressure.swap(false, Relaxed));
                assert_eq!(stats.audio_dropped.load(Relaxed), 0);
            }
        }
        assert_eq!(tx.audio(0, 130, &[4]), 0);
        assert_eq!(stats.audio_dropped.load(Relaxed), 1);
        assert_eq!(stats.dropped.load(Relaxed), 0);
        assert_eq!(tx.feedback(), (true, true));
        assert_eq!(tx.send(Kind::Config, 131, 0, &[7]), 1);
        assert_eq!(tx.send(Kind::Key, 131, 1, &[1]), 1);
        assert_eq!(rx.len(), UPLOAD_AUDIO + 4);
    }

    #[test]
    fn both_live_tracks_can_bridge_a_full_gop_after_a_route_change() {
        let mut tx = Fanout::new(6_000_000);
        let stats = Arc::<Counters>::default();
        stats.live.store(true, Relaxed);
        let rx = tx.add(stats.clone());
        assert_eq!(tx.send(Kind::Key, 0, 1, &[1]), 1);
        drop(rx.try_recv().unwrap());
        tx.route(&stats, 2, Some(4));
        tx.wait_for_key();
        let mut packets = 0;
        for sample in (0..96_000u64).step_by(1024) {
            let us = sample * 1_000_000 / 48_000;
            assert_eq!(tx.audio(2, us, &[5]), 1);
            assert_eq!(tx.audio(4, us, &[7]), 1);
            packets += 2;
        }
        assert_eq!(tx.feedback(), (true, true));
        assert_eq!(tx.send(Kind::Config, 2_000_000, 0, &[4]), 1);
        assert_eq!(tx.send(Kind::Key, 2_000_000, 1, &[1]), 1);
        assert_eq!(rx.len(), packets + 2);
        assert_eq!(stats.audio_dropped.load(Relaxed), 0);
        for i in 0..packets {
            let p = rx.try_recv().unwrap();
            assert_eq!(p.kind, Kind::Audio);
            assert_eq!(p.vod, i % 2 == 1);
            assert_eq!(p.data[0], if p.vod { 7 } else { 5 });
        }
        assert_eq!(rx.try_recv().unwrap().kind, Kind::Config);
        assert_eq!(rx.try_recv().unwrap().kind, Kind::Key);
    }

    #[test]
    fn recovery_waits_for_a_free_key_buffer_even_after_dequeue() {
        let mut tx = Fanout::new(4_000_000);
        let stats = Arc::<Counters>::default();
        stats.live.store(true, Relaxed);
        let rx = tx.add(stats);
        for i in 0..2 {
            assert_eq!(tx.send(Kind::Key, i, 1, &[1]), 1);
        }
        let writing = rx.try_recv().unwrap();
        tx.wait_for_key();
        assert_eq!(tx.feedback(), (false, false));
        drop(writing);
        assert_eq!(tx.feedback(), (false, true));
    }

    #[test]
    fn a_missing_key_never_starts_audio_early_or_changes_the_recording_and_spool() {
        let mut tx = Fanout::new(4_000_000);
        let stats = || {
            let s = Arc::<Counters>::default();
            s.live.store(true, Relaxed);
            s
        };
        let stream = tx.add(stats());
        let file = tx.add_disk(stats(), 0);
        let delay = tx.subscribe(stats(), 0, None, true);
        tx.wait_for_key();
        assert_eq!(tx.audio(0, 1, &[1]), 0);
        assert_eq!(tx.send(Kind::Key, 2, 1, &[1]), 3);
        tx.wait_for_key();
        assert_eq!(tx.audio(0, 3, &[2]), 1);
        assert_eq!(stream.len(), 2);
        assert_eq!(file.len(), 1);
        assert_eq!(delay.len(), 1);
        assert_eq!(tx.send(Kind::Key, 4, 1, &[3]), 3);
        assert_eq!(tx.audio(0, 5, &[4]), 3);
    }
    #[test]
    fn cap_recovers_after_a_burst() {
        let mut c = RateCap::default();
        assert!(c.allow(0, 4_000_000));
        c.sent(300_000, true);
        assert!(!c.allow(10000, 4_000_000));
        assert_eq!(c.ceiling(4_000_000), 4_000_000);
        c.sent(250_000, false);
        assert!(!c.allow(11000, 4_000_000));
        assert!(c.ceiling(4_000_000) < 4_000_000);
        assert!(c.allow(2000000, 4_000_000));
        assert_eq!(c.ceiling(4_000_000), 4_000_000);
    }

    #[test]
    fn a_gradual_overrun_with_large_keys_uses_a_small_correction_without_skips() {
        // Model a driver that follows a bitrate request after three frames.
        // The large key at the start of each two-second GOP is legitimate.
        let target = 6_000_000;
        for fps in [30u64, 60] {
            for excess in [0, 3, 5] {
                let mut cap = RateCap::new(true);
                let mut delayed = [target; 3];
                let mut minimum = target;
                let mut total = 0;
                for i in 0..32 * fps {
                    let tick = i * 1_000_000 / fps;
                    assert!(cap.allow(tick, target), "{fps} fps, +{excess}% at {tick}");
                    let request = cap.ceiling(target);
                    minimum = minimum.min(request);
                    let rate = std::mem::replace(&mut delayed[i as usize % 3], request);
                    let key = i.is_multiple_of(2 * fps);
                    let size = if key {
                        300_000
                    } else {
                        (1_500_000 * (100 + excess) / 100 - 300_000) / (2 * fps - 1)
                    };
                    let bytes =
                        (size * u64::from(rate) + u64::from(target) / 2) / u64::from(target);
                    cap.sent(bytes as usize, key);
                    total += bytes * 8;
                }
                assert_eq!(minimum, if excess == 0 { target } else { 5_400_000 });
                assert!((5_900_000..=6_100_000).contains(&(total / 32)));
                assert!(cap.allow(34_000_000, target));
                assert_eq!(cap.ceiling(target), target);
            }
        }
    }

    #[test]
    fn a_reduced_live_budget_can_drain_driver_overrun_without_skipping() {
        let target = 6_000_000;
        let limit = 3_000_000;
        for fps in [30u64, 60] {
            for excess in [0, 2, 5, 10, 15] {
                let mut cap = RateCap::new(true);
                let mut pending = [limit; 3];
                let mut minimum = limit;
                let mut bits = 0;
                for i in 0..60 * fps {
                    let now = i * 1_000_000 / fps;
                    assert!(cap.allow(now, limit), "{fps} fps, +{excess}% at {now}");
                    let request = cap.ceiling(target);
                    assert!(request <= limit);
                    minimum = minimum.min(request);
                    let applied = std::mem::replace(&mut pending[i as usize % 3], request);
                    let bytes = (u64::from(applied) * (100 + excess) + 400 * fps) / (800 * fps);
                    cap.sent(bytes as usize, false);
                    bits += bytes * 8;
                }
                assert_eq!(minimum < limit, excess > 0);
                assert!((2_970_000..=3_030_000).contains(&(bits / 60)));
                assert!(cap.allow(62_000_000, limit));
                assert_eq!(cap.ceiling(target), limit);
            }
        }
    }

    #[test]
    fn a_sustained_burst_gets_more_room_to_drain_before_the_hard_limit() {
        let mut cap = RateCap::new(true);
        let limit = 3_000_000;
        let target = 6_000_000;
        assert!(cap.allow(0, limit));
        cap.sent(160_000, false);
        assert!(cap.allow(16_667, limit));
        assert_eq!(cap.ceiling(target), 2_550_000);
        // Output is still filling the whole reduced budget. The driver
        // should get time to respond before the next request.
        cap.sent(90_000, false);
        assert!(cap.allow(256_667, limit));
        assert_eq!(cap.ceiling(target), 2_550_000);
        cap.sent(3_750, false);
        assert!(cap.allow(266_667, limit));
        assert_eq!(cap.ceiling(target), 1_950_000);
        // No change to a full rate profile's existing 50% ceiling.
        assert_eq!(cap.ceiling(limit), 1_500_000);
        assert!(cap.allow(600_000, limit));
        assert_eq!(cap.ceiling(target), limit);
    }

    #[test]
    fn extra_headroom_preserves_the_floor_local_files_and_normal_keyframes() {
        let target = 6_000_000;
        let mut upload = RateCap::new(true);
        let mut local = RateCap::new(false);
        for cap in [&mut upload, &mut local] {
            assert!(cap.allow(0, 3_000_000));
            cap.sent(105_000, true);
            assert!(cap.allow(16_667, 3_000_000));
            assert_eq!(cap.ceiling(target), 3_000_000);
            // A full queue still enforces the hard limit.
            cap.sent(130_000, false);
        }
        assert!(!upload.allow(33_333, 3_000_000));
        assert!(upload.ceiling(target) < 3_000_000);
        assert!(local.allow(33_333, 3_000_000));
        assert_eq!(local.ceiling(target), 3_000_000);
        assert!(!upload.allow(50_000, MIN_UPLOAD_BPS));
        assert_eq!(upload.ceiling(target), MIN_UPLOAD_BPS);
    }

    #[test]
    fn gradual_feedback_leaves_the_emergency_cap_and_local_recordings_intact() {
        let target = 6_000_000;
        let mut upload = RateCap::new(true);
        let mut local = RateCap::new(false);
        for cap in [&mut upload, &mut local] {
            for i in 0..=180 {
                assert!(cap.allow(i * 1_000_000 / 60, target));
                cap.sent(13_500, false);
            }
        }
        assert_eq!(local.ceiling(target), target);
        assert_eq!(upload.ceiling(target), 5_400_000);
        upload.sent(400_000, false);
        assert!(!upload.allow(3_016_667, target));
        assert!(upload.ceiling(target) <= 2_100_000);
    }

    #[test]
    fn persistent_motion_bursts_leave_time_for_a_delayed_encoder_to_respond() {
        // Repeated half-second bursts at 3x the usual inter-frame size.
        // The driver applies requests three inputs later.
        let target = 6_000_000;
        for fps in [30u64, 60] {
            let mut cap = RateCap::new(true);
            let mut pending = [target; 3];
            let mut total = 0;
            for i in 0..16 * fps {
                let us = i * 1_000_000 / fps;
                assert!(cap.allow(us, target), "{fps} fps at {us}");
                let request = cap.ceiling(target);
                let rate = std::mem::replace(&mut pending[i as usize % 3], request);
                let key = i.is_multiple_of(2 * fps);
                let delta = 1_350_000 / (2 * fps - 1);
                let size = if key {
                    150_000
                } else if i % (4 * fps) < fps / 2 {
                    3 * delta
                } else {
                    delta
                };
                let bytes = (size * u64::from(rate) + 3_000_000) / 6_000_000;
                total += bytes * 8;
                cap.sent(bytes as usize, key);
            }
            assert!((5_900_000..=6_100_000).contains(&(total / 16)));
            assert!(cap.allow(17_000_000, target));
            assert_eq!(cap.ceiling(target), target);
        }
    }

    #[test]
    fn short_batches_and_keys_cannot_trip_the_sustained_burst_response() {
        let target = 6_000_000;
        for local in [true, false] {
            let mut cap = RateCap::new(!local);
            assert!(cap.allow(0, target));
            cap.sent(150_000, true);
            assert!(cap.allow(16_667, target));
            assert_eq!(cap.burst_ticks, 0);
            for i in 2..=3 {
                cap.sent(15_000, false);
                cap.sent(15_000, false);
                assert!(cap.allow(i * 16_667, target));
                assert_eq!(cap.ceiling(target), target);
            }
            assert_eq!(cap.burst_ticks, if local { 0 } else { 2 });
            cap.sent(14_000, false);
            assert!(cap.allow(66_668, target));
            assert_eq!(cap.burst_ticks, 0);
            cap.sent(35_000, false);
            assert!(cap.allow(83_335, target));
            cap.sent(40_000, true);
            assert_eq!(cap.burst_ticks, 0);
            assert!(cap.allow(100_002, target));
            cap.sent(35_000, false);
            assert!(cap.allow(116_669, 5_800_000));
            assert_eq!(cap.burst_ticks, 0);
        }
    }

    #[test]
    fn a_local_keyframe_burst_has_room_but_sustained_excess_is_still_bounded() {
        let mut upload = RateCap::new(true);
        let mut local = RateCap::new(false);
        let bps = 4_000_000;
        for cap in [&mut upload, &mut local] {
            assert!(cap.allow(0, bps));
            cap.sent(350_000, true);
        }
        assert!(!upload.allow(16_667, bps));
        assert!(local.allow(16_667, bps));
        assert_eq!(local.ceiling(bps), bps);
        local.sent(800_000, false);
        assert!(!local.allow(33_334, bps));
        assert!(local.ceiling(bps) < bps);
        assert!(local.allow(3_000_000, bps));
        assert_eq!(local.ceiling(bps), bps);
    }
}

/// A refused ICodecAPI setting is not the encoder's new rate. Back off
/// unsupported calls while the independent frame budget stays in effect.
#[derive(Default)]
pub struct EncoderRate {
    applied: u32,
    retry_at: u64,
    delay: u64,
}
impl EncoderRate {
    /// Returns true only for a new refusal, not for a deferred attempt.
    pub fn refused(&mut self, now: u64, desired: u32, set: impl FnOnce(u32) -> bool) -> bool {
        if desired == self.applied || now < self.retry_at {
            return false;
        }
        if set(desired) {
            self.applied = desired;
            self.delay = 0;
            self.retry_at = 0;
            return false;
        }
        self.delay = (self.delay * 2).clamp(250_000, 4_000_000);
        self.retry_at = now.saturating_add(self.delay);
        true
    }
}

#[test]
fn rejected_rate_is_retried_without_hammering_the_driver() {
    let mut rate = EncoderRate::default();
    assert!(!rate.refused(0, 6_000_000, |_| true));
    assert!(rate.refused(1, 4_000_000, |_| false));
    assert!(!rate.refused(250_000, 4_000_000, |_| panic!()));
    assert!(!rate.refused(250_001, 6_000_000, |_| panic!()));
    assert!(rate.refused(250_002, 4_000_000, |_| false));
    assert!(!rate.refused(750_001, 3_000_000, |_| panic!()));
    assert!(!rate.refused(750_002, 3_000_000, |value| value == 3_000_000));
    assert!(!rate.refused(750_003, 3_000_000, |_| panic!()));
    assert!(rate.refused(750_004, 6_000_000, |_| false));
    assert_eq!(rate.delay, 250_000);
}

/// Congestion affects the shared format only. Keep cuts a second apart
/// unless confirmed slow delivery threatens the half-second upload queue.
/// Recovery starts after five quiet seconds. An active upload can take
/// smaller steps more often while every live queue stays clear.
pub struct Bandwidth {
    target: u32,
    network: u32,
    last_raise: u64,
    last_cut: Option<u64>,
    last_queued: u64,
    probing: bool,
    writing: bool,
}
impl Bandwidth {
    pub fn new(target: u32) -> Self {
        Self {
            target,
            network: target,
            last_raise: 0,
            last_cut: None,
            last_queued: 0,
            probing: false,
            writing: false,
        }
    }
    pub fn upload_budget(&self) -> u32 {
        self.network
    }
    pub fn update(&mut self, us: u64, busy: bool, hot: bool) -> u32 {
        self.update_measured(us, busy, hot, None, UploadFlow::Unknown)
    }
    fn update_measured(
        &mut self,
        us: u64,
        busy: bool,
        hot: bool,
        ceiling: Option<u32>,
        flow: UploadFlow,
    ) -> u32 {
        if busy {
            self.probing = false;
            self.writing = false;
            self.last_raise = us;
            self.last_queued = us;
            let interval = if ceiling.is_some() {
                150_000
            } else {
                1_000_000
            };
            if self
                .last_cut
                .is_none_or(|last| us.saturating_sub(last) >= interval)
            {
                // Aim toward measured throughput, bounded to one or two
                // ordinary 20% steps even on a very slow sample.
                let next = self.network * 4 / 5;
                let cut = ceiling.map_or(next, |bps| bps.clamp(next * 4 / 5, next));
                self.network = cut.max(self.target.min(MIN_UPLOAD_BPS));
                self.last_cut = Some(us);
            }
        } else if self.network < self.target {
            self.recover(us, flow);
        }
        self.network.min(if hot {
            self.target * 7 / 10
        } else {
            self.target
        })
    }

    fn recover(&mut self, us: u64, flow: UploadFlow) {
        // A worker can wake one frame late on a busy PC. Defer a quick
        // raise until the write finishes, but only restart the quiet
        // interval if it spans two ticks or a real backlog is visible.
        let writing = flow == UploadFlow::Writing;
        if flow < UploadFlow::Writing || (writing && self.writing) {
            self.last_queued = us;
        }
        self.writing = writing;
        if flow == UploadFlow::Unknown {
            self.probing = false;
        }
        let clear = flow == UploadFlow::Clear && us.saturating_sub(self.last_queued) >= 1_000_000;
        let interval = if self.probing && clear {
            1_250_000
        } else {
            5_000_000
        };
        if us.saturating_sub(self.last_raise) < interval {
            return;
        }
        // Keep the five-second 25% step when delivery is unknown.
        // Otherwise try 10% first. A single ordinary 20% cut can
        // still be undone in one step after a clear interval.
        let full_step = self.network.saturating_add(self.network / 4);
        let next = if flow == UploadFlow::Unknown || (clear && full_step >= self.target) {
            full_step
        } else if self.probing && clear && self.network < self.target / 2 {
            // After a deep cut, a successful first probe and a full
            // quiet interval let us recover in slightly larger steps.
            self.network.saturating_add(self.network / 8)
        } else {
            self.network.saturating_add(self.network / 10)
        };
        self.network = next.min(self.target);
        self.probing = flow != UploadFlow::Unknown;
        self.last_raise = us;
    }
}
#[test]
fn heat_and_congestion_recover_separately() {
    let mut b = Bandwidth::new(6_000_000);
    assert_eq!(b.update(0, false, false), 6_000_000);
    assert_eq!(b.update(1000, true, false), 4_800_000);
    assert_eq!(b.update(500_000, true, false), 4_800_000);
    assert_eq!(b.update(2_000_000, false, true), 4_200_000);
    assert_eq!(b.update(5_499_999, false, false), 4_800_000);
    assert_eq!(b.update(5_500_000, false, false), 6_000_000);
}

#[cfg(test)]
mod fanout_tests {
    use super::*;
    #[test]
    fn headroom_counts_driver_inputs_and_never_uses_the_next_key_slot() {
        for lag in [0usize, 1, 3, 6, 9] {
            let mut fan = Fanout::new(6_000_000);
            let (stats, rx) = connect(&mut fan);
            fan.send(Kind::Key, 0, 16_666, &[1]);
            drop(rx.try_recv().unwrap());
            for n in 1..=UPLOAD_VIDEO - lag.min(6) {
                let t = n as u64 * 16_666;
                assert!(!fan.defer_video(false));
                fan.video_submitted(t);
                assert_eq!(fan.send(Kind::Video, t, 16_666, &[2]), 1);
            }
            for n in 0..lag {
                fan.video_submitted(600_000 + n as u64 * 16_666);
            }
            assert!(fan.defer_video(false));
            assert!(stats.pressure.load(Relaxed));
            assert!(!fan.defer_video(true));
            assert_eq!(fan.send(Kind::Config, 800_000, 0, &[3]), 1);
            assert_eq!(fan.send(Kind::Key, 800_000, 16_666, &[4]), 1);
            // The new key also retires any unreported inputs.
            assert_eq!(fan.defer_video(false), lag == 0);
            drop(rx.try_recv().unwrap());
            assert!(!fan.defer_video(false));
            assert_eq!(fan.send(Kind::Video, 816_666, 16_666, &[5]), 1);
            assert_eq!(stats.dropped.load(Relaxed), 0);
        }
    }

    #[test]
    fn only_a_full_set_of_playing_uploads_can_defer_an_input() {
        let mut fan = Fanout::new(6_000_000);
        let (one, stalled) = connect(&mut fan);
        let (two, healthy) = connect(&mut fan);
        fan.send(Kind::Key, 0, 16_666, &[1]);
        drop(stalled.try_recv().unwrap());
        drop(healthy.try_recv().unwrap());
        for i in 1..=UPLOAD_VIDEO {
            fan.send(Kind::Video, i as u64 * 16_666, 16_666, &[1]);
        }
        assert!(fan.defer_video(false));
        two.live.store(false, Relaxed);
        assert!(!fan.defer_video(false));
        two.live.store(true, Relaxed);
        drop(healthy.try_recv().unwrap());
        assert!(!fan.defer_video(false));
        fan.remove(&two);
        assert!(fan.defer_video(false));
        for writer in [Writer::Disk, Writer::Delay] {
            let file = Arc::<Counters>::default();
            file.live.store(true, Relaxed);
            let _rx = fan.add_writer(file.clone(), 0, None, writer);
            assert!(!fan.defer_video(false));
            fan.remove(&file);
        }
        assert!(fan.defer_video(false));
        fan.wait_for_key();
        assert!(!fan.defer_video(false));
        fan.remove(&one);
        assert!(!fan.defer_video(false));
    }

    #[test]
    fn a_full_queue_retains_feedback_while_skips_leave_no_new_packet() {
        for (depth, expected) in [(UPLOAD_RESUME - 1, 4_800_000), (UPLOAD_RESUME, 3_072_000)] {
            let mut fan = Fanout::new(6_000_000);
            let (stats, rx) = connect(&mut fan);
            let mut rate = Bandwidth::new(6_000_000);
            fan.send(Kind::Key, 0, 16_666, &[1]);
            drop(rx.try_recv().unwrap());
            for i in 1..=depth {
                fan.send(Kind::Video, i as u64 * 16_666, 16_666, &[2]);
            }
            assert_eq!(fan.update_upload(350_000, false, &mut rate).0, 6_000_000);
            stats.pressure.store(true, Relaxed);
            for ms in [400, 450, 500, 550] {
                stats.sent.store((ms - 350) * 250, Relaxed);
                fan.update_upload(ms * 1_000, false, &mut rate);
            }
            assert_eq!(rate.upload_budget(), expected);
            while rx.try_recv().is_ok() {}
            stats.sent.store(100_000, Relaxed);
            assert_eq!(fan.update_upload(750_000, false, &mut rate).0, expected);
        }
    }

    #[test]
    fn changing_one_track_does_not_replay_queued_audio_or_interrupt_an_unchanged_mix() {
        let mut fan = Fanout::new(6_000_000);
        let stats = Arc::<Counters>::default();
        stats.live.store(true, Relaxed);
        let rx = fan.add_routed(stats.clone(), 0, Some(1));
        fan.send(Kind::Key, 0, 16_666, &[9]);
        drop(rx.try_recv().unwrap());

        fan.route_at(&stats, 2, Some(1), 200_000);
        fan.route_at(&stats, 2, Some(1), 250_000);
        assert_eq!(fan.audio(0, 190_000, &[0]), 0);
        assert_eq!(fan.audio(2, 199_999, &[2]), 0);
        assert_eq!(fan.audio(1, 180_000, &[1]), 1);
        assert_eq!(fan.audio(2, 200_000, &[2]), 1);
        fan.route_at(&stats, 2, Some(3), 300_000);
        assert_eq!(fan.audio(1, 280_000, &[1]), 0);
        assert_eq!(fan.audio(3, 299_999, &[3]), 0);
        assert_eq!(fan.audio(2, 280_000, &[2]), 1);
        assert_eq!(fan.audio(3, 300_000, &[3]), 1);
        let got: Vec<_> = rx.try_iter().map(|p| (p.us, p.vod, p.data[0])).collect();
        assert_eq!(
            got,
            [
                (180_000, true, 1),
                (200_000, false, 2),
                (280_000, false, 2),
                (300_000, true, 3)
            ]
        );
        assert_eq!(stats.audio_dropped.load(Relaxed), 0);
    }

    #[test]
    fn a_new_writer_starts_at_its_join_time_without_discarding_an_existing_writers_sound() {
        let mut fan = Fanout::new(6_000_000);
        let (_, live) = connect(&mut fan);
        fan.send(Kind::Key, 0, 16_666, &[9]);
        let mut staged = Fanout::new(6_000_000);
        let file = Arc::<Counters>::default();
        file.live.store(true, Relaxed);
        let disk = staged.add_disk(file, 0);
        let delay = staged.subscribe(Arc::default(), 0, Some(2), true);
        let (_, new_live) = connect(&mut staged);
        fan.attach_at(staged, 120_000);
        fan.send(Kind::Key, 100_000, 16_666, &[8]);
        assert_eq!(fan.audio(0, 119_999, &[1]), 1);
        assert_eq!(fan.audio(2, 119_999, &[2]), 0);
        assert_eq!(fan.audio(0, 120_000, &[3]), 4);
        assert_eq!(fan.audio(2, 120_000, &[4]), 1);
        let audio = |rx: Receiver<Packet>| {
            rx.try_iter()
                .filter(|p| p.kind == Kind::Audio)
                .map(|p| (p.vod, p.data[0]))
                .collect::<Vec<_>>()
        };
        assert_eq!(audio(live), [(false, 1), (false, 3)]);
        assert_eq!(audio(disk), [(false, 3)]);
        assert_eq!(audio(new_live), [(false, 3)]);
        assert_eq!(audio(delay), [(false, 3), (true, 4)]);
    }

    fn connect(output: &mut Fanout) -> (Arc<Counters>, Receiver<Packet>) {
        let stats = Arc::<Counters>::default();
        stats.live.store(true, Relaxed);
        let rx = output.add(stats.clone());
        (stats, rx)
    }

    #[test]
    fn a_clear_upload_probes_once_then_restores_detail_in_small_steps() {
        for fps in [30u64, 60] {
            let mut fan = Fanout::new(6_000_000);
            let (live, rx) = connect(&mut fan);
            let mut rate = Bandwidth::new(6_000_000);
            fan.send(Kind::Key, 0, (1_000_000 / fps) as u32, &[1]);
            drop(rx.try_recv().unwrap());
            live.congested_bps.store(3_000_000, Relaxed);
            let step = (5 * fps).div_ceil(4);
            for tick in 0..=10 * fps {
                let us = tick * 1_000_000 / fps;
                live.sent.store(us / 2, Relaxed);
                let expected = if tick < 5 * fps {
                    3_840_000
                } else {
                    match (tick - 5 * fps) / step {
                        0 => 4_224_000,
                        1 => 4_646_400,
                        2 => 5_111_040,
                        _ => 6_000_000,
                    }
                };
                assert_eq!(
                    fan.update_upload(us, false, &mut rate).0,
                    expected,
                    "{fps} fps at {us}"
                );
            }
        }
    }

    #[test]
    fn a_deep_cut_needs_a_clear_probe_before_using_larger_recovery_steps() {
        let mut b = Bandwidth::new(6_000_000);
        b.network = 2_000_000;
        b.recover(5_000_000, UploadFlow::Clear);
        assert_eq!(b.network, 2_200_000);
        b.recover(6_249_999, UploadFlow::Clear);
        assert_eq!(b.network, 2_200_000);
        b.recover(6_250_000, UploadFlow::Writing);
        assert_eq!(b.network, 2_200_000);
        b.recover(6_300_000, UploadFlow::Clear);
        assert_eq!(b.network, 2_475_000);
        b.recover(11_300_000, UploadFlow::Queued);
        assert_eq!(b.network, 2_722_500);
        b.network = 3_000_000;
        b.recover(12_550_000, UploadFlow::Clear);
        assert_eq!(b.network, 3_300_000);
    }

    #[test]
    fn a_single_late_write_delays_the_probe_without_restarting_the_quiet_interval() {
        for (pending, resume) in [(1, 6300), (2, 7250)] {
            let mut fan = Fanout::new(6_000_000);
            let (live, rx) = connect(&mut fan);
            let mut rate = Bandwidth::new(6_000_000);
            fan.send(Kind::Key, 0, 16_666, &[1]);
            drop(rx.try_recv().unwrap());
            live.congested_bps.store(3_000_000, Relaxed);
            for ms in (0u64..=7250).step_by(50) {
                let us = ms * 1_000;
                live.sent.store(us / 2, Relaxed);
                if (5250..=6250).contains(&ms) && ms % 250 == 0 {
                    for _ in 0..pending {
                        assert_eq!(fan.send(Kind::Video, us, 16_666, &[2; 8000]), 1);
                    }
                }
                let expected = if ms < 5000 {
                    3_840_000
                } else if ms < resume {
                    4_224_000
                } else {
                    4_646_400
                };
                assert_eq!(
                    fan.update_upload(us, false, &mut rate).0,
                    expected,
                    "{pending} frames at {ms} ms"
                );
                while rx.try_recv().is_ok() {}
            }
        }
    }

    #[test]
    fn every_live_socket_and_in_flight_frame_must_clear_before_a_quick_raise() {
        for size in [8000, 170_000] {
            let mut fan = Fanout::new(6_000_000);
            let (a, first) = connect(&mut fan);
            let (b, second) = connect(&mut fan);
            let disk = Arc::<Counters>::default();
            disk.live.store(true, Relaxed);
            let _file = fan.add_disk(disk, 0);
            let _spool = fan.subscribe(Arc::default(), 0, None, true);
            fan.send(Kind::Key, 0, 16_666, &[1]);
            drop(first.try_recv().unwrap());
            drop(second.try_recv().unwrap());
            let mut rate = Bandwidth::new(6_000_000);
            a.congested_bps.store(3_000_000, Relaxed);
            let mut pending = None;
            for ms in (0u64..=8500).step_by(50) {
                let us = ms * 1000;
                for stats in [&a, &b] {
                    stats.sent.store(us / 2, Relaxed);
                }
                // A single backed-up socket interrupts the clear interval.
                b.tcp_unsent
                    .store(if ms == 5500 { 44_000 } else { 0 }, Relaxed);
                if ms == 7000 {
                    fan.send(Kind::Video, us, 16_666, &vec![2; size]);
                    drop(first.try_recv().unwrap());
                    pending = Some(second.try_recv().unwrap());
                }
                if ms == 7300 {
                    drop(pending.take().unwrap());
                }
                let expected = match ms {
                    0..5000 => 3_840_000,
                    5000..6500 => 4_224_000,
                    6500..8250 => 4_646_400,
                    _ => 5_111_040,
                };
                assert_eq!(
                    fan.update_upload(us, false, &mut rate).0,
                    expected,
                    "frame size {size} at {ms} ms"
                );
            }
        }
    }

    #[test]
    fn interrupted_progress_cancels_the_quick_probe_schedule() {
        for reason in [
            "stalled",
            "hot",
            "disconnected",
            "missing counter",
            "new pressure",
        ] {
            let mut fan = Fanout::new(6_000_000);
            let (live, rx) = connect(&mut fan);
            fan.send(Kind::Key, 0, 16_666, &[1]);
            drop(rx.try_recv().unwrap());
            let mut rate = Bandwidth::new(6_000_000);
            live.congested_bps.store(3_000_000, Relaxed);
            for ms in (0u64..=9750).step_by(50) {
                let us = ms * 1000;
                if reason != "stalled" || !(5100..5800).contains(&ms) {
                    live.sent.store(us / 2, Relaxed);
                }
                let interrupt = ms == 5500;
                live.live
                    .store(!interrupt || reason != "disconnected", Relaxed);
                live.tcp_unsent.store(
                    if interrupt && reason == "missing counter" {
                        u64::MAX
                    } else {
                        0
                    },
                    Relaxed,
                );
                live.pressure
                    .store(interrupt && reason == "new pressure", Relaxed);
                fan.update_upload(us, interrupt && reason == "hot", &mut rate);
                if ms >= 5000 {
                    let expected = if ms >= 5500 && reason == "new pressure" {
                        3_379_200
                    } else {
                        4_224_000
                    };
                    assert_eq!(rate.upload_budget(), expected, "{reason} at {ms} ms");
                }
            }
        }
    }

    #[test]
    fn a_single_cut_can_still_clear_after_five_seconds() {
        let mut fan = Fanout::new(6_000_000);
        let (live, rx) = connect(&mut fan);
        fan.send(Kind::Key, 0, 16_666, &[1]);
        drop(rx.try_recv().unwrap());
        live.pressure.store(true, Relaxed);
        let mut rate = Bandwidth::new(6_000_000);
        for ms in (0u64..=5000).step_by(50) {
            live.sent.store(ms * 500, Relaxed);
            let expected = if ms < 5000 { 4_800_000 } else { 6_000_000 };
            assert_eq!(fan.update_upload(ms * 1000, false, &mut rate).0, expected);
        }
    }

    #[test]
    fn a_growing_socket_can_report_the_slower_of_two_live_connections_once() {
        let mut output = Fanout::new(6_000_000);
        let (first, _rx1) = connect(&mut output);
        let (second, _rx2) = connect(&mut output);
        let mut budget = Bandwidth::new(6_000_000);
        first.congested_bps.store(4_200_000, Relaxed);
        second.congested_bps.store(4_600_000, Relaxed);
        assert_eq!(output.update_upload(0, false, &mut budget).0, 4_200_000);
        assert_eq!(
            output.update_upload(300_000, false, &mut budget).0,
            4_200_000
        );
        // A single outlier cannot take the whole stream down to 300 kbps.
        second.congested_bps.store(300_000, Relaxed);
        assert_eq!(
            output.update_upload(550_000, false, &mut budget).0,
            2_688_000
        );
        assert_eq!(
            output.update_upload(5_550_000, false, &mut budget).0,
            3_360_000
        );
    }

    #[test]
    fn only_a_fresh_direct_upload_can_lower_the_budget_to_a_measured_rate() {
        let mut output = Fanout::new(6_000_000);
        let (large, _rx1) = connect(&mut output);
        let (failed, _rx2) = connect(&mut output);
        let delayed = Arc::<Counters>::default();
        let _delay = output.subscribe(delayed.clone(), 0, None, true);
        output.sinks[0].delivery.settle_until = 750_000;
        failed.failed.store(true, Relaxed);
        delayed.live.store(true, Relaxed);
        let mut budget = Bandwidth::new(6_000_000);
        for stats in [&large, &failed, &delayed] {
            stats.congested_bps.store(900_000, Relaxed);
        }
        assert_eq!(output.update_upload(0, false, &mut budget).0, 4_800_000);
        large.congested_bps.store(900_000, Relaxed);
        assert_eq!(
            output.update_upload(500_000, false, &mut budget).0,
            4_800_000
        );
        large.congested_bps.store(100_000, Relaxed);
        assert_eq!(
            output.update_upload(800_000, false, &mut budget).0,
            4_800_000
        );
        large.congested_bps.store(3_900_000, Relaxed);
        assert_eq!(
            output.update_upload(900_000, false, &mut budget).0,
            3_840_000
        );
    }

    #[test]
    fn a_slow_publisher_can_back_off_before_a_full_second_and_recovers_gradually() {
        for fps in [30u64, 60] {
            let mut output = Fanout::new(6_000_000);
            let (fast, _first) = connect(&mut output);
            let (slow, _second) = connect(&mut output);
            let mut budget = Bandwidth::new(6_000_000);
            for tick in 0..=fps * 7 / 10 {
                let us = tick * 1_000_000 / fps;
                fast.sent.store(us, Relaxed); // 8 Mbps
                slow.sent.store(3_000_000 * us / 8_000_000, Relaxed);
                slow.pressure.store(us >= 300_000, Relaxed);
                fast.request_key.store(us == 300_000, Relaxed);
                let (limit, request) = output.update_upload(us, false, &mut budget);
                assert_eq!(request, us == 300_000);
                if us < 300_000 {
                    assert_eq!(limit, 6_000_000);
                } else if us < 450_000 {
                    assert_eq!(limit, 4_800_000);
                }
            }
            assert_eq!(budget.upload_budget(), 3_072_000);
            assert_eq!(
                output.update_upload(5_699_999, false, &mut budget).0,
                3_072_000
            );
            assert_eq!(
                output.update_upload(5_700_000, false, &mut budget).0,
                3_840_000
            );
            assert_eq!(
                output.update_upload(10_700_000, true, &mut budget).0,
                4_200_000
            );
            assert_eq!(budget.upload_budget(), 4_800_000);
            assert_eq!(
                output.update_upload(15_700_000, false, &mut budget).0,
                6_000_000
            );
        }
    }

    #[test]
    fn only_a_current_sample_from_the_congested_socket_can_speed_up_cuts() {
        for bps in [0u64, 100_000, 6_500_000] {
            let mut output = Fanout::new(6_000_000);
            let (blocked, _first) = connect(&mut output);
            let (quiet, _second) = connect(&mut output);
            let (offline, _third) = connect(&mut output);
            let (failed, _fourth) = connect(&mut output);
            let delay = Arc::<Counters>::default();
            let _spool = output.subscribe(delay.clone(), 0, None, true);
            let mut budget = Bandwidth::new(6_000_000);
            for us in (0..=900_000).step_by(50_000) {
                blocked.sent.store(bps * us / 8_000_000, Relaxed);
                offline.live.store(us < 300_000, Relaxed);
                failed.failed.store(us >= 300_000, Relaxed);
                delay.live.store(true, Relaxed);
                for stats in [&quiet, &offline, &failed, &delay] {
                    stats.sent.store(2_000_000 * us / 8_000_000, Relaxed);
                }
                for stats in [&blocked, &offline, &failed, &delay] {
                    stats.pressure.store(us >= 300_000, Relaxed);
                }
                output.update_upload(us, false, &mut budget);
            }
            assert_eq!(budget.upload_budget(), 4_800_000, "{bps}");
        }
    }

    #[test]
    fn a_slow_keyframe_cannot_trigger_a_second_cut_before_new_writes_are_measured() {
        let mut output = Fanout::new(6_000_000);
        let (stats, rx) = connect(&mut output);
        let mut budget = Bandwidth::new(6_000_000);
        output.send(Kind::Key, 0, 16_666, &vec![0; 260_000]);
        let mut key = Some(rx.recv().unwrap());
        for us in (0..=1_000_000).step_by(50_000) {
            if us == 500_000 {
                drop(key.take());
                stats.sent.store(260_000, Relaxed);
            } else if us > 500_000 {
                stats.sent.fetch_add(18_750, Relaxed);
            }
            stats.pressure.store(us >= 400_000, Relaxed);
            let (limit, _) = output.update_upload(us, false, &mut budget);
            if (400_000..850_000).contains(&us) {
                assert_eq!(limit, 4_800_000);
            } else if us == 850_000 {
                assert_eq!(limit, 3_840_000);
            }
        }
    }

    #[test]
    fn interruptions_and_reconnects_clear_delivery_history() {
        let mut output = Fanout::new(6_000_000);
        let (stats, _rx) = connect(&mut output);
        let mut budget = Bandwidth::new(6_000_000);
        for us in [
            0, 150_000, 300_000, 500_000, 550_000, 600_000, 650_000, 700_000,
        ] {
            stats.live.store(us != 550_000, Relaxed);
            stats.pressure.store(us >= 300_000, Relaxed);
            stats.sent.store(us / 4, Relaxed);
            output.update_upload(us, false, &mut budget);
        }
        assert_eq!(budget.upload_budget(), 4_800_000);
        stats.pressure.store(true, Relaxed);
        stats.sent.store(750_000 / 4, Relaxed);
        assert_eq!(
            output.update_upload(750_000, false, &mut budget).0,
            3_840_000
        );
        let mut d = Delivery::default();
        assert_eq!(d.slow_rate(0, 0, true, 6_000_000), None);
        assert_eq!(d.slow_rate(50_000, 12_500, true, 6_000_000), None);
        assert_eq!(d.slow_rate(100_000, 25_000, true, 6_000_000), None);
        assert_eq!(
            d.slow_rate(150_000, 37_500, true, 6_000_000),
            Some(2_000_000)
        );
        assert_eq!(d.slow_rate(200_000, 0, true, 6_000_000), None);
        assert_eq!(d.slow_rate(210_000, 100, true, 6_000_000), None);
    }

    #[test]
    fn twitch_keyframe_burst_preserves_motion_and_both_audio_tracks() {
        let mut output = Fanout::new(6_000_000);
        let stats = Arc::<Counters>::default();
        stats.live.store(true, Relaxed);
        let rx = output.subscribe(stats.clone(), 0, Some(1), false);
        output.send(Kind::Config, 0, 0, &[1]);
        output.send(Kind::Key, 0, 16_666, &vec![2; 220_000]);
        drop(rx.recv().unwrap());
        // A 220 kB IDR takes ~293 ms at 6 Mbps. Keep that packet in
        // flight while the next 300 ms of 60 fps video and two mixes arrive.
        let key = rx.recv().unwrap();
        let mut audio = 0;
        for i in 1..=18 {
            let us = i * 1_000_000 / 60;
            while audio * 21_333 < us {
                for track in 0..2 {
                    assert_eq!(output.audio(track, audio * 21_333, &[3; 400]), 1);
                }
                audio += 1;
            }
            assert_eq!(output.send(Kind::Video, us, 16_667, &[4; 9000]), 1);
            assert_eq!(output.feedback(), (false, false), "frame {i}");
        }
        drop(key);
        let packets: Vec<_> = rx.try_iter().collect();
        assert_eq!(packets.len(), 18 + 2 * audio as usize);
        assert_eq!(packets.iter().filter(|p| p.vod).count(), audio as usize);
        assert_eq!(stats.dropped.load(Relaxed), 0);
    }

    #[test]
    fn recovering_keyframe_queues_keep_full_bitrate_but_a_slow_link_still_backs_off() {
        // Feed the same two-second 6 Mbps GOP and two 160 kbps AAC tracks
        // to each simulated socket. A packet stays in flight until the link
        // has carried all of its bytes, including approximate RTMP overhead.
        for fps in [30u64, 60] {
            for key in [150_000, 220_000, 260_000, 300_000] {
                let idr = vec![1; key];
                let delta = vec![2; (1_500_000 - key) / (2 * fps as usize - 1)];
                for kbps in [5000, 6500, 7000, 7500, 8000, 9000, 10000] {
                    let link = kbps * 1000u64;
                    let mut out = Fanout::new(6_000_000);
                    let stats = Arc::<Counters>::default();
                    stats.live.store(true, Relaxed);
                    let rx = out.add_routed(stats.clone(), 0, Some(1));
                    let mut pending = std::collections::VecDeque::<(u64, Packet)>::new();
                    let mut budget = Bandwidth::new(6_000_000);
                    let mut due = 0u64;
                    let mut audio = 0u64;
                    let mut cut = None;
                    for i in 0..10 * fps {
                        let us = i * 1_000_000 / fps;
                        while pending.front().is_some_and(|&(end, _)| end <= us) {
                            let (_, packet) = pending.pop_front().unwrap();
                            stats.sent.fetch_add(packet.data.len() as u64, Relaxed);
                        }
                        let duration = (1_000_000 / fps) as u32;
                        if i % (2 * fps) == 0 {
                            out.send(Kind::Config, us, 0, &[0; 50]);
                            out.send(Kind::Key, us, duration, &idr);
                        } else {
                            out.send(Kind::Video, us, duration, &delta);
                        }
                        while audio * 1_024_000_000 / 48_000 <= us {
                            for track in 0..2 {
                                out.audio(track, audio * 1_024_000_000 / 48_000, &[3; 426]);
                            }
                            audio += 1;
                        }
                        for p in rx.try_iter() {
                            due = due.max(us)
                                + ((p.data.len() + 17) as u64 * 8_000_000).div_ceil(link);
                            pending.push_back((due, p));
                        }
                        if out.update_upload(us, false, &mut budget).0 < 6_000_000 {
                            cut.get_or_insert(us);
                        }
                    }
                    if link < 6_000_000 {
                        assert!(cut.is_some_and(|t| t <= 600_000));
                    } else {
                        assert_eq!(cut, None, "{fps} fps, {key} byte key, {link} bps");
                        assert_eq!(stats.dropped.load(Relaxed), 0);
                    }
                }
            }
        }
    }

    #[test]
    fn a_sustained_backlog_signals_before_dropping_frames() {
        let mut output = Fanout::new(6_000_000);
        let (stats, _rx) = connect(&mut output);
        output.send(Kind::Key, 0, 16_666, &[1]);
        for i in 1..=28 {
            output.send(Kind::Video, i * 1_000_000 / 60, 16_666, &[2]);
        }
        assert_eq!(stats.dropped.load(Relaxed), 0);
        assert_eq!(output.feedback(), (true, false));
    }

    #[test]
    fn stalled_recording_does_not_cut_a_healthy_stream_bitrate() {
        let mut output = Fanout::new(6_000_000);
        let disk = Arc::<Counters>::default();
        disk.live.store(true, Relaxed);
        let blocked = output.add_disk(disk.clone(), 0);
        let (network, rx) = connect(&mut output);
        output.send(Kind::Key, 0, 16_666, &[1]);
        drop(rx.try_recv().unwrap());
        for i in 1..=90 {
            output.send(Kind::Video, i * 1_000_000 / 60, 16_666, &[2]);
            drop(rx.try_recv().unwrap());
            assert_eq!(output.feedback(), (false, false));
        }
        assert_eq!(blocked.len(), 13);
        assert!(disk.dropped.load(Relaxed) > 0);
        assert_eq!(network.dropped.load(Relaxed), 0);
        while blocked.try_recv().is_ok() {}
        assert_eq!(output.feedback(), (false, true));
    }

    #[test]
    fn network_cut_and_encoder_overshoot_do_not_multiply() {
        let mut cap = RateCap::new(true);
        let target = 6_000_000;
        let allocation = 4_800_000;
        assert!(cap.allow(0, allocation));
        assert_eq!(cap.ceiling(target), allocation);
        cap.sent(180_000, false);
        assert!(cap.allow(16_667, allocation));
        assert_eq!(cap.ceiling(target), 4_200_000);
        assert!(cap.allow(1_000_000, allocation));
        assert_eq!(cap.ceiling(target), allocation);
    }

    #[test]
    fn four_consumers_share_buffer_storage_and_reuse_it_once_released() {
        let mut output = Fanout::new(6_000_000);
        let readers = (0..4).map(|_| connect(&mut output)).collect::<Vec<_>>();
        let mut address = None;
        let key = vec![2; 220_000];
        let frame = vec![3; 25_000];
        for i in 0..600 {
            let (kind, data) = if i % 60 == 0 {
                (Kind::Key, &key)
            } else {
                (Kind::Video, &frame)
            };
            assert_eq!(output.send(kind, i, 33_333, data), 4);
            let packets = readers
                .iter()
                .map(|(_, r)| r.try_recv().unwrap())
                .collect::<Vec<_>>();
            assert!(packets
                .iter()
                .all(|p| Arc::ptr_eq(&p.data, &packets[0].data)));
            if kind == Kind::Video {
                assert_eq!(
                    *address.get_or_insert(packets[0].data.as_ptr()),
                    packets[0].data.as_ptr()
                );
            }
            assert_eq!(output.send(Kind::Audio, i, 21_333, &[5; 512]), 4);
            for (_, rx) in &readers {
                assert_eq!(rx.try_recv().unwrap().data.len(), 512);
            }
        }
        let bytes: usize = output
            .pools
            .iter()
            .flat_map(|p| &p.0)
            .map(|b| b.capacity())
            .sum();
        let [small, regular, big] = output.limits;
        let previous = 4 * (22 * small + 12 * regular + 2 * big);
        eprintln!("4 consumers, 600 samples per track: {bytes} bytes pooled payload capacity, prior fixed pools {previous} bytes");
        assert!(bytes < 320 * 1024);
        assert!(output.pools.iter().all(|p| p.0.len() == 1));
    }

    #[test]
    fn blocked_writer_does_not_corrupt_or_starve_fast_output_and_resumes_on_key() {
        let mut output = Fanout::new(4_000_000);
        let (slow, blocked) = connect(&mut output);
        let (fast, ready) = connect(&mut output);
        assert_eq!(output.send(Kind::Key, 0, 1, &[42]), 2);
        let first = blocked.try_recv().unwrap();
        drop(ready.try_recv().unwrap());
        for i in 1..=10_000 {
            output.send(Kind::Video, i, 1, &[i as u8; 128]);
            let p = ready.try_recv().unwrap();
            assert_eq!((p.us, p.data[0]), (i, i as u8));
        }
        assert_eq!(first.data.as_slice(), &[42]);
        assert!(slow.dropped.load(Relaxed) > 0);
        assert_eq!(fast.dropped.load(Relaxed), 0);
        assert!(output.pools[1].0.len() <= UPLOAD_VIDEO + 1);
        assert!(slow.request_key.load(Relaxed));
        assert_eq!(output.feedback(), (true, false));
        drop(first);
        while blocked.try_recv().is_ok() {}
        assert_eq!(output.feedback(), (false, true));
        assert_eq!(output.send(Kind::Video, 10_001, 1, &[1]), 1);
        assert!(blocked.try_recv().is_err());
        assert_eq!(output.send(Kind::Config, 10_002, 0, &[2]), 2);
        assert_eq!(output.send(Kind::Key, 10_002, 1, &[3]), 2);
        assert_eq!(blocked.try_recv().unwrap().kind, Kind::Config);
        assert_eq!(blocked.try_recv().unwrap().kind, Kind::Key);
        slow.failed.store(true, Relaxed);
        assert!(!output.all_failed());
        assert_eq!(output.send(Kind::Video, 10_003, 1, &[4]), 1);
        assert!(blocked.try_recv().is_err());
    }
}
