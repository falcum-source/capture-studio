//! Encoded packets only. A producer can never block the encoder on a slow
//! disk or network destination. Storage is allocated when the pipe is opened.
use crossbeam_channel::{bounded, Receiver, Sender};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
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
    pub us: u64,
    pub duration: u32,
    pub data: Vec<u8>,
    recycle: Sender<Vec<u8>>,
}
impl Drop for Packet {
    fn drop(&mut self) {
        let _ = self.recycle.try_send(std::mem::take(&mut self.data));
    }
}
#[derive(Default)]
pub struct Counters {
    pub dropped: AtomicU64,
    pub sent: AtomicU64,
    pub pressure: AtomicBool,
    pub request_key: AtomicBool,
    pub save: AtomicBool,
    pub buffered: AtomicU64,
    pub replay_failed: AtomicBool,
    pub exporting: AtomicBool,
    pub live: AtomicBool,
    pub failed: AtomicBool,
    pub rate_refusals: AtomicU64,
}
struct Pool {
    returned: Sender<Vec<u8>>,
    free: Receiver<Vec<u8>>,
}
impl Pool {
    fn new(n: usize, cap: usize) -> Self {
        let (returned, free) = bounded(n);
        for _ in 0..n {
            let _ = returned.try_send(Vec::with_capacity(cap));
        }
        Self { returned, free }
    }
}
pub struct Pipe {
    tx: Sender<Packet>,
    small: Pool,
    regular: Pool,
    big: Pool,
    pub stats: Arc<Counters>,
    waiting: bool,
}

impl Pipe {
    pub fn new(bitrate: u32) -> (Self, Receiver<Packet>) {
        let (tx, rx) = bounded(36);
        let regular = (bitrate as usize / 8 / 12).clamp(128 * 1024, 512 * 1024);
        let big = (bitrate as usize / 8).clamp(1024 * 1024, 8 * 1024 * 1024);
        let pipe = Self {
            tx,
            small: Pool::new(22, 8192),
            regular: Pool::new(12, regular),
            big: Pool::new(2, big),
            stats: Arc::default(),
            waiting: true,
        };
        (pipe, rx)
    }
    pub fn send(&mut self, kind: Kind, us: u64, duration: u32, bytes: &[u8]) -> bool {
        if self.waiting && matches!(kind, Kind::Video | Kind::Audio) {
            if kind == Kind::Video {
                self.stats.dropped.fetch_add(1, Relaxed);
            }
            return false;
        }
        let audio = kind == Kind::Audio;
        let sync = matches!(kind, Kind::Config | Kind::Key);
        let pool = if audio || kind == Kind::Config {
            &self.small
        } else {
            &self.regular
        };
        let take = |p: &Pool| {
            let mut data = p.free.try_recv().ok()?;
            if data.capacity() < bytes.len() {
                let _ = p.returned.try_send(data);
                return None;
            }
            data.clear();
            data.extend_from_slice(bytes);
            Some(Packet {
                kind,
                us,
                duration,
                data,
                recycle: p.returned.clone(),
            })
        };
        let packet = if !sync && self.tx.len() >= 30 {
            None
        } else {
            take(pool).or_else(|| {
                if !audio && (sync || self.big.free.len() > 1) {
                    take(&self.big)
                } else {
                    None
                }
            })
        };
        if packet.is_some_and(|p| self.tx.try_send(p).is_ok()) {
            if kind == Kind::Key {
                self.waiting = false;
            }
            return true;
        }
        self.stats.pressure.store(true, Relaxed);
        if !audio {
            self.waiting = true;
            self.stats.dropped.fetch_add(1, Relaxed);
            self.stats.request_key.store(true, Relaxed);
        }
        false
    }
    pub fn wait_for_key(&mut self) {
        self.waiting = true;
        self.stats.request_key.store(true, Relaxed);
    }
    pub fn busy(&self) -> bool {
        self.tx.len() > 21 || self.stats.pressure.swap(false, Relaxed)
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
            sample: Vec::with_capacity(8 * 1024 * 1024),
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
                if self.sample.len() + 4 + unit.len() > self.sample.capacity() {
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
                if !self.nal(&data[i + 4..i + 4 + n]) {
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
            if !self.nal(&data[offset..end]) {
                return false;
            }
            offset = next;
        }
        self.nal(&data[offset..])
    }
}

/// Destinova's half-second hard cap (wmf_rate_cap.h). Applied before the
/// hardware encoder, so an omitted frame can't break a decoder's reference chain.
#[derive(Default)]
pub struct RateCap {
    level: u64,
    pressure: u64,
    last: u64,
    step: usize,
    stepped: u64,
    limit: u32,
}
impl RateCap {
    pub fn allow(&mut self, now_us: u64, limit: u32) -> bool {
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
        if percent >= 100 && self.step >= 3 && now_us.saturating_sub(self.stepped) >= 250000 {
            want = (self.step + 1).min(5);
        }
        if want > self.step {
            self.step = want;
            self.stepped = now_us;
        } else if percent < 25 {
            self.step = 0;
        }
        self.level <= room
    }
    fn room(&self) -> u64 {
        (self.limit as u64 / 2).max(200000)
    }
    pub fn sent(&mut self, size: usize, key: bool) {
        let bits = size as u64 * 8;
        self.level += bits;
        self.pressure += if key && self.pressure < self.room() / 10 {
            bits.min(self.room() * 4 / 10)
        } else {
            bits
        };
    }
    pub fn ceiling(&self, allocation: u32) -> u32 {
        allocation.min((self.limit as u64 * [100, 70, 50, 35, 25, 15][self.step] / 100) as u32)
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
        let (mut tx, rx) = Pipe::new(4_000_000);
        assert!(!tx.send(Kind::Video, 0, 1, &[3]));
        assert!(tx.send(Kind::Key, 0, 1, &[3]));
        for i in 1..50 {
            tx.send(Kind::Video, i, 1, &[3]);
        }
        assert!(rx.len() < 36);
        assert!(tx.stats.pressure.load(Relaxed));
        while rx.try_recv().is_ok() {}
        assert!(!tx.send(Kind::Video, 51, 1, &[3]));
        assert!(tx.send(Kind::Key, 52, 1, &[3]));
        assert!(tx.send(Kind::Video, 53, 1, &[3]));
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

/// Congestion affects the shared format only. One reduction per second at
/// most. All of its healthy outputs climb back together after five seconds.
pub struct Bandwidth {
    target: u32,
    network: u32,
    last_raise: u64,
    last_cut: Option<u64>,
}
impl Bandwidth {
    pub fn new(target: u32) -> Self {
        Self {
            target,
            network: target,
            last_raise: 0,
            last_cut: None,
        }
    }
    pub fn update(&mut self, us: u64, busy: bool, hot: bool) -> u32 {
        if busy {
            self.last_raise = us;
            if self
                .last_cut
                .is_none_or(|last| us.saturating_sub(last) >= 1_000_000)
            {
                self.network = (self.network * 4 / 5).max(self.target.min(450_000));
                self.last_cut = Some(us);
            }
        } else if us.saturating_sub(self.last_raise) >= 5_000_000 {
            self.network = (self.network * 5 / 4).min(self.target);
            self.last_raise = us;
        }
        self.network.min(if hot {
            self.target * 7 / 10
        } else {
            self.target
        })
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
