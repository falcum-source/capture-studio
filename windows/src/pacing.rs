//! Independent monotonic clocks for capture and preview. Neither plays a
//! backlog after a stall. Audio and capture use the same session origin.
use std::time::{Duration, Instant};

/// One observation of the capture clock shared by every active encoder.
/// The supported 30 and 60 fps rates lie on the same integral 60 Hz grid.
/// Derive each deadline from the origin to avoid drift and rounding errors.
#[derive(Clone, Copy)]
pub struct CaptureTick {
    index: u64,
    stride: u64,
}

impl CaptureTick {
    pub fn at(elapsed_us: u64, fps: u32) -> Self {
        let stride = if fps == 60 { 1 } else { 2 };
        let index = elapsed_us * 60 / 1_000_000;
        Self {
            index: index - index % stride,
            stride,
        }
    }

    pub fn next_us(self) -> u64 {
        // Round up when sleeping so we cannot wake up in the same slot.
        ((self.index + self.stride) * 1_000_000).div_ceil(60)
    }
}

pub struct FrameTime {
    pub us: u64,
    pub duration_us: u64,
    pub missed: u64,
}

/// Optional quality work is reserved for a stream with spare capacity.
/// A recording sharing the same encoder doesn't count as another session.
#[derive(Default)]
pub struct StreamTuning {
    tier: usize,
    sessions: usize,
    stalls: [Option<u64>; 2],
    resume: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StreamMode {
    Economy,
    Balanced,
    Detail,
}

impl StreamMode {
    /// Media Foundation QualityVsSpeed uses 0–33, 34–66 and 67–100 for
    /// low, medium and high complexity. Respect the MFT's advertised steps
    /// and never reduce an already higher driver default.
    pub fn quality_hint(self, original: u32, [min, max, step]: [u32; 3]) -> u32 {
        let target = match self {
            Self::Economy => return original,
            Self::Balanced => 60,
            Self::Detail => 75,
        };
        if !(min..=max).contains(&original) || max > 100 || step == 0 || target <= original {
            return original;
        }
        original.max(min + (target.min(max) - min) / step * step)
    }
}

/// A driver can reject a live change even after advertising support.
/// Remember what actually succeeded. A rejected increase can wait for
/// another mode change, but retry a refused reduction while under load.
pub struct QualityHint {
    original: u32,
    range: [u32; 3],
    applied: u32,
    requested: u32,
    retry_at: Option<u64>,
}

impl QualityHint {
    pub fn new(original: u32, range: [u32; 3]) -> Self {
        Self {
            original,
            range,
            applied: original,
            requested: original,
            retry_at: None,
        }
    }

    pub fn apply(&mut self, us: u64, mode: StreamMode, set: impl FnOnce(u32) -> bool) {
        let value = mode.quality_hint(self.original, self.range);
        if self.requested == value && self.retry_at.is_none_or(|retry| us < retry) {
            return;
        }
        self.requested = value;
        self.retry_at = None;
        if value == self.applied {
            return;
        }
        if set(value) {
            self.applied = value;
        } else if value < self.applied {
            self.retry_at = Some(us.saturating_add(1_000_000));
        }
    }
}

impl StreamTuning {
    pub fn configure(&mut self, tier: usize, sessions: usize) {
        self.tier = tier;
        self.sessions = sessions;
    }

    pub fn stall(&mut self, us: u64) {
        // A late tick may also find the encoder busy. Count that poll
        // once, then back off for three distinct stalls in any one second.
        if self.stalls[1] == Some(us) {
            return;
        }
        if self.stalls[0].is_some_and(|first| us.saturating_sub(first) <= 1_000_000) {
            self.resume = us.saturating_add(15_000_000);
        }
        self.stalls = [self.stalls[1], Some(us)];
    }

    pub fn mode(&self, us: u64, streaming: bool, hot: bool) -> StreamMode {
        if !streaming || hot || self.tier == 0 || us < self.resume {
            StreamMode::Economy
        } else if self.tier >= 2 && self.sessions == 1 {
            StreamMode::Detail
        } else {
            StreamMode::Balanced
        }
    }
}

/// Schedule sync frames in media time, including when a driver ignores a GOP
/// setting or the capture rate changes. Only accepted inputs start a timeout.
/// A pending request stays live until an actual keyframe reaches the muxers.
#[derive(Default)]
pub struct Keyframes {
    last: Option<u64>,
    requested: bool,
    retry_at: u64,
}

impl Keyframes {
    pub fn started(&self) -> bool {
        self.last.is_some()
    }

