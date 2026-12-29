//! Run on the capture thread so preview, recording and the virtual camera
//! share even exclusive webcam readers. Only the camera reads finished
//! pixels back from the GPU. Never wait for the consumer or for a GPU copy.
mod queue;
use super::{Artwork, Editor, Plan, Screen, Switch, Track};
use crate::{gpu::Processor, visual_stack::ChangedLayers};
use capture_studio::{
    live::CameraLayout,
    pacing::{Cadence, CaptureTick},
};
use std::time::{Duration, Instant};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::E_FAIL,
        Graphics::{Direct3D11::*, Dxgi::Common::*, Dxgi::DXGI_ERROR_WAS_STILL_DRAWING},
        Media::MediaFoundation::IMFDXGIBuffer,
    },
};

pub(super) struct Spec {
    pub layout: CameraLayout,
    pub layers: Vec<Artwork>,
}

impl Spec {
    pub fn new(editor: &Editor, layout: CameraLayout) -> std::result::Result<Self, String> {
        let q = layout.quality();
        let side = usize::from(q.width < q.height);
        let feedback = editor.doc.scene().layers.iter().any(|layer| {
            layer.shown(side)
                && layer.video().is_some_and(|input| {
                    input.kind.video_device()
                        && input.name.eq_ignore_ascii_case("OBS Virtual Camera")
                })
        });
        if feedback {
            return Err("Hide OBS Virtual Camera as an input on this layout first.".into());
        }
        // Use the same privacy policy as a local recording.
        let layers = super::artwork(editor, q, false)?;
        Ok(Self { layout, layers })
    }
}

pub(super) struct Camera {
    queue: queue::Queue,
    pub gpu: Processor,
    pub layers: Vec<Artwork>,
    context: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
    cadence: Cadence,
    pending: Option<u64>,
    last_frame: Option<Instant>,
    dirty: bool,
    pub ready: bool,
}

impl Camera {
    pub fn open(device: &ID3D11Device, spec: Spec) -> std::result::Result<Self, String> {
        let queue = queue::Queue::open(spec.layout)?;
        Self::create(device, spec, queue)
            .map_err(|e| format!("Virtual camera GPU setup failed (0x{:08X}).", e.code().0))
    }

    fn create(device: &ID3D11Device, spec: Spec, queue: queue::Queue) -> Result<Self> {
        let q = spec.layout.quality();
        let mut gpu = Processor::new(device, q)?;
        gpu.scene(&spec.layers)?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: q.width,
            Height: q.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut staging = None;
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            Ok(Self {
                queue,
                gpu,
                layers: spec.layers,
                context: device.GetImmediateContext()?,
                staging: staging.ok_or(E_FAIL)?,
                cadence: Cadence::default(),
                pending: None,
                last_frame: None,
                dirty: true,
                ready: false,
            })
        }
    }

    pub fn edit(&mut self, spec: Spec, plan: &Plan) -> Result<()> {
        let prepared = self.gpu.prepare_edit(&spec.layers, plan)?;
        self.gpu.apply_scene(prepared);
        self.layers = spec.layers;
        self.gpu.finish_switch();
        // Discard an in-flight picture of the previous layout.
        self.pending = None;
        self.dirty = true;
        Ok(())
    }

    fn publish(&mut self, ns: u64) -> Result<bool> {
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let result = self.context.Map(
                &self.staging,
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            );
            if result
                .as_ref()
                .is_err_and(|e| e.code() == DXGI_ERROR_WAS_STILL_DRAWING)
            {
                return Ok(false);
            }
            result?;
            self.queue
                .publish(mapped.pData.cast(), mapped.RowPitch as usize, ns);
            self.context.Unmap(&self.staging, 0);
        }
        self.ready = true;
        self.last_frame = Some(Instant::now());
        self.pending = None;
        Ok(true)
    }

    pub fn frame(
        &mut self,
        tick: CaptureTick,
        tracks: &[Track<Option<Screen>>],
        changed: ChangedLayers,
        switch: Option<(&Switch, f32)>,
    ) -> Result<()> {
        self.dirty |= changed.affects(&self.layers) || switch.is_some();
        let last = self.last_frame.get_or_insert_with(Instant::now);
        if last.elapsed() > Duration::from_secs(5) {
            return Err(E_FAIL.into());
        }
        if let Some(ns) = self.pending {
            if !self.publish(ns)? {
                return Ok(());
            }
        }
        let Some(time) = self.cadence.take(tick, 30) else {
            return Ok(());
        };
        if let Some(sample) = self.gpu.convert(&self.layers, tracks, switch, self.dirty)? {
            unsafe {
                let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
                let mut raw = std::ptr::null_mut();
                buffer.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                let texture = ID3D11Texture2D::from_raw(raw);
                self.context.CopyResource(&self.staging, &texture);
                self.context.Flush();
            }
            self.pending = Some(time.us * 1000);
            self.dirty = false;
        }
        Ok(())
    }
}
