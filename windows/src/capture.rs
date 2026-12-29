//! Session lifetime and thread boundaries. No desktop painting or UI timers
//! here. Only compressed media crosses from capture to disk or sockets.
mod camera;
mod outputs;
use crate::{
    audio::{self, Control},
    hardware::{Card, Media},
    screen::{Plan, Screen, Track},
    thermal::Thermal,
    video::Video,
    visual_stack::ChangedLayers,
};
use capture_studio::{
    editor::{Artwork, Editor, SceneSnapshot},
    live::{CameraLayout, Live, Mode},
    media::Counters,
    outputs::{Group, SLOTS},
    performance::{kbps, Performance},
    record::Recorder,
    rtmp::{routes, Endpoint, PublishError},
    sound::Settings,
    studio::{Quality, Studio},
    transition::{Switch, Timeline},
};
use crossbeam_channel::{bounded, Receiver, Sender};
pub(crate) use outputs::Network;
use outputs::{Active, Banners, Pending, Prepared, Request};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering::Relaxed},
        Arc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use windows::Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::PostMessageW};

type Layers = Vec<Arc<[Artwork]>>;
struct Change {
    camera: Option<camera::Spec>,
    scene: Arc<SceneSnapshot>,
    done: Sender<Result<(), Arc<SceneSnapshot>>>,
    plan: Plan,
    cursor: bool,
    layers: Layers,
    switch: Option<Switch>,
}
fn artwork(editor: &Editor, q: Quality, streaming: bool) -> Result<Vec<Artwork>, String> {
    let mut layers = editor.artwork(q.width, q.height, streaming)?;
    for layer in &mut layers {
        if let Artwork::Static(bitmap) = layer {
            capture_studio::audience::to_bgra(bitmap);
        }
    }
    Ok(layers)
}

