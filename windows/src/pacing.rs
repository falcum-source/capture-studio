//! Monotonic preview and meter deadlines. Rendering never makes up a backlog. Capture
//! and audio have their own clocks and never depend on this scheduler.
use std::time::{Duration, Instant};

/// One wakeup for all visible editor animations, independent of output profiles.
pub const EDITOR_FPS: u32 = 60;

#[derive(Default)]
pub struct EditorClock(Option<Clock>);

impl EditorClock {
    pub fn take(&mut self, now: Instant, preview: bool, meters: bool) -> Option<u64> {
        if !preview && !meters {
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
}
#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub target: u32,
    pub source: &'static str,
    pub lines: i32,
    samples: [Sample; 2],
}
impl Stats {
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
        format!("\nPreview only · {} · {} lines · {} fps target\nPolling rate, changed frames, missed deadlines, longest poll gap, mean pointer poll to commit\nFocused {a}\nBackground {b}\n",self.source,self.lines,self.target)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
