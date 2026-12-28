//! One D3D11 video processor per distinct output. The only CPU upload here
//! is for static artwork or a new chat/alert tile. A separate desktop pointer
//! texture is shared across outputs. Screen pixels never leave the GPU.
use crate::{samples::Inputs, screen::Pointer, video::Composition};
use capture_studio::{
    audience::Tiles,
    draw::rect,
    editor::Artwork,
    studio::{Quality, MAX_OVERLAYS},
    transform::Frame,
};
const MAX_INPUTS: usize = 2 + MAX_OVERLAYS; // screen, cursor, scene
use std::mem::ManuallyDrop;
use tiny_skia::Pixmap;
use windows::{
    core::{Interface, Result},
    Graphics::SizeInt32,
    Win32::{
        Foundation::*,
        Graphics::{Direct3D11::*, Dxgi::Common::*},
        Media::MediaFoundation::*,
    },
};

const POOL: usize = 4;

fn bounds([left, top, right, bottom]: [i32; 4]) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn texture_desc(
    w: u32,
    h: u32,
    format: DXGI_FORMAT,
    bind: D3D11_BIND_FLAG,
) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        ..Default::default()
    }
}

struct LayerView {
    view: ID3D11VideoProcessorInputView,
    source: RECT,
    dest: RECT,
}

type CachedView = (usize, ID3D11VideoProcessorInputView);

pub struct Processor {
    device: ID3D11Device,
    vd: ID3D11VideoDevice,
    vc: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    screen: [Option<CachedView>; 2],
    layers: Vec<Option<LayerView>>,
    source: RECT,
    dest: RECT,
    max_inputs: u32,
    next_layer: Option<u32>,
    cursor: Option<CachedView>,
    cursor_disabled: bool,
    output: Vec<ID3D11VideoProcessorOutputView>,
    inputs: Inputs,
    frame: u32,
    q: Quality,
    pub size: SizeInt32,
}