fn overlays(editor: &Editor, groups: &[Group]) -> Result<Layers, String> {
    let mut layers: Layers = Vec::with_capacity(groups.len());
    for (i, g) in groups.iter().enumerate() {
        let q = g.quality;
        // Resolution and orientation determine artwork. Different encode
        // rates can reuse one raster and keep it for a source resize.
        if let Some(j) = groups[..i].iter().position(|other| {
            other.quality.width == q.width
                && other.quality.height == q.height
                && other.slots.is_empty() == g.slots.is_empty()
        }) {
            layers.push(layers[j].clone());
            continue;
        }
        layers.push(artwork(editor, q, !g.slots.is_empty())?.into());
    }
    Ok(layers)
}
struct Meter {
    stats: Arc<Counters>,
    start: Instant,
}
pub struct State {
    pub preview: Arc<crate::preview::Feed>,
    pub display: std::sync::Mutex<capture_studio::audience::Settings>,
    pub control: Arc<Control>,
    pub encoder: OnceLock<String>,
    clock: OnceLock<Instant>,
    end: OnceLock<Instant>,
    pub temperature: AtomicI32,
    pub stats: Arc<Counters>,
    meters: Mutex<Vec<Meter>>,
    audio_failed: AtomicBool,
    camera_failed: AtomicBool,
    notes: Sender<String>,
}
pub struct Capture {
    dir: PathBuf,
    pub state: Arc<State>,
    active: Active,
    request: Sender<Request>,
    changing: Option<Pending>,
    pub notes: Receiver<String>,
    submitted: Arc<SceneSnapshot>,
    scene_result: Option<Receiver<Result<(), Arc<SceneSnapshot>>>>,
    deferred_settings: bool,
    layers: Sender<Change>,
    pending: Receiver<Change>,
    worker: Option<JoinHandle<Result<(), String>>>,
    last_bytes: u64,
    last_sent: [u64; SLOTS],
    last_time: Instant,
}
impl Capture {
    pub fn start(
        hwnd: usize,
        msg: u32,
        editor: &Editor,
        mode: Mode,
        plan: Plan,
        dir: PathBuf,
        model: PathBuf,
    ) -> Result<(Self, Live), String> {
        let doc = mode.plan(&editor.doc)?;
        let live = Live::new(mode, &doc);
        if plan.missing.iter().any(|&i| {
            let layer = &doc.scene().layers[i];
            live.groups.iter().any(|group| {
                let q = group.quality;
                layer.shown(usize::from(q.width < q.height))
            }) || live
                .camera
                .is_some_and(|layout| layer.shown(usize::from(layout == CameraLayout::Vertical)))
        }) {
            return Err(
                "Reconnect or hide the unavailable sources before starting capture.".into(),
            );
        }
        let initial = overlays(editor, &live.groups)?;
        let (notes, rx) = bounded(16);
        let (layers, commands) = bounded(1);
        let (request, changes) = bounded(1);
        let mut active = Active::default().next(&doc);
        active.camera = live.camera;
        let camera = live
            .camera
            .map(|layout| camera::Spec::new(editor, layout))
            .transpose()?;
        let pending = commands.clone();
        let state = Arc::new(State {
            preview: Arc::default(),
            display: std::sync::Mutex::new(doc.audience_settings()),
            control: Arc::default(),
            encoder: OnceLock::new(),
            clock: OnceLock::new(),
            end: OnceLock::new(),
            temperature: AtomicI32::new(-1),
            stats: Arc::default(),
            meters: Mutex::default(),
            audio_failed: AtomicBool::new(false),
            camera_failed: AtomicBool::new(false),
            notes,
        });
        Settings::from_studio(&doc).store(&state.control.settings);
        state.control.app_levels.store(&doc.routing);
        let shared = state.clone();
        let submitted = Arc::new(editor.snapshot());
        let session = Session {
            camera,
            scene: submitted.clone(),
            dir: dir.clone(),
            model,
            initial,
            commands,
            changes,
            active: active.clone(),
        };
        let worker = thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
                }
                let result = run(&doc, plan, session, shared);
                unsafe {
                    let _ = PostMessageW(HWND(hwnd as _), msg, WPARAM(0), LPARAM(0));
                }
                result
            })
            .map_err(|_| "Could not create the video thread.")?;
        Ok((
            Self {
                dir,
                state,
                active,
                request,
                changing: None,
                notes: rx,
                submitted,
                scene_result: None,
                deferred_settings: false,
                layers,
                pending,
                worker: Some(worker),
                last_bytes: 0,
                last_sent: [0; SLOTS],
                last_time: Instant::now(),
            },
            live,
        ))
    }
    pub fn board(&self) -> capture_studio::audience::network::Shared {
        self.active
            .network
            .as_ref()
            .map(|n| n.board.clone())
            .unwrap_or_default()
    }
    pub fn set_output(
        &mut self,
        editor: &mut Editor,
        mode: Mode,
        enabled: bool,
    ) -> Result<(), String> {
        if self.scene_result.is_some() {
            return Err("Wait for the scene change to finish.".into());
        }
        let live = editor.live.as_ref().ok_or("Capture has stopped.")?;
        let doc = live.change(&editor.doc, mode, enabled)?;
        let camera = match mode {
            Mode::Camera(layout) => enabled.then_some(layout),
            _ => live.camera,
        };
        self.request_change(editor, doc, camera)
    }

    pub fn update_settings(&mut self, editor: &mut Editor) -> Result<(), String> {
        let live = editor.live.as_ref().ok_or("Capture has stopped.")?;
        let plan = live.settings(&editor.doc)?;
        if !live.subscriptions_changed(&plan) {
            return Ok(());
        }
        if live.changing || live.stopping {
            return Err("Settings saved. Output change in progress.".into());
        }
        // A single Save can change both cursor visibility and the replay
        // encoder. Wait for the scene before replacing its output groups.
        self.deferred_settings = self.scene_result.is_some();
        if self.deferred_settings {
            return Ok(());
        }
        let camera = live.camera;
        self.request_change(editor, plan, camera)
    }

    fn request_change(
        &mut self,
        editor: &mut Editor,
        doc: Studio,
        camera: Option<CameraLayout>,
    ) -> Result<(), String> {
        let live = editor.live.as_ref().ok_or("Capture has stopped.")?;
        let next = Mode::encoded_groups(&doc);
        let layers = if Group::same_video_outputs(&live.groups, &next) {
            None
        } else {
            Some(overlays(editor, &next)?)
        };
        let mut active = self.active.next(&doc);
        active.camera = camera;
        let start = camera.filter(|_| self.active.camera.is_none());
        let (done, result) = bounded(1);
        self.request
            .try_send(Request {
                camera: start.map(|l| camera::Spec::new(editor, l)).transpose()?,
                prepared: Prepared::new(&self.dir, &self.state, &self.active, &active, &doc)?,
                doc: doc.clone(),
                active: active.clone(),
                layers,
                done,
            })
            .map_err(|_| "Capture is busy or has stopped.")?;
        self.changing = Some(Pending {
            doc,
            active,
            result,
        });
        editor.live.as_mut().unwrap().changing = true;
        Ok(())
    }
    pub fn scene_changed(&self, ui: &Editor) -> bool {
        !self.submitted.matches(ui)
    }

    /// The video thread acknowledges only the newest outstanding edit. If
    /// staging failed, it returns the last layout accepted by every output.
    pub fn poll_scene(&mut self, ui: &mut Editor) -> bool {
        let Some(result) = self.scene_result.as_ref().and_then(|r| r.try_recv().ok()) else {
            return false;
        };
        self.scene_result = None;
        if let Err(previous) = result {
            self.deferred_settings = false;
            self.submitted = previous;
            self.submitted.restore(ui);
            ui.notice(
                "The GPU couldn't apply that edit. The previous scene is still live.",
                true,
            );
            return true;
        }
        if std::mem::take(&mut self.deferred_settings) {
            if let Err(message) = self.update_settings(ui) {
                ui.notice(&message, true);
            }
        }
        false
    }

    pub fn scene(
        &mut self,
        ui: &mut Editor,
        plan: Plan,
        mut switch: Option<Switch>,
    ) -> Result<(), String> {
        if let Some(live) = &ui.live {
            let layers = overlays(ui, &live.groups);
            let camera = live
                .camera
                .map(|layout| camera::Spec::new(ui, layout))
                .transpose();
            let next = layers.inspect_err(|_| self.submitted.restore(ui))?;
            let camera = camera.inspect_err(|_| self.submitted.restore(ui))?;
            // The outgoing snapshot must refer to the readers actually in use.
            // If an intermediate switch was never consumed, cut to the latest.
            if self.pending.try_recv().is_ok() {
                switch = None;
            }
            if let Some(switch) = &mut switch {
                switch.prepare_capture();
            }
            let (done, result) = bounded(1);
            let scene = Arc::new(ui.snapshot());
            self.layers
                .try_send(Change {
                    camera,
                    scene: scene.clone(),
                    done,
                    plan,
                    cursor: ui.doc.cursor,
                    layers: next,
                    switch,
                })
                .map_err(|_| "Capture has stopped.")?;
            self.scene_result = Some(result);
            self.submitted = scene;
        }
        Ok(())
    }
    pub fn audio(&self, doc: &Studio) {
        Settings::from_studio(doc).store(&self.state.control.settings);
        self.state.control.app_levels.store(&doc.routing);
    }
    pub fn saved(&self) -> Option<String> {
        let names = self
            .active
            .files
            .as_ref()?
            .saved
            .iter()
            .filter_map(OnceLock::get)
            .collect::<Vec<_>>();
        match names.as_slice() {
            [] => None,
            [name] => Some((*name).clone()),
            _ => Some(format!(
                "{} MP4 files in Videos → Capture Studio",
                names.len()
            )),
        }
    }
    pub fn save(&self) -> Result<(), &'static str> {
        let s = self.active.replay.as_ref().ok_or("Replay is off.")?;
        if s.failed.load(Relaxed) {
            return Err("Check space in the recording folder.");
        }
        if s.replay_failed.load(Relaxed) {
            return Err("Replay is unavailable for this capture.");
        }
        if s.buffered.load(Relaxed) == 0 {
            return Err("The replay needs a second of video first.");
        }
        if s.exporting.load(Relaxed) || s.save.swap(true, Relaxed) {
            return Err("A replay is already being saved.");
        }
        s.request_key.store(true, Relaxed);
        Ok(())
    }
    pub fn update(&mut self, live: &mut Live, report: &mut Performance) {
        if let Some(result) = self
            .changing
            .as_ref()
            .and_then(|pending| pending.result.try_recv().ok())
        {
            let change = self.changing.take().unwrap();
            live.changing = false;
            match result {
                Ok(()) => {
                    let network_changed =
                        self.active.network.is_some() != change.active.network.is_some();
                    self.active = change.active;
                    live.camera = self.active.camera;
                    live.reconfigure(&change.doc);
                    if network_changed {
                        self.last_sent = [0; SLOTS];
                        report.targets = Default::default();
                    }
                }
                Err(message) => {
                    let _ = self.state.notes.try_send(message);
                }
            }
        }
        if self.state.camera_failed.swap(false, Relaxed) {
            live.camera = None;
            self.active.camera = None;
        }
        let end = self.state.end.get().copied().unwrap_or_else(Instant::now);
        if let Some(t) = self.state.clock.get() {
            live.seconds = end.saturating_duration_since(*t).as_secs();
        }
        live.started = self.state.stats.live.load(Relaxed);
        live.hot = self.state.control.hot.load(Relaxed);
        let files = self.active.files.as_ref();
        live.disk_failed = files.is_some_and(|f| f.stats[0].failed.load(Relaxed));
        live.other_disk_failures = files.map_or(0, |f| {
            f.stats[1..]
                .iter()
                .filter(|s| s.failed.load(Relaxed))
                .count()
        });
        let empty = Counters::default();
        let replay = self.active.replay.as_deref().unwrap_or(&empty);
        live.replay_failed = replay.failed.load(Relaxed) || replay.replay_failed.load(Relaxed);
        live.audio_failed = self.state.audio_failed.load(Relaxed);
        live.buffered = replay.buffered.load(Relaxed);
        live.saving = replay.exporting.load(Relaxed) || replay.save.load(Relaxed);
        let bytes = self.state.stats.sent.load(Relaxed);
        let delta = self.last_time.elapsed().as_millis() as u64;
        let refresh = delta >= 250;
        if refresh {
            report.rate = kbps(bytes.saturating_sub(self.last_bytes), delta);
            self.last_bytes = bytes;
            self.last_time = Instant::now();
        }
        if report.encoder.is_empty() {
            if let Some(name) = self.state.encoder.get() {
                report.encoder.clone_from(name);
            }
        }
        report.formats = live.groups.len();
        report.codecs = capture_studio::codec::Codec::labels(&live.groups);
        report.recording = live.full;
        if let Ok(meters) = self.state.meters.lock() {
            report.encoders = live
                .groups
                .iter()
                .zip(meters.iter())
                .map(|(g, m)| {
                    capture_studio::performance::Encoder::measure(
                        g,
                        &m.stats,
                        end.saturating_duration_since(m.start),
                    )
                })
                .collect();
        }
        report.seconds = live.seconds;
        if let Some(start) = self.state.clock.get() {
            report.average = kbps(
                bytes,
                end.saturating_duration_since(*start).as_millis() as u64,
            );
        }
        report.dropped = self.state.stats.dropped.load(Relaxed);
        report.audio_dropped = self.state.control.audio_dropped.load(Relaxed);
        report.replay_audio_drops = replay.audio_dropped.load(Relaxed);
        report.file_audio_drops = files.map_or(0, |files| {
            files
                .stats
                .iter()
                .map(|s| s.audio_dropped.load(Relaxed))
                .sum()
        });
        report.disk_drops = replay.dropped.load(Relaxed)
            + files.map_or(0, |files| {
                files
                    .stats
                    .iter()
                    .map(|s| s.dropped.load(Relaxed))
                    .sum::<u64>()
            });
        report.rate_refusals = self.state.stats.rate_refusals.load(Relaxed);
        report.heat = Some(self.state.temperature.load(Relaxed)).filter(|n| *n >= 0);
        report.hot = live.hot;
        report.buffered = live.buffered;
        for g in &live.groups {
            for &slot in &g.slots {
                let t = &mut report.targets[slot];
                let Some(network) = &self.active.network else {
                    continue;
                };
                let stats = &network.stats[slot];
                t.active = true;
                t.connected = stats.live.load(Relaxed);
                t.delay_left = stats.delay_left.load(Relaxed);
                t.failure = network.failures[slot].get().copied();
                if t.failure.is_some() {
                    t.connected = false;
                }
                t.retry = if t.connected || t.failure.is_some() {
                    None
                } else {
                    network.retries[slot].lock().ok().and_then(|r| *r)
                };
                t.service = live.services[slot];
                t.dropped = stats.dropped.load(Relaxed);
                t.audio_dropped = stats.audio_dropped.load(Relaxed);
                if refresh {
                    let sent = stats.sent.load(Relaxed);
                    t.kbps = kbps(sent.saturating_sub(self.last_sent[slot]), delta);
                    self.last_sent[slot] = sent;
                }
                if !t.connected {
                    t.kbps = 0;
                }
            }
        }
        live.update_outputs(report);
    }
    pub fn stop(&self) {
        self.state.control.stop.store(true, Relaxed);
    }
    pub fn join(&mut self) -> Result<(), String> {
        self.stop();
        if let Some(h) = self.worker.take() {
            h.join().map_err(|_| "Capture stopped unexpectedly.")??;
        }
        Ok(())
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.join();
    }
}