    pub fn request(&mut self) {
        self.requested = true;
    }

    pub fn due(&self, now: u64, streaming: bool) -> bool {
        let interval = if streaming { 2_000_000 } else { 4_000_000 };
        now >= self.retry_at
            && (self.requested
                || self
                    .last
                    .is_none_or(|last| now.saturating_sub(last) + 1000 >= interval))
    }

    pub fn submitted(&mut self, now: u64) {
        self.requested = true;
        self.retry_at = now + 350_000;
    }

    pub fn received(&mut self, us: u64) {
        self.last = Some(us);
        self.requested = false;
        self.retry_at = 0;
    }
}

#[derive(Default)]
pub struct Cadence {
    previous: Option<CaptureTick>,
}

impl Cadence {
    /// Timestamp exactly one sample per due slot even when the source has
    /// not changed. Missed slots keep their elapsed time in the A/V timeline.
    pub fn take(&mut self, tick: CaptureTick, fps: u32) -> Option<FrameTime> {
        let stride = if fps == 60 { 1 } else { 2 };
        let index = tick.index - tick.index % stride;
        let mut missed = 0;
        if let Some(last) = self.previous {
            if index <= last.index {
                return None;
            }
            if last.stride == stride {
                missed = (index - last.index) / stride - 1;
            }
        }
        self.previous = Some(CaptureTick { index, stride });
        let us = index * 1_000_000 / 60;
        Some(FrameTime {
            us,
            duration_us: (index + stride) * 1_000_000 / 60 - us,
            missed,
        })
    }
}

// Keep a single high-resolution synchronization timer on the capture
// thread. Avoid spin waits and process-wide changes to timer resolution.
#[cfg(windows)]
mod timer {
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        System::Threading::*,
    };

    pub struct CaptureTimer(Option<HANDLE>);

    impl Default for CaptureTimer {
        fn default() -> Self {
            Self(unsafe {
                CreateWaitableTimerExW(
                    None,
                    None,
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS.0,
                )
                .ok()
            })
        }
    }

    impl CaptureTimer {
        pub fn sleep(&self, us: u64) {
            if us == 0 {
                return;
            }
            if let Some(timer) = self.0 {
                let due = -(us as i64 * 10);
                unsafe {
                    if SetWaitableTimer(timer, &due, 0, None, None, false).is_ok()
                        && WaitForSingleObject(timer, INFINITE) == WAIT_OBJECT_0
                    {
                        return;
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_micros(us));
        }
    }

    impl Drop for CaptureTimer {
        fn drop(&mut self) {
            if let Some(timer) = self.0 {
                unsafe {
                    let _ = CloseHandle(timer);
                }
            }
        }
    }
}
#[cfg(windows)]
pub use timer::CaptureTimer;

/// One wakeup for all visible editor animations, independent of output profiles.
pub const EDITOR_FPS: u32 = 60;

#[derive(Default)]
pub struct EditorClock(Option<Clock>);

impl EditorClock {
    pub fn take(&mut self, now: Instant, visual: bool, meters: bool) -> Option<u64> {
        if !visual && !meters {
            self.0 = None;
            return None;
        }
        self.0
            .get_or_insert_with(|| Clock::new(now, EDITOR_FPS))
            .take(now)
    }

    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.0.as_ref().map(|clock| clock.wait(now))
    }
}

pub struct Clock {
    period: Duration,
    next: Instant,
}
impl Clock {
    pub fn new(now: Instant, fps: u32) -> Self {
        Self {
            period: Duration::from_secs_f64(1. / fps as f64),
            next: now,
        }
    }
    pub fn wait(&self, now: Instant) -> Duration {
        self.next.saturating_duration_since(now)
    }
    pub fn take(&mut self, now: Instant) -> Option<u64> {
        let late = now.checked_duration_since(self.next)?;
        let skipped = late.as_nanos() / self.period.as_nanos();
        self.next = now + self.period
            - Duration::from_nanos((late.as_nanos() % self.period.as_nanos()) as u64);
        Some(skipped as u64)
    }
}

#[derive(Default, Clone, Copy)]
struct Sample {
    time: Duration,
    ticks: u64,
    frames: u64,
    skipped: u64,
    pointer: Duration,
    changes: u64,
    longest: Duration,
    hitches: u64,
}

#[derive(Default, Clone, Copy)]
struct Work {
    count: u64,
    over_budget: u64,
    longest: Duration,
}

impl Work {
    fn add(&mut self, elapsed: Duration) {
        self.count += 1;
        self.over_budget += u64::from(elapsed > Duration::from_secs(1) / EDITOR_FPS);
        self.longest = self.longest.max(elapsed);
    }

