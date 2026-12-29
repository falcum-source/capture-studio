//! Explicit local actions can never publish, even with saved stream keys.
use crate::{
    outputs::{Group, Outputs, SLOTS},
    performance::Performance,
    rtmp::PublishError,
    studio::{Studio, SECONDS, SITES},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraLayout {
    Horizontal,
    Vertical,
}

impl CameraLayout {
    pub fn quality(self) -> crate::studio::Quality {
        let (width, height) = match self {
            Self::Horizontal => (1280, 720),
            Self::Vertical => (720, 1280),
        };
        crate::studio::Quality {
            width,
            height,
            fps: 30,
            bitrate: 0,
            audio: 0,
        }
    }

    pub fn check(self, doc: &Studio) -> Result<(), &'static str> {
        if self == Self::Vertical && !doc.vertical {
            return Err("Enable Wide + 9:16 in Settings → Preview first.");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Record,
    Buffer,
    Stream,
    Camera(CameraLayout),
}
impl Mode {
    pub fn plan(self, source: &Studio) -> Result<Studio, &'static str> {
        if let Self::Camera(layout) = self {
            layout.check(source)?;
            return Ok(Self::camera_only(source));
        }
        Self::outputs(source, self == Self::Stream, self == Self::Record)
    }

    fn camera_only(source: &Studio) -> Studio {
        let mut doc = source.clone();
        doc.full = false;
        doc.replay = 0;
        doc.outputs.detach_streams(false);
        doc
    }

    // Studio::groups also supplies hypothetical recording formats for PC
    // check. A raw camera has no encoders, even with saved recording profiles.
    pub fn encoded_groups(doc: &Studio) -> Vec<Group> {
        if doc.full || doc.replay != 0 || doc.outputs.active().next().is_some() {
            doc.groups()
        } else {
            Vec::new()
        }
    }
    pub fn outputs(source: &Studio, stream: bool, record: bool) -> Result<Studio, &'static str> {
        let mut doc = source.clone();
        doc.full = record;
        if stream {
            if doc.outputs.active().next().is_none() {
                return Err("Set up a stream output first.");
            }
        } else {
            if !record && SECONDS[doc.replay] == 0 {
                return Err("Choose a replay length first.");
            }
            doc.outputs.detach_streams(record);
        }
        if doc.tier == 0 && doc.groups().len() > 1 {
            return Err("Potato mode needs matching output formats. Use PC check to review them.");
        }
        Ok(doc)
    }
}
#[derive(Clone, Debug)]
pub struct Live {
    pub mode: Mode,
    pub camera: Option<CameraLayout>,
    pub started: bool,
    pub stopping: bool,
    pub seconds: u64,
    pub kbps: u64,
    pub buffered: u64,
    pub saving: bool,
    pub hot: bool,
    pub outputs: usize,
    pub connected: usize,
    pub delay_left: u64,
    pub failed: usize,
    pub services: [&'static str; SLOTS],
    failure: Option<(usize, PublishError)>,
    retry: Option<(usize, usize, PublishError)>,
    pub disk_failed: bool,
    pub other_disk_failures: usize,
    pub replay_failed: bool,
    pub audio_failed: bool,
    pub full: bool,
    pub buffer_only_start: bool,
    pub changing: bool,
    pub groups: Vec<Group>,
    pub tier: usize,
    pub overlays: crate::audience::OverlayRouting,
    pub replay: usize,
    // These are the connected endpoints and open file formats. Never
    // reconstruct them from settings edited since this capture started.
    current: Outputs,
}
impl Live {
    pub fn new(mode: Mode, plan: &Studio) -> Self {
        let groups = Mode::encoded_groups(plan);
        Self {
            mode,
            camera: match mode {
                Mode::Camera(layout) => Some(layout),
                _ => None,
            },
            started: false,
            stopping: false,
            seconds: 0,
            kbps: 0,
            buffered: 0,
            saving: false,
            hot: false,
            outputs: plan.outputs.active().count(),
            connected: 0,
            delay_left: 0,
            failed: 0,
            services: plan.outputs.streams.each_ref().map(|d| SITES[d.site]),
            failure: None,
            retry: None,
            disk_failed: false,
            other_disk_failures: 0,
            replay_failed: false,
            audio_failed: false,
            full: mode == Mode::Record || (mode == Mode::Stream && plan.full),
            buffer_only_start: mode == Mode::Buffer,
            changing: false,
            overlays: crate::audience::OverlayRouting::new(plan, &groups),
            groups,
            tier: plan.tier,
            replay: plan.replay,
            current: plan.outputs.clone(),
        }
    }
    pub fn active(&self, mode: Mode) -> bool {
        match mode {
            Mode::Record => self.full,
            Mode::Stream => self.mode == Mode::Stream,
            Mode::Buffer => self.buffer_only_start,
            Mode::Camera(layout) => self.camera == Some(layout),
        }
    }

