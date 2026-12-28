//! Per-destination delay, after audio routing and hardware encoding. Keep
//! payloads on disk and return each borrowed encoder buffer immediately.
use super::{Counters, Kind, Packet, PublishError, Stage};
use crate::{
    media::Fanout,
    outputs::{MAX_DELAY_SECONDS, SLOTS},
    record::{check_space, make_file, reserve},
    studio::{Quality, Studio, SECONDS},
};
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError, Sender};
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

struct Sample {
    due: Instant,
    kind: Kind,
    vod: bool,
    us: u64,
    duration: u32,
    len: usize,
}

pub struct Delay {
    file: File,
    limit: u64,
    read: u64,
    write: u64,
    queue: VecDeque<Sample>,
    wait: Duration,
    bitrate: u32,
}

impl Delay {
    fn budget(q: Quality, seconds: u32) -> u64 {
        // Both live and VOD audio, plus headroom for keyframes, variable
        // encoded sizes and connection setup. Never grow past this budget.
        let rate = (u64::from(q.bitrate) + 2 * u64::from(q.audio)) / 8;
        rate * (u64::from(seconds) + 6) * 5 / 4 + 2 * 1024 * 1024
    }

    pub fn prepare(dir: &Path, doc: &Studio) -> Result<[Option<Self>; SLOTS], String> {
        let mut delays = Default::default();
        let mut budget = 0;
        for (_, d) in doc.outputs.active().filter(|(_, d)| d.delay_seconds > 0) {
            if d.delay_seconds > MAX_DELAY_SECONDS {
                return Err("Choose a stream delay of 600 seconds or less.".into());
            }
            budget += Self::budget(d.profile.quality(doc.tier), d.delay_seconds);
        }
        if budget == 0 {
            return Ok(delays);
        }
        for g in doc.groups() {
            if let Some(i) = g.recording {
                budget += reserve(g.quality, if i == 0 { SECONDS[doc.replay] } else { 0 });
            }
        }
        check_space(dir, budget).map_err(|e| format!("Can’t start stream delay. {e}"))?;
        for (i, d) in doc.outputs.active().filter(|(_, d)| d.delay_seconds > 0) {
            let (_, file) = make_file(dir, &format!("StreamDelay-{i}"), true)
                .map_err(|_| format!("Can’t create the delay file for Output {}.", i + 1))?;
            let q = d.profile.quality(doc.tier);
            // 60 video, 2 × 47 audio and periodic configuration packets/s.
            delays[i] = Some(Self {
                file,
                limit: Self::budget(q, d.delay_seconds),
                read: 0,
                write: 0,
                queue: VecDeque::with_capacity((d.delay_seconds as usize + 6) * 180),
                wait: Duration::from_secs(d.delay_seconds.into()),
                bitrate: q.bitrate,
            });
        }
        Ok(delays)
    }

    fn push(&mut self, packet: Packet, now: Instant) -> io::Result<()> {
        let len = packet.data.len();
        if self.queue.len() == self.queue.capacity()
            || self.write - self.read + len as u64 > self.limit
        {
            // Fail closed. Never shorten the delay to recover disk space.
            return Err(io::Error::other("Stream delay buffer full"));
        }
        let offset = self.write % self.limit;
        let split = len.min((self.limit - offset) as usize);
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(&packet.data[..split])?;
        if split < len {
            self.file.rewind()?;
            self.file.write_all(&packet.data[split..])?;
        }
        self.write += len as u64;
        self.queue.push_back(Sample {
            due: now + self.wait,
            kind: packet.kind,
            vod: packet.vod,
            us: packet.us,
            duration: packet.duration,
            len,
        });
        Ok(())
    }

    fn pop(&mut self, out: &mut Fanout, bytes: &mut Vec<u8>, online: bool) -> io::Result<()> {
        let sample = self.queue.pop_front().unwrap();
        let offset = self.read % self.limit;
        self.read += sample.len as u64;
        if !online {
            return Ok(());
        }
        bytes.resize(sample.len, 0);
        let split = sample.len.min((self.limit - offset) as usize);
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(&mut bytes[..split])?;
        if split < sample.len {
            self.file.rewind()?;
            self.file.read_exact(&mut bytes[split..])?;
        }
        // Routing already took place before the spool. Use synthetic track
        // numbers here solely to preserve the original live/VOD flag.
        if sample.kind == Kind::Audio {
            out.audio(usize::from(sample.vod), sample.us, bytes);
        } else {
            out.send(sample.kind, sample.us, sample.duration, bytes);
        }
        Ok(())
    }

    /// Keep the socket closed until the first sample is old enough. The
    /// separate worker keeps accepting packets during handshakes and retries.
    pub fn run(
        self,
        input: &Receiver<Packet>,
        stats: &Arc<Counters>,
        stop: &AtomicBool,
        publish: impl FnOnce(&Receiver<Packet>) -> Result<(), PublishError>,
    ) -> Result<(), PublishError> {
        let done = AtomicBool::new(false);
        let (ready, start) = bounded(1);
        let mut out = Fanout::new(self.bitrate);
        let packets = out.add_routed(stats.clone(), 0, Some(1));
        stats.delay_left.store(self.wait.as_secs(), Relaxed);
        stats.request_key.store(true, Relaxed);
        let result = thread::scope(|scope| {
            let writer = thread::Builder::new()
                .name("stream delay".to_owned())
                .spawn_scoped(scope, || self.pump(input, stats, stop, &done, ready, out))
                .map_err(|e| Stage::Delay.error(e))?;
            let result = if start.recv().is_ok() && !stop.load(Relaxed) {
                publish(&packets)
            } else {
                Ok(())
            };
            done.store(true, Relaxed);
            writer
                .join()
                .map_err(|_| Stage::Delay.error(io::Error::other("Delay worker stopped")))?
                .map_err(|e| Stage::Delay.error(e))?;
            result
        });
        stats.delay_left.store(0, Relaxed);
        result
    }