impl Processor {
    pub fn new(
        device: &ID3D11Device,
        size: SizeInt32,
        q: Quality,
        layer: &Composition,
    ) -> Result<Self> {
        unsafe {
            let vd: ID3D11VideoDevice = device.cast()?;
            let vc: ID3D11VideoContext = device.GetImmediateContext()?.cast()?;
            let rate = DXGI_RATIONAL {
                Numerator: q.fps,
                Denominator: 1,
            };
            let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                OutputFrameRate: rate,
                InputWidth: size.Width as u32,
                InputHeight: size.Height as u32,
                OutputWidth: q.width,
                OutputHeight: q.height,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            };
            let enumerator = vd.CreateVideoProcessorEnumerator(&desc)?;
            let processor = vd.CreateVideoProcessor(&enumerator, 0)?;
            vc.VideoProcessorSetOutputBackgroundColor(
                &processor,
                false,
                &D3D11_VIDEO_COLOR::default(),
            );
            // RGB input is full range. Output uses the BT.709 matrix in video range.
            vc.VideoProcessorSetOutputColorSpace(
                &processor,
                &D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                    _bitfield: (1 << 2) | (1 << 4),
                },
            );
            vc.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            vc.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            vc.VideoProcessorSetStreamColorSpace(
                &processor,
                0,
                &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 2 },
            );
            let mut caps = D3D11_VIDEO_PROCESSOR_CAPS::default();
            enumerator.GetVideoProcessorCaps(&mut caps)?;
            let max_inputs = caps
                .MaxInputStreams
                .min(caps.MaxStreamStates)
                .min(MAX_INPUTS as u32);
            for slot in 1..max_inputs {
                vc.VideoProcessorSetStreamAutoProcessingMode(&processor, slot, false);
                vc.VideoProcessorSetStreamFrameFormat(
                    &processor,
                    slot,
                    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                );
                vc.VideoProcessorSetStreamAlpha(&processor, slot, true, 1.);
            }
            let mut output = Vec::with_capacity(POOL);
            let mut buffers = Vec::with_capacity(POOL);
            let mut td = texture_desc(
                q.width,
                q.height,
                DXGI_FORMAT_NV12,
                D3D11_BIND_RENDER_TARGET | D3D11_BIND_VIDEO_ENCODER,
            );
            let view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            for _ in 0..POOL {
                let mut tex = None;
                if device.CreateTexture2D(&td, None, Some(&mut tex)).is_err() {
                    td.BindFlags = D3D11_BIND_RENDER_TARGET.0 as u32;
                    device.CreateTexture2D(&td, None, Some(&mut tex))?;
                }
                let tex = tex.ok_or(E_FAIL)?;
                let mut view = None;
                vd.CreateVideoProcessorOutputView(&tex, &enumerator, &view_desc, Some(&mut view))?;
                output.push(view.ok_or(E_FAIL)?);
                let buf = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &tex, 0, false)?;
                buf.SetCurrentLength(q.width * q.height * 3 / 2)?;
                buffers.push(buf);
            }
            let mut gpu = Self {
                device: device.clone(),
                vd,
                vc,
                enumerator,
                processor,
                screen: [None, None],
                layers: Vec::with_capacity(MAX_OVERLAYS),
                source: RECT::default(),
                dest: RECT::default(),
                max_inputs,
                next_layer: None,
                cursor: None,
                cursor_disabled: false,
                output,
                inputs: Inputs::new(buffers)?,
                frame: 0,
                q,
                size,
            };
            gpu.layer(layer)?;
            Ok(gpu)
        }
    }

    fn view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11VideoProcessorInputView> {
        let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let mut view = None;
        unsafe {
            self.vd.CreateVideoProcessorInputView(
                texture,
                &self.enumerator,
                &desc,
                Some(&mut view),
            )?;
        }
        Ok(view.ok_or(E_FAIL)?)
    }

    pub fn layer(&mut self, layer: &Composition) -> Result<()> {
        let stage = rect(0., 0., self.q.width as f32, self.q.height as f32);
        let (width, height) = (self.size.Width, self.size.Height);
        let frame = Frame::capture(stage, width as f32 / height as f32, layer.capture);
        let (mut source, dest) = frame.video_rects(stage, width, height);
        if layer.nv12 {
            // Device textures share chroma across 2x2 blocks.
            for axis in 0..2 {
                source[axis] &= !1;
                source[axis + 2] = (source[axis + 2] & !1).max(source[axis] + 2);
            }
        }
        // Pointer mapping uses the same clipped rectangles as the screen.
        self.source = bounds(source);
        self.dest = bounds(dest);
        self.set_rect(0, &self.source, &self.dest);
        self.next_layer = None;
        self.layers.clear();
        let mut slot = 1;
        for layer in layer.artwork.iter() {
            let view = match layer {
                Artwork::Static(image) => {
                    let dest = RECT {
                        left: 0,
                        top: 0,
                        right: self.q.width as i32,
                        bottom: self.q.height as i32,
                    };
                    let view = self.upload(slot, image, dest)?;
                    slot += 1;
                    Some(view)
                }
                Artwork::Live(..) => None,
            };
            self.layers.push(view);
        }
        Ok(())
    }
    pub fn audience(&mut self, scene: &[Artwork], tiles: Option<&Tiles>) -> Result<()> {
        self.next_layer = None;
        // Clear all previous live pixels even if an upload subsequently fails.
        for (view, layer) in self.layers.iter_mut().zip(scene) {
            if matches!(layer, Artwork::Live(..)) {
                *view = None;
            }
        }
        let Some(tiles) = tiles else { return Ok(()) };
        let mut slot = 1 + self.layers.iter().flatten().count() as u32;
        for (i, layer) in scene.iter().enumerate() {
            let Artwork::Live(feed, position) = layer else {
                continue;
            };
            if let Some(tile) = tiles.get(*feed) {
                let Some((source, dest)) =
                    tile.regions(*feed, *position, self.q.width, self.q.height)
                else {
                    continue;
                };
                let mut view = self.upload(slot, &tile.bitmap, bounds(dest))?;
                view.source = bounds(source);
                self.layers[i] = Some(view);
                slot += 1;
            }
        }
        Ok(())
    }
    fn upload(&self, slot: u32, layer: &Pixmap, dest: RECT) -> Result<LayerView> {
        unsafe {
            if self.max_inputs <= slot {
                return Err(E_NOTIMPL.into());
            }
            let td = texture_desc(
                layer.width(),
                layer.height(),
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_BIND_SHADER_RESOURCE,
            );
            // The overlay pixels arrive in straight BGRA for per-pixel alpha.
            let data = D3D11_SUBRESOURCE_DATA {
                pSysMem: layer.data().as_ptr().cast(),
                SysMemPitch: layer.width() * 4,
                SysMemSlicePitch: 0,
            };
            let mut tex = None;
            self.device
                .CreateTexture2D(&td, Some(&data), Some(&mut tex))?;
            let overlay = self.view(&tex.ok_or(E_FAIL)?)?;
            let src = RECT {
                left: 0,
                top: 0,
                right: layer.width() as i32,
                bottom: layer.height() as i32,
            };
            Ok(LayerView {
                view: overlay,
                source: src,
                dest,
            })
        }
    }

    fn set_rect(&self, slot: u32, src: &RECT, dest: &RECT) {
        unsafe {
            self.vc
                .VideoProcessorSetStreamSourceRect(&self.processor, slot, true, Some(src));
            self.vc
                .VideoProcessorSetStreamDestRect(&self.processor, slot, true, Some(dest));
        }
    }

    fn pointer_view(&mut self, p: &Pointer) -> Option<ID3D11VideoProcessorInputView> {
        let needed = 2 + self.layers.iter().flatten().count() as u32;
        if self.cursor_disabled || self.max_inputs < needed {
            return None;
        }
        let bounds = |r: RECT| [r.left, r.top, r.right, r.bottom];
        let rect = |[left, top, right, bottom]: [i32; 4]| RECT {
            left,
            top,
            right,
            bottom,
        };
        let (crop, dest) = p
            .sprite
            .map(p.x, p.y, bounds(self.source), bounds(self.dest))?;
        let tex = p.texture.as_ref()?;
        let address = tex.as_raw() as usize;
        if self.cursor.as_ref().is_none_or(|(ptr, _)| *ptr != address) {
            let Ok(view) = self.view(tex) else {
                self.cursor_disabled = true;
                return None;
            };
            self.cursor = Some((address, view));
        }
        self.set_rect(1, &rect(crop), &rect(dest));
        Some(self.cursor.as_ref()?.1.clone())
    }

    pub fn convert(
        &mut self,
        texture: &ID3D11Texture2D,
        pointer: Option<&Pointer>,
    ) -> Result<Option<IMFSample>> {
        let Some((index, sample)) = self.inputs.take()? else {
            return Ok(None);
        };
        let address = texture.as_raw() as usize;
        let view = if let Some((_, view)) = self
            .screen
            .iter()
            .flatten()
            .find(|(ptr, _)| *ptr == address)
        {
            view.clone()
        } else {
            let view = self.view(texture)?;
            self.screen.rotate_right(1);
            self.screen[0] = Some((address, view.clone()));
            view
        };
        let cursor = pointer.and_then(|p| self.pointer_view(p));
        if let Some(cursor) = cursor {
            if self.blit(index, &view, Some(cursor)).is_err() {
                // Some drivers advertise more simultaneous input planes than
                // they can blend at this resolution. Keep video and artwork.
                self.cursor_disabled = true;
                self.blit(index, &view, None)?;
            }
        } else {
            self.blit(index, &view, None)?;
        }
        self.frame = self.frame.wrapping_add(1);
        Ok(Some(sample))
    }

    fn blit(
        &mut self,
        index: usize,
        view: &ID3D11VideoProcessorInputView,
        cursor: Option<ID3D11VideoProcessorInputView>,
    ) -> Result<()> {
        let stream = |s| D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: TRUE,
            pInputSurface: ManuallyDrop::new(s),
            ..Default::default()
        };
        let mut streams: [_; MAX_INPUTS] = std::array::from_fn(|_| stream(None));
        streams[0] = stream(Some(view.clone()));
        let mut count = 1;
        if let Some(cursor) = cursor {
            streams[1] = stream(Some(cursor));
            count += 1;
        }
        let changed = self.next_layer != Some(count as u32);
        self.next_layer = Some(count as u32);
        for extra in self.layers.iter().flatten() {
            if changed {
                self.set_rect(count as u32, &extra.source, &extra.dest);
            }
            streams[count] = stream(Some(extra.view.clone()));
            count += 1;
        }
        unsafe {
            let result = self.vc.VideoProcessorBlt(
                &self.processor,
                &self.output[index],
                self.frame,
                &streams[..count],
            );
            for s in &mut streams {
                ManuallyDrop::drop(&mut s.pInputSurface);
            }
            result
        }
    }
}
