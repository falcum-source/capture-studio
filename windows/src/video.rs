//! Single hardware transform per unique format. Reuse buffers across frames.
//! Poll async MFT events without blocking WGC.
use crate::{
    gpu::Processor,
    hardware::Encoder,
    samples::{self, Output},
    visual_stack::ChangedLayers,
};
use capture_studio::editor::Artwork;
use capture_studio::{
    codec::Bitstream,
    media::{Bandwidth, Counters, Fanout, Kind, RateCap},
    outputs::Group,
    pacing::{Cadence, CaptureTick, Keyframes, StreamMode, StreamTuning},
    studio::Quality,
    transition::Switch,
};
use std::sync::{atomic::Ordering::Relaxed, Arc};
use windows::{
    core::{Interface, Result},
    Win32::{Foundation::*, Graphics::Direct3D11::*, Media::MediaFoundation::*},
};

enum DropReason {
    Late,
    Limited,
    Busy,
    Invalid,
}

pub struct Video {
    enc: Encoder,
    events: Option<IMFMediaEventGenerator>,
    need: u32,
    out: Output,
    scratch: Option<IMFMediaBuffer>,
    gpu: Processor,
    layer: Arc<[Artwork]>,
    tile: crate::watch::Banner,
    streaming: bool,
    q: Quality,
    cadence: Cadence,
    tuning: StreamTuning,
    last_input: u64,
    keys: Keyframes,
    dirty: bool,
    last_pts: Option<u64>,
    bitstream: Bitstream,
    cap: RateCap,
    rate: Bandwidth,
    pub sinks: Fanout,
    pub meter: Arc<Counters>,
    stats: Arc<Counters>,
    pub drained: bool,
}
impl Video {
    pub fn new(
        device: &ID3D11Device,
        enc: Encoder,
        group: &Group,
        layer: Arc<[Artwork]>,
        stats: Arc<Counters>,
    ) -> std::result::Result<Self, String> {
        let q = group.quality;
        let failed = |stage: &str, err: windows::core::Error| {
            format!(
                "{stage} failed at {}×{} (0x{:08X}). Run PC check.",
                q.width,
                q.height,
                err.code().0
            )
        };
        let mut gpu = Processor::new(device, q).map_err(|e| failed("GPU setup", e))?;
        gpu.scene(&layer).map_err(|e| failed("Scene setup", e))?;
        let events = unsafe {
            if enc
                .mft
                .GetAttributes()
                .map_err(|e| failed("Encoder settings", e))?
                .GetUINT32(&MF_TRANSFORM_ASYNC)
                .unwrap_or(0)
                != 0
            {
                Some(enc.mft.cast().map_err(|e| failed("Encoder events", e))?)
            } else {
                None
            }
        };
        let out = Output::new(&enc.mft, enc.output, 4 * 1024 * 1024)
            .map_err(|e| failed("Encoder output", e))?;
        Ok(Self {
            enc,
            events,
            need: 0,
            out,
            scratch: None,
            gpu,
            layer,
            tile: None,
            streaming: !group.slots.is_empty(),
            q,
            cadence: Cadence::default(),
            tuning: StreamTuning::default(),
            last_input: 0,
            keys: Keyframes::default(),
            dirty: true,
            last_pts: None,
            bitstream: Bitstream::new(group.codec),
            cap: RateCap::new(!group.slots.is_empty()),
            rate: Bandwidth::new(q.bitrate),
            sinks: Fanout::new(q.bitrate),
            meter: Arc::default(),
            stats,
            drained: false,
        })
    }

    // Exercise the same BGRA input and NV12 output as capture, with no
    // desktop, camera or sinks. Never submit the test frame to the encoder.
    pub fn check_frame(&mut self) -> bool {
        matches!(self.gpu.convert(&[], &[], None, true), Ok(Some(_)))
    }

    pub fn configure(&mut self, tier: usize, sessions: usize) {
        self.tuning.configure(tier.min(self.enc.tier), sessions);
    }

    pub fn set_streaming(&mut self, streaming: bool) {
        if self.streaming == streaming {
            return;
        }
        self.streaming = streaming;
        let seconds = if streaming { 2 } else { 4 };
        // Some drivers accept a runtime GOP change, others only permit
        // per-frame key requests. Keep the time-based request path below.
        unsafe {
            let _ = self
                .enc
                .api
                .SetValue(&CODECAPI_AVEncMPVGOPSize, &(self.q.fps * seconds).into());
        }
        // A newly attached publisher gets its own upload budget. A recording
        // left behind after disconnect must not inherit network congestion.
        self.cap = RateCap::new(streaming);
        self.rate = Bandwidth::new(self.q.bitrate);
        if !streaming {
            self.tile = None;
            self.gpu.finish_switch();
            let _ = self.gpu.audience(&self.layer, None, [true; 2]);
        }
        self.dirty = true;
        self.keys.request();
    }