    fn pump(
        mut self,
        input: &Receiver<Packet>,
        stats: &Counters,
        stop: &AtomicBool,
        done: &AtomicBool,
        ready: Sender<()>,
        mut out: Fanout,
    ) -> io::Result<()> {
        let mut ready = Some(ready);
        let mut startup = None;
        let mut bytes = Vec::new();
        while !stop.load(Relaxed) && !done.load(Relaxed) {
            let now = Instant::now();
            let mut timeout = Duration::from_millis(50);
            if let Some(first) = self.queue.front() {
                let online = stats.live.load(Relaxed);
                if ready.is_some() {
                    let left = first.due.saturating_duration_since(now);
                    stats
                        .delay_left
                        .store(left.as_nanos().div_ceil(1_000_000_000) as u64, Relaxed);
                    if left.is_zero() {
                        let _ = ready.take().unwrap().send(());
                    }
                }
                // Preserve the opening keyframe during a normal handshake.
                // Keep pacing relative to it. On a longer outage discard
                // expired samples until the next delayed configuration/key.
                let grace = Duration::from_secs(3);
                let late = now.saturating_duration_since(first.due);
                if startup.is_none() && ready.is_none() && (online || late >= grace) {
                    startup = Some(late.min(grace));
                }
                let due = first.due + startup.unwrap_or_default();
                if startup.is_some() && now >= due {
                    self.pop(&mut out, &mut bytes, online)?;
                    continue;
                }
                if due > now {
                    timeout = timeout.min(due - now);
                }
            }
            match input.recv_timeout(timeout) {
                Ok(p) => self.push(p, Instant::now())?,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        // End stream always discards the unsent tail and closes the temp file.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    fn setup(seconds: u32) -> (Delay, std::path::PathBuf) {
        let dir = env::temp_dir().join(format!("studio-delay-{}", getrandom::u64().unwrap()));
        let mut doc = Studio::default();
        doc.outputs.streams[0].site = 1;
        doc.outputs.streams[1].site = 2;
        doc.outputs.streams[2].site = 2;
        doc.outputs.streams[2].paused = true;
        doc.outputs.streams[2].delay_seconds = seconds;
        assert!(Delay::prepare(&dir, &doc)
            .unwrap()
            .iter()
            .all(Option::is_none));
        assert!(!dir.exists());
        doc.outputs.streams[0].delay_seconds = seconds;
        let [first, second, third] = Delay::prepare(&dir, &doc).unwrap();
        assert!(second.is_none() && third.is_none());
        (first.unwrap(), dir)
    }

    #[test]
    fn ring_wraps_without_overwriting_unread_audio_or_holding_encoder_buffers() {
        let (mut delay, dir) = setup(1);
        delay.limit = 9;
        let stats = Arc::<Counters>::default();
        let mut source = Fanout::new(4_000_000);
        let input = source.subscribe(stats.clone(), 3, Some(5), true);
        let mut destination = Fanout::new(4_000_000);
        let rx = destination.add_routed(stats.clone(), 0, Some(1));
        stats.live.store(true, Relaxed);
        let mut bytes = vec![];
        source.send(Kind::Config, 0, 0, &[1, 2, 3]);
        source.send(Kind::Key, 0, 1, &[4, 5, 6]);
        for packet in input.try_iter() {
            delay.push(packet, Instant::now()).unwrap();
        }
        delay.pop(&mut destination, &mut bytes, true).unwrap();
        source.audio(5, 20000, &[7, 8, 9, 10]);
        delay
            .push(input.try_recv().unwrap(), Instant::now())
            .unwrap();
        source.audio(3, 21000, &[11, 12, 13]);
        assert!(delay
            .push(input.try_recv().unwrap(), Instant::now())
            .is_err());
        for _ in 0..2 {
            delay.pop(&mut destination, &mut bytes, true).unwrap();
        }
        let packets: Vec<_> = rx.try_iter().collect();
        assert_eq!(packets.len(), 3);
        assert_eq!(packets[1].data.as_slice(), [4, 5, 6]);
        assert!(packets[2].vod);
        assert_eq!(packets[2].data.as_slice(), [7, 8, 9, 10]);
        for us in 1..100 {
            assert_eq!(source.send(Kind::Video, us, 1, &[42]), 1);
            delay
                .push(input.try_recv().unwrap(), Instant::now())
                .unwrap();
            delay.pop(&mut destination, &mut bytes, false).unwrap();
        }
        assert!(delay.file.metadata().unwrap().len() <= delay.limit);
        assert!(rx.is_empty());
        drop(delay);
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn stop_during_delay_discards_everything_without_contacting_the_server() {
        let (delay, dir) = setup(30);
        let stats = Arc::<Counters>::default();
        let mut source = Fanout::new(4_000_000);
        let input = source.subscribe(stats.clone(), 0, None, true);
        let stop = AtomicBool::new(false);
        source.send(Kind::Config, 0, 0, &[1]);
        source.send(Kind::Key, 0, 1, &[2]);
        thread::scope(|scope| {
            let client =
                scope.spawn(|| delay.run(&input, &stats, &stop, |_| panic!("sent too early")));
            let start = Instant::now();
            while !input.is_empty() && start.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(5));
            }
            stop.store(true, Relaxed);
            client.join().unwrap().unwrap();
            assert!(start.elapsed() < Duration::from_secs(3));
        });
        assert!(!stats.live.load(Relaxed));
        assert_eq!(stats.delay_left.load(Relaxed), 0);
        fs::remove_dir(dir).unwrap();
    }
}