    /// Keep a separately started replay buffer alive after the last output.
    /// A replay enabled in settings alone ends along with its parent capture.
    pub fn change(
        &self,
        source: &Studio,
        mode: Mode,
        enabled: bool,
    ) -> Result<Studio, &'static str> {
        if self.stopping
            || self.changing
            || !self.started
            || mode == Mode::Buffer
            || self.active(mode) == enabled
        {
            return Err("Wait for the current capture change to finish.");
        }
        if let Mode::Camera(layout) = mode {
            if enabled {
                layout.check(source)?;
                if self.camera.is_some() {
                    return Err("Stop the virtual camera before changing its layout.");
                }
            } else if self.groups.is_empty() {
                return Err("Stop capture to finish the last output.");
            }
            // Only the camera changes. Keep every live destination, file,
            // audio subscription and replay setting exactly as it is.
            let mut next = source.clone();
            next.outputs.clone_from(&self.current);
            next.tier = self.tier;
            next.full = self.full;
            next.replay = self.replay;
            return Ok(next);
        }
        let stream = if mode == Mode::Stream {
            enabled
        } else {
            self.active(Mode::Stream)
        };
        let record = if mode == Mode::Record {
            enabled
        } else {
            self.full
        };
        if !stream && !record && !self.buffer_only_start {
            if self.camera.is_some() {
                return Ok(Mode::camera_only(source));
            }
            return Err("Stop capture to finish the last output.");
        }
        let replay = if self.groups.is_empty() {
            source.replay
        } else {
            self.replay
        };
        self.plan(source, stream, record, replay)
    }