    fn summary(&self) -> String {
        format!(
            "{} calls · {} over budget · {:.1} ms max",
            self.count,
            self.over_budget,
            self.longest.as_secs_f64() * 1000.
        )
    }
}

#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub target: u32,
    pub source: &'static str,
    pub lines: i32,
    pub shared: bool,
    samples: [Sample; 2],
    polls: Work,
    paints: Work,
}
impl Stats {
    pub fn poll_time(&mut self, elapsed: Duration) {
        self.polls.add(elapsed);
    }

    pub fn paint_time(&mut self, elapsed: Duration) {
        self.paints.add(elapsed);
    }

    pub fn add(
        &mut self,
        focused: bool,
        gap: Duration,
        skipped: u64,
        frame: bool,
        cursor: Option<Duration>,
    ) {
        let s = &mut self.samples[usize::from(!focused)];
        s.time += gap;
        s.longest = s.longest.max(gap);
        s.hitches += u64::from(gap >= Duration::from_millis(50));
        s.ticks += 1;
        s.frames += u64::from(frame);
        s.skipped += skipped;
        if let Some(duration) = cursor {
            s.changes += 1;
            s.pointer += duration;
        }
    }
    pub fn rows(&self) -> [String; 2] {
        self.samples.map(|s| {
            let secs = s.time.as_secs_f64();
            if secs < 0.5 {
                return "Move the source for at least one second".into();
            }
            let cursor = if s.changes > 0 {
                format!(
                    "{:.1} ms",
                    s.pointer.as_secs_f64() * 1000. / s.changes as f64
                )
            } else {
                "—".to_owned()
            };
            format!(
                "{:.1} Hz · {:.1} fps · {} missed · {} ms max · {}",
                s.ticks as f64 / secs,
                s.frames as f64 / secs,
                s.skipped,
                s.longest.as_millis(),
                cursor
            )
        })
    }
    pub fn report(&self) -> String {
        if self.target == 0 {
            return String::new();
        }
        let [a, b] = self.rows();
        let input = if self.shared {
            "shared capture"
        } else {
            "preview only"
        };
        let [fg, bg] = self.samples;
        format!(
            " · {input} · {} · {} lines · {} fps target\r\n\
             Polling rate, changed frames, missed deadlines, longest poll gap, mean pointer poll to commit\r\n\
             Focused {a}\r\nBackground {b}\r\n\
             Gaps of 50 ms or more · {} in {:.1} s focused · {} in {:.1} s background\r\n\
             Editor thread · {:.2} ms budget per frame\r\n\
             Preview polls · {}\r\nWindow paints · {}\r\n",
            self.source, self.lines, self.target,
            fg.hitches, fg.time.as_secs_f64(), bg.hitches, bg.time.as_secs_f64(),
            1000. / EDITOR_FPS as f64, self.polls.summary(), self.paints.summary()
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_quality_increases_never_hammer_the_driver_or_require_a_restore() {
        use StreamMode::*;
        let mut hint = QualityHint::new(40, [0, 100, 1]);
        hint.apply(0, Detail, |value| {
            assert_eq!(value, 75);
            false
        });
        hint.apply(15_000_000, Detail, |_| panic!());
        hint.apply(15_010_000, Economy, |_| panic!());
        hint.apply(15_020_000, Balanced, |value| value == 60);
        assert_eq!(hint.applied, 60);
    }

    #[test]
    fn a_refused_load_reduction_retries_and_heat_preempts_the_retry_timer() {
        use StreamMode::*;
        let mut hint = QualityHint::new(40, [0, 100, 1]);
        hint.apply(0, Detail, |value| value == 75);
        hint.apply(10, Balanced, |_| false);
        hint.apply(100_000, Balanced, |_| panic!());
        assert_eq!(hint.applied, 75);
        hint.apply(200_000, Economy, |_| false);
        hint.apply(1_199_999, Economy, |_| panic!());
        assert_eq!(hint.applied, 75);
        hint.apply(1_200_000, Economy, |value| value == 40);
        assert_eq!(hint.applied, 40);
        hint.apply(2_200_000, Economy, |_| panic!());
        hint.apply(2_300_000, Detail, |_| true);
        hint.apply(2_400_000, Economy, |_| false);
        hint.apply(2_500_000, Detail, |_| panic!());
        hint.apply(3_500_000, Detail, |_| panic!());
        assert_eq!(hint.applied, 75);
    }

    #[test]
    fn quality_follows_the_real_encoder_count_and_backs_off_under_load() {
        use StreamMode::*;
        assert_eq!(Detail.quality_hint(50, [0, 100, 1]), 75);
        assert_eq!(Detail.quality_hint(50, [0, 100, 10]), 70);
        assert_eq!(Balanced.quality_hint(70, [0, 100, 1]), 70);
        assert_eq!(Balanced.quality_hint(0, [0, 100, 1]), 60);
        assert_eq!(Economy.quality_hint(40, [0, 100, 1]), 40);
        assert_eq!(Detail.quality_hint(30, [0, 100, 0]), 30);
        assert_eq!(Detail.quality_hint(30, [80, 100, 10]), 30);
        let mut tune = StreamTuning::default();
        tune.configure(0, 1);
        assert_eq!(tune.mode(0, true, false), Economy);
        tune.configure(1, 1);
        assert_eq!(tune.mode(0, true, false), Balanced);
        tune.configure(2, 2);
        assert_eq!(tune.mode(0, true, false), Balanced);
        tune.configure(2, 1);
        assert_eq!(tune.mode(0, true, false), Detail);
        assert_eq!(tune.mode(0, true, true), Economy);
        assert_eq!(tune.mode(0, false, false), Economy);
        tune.stall(250_000);
        tune.stall(1_500_000);
        tune.stall(1_750_000);
        assert_eq!(tune.mode(1_750_000, true, false), Detail);
        tune.stall(2_000_000);
        assert_eq!(tune.mode(2_000_000, true, false), Economy);
        assert_eq!(tune.mode(16_999_999, true, false), Economy);
        assert_eq!(tune.mode(17_000_000, true, false), Detail);
    }

    #[test]
    fn late_and_busy_on_one_tick_only_count_once_across_a_second_boundary() {
        let mut tune = StreamTuning::default();
        tune.configure(2, 1);
        for us in [0, 900_000, 900_000, 1_100_000, 1_100_000] {
            tune.stall(us);
            assert_eq!(tune.mode(us, true, false), StreamMode::Detail);
        }
        tune.stall(1_200_000);
        assert_eq!(tune.mode(1_200_000, true, false), StreamMode::Economy);
        tune.stall(1_350_000);
        assert_eq!(tune.mode(16_200_000, true, false), StreamMode::Economy);
        assert_eq!(tune.mode(16_350_000, true, false), StreamMode::Detail);
    }

    #[test]
    fn sync_requests_survive_skips_and_coalesce_until_the_driver_responds() {
        let mut keys = Keyframes::default();
        assert!(keys.due(0, true));
        keys.submitted(0);
        assert!(!keys.started());
        assert!(!keys.due(16_666, true));
        keys.received(0);
        assert!(keys.started());
        assert!(!keys.due(1_983_333, true));
        assert!(keys.due(2_000_000, true));
        assert!(!keys.due(2_000_000, false));
        assert!(keys.due(4_000_000, false));

        // A new connection can join immediately, even just after a key.
        keys.received(4_000_000);
        keys.request();
        assert!(keys.due(4_016_666, true));
        assert!(keys.due(4_033_333, true)); // Previous input was busy.
        keys.submitted(4_033_333);
        for i in 1..21 {
            keys.request();
            assert!(!keys.due(4_033_333 + i * 1_000_000 / 60, true));
        }
        assert!(keys.due(4_383_333, true));
        keys.submitted(4_383_333);
        keys.received(4_383_333);
        assert!(!keys.due(4_733_333, true));
        assert!(keys.due(6_383_333, true));
    }

    #[test]
    fn preview_report_separates_long_gaps_from_slow_draws() {
        let mut stats = Stats {
            target: EDITOR_FPS,
            ..Default::default()
        };
        for ms in [49, 50, 91] {
            stats.add(true, Duration::from_millis(ms), 0, true, None);
            stats.poll_time(Duration::from_micros(300));
        }
        stats.add(false, Duration::from_millis(38), 1, false, None);
        stats.paint_time(Duration::from_millis(17));
        stats.paint_time(Duration::from_millis(16));
        let report = stats.report();
        assert!(report.contains("2 in 0.2 s focused · 0 in 0.0 s background"));
        assert!(report.contains("Preview polls · 3 calls · 0 over budget · 0.3 ms max"));
        assert!(report.contains("Window paints · 2 calls · 1 over budget · 17.0 ms max"));
    }

    #[test]
    fn simultaneous_capture_rates_stay_on_time_over_a_long_session() {
        let mut fast = Cadence::default();
        let mut slow = Cadence::default();
        let mut elapsed = 0;
        let mut fast_end = 0;
        let mut slow_end = 0;
        for i in 0..60 * 60 * 60 {
            // Alternating wake-up jitter exceeded the old 1 ms early cutoff.
            let tick = CaptureTick::at(elapsed + (i % 7) * 1200, 60);
            let frame = fast.take(tick, 60).unwrap();
            assert_eq!(frame.missed, 0);
            assert_eq!(frame.us, fast_end);
            assert!(matches!(frame.duration_us, 16_666 | 16_667));
            fast_end += frame.duration_us;
            assert!(fast.take(tick, 60).is_none());
            if i % 2 == 0 {
                let frame = slow.take(tick, 30).unwrap();
                assert_eq!(frame.missed, 0);
                assert_eq!(frame.us, slow_end);
                assert!(matches!(frame.duration_us, 33_333 | 33_334));
                slow_end += frame.duration_us;
            } else {
                assert!(slow.take(tick, 30).is_none());
            }
            elapsed = tick.next_us();
        }
        assert_eq!(elapsed, 3_600_000_000);
        assert_eq!(elapsed, fast_end);
        assert_eq!(elapsed, slow_end);
    }

    #[test]
    fn capture_counts_late_slots_and_changes_rates_without_catching_up() {
        let mut cadence = Cadence::default();
        let mut take = |us, fps| cadence.take(CaptureTick::at(us, fps), fps);
        assert_eq!(take(0, 60).unwrap().us, 0);
        assert!(take(16_666, 60).is_none());
        assert_eq!(take(16_667, 60).unwrap().us, 16_666);
        let after_stall = take(100_001, 60).unwrap();
        assert_eq!((after_stall.us, after_stall.missed), (100_000, 4));
        assert_eq!(CaptureTick::at(100_001, 60).next_us(), 116_667);
        assert!(take(116_667, 30).is_none());
        assert_eq!(take(133_334, 30).unwrap().missed, 0);
        assert_eq!(CaptureTick::at(133_334, 30).next_us(), 166_667);
        assert_eq!(take(166_667, 60).unwrap().missed, 0);
        assert_eq!(take(183_334, 60).unwrap().us, 183_333);
        // A newly enabled encoder joins the current session, not a backlog.
        let joined = Cadence::default()
            .take(CaptureTick::at(900_000, 60), 60)
            .unwrap();
        assert_eq!((joined.us, joined.missed), (900_000, 0));
    }

    #[test]
    fn preview_and_meters_share_sixty_deadlines_and_sleep_when_idle() {
        let start = Instant::now();
        let mut clock = EditorClock::default();
        assert_eq!(clock.wait(start), None);
        for (second, preview, meters) in [(0, true, false), (1, true, true), (2, false, true)] {
            let mut ticks = 0;
            for ms in 0..1000 {
                let now = start + Duration::from_millis(second * 1000 + ms);
                if let Some(missed) = clock.take(now, preview, meters) {
                    ticks += 1;
                    assert_eq!(missed, 0);
                    assert_eq!(clock.take(now, preview, meters), None);
                }
                assert!(clock.wait(now).unwrap() <= Duration::from_millis(17));
            }
            assert_eq!(ticks, 60);
        }
        let idle = start + Duration::from_secs(3);
        assert_eq!(clock.take(idle, false, false), None);
        assert_eq!(clock.wait(idle), None);
        assert_eq!(
            clock.take(idle + Duration::from_secs(60), true, true),
            Some(0)
        );
    }

    #[test]
    fn deadlines_keep_phase_under_jitter_and_skip_stalls() {
        for fps in [15, 30, 60] {
            let start = Instant::now();
            let mut clock = Clock::new(start, fps);
            let mut now = start;
            for i in 0..fps * 10 {
                now += clock.wait(now) + Duration::from_micros((i % 5 * 600) as u64);
                assert_eq!(clock.take(now), Some(0));
                assert_eq!(clock.take(now), None);
            }
            assert!(
                (now + clock.wait(now))
                    .duration_since(start)
                    .abs_diff(Duration::from_secs(10))
                    < Duration::from_micros(1)
            );
            now += clock.wait(now) + Duration::from_millis(205);
            assert_eq!(clock.take(now), Some(fps as u64 / 5));
            assert!(clock.wait(now) > Duration::ZERO);
        }
    }
    #[test]
    fn focus_transitions_preserve_phase_and_isolate_stalls_in_the_report() {
        for fps in [15, 30, 60] {
            let start = Instant::now();
            let mut now = start;
            let mut clock = Clock::new(start, fps);
            assert_eq!(clock.take(start), Some(0));
            let period = clock.wait(start);
            let mut stats = Stats {
                target: fps,
                source: "synthetic",
                lines: 720,
                ..Stats::default()
            };
            // Same scheduler throughout. Two full seconds per focus state.
            for focused in [true, false, true, false] {
                for index in 0..fps {
                    let before = now;
                    now += clock.wait(now);
                    let missed = clock.take(now).unwrap();
                    stats.add(
                        focused,
                        now - before,
                        missed,
                        focused || index % 3 == 0,
                        Some(Duration::from_micros(if focused { 250 } else { 750 })),
                    );
                }
            }
            assert_eq!(now - start, period * (4 * fps));
            let [fg, bg] = stats.rows();
            assert!(fg.starts_with(&format!("{fps}.0 Hz · {fps}.0 fps · 0 missed")));
            assert!(bg.starts_with(&format!("{fps}.0 Hz · {}.0 fps · 0 missed", fps / 3)));
            assert_eq!(
                stats.samples[0].pointer,
                Duration::from_micros(500 * fps as u64)
            );
            assert_eq!(
                stats.samples[1].pointer,
                Duration::from_micros(1500 * fps as u64)
            );
            let gap = period * 5;
            now += gap;
            let missed = clock.take(now).unwrap();
            assert_eq!(missed, 4);
            stats.add(false, gap, missed, false, None);
            assert_eq!(clock.take(now), None);
            assert_eq!(clock.wait(now), period);
            let report = stats.report();
            assert!(report.contains(&format!("Focused {fg}")));
            assert!(report.lines().any(|line| line.starts_with("Background ")
                && line.contains(&format!("4 missed · {} ms max", gap.as_millis()))));
            assert!(Stats::default().report().is_empty());
        }
    }

    #[test]
    fn static_video_and_pointer_only_ticks_are_separate_from_missed_deadlines() {
        let mut stats = Stats::default();
        for _ in 0..30 {
            stats.add(true, Duration::from_secs_f64(1. / 30.), 0, true, None);
            stats.add(
                false,
                Duration::from_secs_f64(1. / 30.),
                0,
                false,
                Some(Duration::from_micros(500)),
            );
        }
        let [a, b] = stats.rows();
        assert!(a.contains("30.0 Hz · 30.0 fps · 0 missed"));
        assert!(b.contains("30.0 Hz · 0.0 fps · 0 missed") && b.ends_with("0.5 ms"));
    }
}