struct Workers {
    active: Active,
    banners: Option<Banners>,
    state: Arc<State>,
    threads: Vec<JoinHandle<()>>,
}
impl Workers {
    fn start(&mut self, name: &str, task: impl FnOnce() + Send + 'static) -> Result<(), String> {
        self.threads.push(
            thread::Builder::new()
                .name(name.into())
                .spawn(task)
                .map_err(|_| format!("Could not start {name}."))?,
        );
        Ok(())
    }
}
impl Drop for Workers {
    fn drop(&mut self) {
        self.state.control.stop.store(true, Relaxed);
        if let Some(network) = &self.active.network {
            network.stop.store(true, Relaxed);
        }
        for h in self.threads.drain(..) {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

fn temperature(state: Arc<State>) {
    let Some(t) = Thermal::open() else {
        return;
    };
    while !state.control.stop.load(Relaxed) {
        let reading = t.hottest();
        state.temperature.store(reading.unwrap_or(-1), Relaxed);
        if let Some(c) = reading {
            let was = state.control.hot.load(Relaxed);
            let hot = if was { c > 75 } else { c >= 85 };
            if was != hot {
                state.control.hot.store(hot, Relaxed);
                let _ = state.notes.try_send(
                    if hot {
                        "Cooling down · 30 fps, lower bitrate and filters paused"
                    } else {
                        "Temperature recovered · settings restored"
                    }
                    .into(),
                );
            }
        }
        thread::park_timeout(Duration::from_secs(5));
    }
}

fn poll(tracks: &mut [Track<Option<Screen>>], state: &State) -> ChangedLayers {
    let mut changed = ChangedLayers::default();
    for track in tracks {
        let Some(screen) = &mut track.value else {
            continue;
        };
        if !screen.closed() {
            if let Ok(new) = screen.acquire() {
                if new {
                    changed.mark(&track.layers);
                }
                continue;
            }
        }
        track.value = None;
        let _ = state.notes.try_send(format!(
            "{} disconnected. Its layer is blank.",
            track.target.name
        ));
        changed.mark(&track.layers);
    }
    changed
}

struct Session {
    camera: Option<camera::Spec>,
    scene: Arc<SceneSnapshot>,
    dir: PathBuf,
    model: PathBuf,
    initial: Layers,
    commands: Receiver<Change>,
    changes: Receiver<Request>,
    active: Active,
}

fn run(doc: &Studio, plan: Plan, session: Session, state: Arc<State>) -> Result<(), String> {
    let Session {
        camera,
        mut scene,
        dir,
        model,
        initial,
        commands,
        changes,
        active,
    } = session;
    let prepared = Prepared::new(&dir, &state, &Active::default(), &active, doc)?;
    let _media =
        Media::start().map_err(|_| "Install the Windows Media Feature Pack to capture video.")?;
    let mut groups = Mode::encoded_groups(doc);
    let mut fps = groups.iter().map(|g| g.quality.fps).max().unwrap_or(30);
    // Drop video senders before joining sinks, including on early returns.
    let mut workers = Workers {
        active: Active::default(),
        banners: None,
        state: state.clone(),
        threads: Vec::new(),
    };
    // Check every format before opening exclusive sources, files or streams.
    let cards = Card::available().map_err(|_| "Could not read the graphics adapters.")?;
    let (card, mut videos) = capture_studio::check::prepare_outputs(
        cards,
        |card| card.start(&groups).ok(),
        |card, i, enc| {
            Video::new(
                &card.device,
                enc,
                &groups[i],
                initial[i].clone(),
                state.stats.clone(),
            )
        },
    )?;
    drop(initial);
    let mut camera = camera
        .map(|spec| camera::Camera::open(&card.device, spec))
        .transpose()?;
    let _ = state.encoder.set(card.name.clone());
    let cursor_mode = |visible: bool| {
        if visible {
            crate::screen::CursorMode::Record
        } else {
            crate::screen::CursorMode::Hidden
        }
    };
    let mut cursor = cursor_mode(doc.cursor);
    let audio_pid = plan.audio_pid(doc);
    let mut tracks: Vec<Track<Option<Screen>>> = vec![];
    let sync = |plan: Plan,
                tracks: &mut Vec<Track<Option<Screen>>>,
                pace,
                cursor,
                switch: Option<&mut Switch>| {
        if !plan.missing.is_empty() {
            let _ = state
                .notes
                .try_send("A source needs reconnecting. Its layer is blank.".into());
        }
        plan.reconcile(tracks, switch, |target| {
            let input = Screen::open(&card.device, target, pace, cursor, None);
            if input.is_err() {
                let _ = state
                    .notes
                    .try_send(format!("Cannot open {}. Its layer is blank.", target.name));
            }
            input.ok()
        });
    };
    sync(plan, &mut tracks, fps, cursor, None);
    // Let devices warm up together before the first encoded frame. A slow
    // input may still join an otherwise ready scene after the grace period.
    let recovering = |tracks: &[Track<Option<Screen>>]| {
        tracks
            .iter()
            .filter_map(|t| t.value.as_ref())
            .any(Screen::recovering)
    };
    let mut start = Instant::now();
    while !tracks.is_empty() {
        if state.control.stop.load(Relaxed) {
            return Ok(());
        }
        poll(&mut tracks, &state);
        if tracks
            .iter()
            .any(|t| t.value.as_ref().is_some_and(|s| s.texture.is_some()))
            && (tracks
                .iter()
                .filter_map(|t| t.value.as_ref())
                .all(|s| s.texture.is_some())
                || start.elapsed() >= Duration::from_secs(2))
        {
            break;
        }
        if recovering(&tracks) {
            start = Instant::now();
        }
        if tracks.iter().all(|t| t.value.is_none()) || start.elapsed() > Duration::from_secs(10) {
            return Err("No video frames. Check camera access and the selected inputs.".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = state.preview.device.set(card.device.clone());
    let queues = workers.stage(doc, &active, &groups, prepared)?;
    workers.connect(doc, active, &mut videos, queues);
    let clock = Instant::now();
    let _ = state.clock.set(clock);
    let mut source = capture_studio::sound::Routes::from_studio(doc, audio_pid);
    if groups.is_empty() {
        source.tracks.clear();
    }
    // More tracks may join when a stream starts during local capture.
    let ctrl = state.control.clone();
    let (audio_tx, mut audio_rx) =
        capture_studio::sound::packets::channel(ctrl.audio_dropped.clone());
    let notes = state.notes.clone();
    let audio_rate = groups
        .first()
        .map_or_else(|| doc.quality().audio, |g| g.quality.audio);
    let sound = state.clone();
    workers.start("sound", move || {
        if audio::run(
            source,
            clock,
            audio_rate,
            &model,
            ctrl,
            notes.clone(),
            audio_tx,
        )
        .is_err()
        {
            sound.audio_failed.store(true, Relaxed);
            let _ = notes.try_send("Audio encoder unavailable. Capturing silent video.".into());
        }
    })?;
    let monitor = state.clone();
    workers.start("heat", move || temperature(monitor))?;
    let mut audience_warning = false;
    let mut warn_overlay = || {
        if !audience_warning {
            audience_warning = true;
            let _ = state.notes.try_send(
                "This GPU can’t add chat on every output. The private feed stays available.".into(),
            );
        }
    };
    let mut transition = None;
    let timer = capture_studio::pacing::CaptureTimer::default();
    let mut last_pace = fps;
    let mut startup_deadline = 8_000_000;
    let mut error = None;
    'capture: while !state.control.stop.load(Relaxed) {
        if camera.is_none() && videos.iter().all(|v| v.sinks.all_failed()) {
            // The individual worker failures survive join. Let Live::completion
            // report them even when there is no local recording or replay.
            break;
        }
        if let Ok(Change {
            camera: camera_scene,
            scene: next,
            done,
            cursor: visible,
            plan,
            layers,
            mut switch,
        }) = commands.try_recv()
        {
            // Validate and upload every format before touching any active
            // readers or views. An unsupported effect must not end the stream.
            let prepared = videos
                .iter_mut()
                .zip(&layers)
                .map(|(video, layer)| video.prepare_edit(layer, &plan))
                .collect::<windows::core::Result<Vec<_>>>();
            let Ok(prepared) = prepared else {
                let _ = done.try_send(Err(scene.clone()));
                continue;
            };
            if let (Some(cam), Some(spec)) = (&mut camera, camera_scene) {
                if cam.edit(spec, &plan).is_err() {
                    let _ = done.try_send(Err(scene.clone()));
                    continue;
                }
            }
            // Reopen disconnected readers on the next scene edit, retaining
            // every healthy reader (including shared cameras).
            tracks.retain(|t| t.value.is_some());
            if cursor != cursor_mode(visible) {
                cursor = cursor_mode(visible);
                // Only display and window capture readers use this setting.
                tracks.retain(|t| {
                    t.target.kind().video_device()
                        || t.target.kind() == capture_studio::editor::SourceList::Browser
                });
            }
            sync(plan, &mut tracks, last_pace, cursor, switch.as_mut());
            for ((video, layer), views) in videos.iter_mut().zip(layers).zip(prepared) {
                video.apply_scene(layer, views);
            }
            scene = next;
            let _ = done.try_send(Ok(()));
            if let Some(effect) = switch.as_ref() {
                if let Some(cam) = &mut camera {
                    let _ = cam.gpu.begin_switch(effect, None);
                }
                if videos.iter_mut().any(|v| v.begin_switch(effect).is_err()) {
                    if let Some(cam) = &mut camera {
                        cam.gpu.finish_switch();
                    }
                    for v in &mut videos {
                        v.finish_switch();
                    }
                    Track::finish(&mut tracks);
                    switch = None;
                    let _ = state
                        .notes
                        .try_send("This GPU can’t blend these scenes. Switched with Cut.".into());
                }
            }
            transition = switch.map(|s| Timeline::new(s, transition.as_ref()));
        }
        if let Ok(request) = changes.try_recv() {
            let done = request.done.clone();
            let refresh_video = request.layers.is_some();
            let result = if request.active.camera != workers.active.camera
                && request.active.camera.is_some()
                && request.camera.is_none()
            {
                Err("The virtual camera stopped. Retry this output change.".into())
            } else if request.active.camera != workers.active.camera {
                // A raw output switch never reconfigures a live encoder or
                // reconnects a publisher. Commit only after setup succeeds.
                request
                    .camera
                    .map(|spec| camera::Camera::open(&card.device, spec))
                    .transpose()
                    .map(|next| {
                        camera = next;
                        workers.active.camera = request.active.camera;
                    })
            } else {
                workers.change(&card, &mut groups, &mut videos, request)
            };
            if refresh_video && result.is_ok() {
                // A new encoder has no copy of the old scene. Finish the cut
                // for every output together instead of ignoring a stop request.
                if transition.take().is_some() {
                    if let Some(cam) = &mut camera {
                        cam.gpu.finish_switch();
                    }
                    Track::finish(&mut tracks);
                    for video in &mut videos {
                        video.finish_switch();
                    }
                }
                fps = groups.iter().map(|g| g.quality.fps).max().unwrap_or(30);
                startup_deadline = clock.elapsed().as_micros() as u64 + 8_000_000;
            }
            let _ = done.try_send(result);
        }
        if let Some(tile) = workers.banners.as_ref().and_then(|(rx, request)| {
            let ready = rx.try_recv().ok();
            let _ = request.try_send(());
            ready
        }) {
            for (video, group) in videos.iter_mut().zip(&groups) {
                let pixels = tile.as_ref().and_then(|frame| frame.for_group(group));
                if video
                    .audience(pixels, transition.as_ref().map(|t| &t.switch))
                    .is_err()
                {
                    warn_overlay();
                }
            }
        }
        let hot = state.control.hot.load(Relaxed);
        let pace = if hot { 30 } else { fps };
        if pace != last_pace {
            for screen in tracks.iter_mut().filter_map(|t| t.value.as_mut()) {
                screen.fps(pace);
            }
            last_pace = pace;
        }
        let now = clock.elapsed().as_micros() as u64;
        let tick = capture_studio::pacing::CaptureTick::at(now, pace);
        for video in &mut videos {
            if video.pump().is_err() {
                error = Some("Hardware encoding stopped. Check the graphics driver.");
                break 'capture;
            }
        }
        let busy = videos.iter().any(|v| v.sinks.audio_backlog());
        audio_rx.drain(now, busy, |track, us, data| {
            for video in &mut videos {
                video.sinks.audio(track, us, data);
            }
        });
        let changed = poll(&mut tracks, &state);
        let progress = transition.as_mut().map(|timeline| {
            let ready = tracks
                .iter()
                .filter(|t| !t.layers.is_empty())
                .filter_map(|t| t.value.as_ref())
                .all(|s| s.texture.is_some());
            timeline.sample(Instant::now(), ready)
        });
        if progress == Some(1.) {
            if let Some(cam) = &mut camera {
                cam.gpu.finish_switch();
            }
            transition = None;
            Track::finish(&mut tracks);
            for video in &mut videos {
                video.finish_switch();
            }
        }
        let mix = transition
            .as_ref()
            .zip(progress)
            .map(|(timeline, t)| (&timeline.switch, t));
        for video in &mut videos {
            if video.frame(tick, &tracks, changed, hot, mix).is_err() {
                error = Some("The GPU could not encode this layout. Try fewer visible layers.");
                break 'capture;
            }
            if video.overlay_failed() {
                warn_overlay();
            }
        }
        if let Some(cam) = &mut camera {
            if cam.frame(tick, &tracks, changed, mix).is_err() {
                let message = "Virtual camera stopped. Check the graphics driver.";
                if videos.is_empty() {
                    error = Some(message);
                    break;
                }
                camera = None;
                workers.active.camera = None;
                state.camera_failed.store(true, Relaxed);
                let _ = state.notes.try_send(message.into());
            }
        }
        state.preview.publish(&tracks);
        if videos.iter().all(Video::started)
            && (!videos.is_empty() || camera.as_ref().is_some_and(|cam| cam.ready))
        {
            state.stats.live.store(true, Relaxed);
        } else if recovering(&tracks) {
            // A desktop switch during startup can outlast the first keyframe timeout.
            startup_deadline = now + 8_000_000;
        } else if now > startup_deadline {
            error = Some("No video frames. Check the selected source and try again.");
            break;
        }
        let remaining = tick
            .next_us()
            .saturating_sub(clock.elapsed().as_micros() as u64);
        if remaining > 0 {
            timer.sleep(remaining);
        }
    }
    drop(camera);
    let _ = state.end.set(Instant::now());
    state.control.stop.store(true, Relaxed);
    if let Some(network) = &workers.active.network {
        network.stop.store(true, Relaxed);
    }
    drop(tracks);
    for v in &mut videos {
        if v.end().is_err() {
            error.get_or_insert("The video encoder could not finish. Check the end of the video.");
        }
    }
    let until = Instant::now() + Duration::from_millis(600);
    let mut drained = false;
    while Instant::now() < until {
        audio_rx.drain(
            clock.elapsed().as_micros() as u64,
            false,
            |track, us, data| {
                for v in &mut videos {
                    v.sinks.audio(track, us, data);
                }
            },
        );
        for v in videos.iter_mut().filter(|v| !v.drained) {
            if v.pump().is_err() {
                error.get_or_insert(
                    "The video encoder could not finish. Check the end of the video.",
                );
                v.drained = true;
            }
        }
        if videos.iter().all(|v| v.drained)
            && workers
                .threads
                .iter()
                .all(|t| t.thread().name() != Some("sound") || t.is_finished())
            && audio_rx.is_empty()
        {
            drained = true;
            break;
        }
        thread::sleep(Duration::from_millis(3));
    }
    if !drained {
        error.get_or_insert("Finishing timed out. Check the end of the video.");
    }
    drop(videos);
    drop(workers);
    if let Some(msg) = error {
        return Err(msg.to_owned());
    }
    Ok(())
}

fn stream(
    target: Endpoint,
    slot: usize,
    q: capture_studio::studio::Quality,
    rx: Receiver<capture_studio::media::Packet>,
    network: Arc<Network>,
    delay: Option<capture_studio::rtmp::Delay>,
) {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
    let stats = &network.stats[slot];
    let stop = &network.stop;
    let publish = |packets: &Receiver<_>| {
        target.publish_with_retries(q, packets, stats, stop, |attempt, error| {
            if let Ok(mut retry) = network.retries[slot].lock() {
                *retry = Some((attempt, error));
            }
        })
    };
    let result = match delay {
        Some(delay) => delay.run(&rx, stats, stop, publish),
        None => publish(&rx),
    };
    if let Ok(mut retry) = network.retries[slot].lock() {
        *retry = None;
    }
    if let Err(error) = result {
        let _ = network.failures[slot].set(error);
        stats.failed.store(true, Relaxed);
    }
}
