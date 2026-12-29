//! A switch replaces just the requested sinks. Keep existing readers, the
//! audio clock, replay ring and all matching GPU sessions on the video thread.
use super::*;
use capture_studio::{media::Fanout, outputs::MAX_FILES, rtmp::Delay, studio::SECONDS};

#[derive(Default)]
pub(super) struct Files {
    pub stats: [Arc<Counters>; MAX_FILES],
    pub saved: [OnceLock<String>; MAX_FILES],
}

#[derive(Default)]
pub(crate) struct Network {
    pub board: capture_studio::audience::network::Shared,
    pub stats: [Arc<Counters>; SLOTS],
    pub failures: [OnceLock<PublishError>; SLOTS],
    pub retries: [Mutex<Option<(usize, PublishError)>>; SLOTS],
    pub stop: AtomicBool,
}

/// Each start owns fresh counters and cancellation state. A worker still
/// finishing a previous file or connection can never update its successor.
#[derive(Clone, Default)]
pub(super) struct Active {
    pub camera: Option<CameraLayout>,
    pub files: Option<Arc<Files>>,
    pub replay: Option<Arc<Counters>>,
    pub network: Option<Arc<Network>>,
}

impl Active {
    pub fn next(&self, doc: &Studio) -> Self {
        Self {
            camera: self.camera,
            replay: (doc.replay != 0).then(|| self.replay.clone().unwrap_or_default()),
            files: doc.full.then(|| self.files.clone().unwrap_or_default()),
            network: doc
                .outputs
                .active()
                .next()
                .is_some()
                .then(|| self.network.clone().unwrap_or_default()),
        }
    }
}

/// Do disk space checks, MP4 creation and credential reads before posting
/// a change to the frame loop. Dropping an uncommitted request closes all
/// files without keeping an empty MP4 and zeroes the endpoint keys.
pub(super) struct Prepared {
    targets: [Option<Endpoint>; SLOTS],
    delays: [Option<Delay>; SLOTS],
    movies: Vec<Option<Recorder>>,
    replay: Option<Result<Recorder, String>>,
}
impl Prepared {
    pub fn new(
        dir: &std::path::Path,
        state: &State,
        old: &Active,
        next: &Active,
        doc: &Studio,
    ) -> Result<Self, String> {
        let (targets, delays) = if old.network.is_none() && next.network.is_some() {
            (
                routes(doc, crate::secrets::read)?,
                Delay::prepare(dir, doc)?,
            )
        } else {
            Default::default()
        };
        let seconds = SECONDS[doc.replay];
        if old
            .replay
            .as_ref()
            .is_some_and(|s| u64::from(seconds) > s.replay_seconds.load(Relaxed))
        {
            Recorder::check_replay_space(dir, doc.outputs.local().quality(doc.tier), seconds)
                .map_err(|e| format!("Can’t extend replay. {e}"))?;
        }
        let replay = next
            .replay
            .as_ref()
            .filter(|_| old.replay.is_none())
            .map(|stats| {
                Recorder::open_codec(
                    dir.to_owned(),
                    false,
                    seconds,
                    doc.outputs.local().quality(doc.tier),
                    doc.outputs.local_codec(),
                    stats.clone(),
                    state.notes.clone(),
                )
                .map_err(|e| format!("Can’t buffer replay. {e}"))
            });
        let movies = if let Some(files) = next.files.as_ref().filter(|_| old.files.is_none()) {
            Recorder::movies(dir, doc, &doc.groups(), &files.stats, &state.notes)
                .map_err(|e| format!("Can’t record. {e}"))?
        } else {
            Vec::new()
        };
        Ok(Self {
            targets,
            delays,
            movies,
            replay,
        })
    }
}

pub(super) struct Request {
    pub camera: Option<camera::Spec>,
    pub prepared: Prepared,
    pub doc: Studio,
    pub layers: Option<Layers>,
    pub active: Active,
    pub done: Sender<Result<(), String>>,
}

pub(super) struct Pending {
    pub doc: Studio,
    pub active: Active,
    pub result: Receiver<Result<(), String>>,
}

pub(super) type Banners = (
    Receiver<Option<capture_studio::audience::StreamTiles>>,
    Sender<()>,
);

impl Workers {
    fn audience(
        &mut self,
        doc: &Studio,
        groups: &[Group],
        network: &Arc<Network>,
    ) -> Option<Banners> {
        if !doc.audience.configured() {
            return None;
        }
        let shared = self.state.clone();
        let network = network.clone();
        let (tx, rx) = bounded(1);
        let pending = rx.clone();
        let (request, frames) = bounded(1);
        let settings = doc.audience.clone();
        let routing = capture_studio::audience::OverlayRouting::new(doc, groups);
        if self
            .start("audience", move || {
                crate::watch::produce(shared, settings, routing, tx, pending, frames, network)
            })
            .is_err()
        {
            let _ = self
                .state
                .notes
                .try_send("Couldn’t open chat and alerts.".into());
            return None;
        }
        Some((rx, request))
    }

