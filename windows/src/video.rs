//! Single hardware H.264 transform per unique format. All per-frame storage
//! is reserved before capture. Poll async MFT events without blocking WGC.
use crate::{
    gpu::Processor,
    hardware::Encoder,
    samples::{self, Output},
};
use capture_studio::{
    media::{Avc, Bandwidth, Counters, Kind, Pipe, RateCap},
    outputs::Group,
    studio::Quality,
};
use std::sync::{atomic::Ordering::Relaxed, Arc};
use tiny_skia::Pixmap;
use windows::{
    core::{Interface, Result},
    Graphics::SizeInt32,
    Win32::{Foundation::*, Graphics::Direct3D11::*, Media::MediaFoundation::*},
};

pub struct Video {
    enc: Encoder,
    events: Option<IMFMediaEventGenerator>,
    need: u32,
    out: Output,
    scratch: IMFMediaBuffer,
    device: ID3D11Device,
    gpu: Processor,
    layer: Option<Pixmap>,
    tile: Option<Arc<capture_studio::audience::Tile>>,
    streaming: bool,
    q: Quality,
    interval: u64,
    next: u64,
    last_input: u64,
    last_idr: Option<u64>,
    requested: bool,
    dirty: bool,
    force_after: u64,
    last_pts: Option<u64>,
    avc: Avc,
    cap: RateCap,
    rate: Bandwidth,
    pub sinks: Vec<Pipe>,
    stats: Arc<Counters>,
    pub drained: bool,
}
impl Video {
    pub fn new(
        device: &ID3D11Device,
        size: SizeInt32,
        enc: Encoder,
        group: &Group,
        layer: Option<Pixmap>,
        stats: Arc<Counters>,
    ) -> Result<Self> {
        let q = group.quality;
        let mut gpu = Processor::new(device, size, q)?;
        gpu.layer(layer.as_ref())?;
        let events = unsafe {
            if enc
                .mft
                .GetAttributes()?
                .GetUINT32(&MF_TRANSFORM_ASYNC)
                .unwrap_or(0)
                != 0
            {
                Some(enc.mft.cast()?)
            } else {
                None
            }
        };
        let out = Output::new(&enc.mft, enc.output, 4 * 1024 * 1024)?;
        let scratch = unsafe { MFCreateMemoryBuffer(8 * 1024 * 1024)? };
        Ok(Self {
            enc,
            events,
            need: 0,
            out,
            scratch,
            device: device.clone(),
            gpu,
            layer,
            tile: None,
            streaming: !group.slots.is_empty(),
            interval: if group.slots.is_empty() {
                4_000_000
            } else {
                2_000_000
            },
            q,
            next: 0,
            last_input: 0,
            last_idr: None,
            requested: true,
            dirty: true,
            force_after: 0,
            last_pts: None,
            avc: Avc::default(),
            cap: RateCap::default(),
            rate: Bandwidth::new(q.bitrate),
            sinks: Vec::with_capacity(4),
            stats,
            drained: false,
        })
    }

    pub fn scene(&mut self, layer: Option<Pixmap>) -> Result<()> {
        self.gpu.layer(layer.as_ref())?;
        self.layer = layer;
        if self.gpu.audience(self.tile.as_deref()).is_err() {
            self.tile = None;
        }
        self.requested = true;
        Ok(())
    }

    pub fn audience(&mut self, tile: Option<Arc<capture_studio::audience::Tile>>) -> Result<()> {
        if self.streaming {
            self.tile = None;
            self.gpu.audience(tile.as_deref())?;
            self.tile = tile;
            self.dirty = true;
        }
        Ok(())
    }

