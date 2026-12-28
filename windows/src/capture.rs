//! Session lifetime and thread boundaries. No desktop painting or UI timers
//! here. Only compressed media crosses from capture to disk or sockets.
use crate::{
    audio::{self, Control},
    hardware::{Card, Media},
    screen::{Plan, Screen, Track},
    thermal::Thermal,
    video::Video,
};
use capture_studio::{
    editor::{Artwork, Editor},
    live::{Live, Mode},
    media::Counters,
    outputs::{Group, MAX_FILES, SLOTS},
    performance::{kbps, Performance},
    record::Recorder,
    rtmp::{routes, Endpoint, PublishError},
    sound::Settings,
    studio::Studio,
    transition::{Switch, Timeline},
};
use crossbeam_channel::{bounded, Receiver, Sender};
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
    plan: Plan,
    layers: Layers,
    switch: Option<Switch>,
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
        let mut artwork = editor.artwork(q.width, q.height, !g.slots.is_empty())?;
        for layer in &mut artwork {
            if let Artwork::Static(bitmap) = layer {
                capture_studio::audience::to_bgra(bitmap);
            }
        }
        layers.push(artwork.into());
    }
    Ok(layers)
}
pub struct State {
    pub preview: Arc<crate::preview::Feed>,
    pub board: capture_studio::audience::network::Shared,
    pub display: std::sync::Mutex<capture_studio::audience::Settings>,
    pub control: Arc<Control>,
    pub encoder: OnceLock<String>,
    clock: OnceLock<Instant>,
    pub temperature: AtomicI32,
    pub stats: Arc<Counters>,
    files: [Arc<Counters>; MAX_FILES],
    saved: [OnceLock<String>; MAX_FILES],
    audio_failed: AtomicBool,
    pub streams: [Arc<Counters>; SLOTS],
    failures: [OnceLock<PublishError>; SLOTS],
    retries: [Mutex<Option<(usize, PublishError)>>; SLOTS],
    notes: Sender<String>,
}
pub struct Capture {
    pub state: Arc<State>,
    pub mode: Mode,
    pub notes: Receiver<String>,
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
            live.groups.iter().any(|group| {
                let q = group.quality;
                doc.scene().layers[i].shown(usize::from(q.width < q.height))
            })
        }) {
            return Err(
                "Reconnect or hide the unavailable sources before starting capture.".into(),
            );
        }
        let initial = overlays(editor, &live.groups)?;
        let (notes, rx) = bounded(16);
        let (layers, commands) = bounded(1);
        let pending = commands.clone();
        let state = Arc::new(State {
            preview: Arc::default(),
            board: Default::default(),
            display: std::sync::Mutex::new(doc.audience_settings()),
            control: Arc::default(),
            encoder: OnceLock::new(),
            clock: OnceLock::new(),
            temperature: AtomicI32::new(-1),
            stats: Arc::default(),
            files: Default::default(),
            saved: Default::default(),
            audio_failed: AtomicBool::new(false),
            streams: Default::default(),
            failures: Default::default(),
            retries: Default::default(),
            notes,
        });
        Settings::from_studio(&doc).store(&state.control.settings);
        let shared = state.clone();
        let worker = thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
                }
                let result = run(&doc, plan, dir, model, initial, commands, shared);
                unsafe {
                    let _ = PostMessageW(HWND(hwnd as _), msg, WPARAM(0), LPARAM(0));
                }
                result
            })
            .map_err(|_| "Could not create the video thread.")?;
        Ok((
            Self {
                state,
                mode,
                notes: rx,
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
    pub fn scene(&self, ui: &Editor, plan: Plan, mut switch: Option<Switch>) -> Result<(), String> {
        if let Some(live) = &ui.live {
            let next = overlays(ui, &live.groups)?;
            // The outgoing snapshot must refer to the readers actually in use.
            // If an intermediate switch was never consumed, cut to the latest.
            if self.pending.try_recv().is_ok() {
                switch = None;
            }
            if let Some(switch) = &mut switch {
                switch.prepare_capture();
            }
            let _ = self.layers.try_send(Change {
                plan,
                layers: next,
                switch,
            });
        }
        Ok(())
    }
    pub fn audio(&self, doc: &Studio) {
        Settings::from_studio(doc).store(&self.state.control.settings);
    }
    pub fn saved(&self) -> Option<String> {
        let names = self
            .state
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
        let s = &self.state.files[0];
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
        if let Some(t) = self.state.clock.get() {
            live.seconds = t.elapsed().as_secs();
        }
        live.started = self.state.stats.live.load(Relaxed);
        live.hot = self.state.control.hot.load(Relaxed);
        live.disk_failed = self.state.files[0].failed.load(Relaxed);
        live.other_disk_failures = self.state.files[1..]
            .iter()
            .filter(|f| f.failed.load(Relaxed))
            .count();
        live.replay_failed = self.state.files[0].replay_failed.load(Relaxed);
        live.audio_failed = self.state.audio_failed.load(Relaxed);
        live.buffered = self.state.files[0].buffered.load(Relaxed);
        live.saving =
            self.state.files[0].exporting.load(Relaxed) || self.state.files[0].save.load(Relaxed);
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
        report.seconds = live.seconds;
        if let Some(start) = self.state.clock.get() {
            report.average = kbps(bytes, start.elapsed().as_millis() as u64);
        }
        report.dropped = self.state.stats.dropped.load(Relaxed);
        report.disk_drops = self
            .state
            .files
            .iter()
            .map(|s| s.dropped.load(Relaxed))
            .sum();
        report.rate_refusals = self.state.stats.rate_refusals.load(Relaxed);
        report.heat = Some(self.state.temperature.load(Relaxed)).filter(|n| *n >= 0);
        report.hot = live.hot;
        report.buffered = live.buffered;
        for g in &live.groups {
            for &slot in &g.slots {
                let t = &mut report.targets[slot];
                let stats = &self.state.streams[slot];
                t.active = true;
                t.connected = stats.live.load(Relaxed);
                t.failure = self.state.failures[slot].get().copied();
                if t.failure.is_some() {
                    t.connected = false;
                }
                t.retry = if t.connected || t.failure.is_some() {
                    None
                } else {
                    self.state.retries[slot].lock().ok().and_then(|r| *r)
                };
                t.service = live.services[slot];
                t.dropped = stats.dropped.load(Relaxed);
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

fn poll(tracks: &mut [Track<Option<Screen>>], state: &State) -> bool {
    let mut changed = false;
    for track in tracks {
        let Some(screen) = &mut track.value else {
            continue;
        };
        if !screen.closed() {
            if let Ok(new) = screen.acquire() {
                changed |= new;
                continue;
            }
        }
        track.value = None;
        let _ = state.notes.try_send(format!(
            "{} disconnected. Its layer is blank.",
            track.target.name
        ));
        changed = true;
    }
    changed
}

fn run(
    doc: &Studio,
    plan: Plan,
    dir: PathBuf,
    model: PathBuf,
    initial: Layers,
    commands: Receiver<Change>,
    state: Arc<State>,
) -> Result<(), String> {
    let mut targets = routes(doc, crate::secrets::read)?;
    let _media =
        Media::start().map_err(|_| "Install the Windows Media Feature Pack to capture video.")?;
    let groups = doc.groups();
    let fps = groups
        .iter()
        .map(|g| g.quality.fps)
        .max()
        .ok_or("Choose a recording or stream output.")?;
    // Drop video senders before joining sinks, including on early returns.
    let mut workers = Workers {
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
    let _ = state.encoder.set(card.name.clone());
    let cursor = if doc.cursor {
        crate::screen::CursorMode::Record
    } else {
        crate::screen::CursorMode::Hidden
    };
    let audio_pid = plan.audio_pid(doc);
    let mut tracks: Vec<Track<Option<Screen>>> = vec![];
    let sync =
        |plan: Plan, tracks: &mut Vec<Track<Option<Screen>>>, pace, switch: Option<&mut Switch>| {
            if !plan.missing.is_empty() {
                let _ = state
                    .notes
                    .try_send("A source needs reconnecting. Its layer is blank.".into());
            }
            plan.reconcile(tracks, switch, |target| {
                let input = Screen::open(&card.device, target, pace, cursor);
                if input.is_err() {
                    let _ = state
                        .notes
                        .try_send(format!("Cannot open {}. Its layer is blank.", target.name));
                }
                input.ok()
            });
        };
    sync(plan, &mut tracks, fps, None);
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
    let writers = Recorder::prepare(&dir, doc, &groups, &state.files, &state.notes)
        .map_err(|e| format!("Can’t record. {e}"))?;
    for ((g, video), writer) in groups.iter().zip(&mut videos).zip(writers) {
        if let (Some(i), Some(recorder)) = (g.recording, writer) {
            let stats = state.files[i].clone();
            stats.live.store(true, Relaxed);
            let rx = video
                .sinks
                .add_routed(stats.clone(), doc.outputs.record_track, None);
            let shared = state.clone();
            let full = doc.full;
            workers.start("disk", move || match recorder.run(rx) {
                Ok(Some(name)) => {
                    let _ = shared.saved[i].set(name);
                }
                Ok(None) => {
                    if full {
                        stats.failed.store(true, Relaxed);
                    }
                }
                Err(_) => {
                    stats.failed.store(true, Relaxed);
                    let _ = shared.notes.try_send(format!(
                        "File {} stopped. Check disk space and folder permissions.",
                        i + 1
                    ));
                }
            })?;
        }
    }
    for (g, v) in groups.iter().zip(&mut videos) {
        for &slot in &g.slots {
            let target = targets[slot].take().ok_or("Stream target is missing.")?;
            let d = &doc.outputs.streams[slot];
            let rx = v
                .sinks
                .add_routed(state.streams[slot].clone(), d.track, d.vod_track());
            let shared = state.clone();
            let q = g.quality;
            workers.start("stream", move || stream(target, slot, q, rx, shared))?;
        }
    }
    let clock = Instant::now();
    let _ = state.clock.set(clock);
    let source = capture_studio::sound::Routes::from_studio(doc, audio_pid);
    let (audio_tx, audio_rx) = bounded(16 * source.tracks.len());
    let ctrl = state.control.clone();
    let notes = state.notes.clone();
    let audio_rate = groups[0].quality.audio;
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
    let mut banners = None;
    if doc.outputs.active().next().is_some() && doc.audience.configured() {
        let shared = state.clone();
        let (tx, rx) = bounded(1);
        let pending = rx.clone();
        // One request at a time. Never block capture on the chat renderer
        // or accumulate old animation frames if composition falls behind.
        let (request, frames) = bounded(1);
        let settings = doc.audience.clone();
        let simulcast = capture_studio::audience::simulcast(doc);
        if workers
            .start("audience", move || {
                crate::watch::produce(shared, settings, simulcast, tx, pending, frames)
            })
            .is_ok()
        {
            banners = Some((rx, request));
        } else {
            let _ = state
                .notes
                .try_send("Couldn’t open chat and alerts.".into());
        }
    }
    let mut audience_warning = false;
    let mut transition = None;
    let mut next = 0;
    let mut last_hot = false;
    let mut startup_deadline = 8_000_000;
    let mut changed = true;
    let mut error = None;
    'capture: while !state.control.stop.load(Relaxed) {
        if videos.iter().all(|v| v.sinks.all_failed()) {
            // The individual worker failures survive join. Let Live::completion
            // report them even when there is no local recording or replay.
            break;
        }
        if let Ok(Change {
            plan,
            layers,
            mut switch,
        }) = commands.try_recv()
        {
            sync(
                plan,
                &mut tracks,
                if last_hot { 30 } else { fps },
                switch.as_mut(),
            );
            for (video, layer) in videos.iter_mut().zip(layers) {
                if video.scene(layer).is_err() {
                    error = Some("The GPU can’t apply this overlay.");
                    break 'capture;
                }
            }
            if let Some(effect) = switch.as_ref() {
                if videos.iter_mut().any(|v| v.begin_switch(effect).is_err()) {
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
            changed = true;
        }
        if let Some(tile) = banners.as_ref().and_then(|(rx, request)| {
            let ready = rx.try_recv().ok();
            let _ = request.try_send(());
            ready
        }) {
            for video in &mut videos {
                if video
                    .audience(tile.clone(), transition.as_ref().map(|t| &t.switch))
                    .is_err()
                    && !audience_warning
                {
                    audience_warning = true;
                    let _=state.notes.try_send("This GPU can’t add chat on every output. The private feed stays available.".into());
                }
            }
            changed = true;
        }
        let hot = state.control.hot.load(Relaxed);
        let pace = if hot { 30 } else { fps };
        if hot != last_hot {
            for screen in tracks.iter_mut().filter_map(|t| t.value.as_mut()) {
                screen.fps(pace);
            }
            last_hot = hot;
        }
        let now = clock.elapsed().as_micros() as u64;
        let step = 1_000_000 / pace as u64;
        next = if now > next + step {
            now + step
        } else {
            next + step
        };
        for video in &mut videos {
            if video.pump().is_err() {
                error = Some("Hardware encoding stopped. Check the graphics driver.");
                break 'capture;
            }
        }
        for a in audio_rx.try_iter().take(16) {
            for video in &mut videos {
                video.sinks.audio(a.track, a.us, a.bytes());
            }
        }
        changed |= poll(&mut tracks, &state);
        let progress = transition.as_mut().map(|timeline| {
            let ready = tracks
                .iter()
                .filter(|t| !t.layers.is_empty())
                .filter_map(|t| t.value.as_ref())
                .all(|s| s.texture.is_some());
            timeline.sample(Instant::now(), ready)
        });
        if progress == Some(1.) {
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
            if video.frame(now, &tracks, changed, hot, mix).is_err() {
                error = Some("The GPU could not encode this layout. Try fewer visible layers.");
                break 'capture;
            }
        }
        state.preview.publish(&tracks);
        changed = false;
        if videos.iter().all(Video::started) {
            state.stats.live.store(true, Relaxed);
        } else if recovering(&tracks) {
            // A desktop switch during startup can outlast the first keyframe timeout.
            startup_deadline = now + 8_000_000;
        } else if now > startup_deadline {
            error = Some("No video frames. Check the selected source and try again.");
            break;
        }
        let remaining = next.saturating_sub(clock.elapsed().as_micros() as u64);
        if remaining > 0 {
            thread::sleep(Duration::from_micros(remaining));
        }
    }
    state.control.stop.store(true, Relaxed);
    drop(tracks);
    for v in &mut videos {
        if v.end().is_err() {
            error.get_or_insert("The video encoder could not finish. Check the end of the video.");
        }
    }
    let until = Instant::now() + Duration::from_millis(600);
    let mut drained = false;
    while Instant::now() < until {
        for audio in audio_rx.try_iter() {
            for v in &mut videos {
                v.sinks.audio(audio.track, audio.us, audio.bytes());
            }
        }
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
    state: Arc<State>,
) {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
    let stats = &state.streams[slot];
    let stop = &state.control.stop;
    let result = target.publish_with_retries(q, &rx, stats, stop, |attempt, error| {
        if let Ok(mut retry) = state.retries[slot].lock() {
            *retry = Some((attempt, error));
        }
    });
    if let Ok(mut retry) = state.retries[slot].lock() {
        *retry = None;
    }
    if let Err(error) = result {
        let _ = state.failures[slot].set(error);
        stats.failed.store(true, Relaxed);
    }
}