    pub fn begin_switch(&mut self, switch: &Switch) -> Result<()> {
        self.gpu.begin_switch(switch, self.tile.clone())
    }

    pub fn finish_switch(&mut self) {
        self.gpu.finish_switch();
        self.dirty = true;
    }

    pub fn prepare_edit(
        &mut self,
        layer: &[Artwork],
        plan: &crate::screen::Plan,
    ) -> Result<crate::gpu::PreparedScene> {
        self.gpu.prepare_edit(layer, plan)
    }

    pub fn scene(&mut self, layer: Arc<[Artwork]>) -> Result<()> {
        self.gpu.scene(&layer)?;
        self.update_layers(layer);
        Ok(())
    }

    pub fn apply_scene(&mut self, layer: Arc<[Artwork]>, prepared: crate::gpu::PreparedScene) {
        self.gpu.apply_scene(prepared);
        self.update_layers(layer);
    }

    fn update_layers(&mut self, layer: Arc<[Artwork]>) {
        // Edits invalidate the composite, not the decoder reference chain.
        // Forcing an IDR for each transform or visibility change wastes the
        // motion budget and can exhaust the half-second upload allowance.
        self.finish_switch();
        self.layer = layer;
        // A failed upload must not stop capture. Keep the latest tile so
        // a future edit can retry it and a privacy change can still clear it.
        let _ = self
            .gpu
            .audience(&self.layer, self.tile.as_deref(), [true; 2]);
    }

    pub fn audience(&mut self, tile: crate::watch::Banner, switch: Option<&Switch>) -> Result<()> {
        // A separate local-only recording must never acquire stream-only feeds.
        if !self.streaming || (tile.is_none() && self.tile.is_none()) {
            return Ok(());
        }
        // Cache the new permission decision even when this scene has no feed.
        // Never restore a previously public tile after an upload failed.
        let changes =
            capture_studio::audience::Tiles::changes(self.tile.as_deref(), tile.as_deref());
        self.tile = tile;
        // Even when a transition upload fails, clear revoked tiles from
        // the ordinary composite before it becomes visible again.
        let transition = switch.map_or(Ok(()), |s| self.gpu.switch_tiles(s, self.tile.clone()));
        if self
            .layer
            .iter()
            .any(|layer| matches!(layer, Artwork::Live(feed, ..) if changes[*feed as usize]))
        {
            self.dirty = true;
            self.gpu
                .audience(&self.layer, self.tile.as_deref(), changes)?;
        }
        transition
    }

    fn send(&mut self, s: &IMFSample) -> Result<()> {
        if self.bitstream.config().is_empty() {
            unsafe {
                if let Ok(ty) = self.enc.mft.GetOutputCurrentType(self.enc.output) {
                    let mut data = [0u8; 8192];
                    let mut len = 0;
                    if ty
                        .GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut data, Some(&mut len))
                        .is_ok()
                    {
                        self.bitstream.sequence(&data[..len as usize]);
                    }
                }
            }
        }
        let ok = samples::with_bytes(s, &mut self.scratch, 8 * 1024 * 1024, |data| {
            self.bitstream.parse(data)
        })?;
        if !ok {
            self.sinks.wait_for_key();
            self.keys.request();
            self.skip(DropReason::Invalid, 1);
            return Ok(());
        }
        let (data, key) = self.bitstream.sample();
        if data.is_empty() {
            return Ok(());
        }
        if self.bitstream.config().is_empty() {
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
        if key {
            self.keys.received(us);
            self.meter.keyframes.fetch_add(1, Relaxed);
        }
        self.cap.sent(data.len(), key);
        self.stats.sent.fetch_add(data.len() as u64, Relaxed);
        self.meter.sent.fetch_add(data.len() as u64, Relaxed);
        self.meter.frames.fetch_add(1, Relaxed);
        if key {
            self.sinks
                .send(Kind::Config, us, 0, self.bitstream.config());
        }
        self.sinks.send(
            if key { Kind::Key } else { Kind::Video },
            us,
            duration,
            data,
        );
        Ok(())
    }