    fn disk(
        &mut self,
        recorder: Recorder,
        queue: &mut Fanout,
        track: usize,
        stats: Arc<Counters>,
        file: Option<(Arc<Files>, usize)>,
    ) -> Result<(), String> {
        stats.live.store(true, Relaxed);
        stats.request_key.store(true, Relaxed);
        let rx = queue.add_disk(stats.clone(), track);
        let notes = self.state.notes.clone();
        self.start("disk", move || match recorder.run(rx) {
            Ok(Some(name)) => {
                if let Some((files, i)) = file {
                    let _ = files.saved[i].set(name);
                }
            }
            Ok(None) if file.is_none() => {}
            result => {
                stats.failed.store(true, Relaxed);
                let message = if let Some((_, i)) = file {
                    if result.is_err() {
                        format!(
                            "File {} stopped. Check disk space and folder permissions.",
                            i + 1
                        )
                    } else {
                        "No recording saved. Wait for the first keyframe before stopping.".into()
                    }
                } else {
                    stats.replay_failed.store(true, Relaxed);
                    "Replay unavailable. Check disk space and folder permissions.".into()
                };
                let _ = notes.try_send(message);
            }
        })
    }

    /// Stage queues off the active fanouts. No packets or network traffic
    /// until all requested writers exist, even if a thread cannot start.
    pub fn stage(
        &mut self,
        doc: &Studio,
        next: &Active,
        groups: &[Group],
        prepared: Prepared,
    ) -> Result<Vec<Fanout>, String> {
        let mut queues: Vec<_> = groups
            .iter()
            .map(|g| Fanout::new(g.quality.bitrate))
            .collect();
        let Prepared {
            mut targets,
            mut delays,
            movies,
            replay,
        } = prepared;
        if let Some(files) = &next.files {
            for ((group, queue), writer) in groups.iter().zip(&mut queues).zip(movies) {
                if let (Some(i), Some(recorder)) = (group.recording, writer) {
                    self.disk(
                        recorder,
                        queue,
                        doc.outputs.record_track,
                        files.stats[i].clone(),
                        Some((files.clone(), i)),
                    )?;
                }
            }
        }
        if let (Some(recorder), Some(stats)) = (replay, &next.replay) {
            let index = groups
                .iter()
                .position(|g| g.recording == Some(0))
                .ok_or("Missing replay profile.")?;
            let result = recorder.and_then(|recorder| {
                self.disk(
                    recorder,
                    &mut queues[index],
                    doc.outputs.record_track,
                    stats.clone(),
                    None,
                )
            });
            if let Err(message) = result {
                if next.files.is_none() && next.network.is_none()
                    || self.active.files.is_some()
                    || self.active.network.is_some()
                {
                    return Err(message);
                }
                stats.failed.store(true, Relaxed);
                stats.replay_failed.store(true, Relaxed);
                let _ = self.state.notes.try_send(message);
            }
        }
        let mut triggers = Vec::new();
        if self.active.network.is_none() {
            if let Some(network) = &next.network {
                for (g, queue) in groups.iter().zip(&mut queues) {
                    for &slot in &g.slots {
                        let target = targets[slot].take().ok_or("Stream target is missing.")?;
                        let d = &doc.outputs.streams[slot];
                        let delay = delays[slot].take();
                        if d.delay_seconds != 0 && delay.is_none() {
                            return Err(
                                "Missing stream delay buffer. Start streaming again.".into()
                            );
                        }
                        let rx = queue.subscribe(
                            network.stats[slot].clone(),
                            d.track,
                            d.vod_track(),
                            delay.is_some(),
                        );
                        let net = network.clone();
                        let q = g.quality;
                        let (start, ready) = bounded(1);
                        self.start("stream", move || {
                            if ready.recv().is_ok() {
                                stream(target, slot, q, rx, net, delay);
                            }
                        })?;
                        triggers.push(start);
                    }
                }
                if self.state.control.stop.load(Relaxed) {
                    return Err("Capture has stopped.".into());
                }
                self.banners = self.audience(doc, groups, network);
            }
        }
        for start in triggers {
            let _ = start.try_send(());
        }
        Ok(queues)
    }

