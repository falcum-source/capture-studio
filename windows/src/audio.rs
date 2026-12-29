//! WASAPI shared-mode 48 kHz stereo. An unsupported app endpoint never
//! falls back to the whole PC.
pub mod apps;
use crate::{
    hardware::Media,
    samples::{self, Inputs, Output},
};
use capture_studio::sound::routing::{app_name, AppLevels, Application, Mixes, TRACKS};
use capture_studio::sound::{Mixer, Pcm, Peaks, Routes, Settings, SAMPLES};
use crossbeam_channel::{bounded, Sender};
use std::{
    mem::{size_of, ManuallyDrop},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{implement, Interface, Result, PROPVARIANT},
    Win32::{
        Foundation::*,
        Media::{Audio::*, MediaFoundation::*},
        System::{Com::*, Variant::VT_BLOB},
    },
};

#[derive(Default)]
pub struct Control {
    pub cue: std::sync::Mutex<Option<Vec<i16>>>,
    pub stop: AtomicBool,
    pub hot: AtomicBool,
    pub settings: AtomicU32,
    pub tracks: AtomicU32,
    // At most one unconsumed device change. The sound thread owns the
    // WASAPI readers and keeps the existing AAC encoders and timeline.
    pub routes: std::sync::Mutex<Option<Routes>>,
    pub model_updated: AtomicBool,
    pub peaks: Peaks,
    pub app_levels: AppLevels,
    pub app_peaks: capture_studio::sound::AppPeaks,
}
pub struct AudioPacket {
    pub track: usize,
    pub us: u64,
    len: usize,
    data: [u8; 6144],
}
impl AudioPacket {
    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Ready(Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl {
    fn ActivateCompleted(&self, _: Option<&IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

unsafe fn app_client(pid: u32) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let mut raw = *PROPVARIANT::default().as_raw();
    raw.Anonymous.Anonymous.vt = VT_BLOB.0;
    raw.Anonymous.Anonymous.Anonymous.blob.cbSize =
        size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32;
    raw.Anonymous.Anonymous.Anonymous.blob.pBlobData = std::ptr::addr_of_mut!(params).cast();
    // The PROPVARIANT borrows stack data through activation. Never free it via CoTaskMemFree.
    let pv = ManuallyDrop::new(PROPVARIANT::from_raw(raw));
    let (tx, rx) = bounded(1);
    let callback: IActivateAudioInterfaceCompletionHandler = Ready(tx).into();
    let op = ActivateAudioInterfaceAsync(
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        &IAudioClient::IID,
        Some(&*pv),
        &callback,
    )?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| E_ABORT)?;
    let mut result = E_FAIL;
    let mut interface = None;
    op.GetActivateResult(&mut result, &mut interface)?;
    result.ok()?;
    interface.ok_or(E_NOINTERFACE)?.cast()
}

pub fn endpoints(mic: bool) -> Vec<(String, String)> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    unsafe {
        let list = (|| -> Result<IMMDeviceCollection> {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            devices.EnumAudioEndpoints(if mic { eCapture } else { eRender }, DEVICE_STATE_ACTIVE)
        })();
        let Ok(list) = list else { return Vec::new() };
        (0..list.GetCount().unwrap_or(0))
            .filter_map(|i| {
                let device = list.Item(i).ok()?;
                let ptr = device.GetId().ok()?;
                let id = ptr.to_string();
                CoTaskMemFree(Some(ptr.0.cast()));
                let label = device
                    .OpenPropertyStore(STGM_READ)
                    .ok()?
                    .GetValue(&PKEY_Device_FriendlyName)
                    .ok()?
                    .to_string();
                Some((id.ok()?, label))
            })
            .collect()
    }
}

struct Source {
    client: IAudioClient,
    reader: IAudioCaptureClient,
    queue: Pcm,
    id: Option<String>,
}
unsafe fn endpoint(mic: bool, id: &str) -> Result<(IAudioClient, String)> {
    let devices: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
    let flow = if mic { eCapture } else { eRender };
    let dev = if id.is_empty() {
        devices.GetDefaultAudioEndpoint(flow, eConsole)?
    } else {
        devices.GetDevice(&windows::core::HSTRING::from(id))?
    };
    let e: IMMEndpoint = dev.cast()?;
    if e.GetDataFlow()? != flow || dev.GetState()? != DEVICE_STATE_ACTIVE {
        return Err(E_INVALIDARG.into());
    }
    let ptr = dev.GetId()?;
    let actual = ptr.to_string();
    CoTaskMemFree(Some(ptr.0.cast()));
    Ok((dev.Activate(CLSCTX_ALL, None)?, actual?))
}
fn format_pcm() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 2,
        nSamplesPerSec: 48000,
        nAvgBytesPerSec: 192000,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}
