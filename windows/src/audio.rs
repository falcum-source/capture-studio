//! WASAPI shared-mode 48 kHz stereo. App loopback is opt-in by selecting
//! a window. An unsupported app endpoint never falls back to the whole PC.
use crate::{
    hardware::Media,
    samples::{self, Inputs, Output},
};
use capture_studio::sound::{Mixer, Pcm, Settings, SAMPLES};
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
    pub model_updated: AtomicBool,
}
pub struct AudioPacket {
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

pub fn microphones() -> Vec<(String, String)> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    unsafe {
        let list = (|| -> Result<IMMDeviceCollection> {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
        })();
        let Ok(list) = list else { return Vec::new() };
        (0..list.GetCount().unwrap_or(0).min(128))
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
}
impl Source {
    fn open(mic: bool, pid: u32, microphone: &str) -> Result<Self> {
        unsafe {
            let client: IAudioClient = if !mic && pid != 0 {
                app_client(pid)?
            } else {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
                let dev = if mic && !microphone.is_empty() {
                    let dev = devices.GetDevice(&windows::core::HSTRING::from(microphone))?;
                    let endpoint: IMMEndpoint = dev.cast()?;
                    if endpoint.GetDataFlow()? != eCapture {
                        return Err(E_INVALIDARG.into());
                    }
                    dev
                } else {
                    devices
                        .GetDefaultAudioEndpoint(if mic { eCapture } else { eRender }, eConsole)?
                };
                dev.Activate(CLSCTX_ALL, None)?
            };
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 2,
                nSamplesPerSec: 48000,
                nAvgBytesPerSec: 192000,
                nBlockAlign: 4,
                wBitsPerSample: 16,
                cbSize: 0,
            };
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
            })
        }
    }
    fn next(&mut self, out: &mut [i16; SAMPLES]) -> Result<()> {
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
        self.queue.pop(out);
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
    mft: IMFTransform,
    inputs: Inputs,
    out: Output,
    scratch: IMFMediaBuffer,
    tx: Sender<AudioPacket>,
    pcm: [i16; 2048],
    used: usize,
    time: u64,
    previous: Option<u64>,
}
impl Aac {
    fn new(rate: u32, tx: Sender<AudioPacket>) -> Result<Self> {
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
            let scratch = MFCreateMemoryBuffer(8192)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                mft,
                inputs,
                out,
                scratch,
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
            samples::with_bytes(&sample, &self.scratch, |data| {
                if data.is_empty() || data.len() > 6144 {
                    return;
                }
                let mut packet = AudioPacket {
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

pub fn run(
    source: (u32, String),
    clock: Instant,
    rate: u32,
    path: &Path,
    control: Arc<Control>,
    notes: Sender<String>,
    tx: Sender<AudioPacket>,
) -> Result<()> {
    let (pid, microphone) = source;
    let _mf = Media::start()?;
    let mut aac = Aac::new(rate, tx)?;
    let mut mixer = Mixer::default();
    let mut cue = capture_studio::audience::sound::Cue::default();
    let mut inputs: [Option<Source>; 2] = [None, None];
    let mut last = None;
    let mut us = 0;
    while !control.stop.load(Relaxed) {
        let s = Settings::load(&control.settings, control.hot.load(Relaxed));
        if last != Some(s) || control.model_updated.swap(false, Relaxed) {
            let previous = last.unwrap_or_default();
            for (i, on) in [s.device, s.mic].into_iter().enumerate() {
                if !on {
                    inputs[i] = None;
                } else if ![previous.device, previous.mic][i] {
                    inputs[i] = Source::open(i == 1, pid, &microphone).ok();
                    if inputs[i].is_none() {
                        let _ = notes.try_send(
                            if i == 1 {
                                "Microphone unavailable. Check Audio settings and Windows permissions."
                            } else if pid != 0 {
                                "App sound unavailable. No other apps are being recorded."
                            } else {
                                "Device sound unavailable. Check your audio output."
                            }
                            .into(),
                        );
                    }
                }
            }
            if !mixer.configure(s, path) {
                let _ = notes.try_send(
                    "Using standard noise cancelling until the download finishes.".into(),
                );
            }
            last = Some(s);
        }
        let now = clock.elapsed().as_micros() as u64;
        if now > us + 100_000 {
            us = now.saturating_sub(10_000);
        }
        if now < us + 10_000 {
            thread::sleep(Duration::from_micros(us + 10_000 - now));
            continue;
        }
        let mut blocks = [[0; SAMPLES]; 2];
        for i in 0..2 {
            if let Some(source) = &mut inputs[i] {
                if source.next(&mut blocks[i]).is_err() {
                    inputs[i] = None;
                    let _ = notes.try_send(
                        "Audio device disconnected. Toggle its switch to reconnect.".into(),
                    );
                }
            }
        }
        let [device, mic] = blocks;
        let mut block = mixer.mix(device, mic, s);
        if let Some(next) = control.cue.try_lock().ok().and_then(|mut slot| slot.take()) {
            cue.start(next);
        }
        cue.mix(&mut block);
        aac.feed(&block, us)?;
        us += 10_000;
    }
    aac.finish()
}