    pub fn connect(
        &mut self,
        doc: &Studio,
        next: Active,
        videos: &mut [Video],
        queues: Vec<Fanout>,
    ) {
        if next.network.is_none() {
            if let Some(old) = &self.active.network {
                old.stop.store(true, Relaxed);
                self.banners = None;
                if let Ok(mut tiles) = self.state.preview.tiles.lock() {
                    *tiles = None;
                }
                if let Ok(mut cue) = self.state.control.cue.lock() {
                    *cue = None;
                }
            }
        }
        let sessions = videos.len();
        let now = self
            .state
            .clock
            .get()
            .map_or(0, |clock| clock.elapsed().as_micros() as u64);
        for (v, queue) in videos.iter_mut().zip(queues) {
            v.configure(doc.tier, sessions);
            if let Some(files) = self.active.files.as_ref().filter(|_| next.files.is_none()) {
                for stats in &files.stats {
                    v.sinks.remove(stats);
                }
            }
            if let Some(net) = self
                .active
                .network
                .as_ref()
                .filter(|_| next.network.is_none())
            {
                for stats in &net.stats {
                    v.sinks.remove(stats);
                }
            }
            if let Some(old) = self
                .active
                .replay
                .as_ref()
                .filter(|_| next.replay.is_none())
            {
                v.sinks.remove(old);
            }
            v.sinks.attach_at(queue, now);
            let track = doc.outputs.record_track;
            if let Some(replay) = &next.replay {
                replay
                    .replay_seconds
                    .store(SECONDS[doc.replay].into(), Relaxed);
                v.sinks.route_at(replay, track, None, now);
            }
            if let Some(files) = &next.files {
                for stats in &files.stats {
                    v.sinks.route_at(stats, track, None, now);
                }
            }
            if let Some(net) = &next.network {
                for (i, d) in doc.outputs.active() {
                    v.sinks.route_at(&net.stats[i], d.track, d.vod_track(), now);
                }
            }
        }
        let mask = if videos.is_empty() {
            0
        } else {
            doc.audio_track_mask()
        };
        self.state.control.tracks.store(mask, Relaxed);
        self.active = next;
        if let Ok(mut meters) = self.state.meters.lock() {
            *meters = videos
                .iter()
                .map(|video| {
                    let start = meters
                        .iter()
                        .find(|m| Arc::ptr_eq(&m.stats, &video.meter))
                        .map_or_else(Instant::now, |m| m.start);
                    Meter {
                        stats: video.meter.clone(),
                        start,
                    }
                })
                .collect();
        }
    }

    pub fn change(
        &mut self,
        card: &Card,
        groups: &mut Vec<Group>,
        videos: &mut Vec<Video>,
        request: Request,
    ) -> Result<(), String> {
        let next = Mode::encoded_groups(&request.doc);
        let Some(layers) = request.layers else {
            if !Group::same_video_outputs(groups, &next) {
                return Err("The active video outputs changed. Try again.".into());
            }
            let queues = self.stage(&request.doc, &request.active, &next, request.prepared)?;
            self.connect(&request.doc, request.active, videos, queues);
            *groups = next;
            self.threads.retain(|h| !h.is_finished());
            return Ok(());
        };
        // Open only new formats. A driver that has run out of concurrent
        // sessions must leave the existing capture and its workers intact.
        let mut fresh = Vec::new();
        for (g, layer) in next.iter().zip(&layers) {
            if !groups.iter().any(|old| old.same_encoder(g)) {
                let enc = card.start_group(g).map_err(|_| {
                    format!(
                        "Can’t start another {} encoder. Match the active format or use PC check.",
                        g.codec.label()
                    )
                })?;
                let mut video = Video::new(
                    &card.device,
                    enc,
                    g,
                    layer.clone(),
                    self.state.stats.clone(),
                )?;
                if !video.check_frame() {
                    return Err("The GPU couldn’t prepare the additional output.".into());
                }
                fresh.push(video);
            }
        }
        // Keep the existing transform when a recording becomes a stream or
        // vice versa. Refresh only those layers whose audience visibility changes.
        let queues = self.stage(&request.doc, &request.active, &next, request.prepared)?;
        let mut old: Vec<_> = videos.drain(..).map(Some).collect();
        let mut fresh = fresh.into_iter();
        let mut ordered: Vec<_> = next
            .iter()
            .map(|g| {
                groups
                    .iter()
                    .position(|old| old.same_encoder(g))
                    .and_then(|i| old[i].take())
                    .unwrap_or_else(|| fresh.next().expect("preflight opened each new format"))
            })
            .collect();
        self.connect(&request.doc, request.active.clone(), &mut ordered, queues);
        for ((g, video), layer) in next.iter().zip(&mut ordered).zip(&layers) {
            if groups
                .iter()
                .any(|old| old.same_encoder(g) && old.slots.is_empty() != g.slots.is_empty())
            {
                video.set_streaming(!g.slots.is_empty());
                if video.scene(layer.clone()).is_err() {
                    let _ = self
                        .state
                        .notes
                        .try_send("Could not update stream overlay.".into());
                }
            }
        }
        *videos = ordered;
        *groups = next;
        self.threads.retain(|h| !h.is_finished());
        Ok(())
    }
}