struct Listen {
    client: IAudioClient,
    writer: IAudioRenderClient,
    capacity: u32,
}
impl Listen {
    unsafe fn open(route: &Routes, loopback: Option<&str>) -> Result<Self> {
        let (client, id) = endpoint(false, route.listen.as_deref().ok_or(E_INVALIDARG)?)?;
        if !route.monitor_safe(loopback, &id) {
            return Err(E_INVALIDARG.into());
        }
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            600_000,
            0,
            &format_pcm(),
            None,
        )?;
        let writer = client.GetService()?;
        let capacity = client.GetBufferSize()?;
        client.Start()?;
        Ok(Self {
            client,
            writer,
            capacity,
        })
    }
    unsafe fn play(&self, block: &[i16; SAMPLES]) -> Result<()> {
        let n = (SAMPLES / 2) as u32;
        // Never block the AAC thread waiting for the listening device.
        if self.client.GetCurrentPadding()? + n <= self.capacity {
            let data = self.writer.GetBuffer(n)?;
            std::ptr::copy_nonoverlapping(block.as_ptr().cast::<u8>(), data, SAMPLES * 2);
            self.writer.ReleaseBuffer(n, 0)?;
        }
        Ok(())
    }
}
impl Drop for Listen {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

impl Source {
    fn open(mic: bool, pid: Option<u32>, route: &Routes) -> Result<Self> {
        unsafe {
            let (client, id) = if let Some(pid) = pid {
                if pid == 0 {
                    return Err(E_INVALIDARG.into());
                }
                (app_client(pid)?, None)
            } else {
                let (c, id) = endpoint(
                    mic,
                    if mic {
                        &route.microphone
                    } else {
                        &route.desktop
                    },
                )?;
                (c, Some(id))
            };
            let format = format_pcm();
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                | if mic { 0 } else { AUDCLNT_STREAMFLAGS_LOOPBACK };
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &format, None)?;
            let reader = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                reader,
                queue: Pcm::default(),
                id,
            })
        }
    }
    fn next(&mut self, out: &mut [i16; SAMPLES]) -> Result<()> {
        self.poll()?;
        self.queue.pop(out);
        Ok(())
    }
    fn poll(&mut self) -> Result<()> {
        unsafe {
            for _ in 0..16 {
                if self.reader.GetNextPacketSize()? == 0 {
                    break;
                }
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags) = (0, 0);
                self.reader
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if frames == 0 {
                    break;
                }
                let mut count = frames as usize * 2;
                if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    while count != 0 {
                        let n = count.min(SAMPLES);
                        self.queue.push(&[0; SAMPLES][..n]);
                        count -= n;
                    }
                } else {
                    self.queue
                        .push(std::slice::from_raw_parts(data.cast::<i16>(), count));
                }
                self.reader.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}
