//! Encoded AAC from the sound thread, in the order it was produced.
//! A busy video thread must not block microphone or device capture.
use super::routing::TRACKS;
use crate::media::{Pool, AUDIO_PACKETS};
use crossbeam_channel::{bounded, Receiver, Sender};
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc,
};

struct Packet {
    track: usize,
    us: u64,
    data: Arc<Vec<u8>>,
}

pub struct AacSender {
    tx: Sender<Packet>,
    pools: [Pool; TRACKS],
    dropped: Arc<AtomicU64>,
}

pub struct AacReceiver {
    rx: Receiver<Packet>,
    busy_since: Option<u64>,
}

pub fn channel(dropped: Arc<AtomicU64>) -> (AacSender, AacReceiver) {
    // Allocate just the queue entries here. Grow a separate payload pool
    // for each active mix, including mixes enabled after startup.
    let (tx, rx) = bounded(AUDIO_PACKETS * TRACKS);
    (
        AacSender {
            tx,
            pools: Default::default(),
            dropped,
        },
        AacReceiver {
            rx,
            busy_since: None,
        },
    )
}

impl AacSender {
    /// Also used when the encoder input pool is still busy for an
    /// entire AAC frame. No output packet can be produced for that unit.
    pub fn missed(&self) {
        self.dropped.fetch_add(1, Relaxed);
    }

    pub fn send(&mut self, track: usize, us: u64, bytes: &[u8]) {
        if bytes.is_empty() || bytes.len() > 6144 || track >= TRACKS {
            self.missed();
            return;
        }
        let queued = self.pools[track]
            .try_copy(bytes, AUDIO_PACKETS)
            .is_some_and(|data| self.tx.try_send(Packet { track, us, data }).is_ok());
        if !queued {
            self.missed();
        }
    }
}

impl AacReceiver {
    pub fn is_empty(&self) -> bool {
        self.rx.is_empty()
    }

    pub fn drain(&mut self, now: u64, busy: bool, mut deliver: impl FnMut(usize, u64, &[u8])) {
        // A 30 Hz tick normally brings one or two packets per mix. Catch
        // up after a pause in batches of at most 12 per mix, leaving room
        // for both live and VOD audio below the upload pressure threshold.
        // If a writer still holds the previous batch, give it up to 100 ms
        // to drain. Never let a stalled writer limit the others indefinitely.
        let limit = if busy
            && self.rx.len() > 2 * TRACKS
            && now.saturating_sub(*self.busy_since.get_or_insert(now)) < 100_000
        {
            2
        } else {
            12
        };
        let mut sent = [0; TRACKS];
        for packet in self.rx.try_iter() {
            deliver(packet.track, packet.us, &packet.data);
            sent[packet.track] += 1;
            if sent[packet.track] == limit {
                return;
            }
        }
        self.busy_since = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_full_mix_cannot_starve_the_others_or_corrupt_a_packet_being_delivered() {
        let lost = Arc::<AtomicU64>::default();
        let (mut tx, mut rx) = channel(lost.clone());
        for i in 0..AUDIO_PACKETS {
            tx.send(0, i as u64, &[i as u8; 321]);
        }
        tx.send(0, 100, &[9]);
        for k in 1..TRACKS {
            tx.send(k, 0, &[k as u8]);
        }
        assert_eq!(lost.load(Relaxed), 1);
        let mut got = [0; TRACKS];
        while !rx.is_empty() {
            rx.drain(0, false, |k, us, data| {
                assert_eq!(us, got[k]);
                if k == 0 {
                    if us == 0 {
                        tx.send(0, 101, &[7]);
                        assert_eq!(lost.load(Relaxed), 2);
                    }
                    assert_eq!(data, [us as u8; 321]);
                } else {
                    assert_eq!(data, [k as u8]);
                }
                got[k] += 1;
            });
        }
        assert_eq!(got[0], AUDIO_PACKETS as u64);
        assert!(got[1..].iter().all(|n| *n == 1));
        tx.send(0, 102, &[0x21, 0x7b]);
        rx.drain(1, false, |k, us, data| {
            assert_eq!((k, us, data), (0, 102, &[0x21, 0x7b][..]));
        });
        assert!(rx.is_empty());
        assert_eq!(lost.load(Relaxed), 2);
    }

    #[test]
    fn all_mixes_can_bridge_two_seconds_and_resume_in_order_in_bounded_batches() {
        let lost = Arc::<AtomicU64>::default();
        let (mut tx, mut rx) = channel(lost.clone());
        for i in 0..AUDIO_PACKETS {
            for k in 0..TRACKS {
                tx.send(k, i as u64 * 21_333, &[k as u8, i as u8]);
            }
        }
        for k in 0..TRACKS {
            tx.send(k, 3_000_000, &[0]);
        }
        let mut i = 0;
        for tick in 0..8 {
            rx.drain(2_000_000 + tick * 16_666, false, |k, us, data| {
                assert_eq!(k, i % TRACKS);
                assert_eq!(us, (i / TRACKS) as u64 * 21_333);
                assert_eq!(data, [k as u8, (i / TRACKS) as u8]);
                i += 1;
            });
            assert!(i <= (tick as usize + 1) * 12 * TRACKS);
        }
        for t in 0..2 {
            rx.drain(2_200_000 + t * 16_666, false, |k, us, data| {
                assert_eq!(k, i % TRACKS);
                assert_eq!(us, (i / TRACKS) as u64 * 21_333);
                assert_eq!(data, [k as u8, (i / TRACKS) as u8]);
                i += 1;
            });
        }
        assert!(rx.is_empty());
        assert_eq!(i, TRACKS * AUDIO_PACKETS);
        assert_eq!(lost.load(Relaxed), TRACKS as u64);
    }

    #[test]
    fn one_slow_writer_only_limits_catch_up_briefly() {
        let (mut tx, mut rx) = channel(Arc::default());
        for i in 0..50 {
            tx.send(3, i, &[1]);
        }
        let mut next = 0;
        for (now, n) in [
            (0, 2),
            (33_333, 2),
            (99_999, 2),
            (100_000, 12),
            (133_333, 12),
            (166_666, 12),
            (200_000, 8),
        ] {
            let start = next;
            rx.drain(now, true, |k, us, _| {
                assert_eq!((k, us), (3, next));
                next += 1;
            });
            assert_eq!(next - start, n);
        }
        assert!(rx.is_empty());
        // A regular tick can still contain several packets on a busy PC.
        for i in 0..3 {
            tx.send(3, i, &[1]);
        }
        rx.drain(233_333, true, |_, _, _| ());
        assert!(rx.is_empty());
    }

    #[test]
    fn invalid_and_disconnected_packets_are_counted_without_blocking() {
        let lost = Arc::<AtomicU64>::default();
        let (mut tx, rx) = channel(lost.clone());
        tx.send(TRACKS, 0, &[1]);
        tx.send(0, 0, &[]);
        tx.send(1, 0, &[1; 6145]);
        assert!(rx.is_empty());
        assert_eq!(lost.load(Relaxed), 3);
        tx.send(0, 0, &[2; 6144]);
        assert!(!rx.is_empty());
        drop(rx);
        tx.send(0, 0, &[1]);
        assert_eq!(lost.load(Relaxed), 4);
        tx.missed();
        assert_eq!(lost.load(Relaxed), 5);
    }
}