    fn plan(
        &self,
        source: &Studio,
        stream: bool,
        record: bool,
        replay: usize,
    ) -> Result<Studio, &'static str> {
        let mut next = source.clone();
        next.tier = self.tier;
        next.replay = replay;
        if self.full || self.replay != 0 {
            next.outputs.pin_local(&self.current, self.full && record);
        }
        if self.active(Mode::Stream) {
            next.outputs.streams.clone_from(&self.current.streams);
        }
        Mode::outputs(&next, stream, record)
    }

    /// Reconfigure subscriptions without reconnecting publishers or reopening
    /// files. A separate replay-only session always needs its last consumer.
    pub fn settings(&self, source: &Studio) -> Result<Studio, &'static str> {
        if matches!(self.mode, Mode::Camera(_)) {
            return Ok(Mode::camera_only(source));
        }
        let replay = if self.mode == Mode::Buffer && source.replay == 0 {
            self.replay
        } else {
            source.replay
        };
        let mut next = self.plan(source, self.active(Mode::Stream), self.full, replay)?;
        next.outputs.record_track = source.outputs.record_track;
        for (active, saved) in next.outputs.streams.iter_mut().zip(&source.outputs.streams) {
            if active.enabled()
                && active.site == saved.site
                && active.key_id == saved.key_id
                && active.server == saved.server
                && active.vod_track().is_some() == saved.vod_track().is_some()
            {
                active.track = saved.track;
                active.vod = saved.vod;
            }
        }
        Ok(next)
    }

    pub fn subscriptions_changed(&self, plan: &Studio) -> bool {
        self.replay != plan.replay
            || self.current.record_track != plan.outputs.record_track
            || self
                .current
                .streams
                .iter()
                .zip(&plan.outputs.streams)
                .any(|(a, b)| (a.track, a.vod) != (b.track, b.vod))
    }

    pub fn reconfigure(&mut self, plan: &Studio) {
        self.groups = Mode::encoded_groups(plan);
        self.overlays = crate::audience::OverlayRouting::new(plan, &self.groups);
        self.buffer_only_start &= plan.replay != 0;
        self.current.clone_from(&plan.outputs);
        self.replay = plan.replay;
        self.full = plan.full;
        self.outputs = plan.outputs.active().count();
        self.services = plan.outputs.streams.each_ref().map(|d| SITES[d.site]);
        self.mode = if self.outputs > 0 {
            Mode::Stream
        } else if self.full {
            Mode::Record
        } else if let Some(layout) = self.camera.filter(|_| self.groups.is_empty()) {
            Mode::Camera(layout)
        } else {
            Mode::Buffer
        };
        self.changing = false;
    }
    pub fn update_outputs(&mut self, report: &Performance) {
        self.connected = 0;
        self.delay_left = 0;
        self.failed = 0;
        self.failure = None;
        self.retry = None;
        self.kbps = if self.outputs == 0 { report.rate } else { 0 };
        for (i, d) in report.targets.iter().enumerate().filter(|(_, d)| d.active) {
            if let Some(error) = d.failure {
                self.failed += 1;
                self.failure.get_or_insert((i, error));
            } else if d.connected {
                self.connected += 1;
                self.kbps += d.kbps;
            } else if d.delay_left > 0 {
                self.delay_left = self.delay_left.max(d.delay_left);
            } else if let Some((attempt, error)) = d.retry {
                self.retry.get_or_insert((i, attempt, error));
            }
        }
    }

    pub fn retry_detail(&self) -> Option<String> {
        let (slot, attempt, error) = self.retry?;
        Some(format!(
            "{} · Output {} · {} · Retry {attempt} of 4",
            self.services[slot],
            slot + 1,
            error.label()
        ))
    }

    pub fn failure_detail(&self) -> Option<String> {
        let (slot, error) = self.failure?;
        Some(format!(
            "{} · Output {} · {} · {}",
            self.services[slot],
            slot + 1,
            error.label(),
            error.hint()
        ))
    }

    pub fn label(&self) -> &'static str {
        if self.stopping {
            "Finishing"
        } else if !self.started {
            "Starting"
        } else {
            match self.mode {
                Mode::Record => "Recording",
                Mode::Buffer => "Replay buffer",
                Mode::Camera(_) => "Virtual camera",
                Mode::Stream if self.failed == self.outputs => "Stream stopped",
                Mode::Stream if self.connected == 0 && self.delay_left > 0 => "Buffering delay",
                Mode::Stream if self.connected == 0 => "Connecting",
                Mode::Stream => "Live",
            }
        }
    }
    pub fn file_count(&self) -> usize {
        if self.full {
            self.groups.iter().filter(|g| g.recording.is_some()).count()
        } else {
            0
        }
    }
    pub fn warning(&self) -> Option<&'static str> {
        if self.other_disk_failures > 0 || (self.disk_failed && self.file_count() > 1) {
            Some("Recording error. Check the recording folder and free space.")
        } else if self.disk_failed {
            Some("Local capture stopped. Check the recording folder.")
        } else if self.outputs > 0 && self.failed == self.outputs {
            Some(if self.full {
                "All streams stopped. Recording locally."
            } else if self.buffered > 0 && !self.replay_failed {
                "All streams stopped. Replay is still running."
            } else {
                "All streams stopped."
            })
        } else if self.failed > 0 {
            Some("Some streams stopped. See Performance for details.")
        } else if self.audio_failed {
            Some("Audio encoder unavailable. Capturing silent video.")
        } else if self.replay_failed {
            Some(if self.full {
                "Replay unavailable. Full recording continues."
            } else {
                "Replay unavailable."
            })
        } else {
            None
        }
    }

    // At stop, a transient note (e.g. a successful replay save) must
    // never stand in for the result of finalising the full recording.
    pub fn completion(&self, saved: Option<&str>, note: Option<String>) -> (String, bool) {
        if self.disk_failed || self.other_disk_failures > 0 {
            if let Some(name) = saved {
                return (
                    format!("Saved {name} · Another recording failed. Check free space."),
                    true,
                );
            }
            return (
                "Local capture failed. Check disk space and try Repair on the MP4.".into(),
                true,
            );
        }
        let detail = self.failure_detail();
        let mut message = if let Some(name) = saved {
            format!("Saved {name}")
        } else if self.full {
            return (
                "No recording saved. Wait for the first video frame before stopping.".into(),
                true,
            );
        } else if detail.is_some() {
            String::new()
        } else {
            note.unwrap_or_else(|| "Capture stopped".into())
        };
        if self.failed > 0 && (self.outputs > 1 || detail.is_none()) {
            if !message.is_empty() {
                message.push_str(" · ");
            }
            message.push_str(&format!(
                "{} of {} streams failed",
                self.failed, self.outputs
            ));
        }
        if let Some(detail) = detail {
            if !message.is_empty() {
                message.push_str(" · ");
            }
            message.push_str(&detail);
        }
        if self.audio_failed {
            message.push_str(" · Audio encoder failed");
        }
        if self.replay_failed {
            message.push_str(" · Replay unavailable");
        }
        (
            message,
            self.failed > 0 || self.audio_failed || self.replay_failed,
        )
    }
    pub fn elapsed(&self) -> String {
        let s = self.seconds;
        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}