impl Drop for Source {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

struct Aac {
    track: usize,
    mft: IMFTransform,
    inputs: Inputs,
    out: Output,
    scratch: Option<IMFMediaBuffer>,
    tx: Sender<AudioPacket>,
    pcm: [i16; 2048],
    used: usize,
    time: u64,
    previous: Option<u64>,
}
impl Aac {
    fn new(track: usize, rate: u32, tx: Sender<AudioPacket>) -> Result<Self> {
        unsafe {
            let mft: IMFTransform = CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER)?;
            let pcm = MFCreateMediaType()?;
            let aac = MFCreateMediaType()?;
            for ty in [&pcm, &aac] {
                ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)?;
                ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            }
            pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192000)?;
            aac.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            aac.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate / 8)?;
            aac.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            aac.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
            if mft.SetInputType(0, &pcm, 0).is_ok() {
                mft.SetOutputType(0, &aac, 0)?;
            } else {
                mft.SetOutputType(0, &aac, 0)?;
                mft.SetInputType(0, &pcm, 0)?;
            }
            let buffers = (0..6)
                .map(|_| MFCreateMemoryBuffer(4096))
                .collect::<Result<Vec<_>>>()?;
            let inputs = Inputs::new(buffers)?;
            let out = Output::new(&mft, 0, 8192)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                track,
                mft,
                inputs,
                out,
                scratch: None,
                tx,
                pcm: [0; 2048],
                used: 0,
                time: 0,
                previous: None,
            })
        }
    }
    fn read(&mut self) -> Result<()> {
        while let Some(sample) = self.out.read(&self.mft)? {
            let raw = unsafe { sample.GetSampleTime().unwrap_or((self.time * 10) as i64) };
            let us = (raw.max(0) as u64 / 10).max(self.previous.map_or(0, |t| t + 21_333));
            samples::with_bytes(&sample, &mut self.scratch, 8192, |data| {
                if data.is_empty() || data.len() > 6144 {
                    return;
                }
                let mut packet = AudioPacket {
                    track: self.track,
                    us,
                    len: data.len(),
                    data: [0; 6144],
                };
                packet.data[..data.len()].copy_from_slice(data);
                let _ = self.tx.try_send(packet);
                self.previous = Some(us);
            })?;
        }
        Ok(())
    }
    fn feed(&mut self, mut block: &[i16], mut us: u64) -> Result<()> {
        while !block.is_empty() {
            if self.used == 0 {
                self.time = us;
            }
            let n = (self.pcm.len() - self.used).min(block.len());
            self.pcm[self.used..self.used + n].copy_from_slice(&block[..n]);
            self.used += n;
            block = &block[n..];
            us += n as u64 * 1_000_000 / 96_000;
            if self.used != self.pcm.len() {
                break;
            }
            self.used = 0;
            let Some((_, sample)) = self.inputs.take()? else {
                continue;
            };
            unsafe {
                let b = sample.GetBufferByIndex(0)?;
                let mut dst = std::ptr::null_mut();
                b.Lock(&mut dst, None, None)?;
                std::ptr::copy_nonoverlapping(self.pcm.as_ptr().cast::<u8>(), dst, 4096);
                b.Unlock()?;
                b.SetCurrentLength(4096)?;
                sample.SetSampleTime((self.time * 10) as i64)?;
                sample.SetSampleDuration(213333)?;
                self.mft.ProcessInput(0, &sample, 0)?;
            }
            self.read()?;
        }
        Ok(())
    }
    fn finish(&mut self) -> Result<()> {
        // The mixer supplies 480 stereo frames per tick, AAC takes 1024.
        // Keep the original timestamp and only pad an incomplete final unit.
        if self.used != 0 {
            self.feed(&[0; 2048][..self.pcm.len() - self.used], self.time)?;
        }
        unsafe {
            self.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        }
        self.read()
    }
}

