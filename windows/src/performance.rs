//! Foreground-only sampling. No paths, scene text, server URLs, keys or
//! other user-provided strings are included in a performance export.
use crate::{outputs::SLOTS, rtmp::PublishError};
use std::fmt::Write;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Destination {
    pub active: bool,
    pub connected: bool,
    pub delay_left: u64,
    pub service: &'static str,
    pub failure: Option<PublishError>,
    pub retry: Option<(usize, PublishError)>,
    pub kbps: u64,
    pub dropped: u64,
    pub audio_dropped: u64,
}

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Encoder {
    pub codec: &'static str,
    pub width: u32,
    pub height: u32,
    pub target: u32,
    pub fps: f64,
    pub frames: u64,
    pub keyframes: u64,
    pub average_kbps: u64,
    pub target_kbps: u64,
    pub upload_kbps: Option<u64>,
    pub requested_kbps: u64,
    pub repeated: u64,
    pub late: u64,
    pub limited: u64,
    pub busy: u64,
    pub invalid: u64,
}
impl Encoder {
    pub fn measure(
        group: &crate::outputs::Group,
        stats: &crate::media::Counters,
        elapsed: std::time::Duration,
    ) -> Self {
        use std::sync::atomic::Ordering::Relaxed;
        let frames = stats.frames.load(Relaxed);
        let target_kbps = u64::from(group.quality.bitrate) / 1000;
        let budget = |bps: u64| if bps == 0 { target_kbps } else { bps / 1000 };
        Self {
            codec: group.codec.label(),
            width: group.quality.width,
            height: group.quality.height,
            target: group.quality.fps,
            fps: if elapsed.is_zero() {
                0.
            } else {
                frames as f64 / elapsed.as_secs_f64()
            },
            frames,
            keyframes: stats.keyframes.load(Relaxed),
            average_kbps: kbps(stats.sent.load(Relaxed), elapsed.as_millis() as u64),
            target_kbps,
            upload_kbps: (!group.slots.is_empty())
                .then(|| budget(stats.upload_budget.load(Relaxed))),
            requested_kbps: budget(stats.requested_bps.load(Relaxed)),
            repeated: stats.repeated.load(Relaxed),
            late: stats.encoder_late.load(Relaxed),
            limited: stats.encoder_limited.load(Relaxed),
            busy: stats.encoder_busy.load(Relaxed),
            invalid: stats.encoder_invalid.load(Relaxed),
        }
    }
}

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Performance {
    pub codecs: String,
    pub encoders: Vec<Encoder>,
    pub recording: bool,
    pub cpu: Option<f64>,
    pub memory_mb: Option<u64>,
    pub encoder: String,
    pub formats: usize,
    pub seconds: u64,
    pub rate: u64,
    pub average: u64,
    pub dropped: u64,
    pub disk_drops: u64,
    pub audio_dropped: u64,
    pub file_audio_drops: u64,
    pub replay_audio_drops: u64,
    pub rate_refusals: u64,
    pub heat: Option<i32>,
    pub hot: bool,
    pub buffered: u64,
    pub targets: [Destination; SLOTS],
}

pub fn kbps(bytes: u64, millis: u64) -> u64 {
    bytes
        .saturating_mul(8)
        .checked_div(millis)
        .unwrap_or_default()
}

#[cfg(any(test, windows))]
fn percent(ticks: u64, millis: u64, cores: u32) -> Option<f64> {
    // FILETIME units are 100 ns. Normalize against all logical CPUs.
    if cores == 0 || millis == 0 {
        return None;
    }
    Some((ticks as f64 / (100. * millis as f64 * cores as f64)).clamp(0., 100.))
}