#[test]
fn terminal_output_status_survives_other_success_notes() {
    let mut doc = Studio::default();
    doc.full = true;
    doc.tier = 2;
    doc.outputs.example();
    let mut live = Live::new(Mode::Stream, &doc);
    live.started = true;
    assert_eq!(live.label(), "Connecting");
    live.connected = 1;
    live.failed = 1;
    assert_eq!(live.label(), "Live");
    assert!(live.warning().is_some());
    live.connected = 0;
    live.failed = live.outputs;
    assert_eq!(live.label(), "Stream stopped");
    assert!(live.warning().unwrap().contains("Recording locally"));
    let replay = || Some("Saved Replay.mp4".into());
    let (msg, error) = live.completion(Some("Recording.mp4"), replay());
    assert!(error && msg.contains("Recording.mp4") && msg.contains("3 of 3"));
    live.failed = 0;
    let (msg, error) = live.completion(None, replay());
    assert!(error && msg.starts_with("No recording"));
    live.disk_failed = true;
    let (msg, error) = live.completion(None, replay());
    assert!(error && msg.contains("Repair"));
    live.disk_failed = false;
    live.replay_failed = true;
    let (msg, error) = live.completion(Some("Recording.mp4"), replay());
    assert!(error && msg.contains("Recording.mp4") && msg.contains("Replay unavailable"));
    live.replay_failed = false;
    assert_eq!(
        live.completion(Some("Recording.mp4"), replay()),
        ("Saved Recording.mp4".into(), false)
    );
}
#[test]
fn local_shortcuts_never_send_to_saved_streams() {
    let mut doc = Studio::default();
    doc.tier = 2;
    doc.outputs.example();
    doc.replay = 1;
    let profile = doc.outputs.local();
    for mode in [Mode::Record, Mode::Buffer] {
        let plan = mode.plan(&doc).unwrap();
        assert_eq!(plan.outputs.active().count(), 0);
        assert_eq!(plan.outputs.local(), profile);
        assert_eq!(plan.full, mode == Mode::Record);
        assert_eq!(plan.groups().len(), 1);
    }
    assert_eq!(Mode::Stream.plan(&doc).unwrap().outputs.active().count(), 3);
    assert!(Mode::Stream.plan(&Studio::default()).is_err());
    assert!(Mode::Buffer.plan(&Studio::default()).is_err());
}