// Each process gets its own queue and noise-filter history. The same list
// drives idle metering, the settings test and actual capture.
struct Feed<'a> {
    mic: bool,
    pid: Option<u32>,
    app: Option<(usize, &'a Application)>,
    mask: u8,
    source: Option<Source>,
    mixer: Mixer,
    retry: Instant,
}
impl<'a> Feed<'a> {
    fn new(mic: bool, pid: Option<u32>, app: Option<(usize, &'a Application)>, mask: u8) -> Self {
        Self {
            mic,
            pid,
            app,
            mask,
            source: None,
            mixer: Mixer::default(),
            retry: Instant::now(),
        }
    }

    fn list(route: &'a Routes) -> Vec<Self> {
        let r = &route.routing;
        let mut feeds = vec![Self::new(true, None, None, r.microphone)];
        if r.apps_only {
            let roots = apps::resolve(&r.apps);
            // Bound the number of readers even for many instances of one app.
            for (i, app) in r.apps.iter().enumerate() {
                let mut found = false;
                for &(_, pid) in roots.iter().filter(|(index, _)| *index == i).take(4) {
                    feeds.push(Self::new(false, Some(pid), Some((i, app)), app.tracks));
                    found = true;
                }
                if !found {
                    feeds.push(Self::new(false, Some(0), Some((i, app)), app.tracks));
                }
            }
        } else {
            feeds.push(Self::new(
                false,
                route.selected_app.then_some(route.pid),
                None,
                r.device,
            ));
        }
        feeds
    }

    fn enabled(&self, s: Settings) -> bool {
        if self.mic {
            s.mic
        } else {
            s.device
        }
    }

    fn configure(&mut self, mut s: Settings, path: &Path) -> bool {
        s.mic &= self.mic;
        s.device &= !self.mic;
        self.mixer.configure(s, path)
    }

    fn open(&mut self, route: &Routes) {
        if let (Some(pid), Some((_, app))) = (self.pid, self.app) {
            if !apps::image(pid).is_some_and(|path| path.eq_ignore_ascii_case(&app.path)) {
                return;
            }
        }
        self.source = Source::open(self.mic, self.pid, route).ok();
    }

    fn unavailable(&self) -> String {
        if let Some((_, app)) = self.app {
            format!(
                "{} unavailable or overlapping another app. Its input is silent.",
                app_name(&app.path)
            )
        } else if self.mic {
            "Microphone unavailable. Check Audio settings and Windows permissions.".into()
        } else if self.pid.is_some() {
            "Selected app unavailable. Desktop sound stays off.".into()
        } else {
            "Device sound unavailable. Check your audio output.".into()
        }
    }
}

pub fn run(
    mut route: Routes,
    clock: Instant,
    rate: u32,
    path: &Path,
    control: Arc<Control>,
    notes: Sender<String>,
    tx: Sender<AudioPacket>,
) -> Result<()> {
    let mut listen: Option<Listen> = None;
    let _mf = Media::start()?;
    let mut encoders = route
        .tracks
        .iter()
        .map(|&track| Aac::new(track, rate, tx.clone()))
        .collect::<Result<Vec<_>>>()?;
    let mut mixes = Mixes::new(&route.tracks);
    let mut subscribed = route.tracks.iter().fold(0u32, |mask, &i| mask | (1 << i));
    let mut cue = capture_studio::audience::sound::Cue::default();
    let timer = capture_studio::pacing::CaptureTimer::default();
    let mut inputs = Feed::list(&route);
    let mut alert_mask = route.routing.alerts;
    let mut last = None;
    let mut us = 0;
    while !control.stop.load(Relaxed) {
        // A virtual camera can be the only remaining output. Release the
        // readers and AAC transforms until a file or stream subscribes again.
        if control.tracks.load(Relaxed) == 0 {
            if last.take().is_some() {
                listen = None;
                for input in &mut inputs {
                    input.source = None;
                }
                encoders.clear();
                subscribed = 0;
                cue = Default::default();
            }
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        // Take input changes and the corresponding levels together. Release
        // the lock before opening devices or processing a single sample.
        let (next, s, trims) = {
            let mut slot = control.routes.lock().unwrap_or_else(|e| e.into_inner());
            (
                slot.take(),
                Settings::load(&control.settings, control.hot.load(Relaxed)),
                control.app_levels.load(),
            )
        };
        if let Some(mut next) = next {
            alert_mask = next.routing.alerts;
            if next.needs_new_readers(&route) {
                drop(inputs);
                listen = None;
                route = next;
                inputs = Feed::list(&route);
                last = None;
            } else {
                for input in &mut inputs {
                    input.mask = if input.mic {
                        next.routing.microphone
                    } else if let Some((i, _)) = input.app {
                        next.routing.apps[i].tracks
                    } else {
                        next.routing.device
                    };
                }
            }
        }
        if last != Some(s) || control.model_updated.swap(false, Relaxed) {
            let previous = last.unwrap_or_default();
            if s.device && !previous.device && inputs.len() == 1 {
                let _ = notes
                    .try_send("No apps selected. Only microphone and alert audio can play.".into());
            }
            for input in &mut inputs {
                if !input.enabled(s) {
                    input.source = None;
                } else if !input.enabled(previous) {
                    if control.stop.load(Relaxed) {
                        return Ok(());
                    }
                    input.open(&route);
                    if input.source.is_none() {
                        let _ = notes.try_send(input.unavailable());
                    }
                }
                if !input.configure(s, path) {
                    let _ = notes.try_send(
                        "Using standard noise cancelling until the download finishes.".into(),
                    );
                }
            }
            if last.is_none() || previous.mic != s.mic || previous.device != s.device {
                listen = None;
                if route.listen.is_some() && inputs[0].source.is_some() {
                    let loopback = inputs[1..]
                        .iter()
                        .find_map(|f| f.source.as_ref()?.id.as_deref());
                    listen = unsafe { Listen::open(&route, loopback) }.ok();
                    if listen.is_none() {
                        let _=notes.try_send("Mic monitoring off. Choose an available output separate from desktop capture.".into());
                    }
                }
            }
            last = Some(s);
        }
        let now = clock.elapsed().as_micros() as u64;
        if now > us + 100_000 {
            us = now.saturating_sub(10_000);
        }
        if now < us + 10_000 {
            timer.sleep(us + 10_000 - now);
            continue;
        }
        let requested = control.tracks.load(Relaxed);
        if requested != subscribed {
            // Keep each retained AAC encoder and its pending PCM. Only a
            // newly subscribed mix starts at the current session timestamp.
            encoders.retain(|e| requested & (1 << e.track) != 0);
            for track in 0..TRACKS {
                if requested & (1 << track) != 0 && !encoders.iter().any(|e| e.track == track) {
                    match Aac::new(track, rate, tx.clone()) {
                        Ok(encoder) => encoders.push(encoder),
                        Err(_) => {
                            let _ = notes.try_send(format!(
                                "Audio track {} unavailable. This mix is silent.",
                                track + 1
                            ));
                        }
                    }
                }
            }
            mixes = Mixes::new(&encoders.iter().map(|e| e.track).collect::<Vec<_>>());
            subscribed = requested;
        }
        let mut levels = [0; 2];
        for input in &mut inputs {
            let Some(source) = &mut input.source else {
                continue;
            };
            let mut block = [0; SAMPLES];
            if source.next(&mut block).is_err() {
                input.source = None;
                let _ = notes.try_send(input.unavailable());
                continue;
            }
            if input.mic {
                levels[1] = input
                    .mixer
                    .route_mic(block, s, input.mask, &mut mixes, |voice| {
                        if listen
                            .as_ref()
                            .is_some_and(|l| unsafe { l.play(voice).is_err() })
                        {
                            listen = None;
                            let _ = notes.try_send(
                                "Listening device disconnected. Capture continues.".into(),
                            );
                        }
                    });
            } else {
                let trim = input.app.map_or(100, |(i, _)| trims[i]);
                let peak = input
                    .mixer
                    .route_app(block, s, input.mask, &mut mixes, trim);
                levels[0] = levels[0].max(peak);
                if let Some((i, _)) = input.app {
                    control.app_peaks.add_channel(i, peak);
                }
            }
        }
        control.peaks.add(levels);
        if let Some(next) = control.cue.try_lock().ok().and_then(|mut slot| slot.take()) {
            cue.start(next);
        }
        if cue.playing() {
            let mut alerts = [0; SAMPLES];
            cue.mix(&mut alerts);
            mixes.add(alert_mask, &alerts, 100);
        }
        for ((_, block), encoder) in mixes.drain().zip(&mut encoders) {
            encoder.feed(&block, us)?;
        }
        us += 10_000;
    }
    for encoder in &mut encoders {
        encoder.finish()?;
    }
    Ok(())
}

/// Read the same inputs as capture, without starting an encoder or playing
/// the mic through the listening output. A settings test isolates one track.
pub struct Meter {
    pub control: Arc<Control>,
    worker: Option<thread::JoinHandle<bool>>,
}
impl Meter {
    pub fn start(
        route: Routes,
        settings: Settings,
        test: bool,
        model: std::path::PathBuf,
    ) -> std::io::Result<Self> {
        let control = Arc::<Control>::default();
        settings.store(&control.settings);
        control.app_levels.store(&route.routing);
        let state = control.clone();
        let worker = thread::Builder::new()
            .name("audio-levels".into())
            .spawn(move || {
                let Ok(_media) = Media::start() else {
                    return false;
                };
                let mut inputs = Feed::list(&route);
                if test && settings.device && inputs.len() == 1 {
                    return false;
                }
                let mut last = None;
                let mut next = Instant::now();
                let mut deadline = None;
                while !state.stop.load(Relaxed) {
                    if deadline.is_some_and(|end| Instant::now() >= end) {
                        break;
                    }
                    let settings = Settings::load(&state.settings, false);
                    if last != Some(settings) || state.model_updated.swap(false, Relaxed) {
                        for input in &mut inputs {
                            input.configure(settings, &model);
                        }
                        last = Some(settings);
                    }
                    let trims = state.app_levels.load();
                    for feed in &mut inputs {
                        if !feed.enabled(settings) {
                            feed.source = None;
                            feed.retry = next;
                            continue;
                        }
                        if feed.source.is_none() {
                            if next < feed.retry {
                                continue;
                            }
                            // App loopback activation can take seconds. Don't
                            // open another input if the mixer closed meanwhile.
                            if state.stop.load(Relaxed) {
                                return true;
                            }
                            feed.open(&route);
                        }
                        if let Some(input) = &mut feed.source {
                            if input.poll().is_ok() {
                                let trim = feed.app.map_or(100, |(i, _)| trims[i]);
                                let peak = feed.mixer.meter_source(
                                    feed.mic as usize,
                                    &mut input.queue,
                                    settings,
                                    &state.peaks,
                                    trim,
                                );
                                if let (Some((i, _)), Some(value)) = (feed.app, peak) {
                                    state.app_peaks.add_channel(i, value);
                                }
                                continue;
                            }
                        }
                        if test {
                            return false;
                        }
                        // A missing endpoint must not disable the other meter.
                        feed.source = None;
                        feed.retry = Instant::now() + Duration::from_secs(3);
                    }
                    if test && deadline.is_none() {
                        deadline = Some(Instant::now() + Duration::from_secs(10));
                    }
                    // The queues are drained. Skip missed polls after a stall.
                    let now = Instant::now();
                    next = (next + Duration::from_millis(10)).max(now);
                    thread::sleep(next.saturating_duration_since(now));
                }
                true
            })?;
        Ok(Self {
            control,
            worker: Some(worker),
        })
    }
    pub fn result(&mut self) -> Option<bool> {
        if self.worker.as_ref()?.is_finished() {
            return Some(self.worker.take()?.join().unwrap_or(false));
        }
        None
    }
}
impl Drop for Meter {
    fn drop(&mut self) {
        self.control.stop.store(true, Relaxed);
    }
}