impl Performance {
    pub fn guidance(&self) -> &'static str {
        if self.hot {
            "Heat protection · 30 fps cap, lower bitrate and filters paused"
        } else if self
            .encoders
            .iter()
            .any(|e| e.upload_kbps.is_some_and(|rate| rate < e.target_kbps))
        {
            "Upload slowed · Check the connection or lower the stream bitrate."
        } else if self.encoders.iter().any(|e| {
            let stalls = e.late + e.busy;
            stalls >= 3 && stalls * 100 >= e.frames
        }) {
            "Encoder falling behind · Try fewer video formats or turn off preview."
        } else if self
            .encoders
            .iter()
            .any(|e| e.requested_kbps < e.target_kbps)
        {
            "Bitrate capped after an encoder burst · See the report for each output."
        } else {
            "Video rates count each encode once. Upload rates include audio."
        }
    }

    pub fn cpu_label(&self) -> String {
        self.cpu.map_or_else(|| "—".into(), |v| format!("{v:.1}%"))
    }
    pub fn memory_label(&self) -> String {
        self.memory_mb
            .map_or_else(|| "—".into(), |v| format!("{v} MB"))
    }
    pub fn heat_label(&self) -> String {
        self.heat
            .map_or_else(|| "Unavailable".into(), |v| format!("{v} °C"))
    }
    pub fn encoder_label(&self) -> String {
        if self.encoder.is_empty() {
            "No capture yet".to_owned()
        } else {
            format!(
                "{} · hardware {} · {} format{}",
                self.encoder,
                self.codecs,
                self.formats,
                if self.formats == 1 { "" } else { "s" }
            )
        }
    }
    /// Session counters remain available after stop. The editor supplies
    /// their time context and samples the process separately.
    pub fn report(&self) -> String {
        let mut text = format!(
            "Duration {} s\r\n\
        Encoder {}\r\nDropped frames {} at encoder, {} to disk\r\n\
        Encoded video {} kbps combined, {} kbps session average\r\n\
        Runtime bitrate changes refused by the driver {}\r\n\
        Hottest reported thermal zone {}{}\r\nReplay buffered {} s\r\n",
            self.seconds,
            self.encoder_label(),
            self.dropped,
            self.disk_drops,
            self.rate,
            self.average,
            self.rate_refusals,
            self.heat_label(),
            if self.hot {
                " · heat protection active"
            } else {
                ""
            },
            self.buffered
        );
        let _ = write!(
            text,
            "Audio losses · {} AAC frames before routing · {} recording packets · {} replay packets\r\n",
            self.audio_dropped, self.file_audio_drops, self.replay_audio_drops
        );
        let _ = write!(
            text,
            "Full recording {}\r\n",
            if self.recording { "on" } else { "off" }
        );
        for (i, e) in self.encoders.iter().enumerate() {
            let _ = write!(
                text,
                "Encoder {} · {} {}×{} · {:.2} fps average / {} target · {} frames · {} repeated inputs · {} keyframes\r\n\
                Video bitrate · {} kbps average · {} kbps target · {} kbps requested from driver\r\n\
                Skipped frames · {} late · {} bitrate limit · {} hardware busy · {} invalid packets\r\n",
                i + 1, e.codec, e.width, e.height, e.fps, e.target, e.frames, e.repeated,
                e.keyframes, e.average_kbps, e.target_kbps, e.requested_kbps,
                e.late, e.limited, e.busy, e.invalid
            );
            if let Some(rate) = e.upload_kbps {
                let _ = write!(
                    text,
                    "Video upload budget · {rate} kbps before heat and burst limits\r\n"
                );
            }
        }
        for (i, d) in self.targets.iter().enumerate().filter(|(_, t)| t.active) {
            let _ = write!(
                text,
                "Output {} · {} · {} kbps sent · {} dropped frames · {} dropped audio packets\r\n",
                i + 1,
                d.label(),
                d.kbps,
                d.dropped,
                d.audio_dropped
            );
            if let Some(error) = d.failure {
                let _ = write!(
                    text,
                    "{} · {} · {}\r\n",
                    d.service,
                    error.hint(),
                    error.kind()
                );
            }
        }
        text
    }
}

impl crate::editor::Editor {
    pub fn performance_report(&self) -> String {
        use crate::editor::Preview;
        let p = &self.performance;
        let state = self.live.as_ref().map_or("off", |live| live.label());
        let preview = match self.preview {
            Preview::Visible => "visible",
            Preview::Paused => "paused",
            Preview::Starting => "starting",
            Preview::Failed => "unavailable",
        };
        let mut text =
            format!(
            "Capture Studio {} · Windows\r\nCapture now · {state} · Preview now · {preview}\r\n\
             CPU {} of PC · Memory {} working set\r\n",
            env!("CARGO_PKG_VERSION"), p.cpu_label(), p.memory_label()
        );
        if self.preview_stats.target != 0 {
            if self.preview != Preview::Visible || self.preview_stats.shared != self.live.is_some()
            {
                text.push_str("\r\nLast preview");
            } else {
                text.push_str("\r\nCurrent preview");
            }
            text.push_str(&self.preview_stats.report());
        }
        if self.live.is_some() {
            text.push_str("\r\nCurrent capture\r\n");
        } else if !p.encoder.is_empty() || p.targets.iter().any(|d| d.active) {
            text.push_str("\r\nLast capture · ended · output states are historical\r\n");
        } else {
            return text;
        }
        text.push_str(&p.report());
        text
    }
}

impl Destination {
    pub fn label(self) -> &'static str {
        if let Some(error) = self.failure {
            error.label()
        } else if self.connected {
            "Connected"
        } else if self.delay_left > 0 {
            "Buffering delay"
        } else if self.retry.is_some() {
            "Reconnecting"
        } else {
            "Offline"
        }
    }
}