    fn read(&mut self) -> Result<bool> {
        let s = match self.out.read(&self.enc.mft) {
            Ok(None) => return Ok(false),
            Ok(Some(s)) => s,
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                let id = self.enc.output;
                unsafe {
                    let codec = self.bitstream.codec();
                    let mut i = 0;
                    loop {
                        let ty = self.enc.mft.GetOutputAvailableType(id, i)?;
                        if ty.GetGUID(&MF_MT_SUBTYPE)? == crate::hardware::subtype(codec) {
                            self.enc.mft.SetOutputType(id, &ty, 0)?;
                            self.bitstream = Bitstream::new(codec);
                            self.sinks.wait_for_key();
                            break;
                        }
                        i += 1;
                    }
                }
                self.out = Output::new(&self.enc.mft, id, 4 * 1024 * 1024)?;
                self.keys.request();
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
    fn skip(&self, reason: DropReason, count: u64) {
        for counters in [&self.meter, &self.stats] {
            let counter = match reason {
                DropReason::Late => &counters.encoder_late,
                DropReason::Limited => &counters.encoder_limited,
                DropReason::Busy => &counters.encoder_busy,
                DropReason::Invalid => &counters.encoder_invalid,
            };
            counter.fetch_add(count, Relaxed);
            counters.dropped.fetch_add(count, Relaxed);
        }
    }

    pub fn frame(
        &mut self,
        tick: CaptureTick,
        tracks: &[crate::screen::Track<Option<crate::screen::Screen>>],
        changed: ChangedLayers,
        hot: bool,
        switch: Option<(&Switch, f32)>,
    ) -> Result<()> {
        if self.sinks.all_failed() {
            return Ok(());
        }
        // Latch changes even on the intervening 60 Hz tick of a 30 fps
        // encoder, or while the driver still holds every output surface.
        self.dirty |= switch.is_some() || changed.affects(&self.layer);
        let fps = if hot { 30 } else { self.q.fps };
        let Some(time) = self.cadence.take(tick, fps) else {
            return Ok(());
        };
        if time.missed != 0 {
            self.tuning.stall(time.us);
            self.skip(DropReason::Late, time.missed);
        }
        let now = time.us;
        let mode = self.tuning.mode(now, self.streaming, hot);
        self.enc.set_quality(now, mode);
        self.dirty |= self.gpu.set_detail(mode == StreamMode::Detail);
        // Async drivers can signal input credit while other outputs or the
        // desktop are being polled. Recheck once, without waiting on the GPU.
        if self.events.is_some() && self.need == 0 {
            self.pump()?;
        }
        let (limit, request_key) = self.sinks.update_upload(now, hot, &mut self.rate);
        if request_key {
            self.keys.request();
        }
        let room = self.cap.allow(now, limit);
        let rate = self.cap.ceiling(self.q.bitrate);
        self.meter
            .upload_budget
            .store(self.rate.upload_budget().into(), Relaxed);
        self.meter.requested_bps.store(rate.into(), Relaxed);
        if self.enc.rate.refused(now, rate, |value| unsafe {
            self.enc
                .api
                .SetValue(&CODECAPI_AVEncCommonMeanBitRate, &value.into())
                .is_ok()
        }) {
            self.stats.rate_refusals.fetch_add(1, Relaxed);
        }
        let force_key = self.keys.due(now, self.streaming);
        // Live 30 fps streams with headroom keep their cadence, just like
        // 60 fps. Throttle idle local, low-power and heat-protected outputs.
        if fps == 30
            && mode == StreamMode::Economy
            && !self.dirty
            && !force_key
            && now.saturating_sub(self.last_input) < 1_000_000
        {
            return Ok(());
        }
        if !room || (self.streaming && self.sinks.defer_video(force_key)) {
            self.skip(DropReason::Limited, 1);
            return Ok(());
        }
        if self.events.is_some() && self.need == 0 {
            self.tuning.stall(now);
            self.skip(DropReason::Busy, 1);
            return Ok(());
        }
        let Some(s) = self.gpu.convert(&self.layer, tracks, switch, self.dirty)? else {
            self.tuning.stall(now);
            self.skip(DropReason::Busy, 1);
            return Ok(());
        };
        unsafe {
            s.SetSampleTime((now * 10) as i64)?;
            s.SetSampleDuration((time.duration_us * 10) as i64)?;
            if force_key {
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
                    self.tuning.stall(now);
                    self.skip(DropReason::Busy, 1);
                    return Ok(());
                }
                return Err(e);
            }
        }
        if force_key {
            self.keys.submitted(now);
        }
        if !self.dirty {
            self.meter.repeated.fetch_add(1, Relaxed);
        }
        self.dirty = false;
        self.last_input = now;
        if self.streaming {
            self.sinks.video_submitted(now);
        }
        self.need = self.need.saturating_sub(1);
        if self.events.is_none() {
            self.pump()?;
        }
        Ok(())
    }
    pub fn overlay_failed(&self) -> bool {
        self.gpu.overlay_failed
    }

    pub fn started(&self) -> bool {
        self.keys.started() || self.sinks.all_failed()
    }
}