    fn send(&mut self, s: &IMFSample) -> Result<()> {
        if self.avc.config.is_empty() {
            unsafe {
                if let Ok(ty) = self.enc.mft.GetOutputCurrentType(self.enc.output) {
                    let mut data = [0u8; 8192];
                    let mut len = 0;
                    if ty
                        .GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut data, Some(&mut len))
                        .is_ok()
                    {
                        self.avc.sequence(&data[..len as usize]);
                    }
                }
            }
        }
        let ok = samples::with_bytes(s, &self.scratch, |data| self.avc.parse(data))?;
        if !ok {
            for sink in &mut self.sinks {
                sink.wait_for_key();
            }
            self.requested = true;
            self.stats.dropped.fetch_add(1, Relaxed);
            return Ok(());
        }
        if self.avc.sample.is_empty() {
            return Ok(());
        }
        if self.avc.config.is_empty() {
            self.requested = true;
            return Err(MF_E_INVALIDMEDIATYPE.into());
        }
        let (us, duration) = unsafe {
            let time = s
                .GetSampleTime()
                .ok()
                .filter(|v| *v >= 0)
                .map(|v| v as u64 / 10)
                .unwrap_or(self.last_input);
            let d = s.GetSampleDuration().unwrap_or_default();
            (
                time,
                if d > 0 {
                    (d / 10).clamp(1, 1_000_000) as u32
                } else {
                    1_000_000 / self.q.fps
                },
            )
        };
        let us = us.max(self.last_pts.map_or(0, |t| t + 1));
        self.last_pts = Some(us);
        let key = self.avc.key;
        if key {
            self.last_idr = Some(us);
        }
        let data = &self.avc.sample;
        self.cap.sent(data.len(), key);
        self.stats.sent.fetch_add(data.len() as u64, Relaxed);
        for pipe in &mut self.sinks {
            if !pipe.stats.live.load(Relaxed) || pipe.stats.failed.load(Relaxed) {
                continue;
            }
            if key && !pipe.send(Kind::Config, us, 0, &self.avc.config) {
                continue;
            }
            pipe.send(
                if key { Kind::Key } else { Kind::Video },
                us,
                duration,
                data,
            );
        }
        Ok(())
    }

    fn read(&mut self) -> Result<bool> {
        let s = match self.out.read(&self.enc.mft) {
            Ok(None) => return Ok(false),
            Ok(Some(s)) => s,
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                let id = self.enc.output;
                unsafe {
                    let t = self.enc.mft.GetOutputAvailableType(id, 0)?;
                    if t.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_H264 {
                        return Err(e);
                    }
                    self.enc.mft.SetOutputType(id, &t, 0)?;
                }
                self.out = Output::new(&self.enc.mft, id, 4 * 1024 * 1024)?;
                self.requested = true;
                return Ok(true);
            }
            Err(e) => return Err(e),
        };
        self.send(&s)?;
        Ok(true)
    }

    pub fn pump(&mut self) -> Result<()> {
        if let Some(events) = self.events.clone() {
            for _ in 0..32 {
                unsafe {
                    let event = match events.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                        Ok(event) => event,
                        Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => break,
                        Err(e) => return Err(e),
                    };
                    #[allow(non_upper_case_globals)] // SDK event identifiers
                    match MF_EVENT_TYPE(event.GetType()? as i32) {
                        METransformNeedInput => self.need = (self.need + 1).min(16),
                        METransformHaveOutput => {
                            self.read()?;
                        }
                        METransformDrainComplete => self.drained = true,
                        MEError => {
                            event.GetStatus()?.ok()?;
                            return Err(E_FAIL.into());
                        }
                        _ => {}
                    }
                }
            }
        } else {
            for _ in 0..16 {
                if !self.read()? {
                    break;
                }
            }
        }
        Ok(())
    }
    pub fn end(&mut self) -> Result<()> {
        unsafe {
            self.enc
                .mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, self.enc.input as usize)?;
            self.enc.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        }
        self.pump()?;
        if self.events.is_none() {
            self.drained = true;
        }
        Ok(())
    }
    pub fn audio(&mut self, us: u64, data: &[u8]) {
        for pipe in &mut self.sinks {
            if pipe.stats.live.load(Relaxed) && !pipe.stats.failed.load(Relaxed) {
                pipe.send(Kind::Audio, us, 21_333, data);
            }
        }
    }

    fn skip(&self) {
        self.stats.dropped.fetch_add(1, Relaxed);
    }

    pub fn frame(
        &mut self,
        now: u64,
        image: &ID3D11Texture2D,
        size: SizeInt32,
        pointer: Option<&crate::screen::Pointer>,
        changed: bool,
        hot: bool,
    ) -> Result<()> {
        self.dirty |= changed;
        let fps = if hot { 30 } else { self.q.fps };
        let delta = 1_000_000 / fps as u64;
        if now + 1000 < self.next {
            return Ok(());
        }
        self.next = if now > self.next + delta {
            now + delta
        } else {
            self.next + delta
        };
        let mut busy = false;
        for sink in &self.sinks {
            if sink.stats.failed.load(Relaxed) {
                continue;
            }
            busy |= sink.busy();
            self.requested |= sink.stats.request_key.swap(false, Relaxed);
        }
        let limit = self.rate.update(now, busy, hot);
        let room = self.cap.allow(now, limit);
        let rate = self.cap.ceiling(limit);
        if self.enc.rate.refused(now, rate, |value| unsafe {
            self.enc
                .api
                .SetValue(&CODECAPI_AVEncCommonMeanBitRate, &value.into())
                .is_ok()
        }) {
            self.stats.rate_refusals.fetch_add(1, Relaxed);
        }
        if self
            .last_idr
            .is_none_or(|last| now.saturating_sub(last) + 1000 >= self.interval)
            && now >= self.force_after
        {
            self.requested = true;
        }
        if !self.dirty && !self.requested && now.saturating_sub(self.last_input) < 1_000_000 {
            return Ok(());
        }
        if !room || (self.events.is_some() && self.need == 0) {
            self.skip();
            return Ok(());
        }
        if self.gpu.size != size {
            let mut gpu = Processor::new(&self.device, size, self.q)?;
            gpu.layer(self.layer.as_ref())?;
            if gpu.audience(self.tile.as_deref()).is_err() {
                self.tile = None;
            }
            self.gpu = gpu;
            self.requested = true;
        }
        let Some(s) = self.gpu.convert(image, pointer)? else {
            self.skip();
            return Ok(());
        };
        unsafe {
            s.SetSampleTime((now * 10) as i64)?;
            s.SetSampleDuration((delta * 10) as i64)?;
            if self.requested {
                let _ = self
                    .enc
                    .api
                    .SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &1u32.into());
            }
            let mut result = self.enc.mft.ProcessInput(self.enc.input, &s, 0);
            if self.events.is_none()
                && result
                    .as_ref()
                    .is_err_and(|e| e.code() == MF_E_NOTACCEPTING)
            {
                self.pump()?;
                result = self.enc.mft.ProcessInput(self.enc.input, &s, 0);
            }
            if let Err(e) = result {
                if e.code() == MF_E_NOTACCEPTING {
                    self.skip();
                    return Ok(());
                }
                return Err(e);
            }
        }
        if self.requested {
            self.force_after = now + 350_000;
        }
        self.requested = false;
        self.dirty = false;
        self.last_input = now;
        self.need = self.need.saturating_sub(1);
        if self.events.is_none() {
            self.pump()?;
        }
        Ok(())
    }
    pub fn started(&self) -> bool {
        self.last_idr.is_some()
    }
}