#[cfg(windows)]
pub struct Monitor {
    at: std::time::Instant,
    cpu: Option<u64>,
    cores: u32,
}
#[cfg(windows)]
impl Default for Monitor {
    fn default() -> Self {
        use windows::Win32::System::Threading::*;
        Self {
            at: std::time::Instant::now(),
            cpu: Self::ticks(),
            cores: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) },
        }
    }
}
#[cfg(windows)]
impl Monitor {
    fn ticks() -> Option<u64> {
        use windows::Win32::{Foundation::FILETIME, System::Threading::*};
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut start,
                &mut end,
                &mut kernel,
                &mut user,
            )
            .ok()?;
        }
        let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
        Some(ticks(kernel) + ticks(user))
    }

    pub fn sample(&mut self, state: &mut Performance) {
        use windows::Win32::System::{ProcessStatus::*, Threading::*};
        let delta = self.at.elapsed().as_millis() as u64;
        if delta >= 250 {
            let current = Self::ticks();
            state.cpu = current
                .zip(self.cpu)
                .and_then(|(now, before)| percent(now.saturating_sub(before), delta, self.cores));
            self.cpu = current;
            self.at = std::time::Instant::now();
        }
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mut mem = PROCESS_MEMORY_COUNTERS {
            cb: size,
            ..Default::default()
        };
        state.memory_mb = unsafe {
            GetProcessMemoryInfo(GetCurrentProcess(), &mut mem, size)
                .ok()
                .map(|_| mem.WorkingSetSize as u64 / 1_048_576)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::{Editor, Preview},
        live::{Live, Mode},
        studio::Studio,
    };

    #[test]
    fn export_keeps_old_connections_out_of_the_idle_snapshot() {
        let mut ui = Editor::new(Studio::default());
        ui.preview = Preview::Visible;
        ui.preview_stats.target = 60;
        ui.preview_stats.source = "Scene";
        ui.preview_stats.lines = 1440;
        let idle = ui.performance_report();
        assert!(idle.contains("Capture now · off · Preview now · visible"));
        assert!(idle.contains("Current preview · preview only"));
        assert!(!idle.contains("Encoder") && !idle.contains("Last capture"));
        ui.performance.encoder = "hardware".into();
        ui.performance.targets[0] = Destination {
            active: true,
            connected: true,
            ..Default::default()
        };
        ui.performance.buffered = 60;
        ui.performance.recording = true;
        let report = ui.performance_report();
        let (current, past) = report.split_once("Last capture · ended").unwrap();
        assert_eq!(current.trim(), idle.trim());
        assert!(past.contains("Output 1 · Connected"));
        assert!(past.contains("Replay buffered 60 s"));
        ui.preview = Preview::Paused;
        assert!(ui
            .performance_report()
            .contains("Last preview · preview only"));
    }

    #[test]
    fn replay_and_shared_preview_have_distinct_report_labels() {
        let mut ui = Editor::new(Studio::default());
        let mut live = Live::new(Mode::Buffer, &ui.doc);
        live.started = true;
        ui.live = Some(live);
        ui.preview = Preview::Visible;
        ui.preview_stats.target = 60;
        ui.preview_stats.shared = true;
        let report = ui.performance_report();
        assert!(report.contains("Capture now · Replay buffer"));
        assert!(report.contains("Current preview · shared capture"));
        assert!(report.contains("Current capture"));
        assert!(!report.contains("Last capture"));
    }

    #[test]
    fn rates_and_missing_measurements_are_honest() {
        assert_eq!(kbps(750_000, 1000), 6000);
        assert_eq!(kbps(750_000, 2000), 3000);
        assert_eq!(kbps(1, 0), 0);
        assert_eq!(percent(10_000_000, 1000, 4), Some(25.0));
        assert_eq!(percent(10_000_000, 0, 4), None);
        let mut stats = Performance::default();
        assert!(stats.report().contains("thermal zone Unavailable"));
        stats.audio_dropped = 7;
        stats.file_audio_drops = 3;
        stats.replay_audio_drops = 2;
        stats.targets[1] = Destination {
            active: true,
            connected: true,
            kbps: 750,
            dropped: 3,
            audio_dropped: 5,
            ..Default::default()
        };
        let text = stats.report();
        assert!(text.contains("Output 2 · Connected · 750 kbps sent · 3 dropped"));
        assert!(text.contains("3 dropped frames · 5 dropped audio packets"));
        assert!(
            text.contains("7 AAC frames before routing · 3 recording packets · 2 replay packets")
        );
        assert!(!text.contains("Output 1"));
    }
}
