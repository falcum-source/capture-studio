//! One D3D11 video processor per distinct output. The only CPU upload here
//! is for static artwork or a new chat/alert tile. A separate desktop pointer
//! texture is shared across outputs. Screen pixels never leave the GPU.
use crate::{
    samples::Inputs,
    screen::{Screen, Track},
};
use capture_studio::{
    audience::Tiles,
    editor::Artwork,
    studio::{Feed, Quality, MAX_LAYERS, MAX_VIDEOS},
    transform::Orientation,
};
const MAX_INPUTS: usize = 1 + MAX_LAYERS + MAX_VIDEOS; // background, layers, cursors
use std::mem::ManuallyDrop;
use tiny_skia::Pixmap;
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::*,
        Graphics::{Direct3D11::*, Dxgi::Common::*},
        Media::MediaFoundation::*,
    },
};

const POOL: usize = 4;
// Keep the black input large enough for a modest 4x scale on every profile.
// It is also the only input when the last visible source disconnects.
const BACKDROP_SCALE: u32 = 4;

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

// CreateVideoProcessorInputView accepts zero bind flags for a default-usage
// texture. SHADER_RESOURCE on its own is invalid, even for the blank backdrop.
// The pointer, artwork and live tiles all go straight to the video processor.
pub(crate) fn bgra_input_desc(w: u32, h: u32) -> D3D11_TEXTURE2D_DESC {
    texture_desc(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_FLAG(0))
}

#[derive(Clone)]
struct LayerView {
    view: ID3D11VideoProcessorInputView,
    source: RECT,
    dest: RECT,
    orientation: Orientation,
}

type CachedView = (usize, ID3D11VideoProcessorInputView);

struct LiveTexture {
    size: (u32, u32),
    texture: ID3D11Texture2D,
    view: ID3D11VideoProcessorInputView,
}

pub struct Processor {
    context: ID3D11DeviceContext,
    live: [Option<LiveTexture>; 2],
    device: ID3D11Device,
    vd: ID3D11VideoDevice,
    vc: ID3D11VideoContext,
    mirror: Option<ID3D11VideoContext1>,
    rotation: bool,
    orientations: [Orientation; MAX_INPUTS],
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    cache: Vec<CachedView>,
    layers: Vec<Option<LayerView>>,
    black: Option<LayerView>,
    max_inputs: u32,
    cursor_disabled: bool,
    output: Vec<ID3D11VideoProcessorOutputView>,
    inputs: Inputs,
    frame: u32,
    q: Quality,
}

impl Processor {
    pub fn new(device: &ID3D11Device, q: Quality) -> Result<Self> {
        unsafe {
            let vd: ID3D11VideoDevice = device.cast()?;
            let context = device.GetImmediateContext()?;
            let vc: ID3D11VideoContext = context.cast()?;
            let rate = DXGI_RATIONAL {
                Numerator: q.fps,
                Denominator: 1,
            };
            let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                OutputFrameRate: rate,
                InputWidth: q.width,
                InputHeight: q.height,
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
            let mut caps = D3D11_VIDEO_PROCESSOR_CAPS::default();
            enumerator.GetVideoProcessorCaps(&mut caps)?;
            let max_inputs = caps
                .MaxInputStreams
                .min(caps.MaxStreamStates)
                .min(MAX_INPUTS as u32);
            for slot in 0..max_inputs {
                vc.VideoProcessorSetStreamAutoProcessingMode(&processor, slot, false);
                vc.VideoProcessorSetStreamFrameFormat(
                    &processor,
                    slot,
                    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                );
                vc.VideoProcessorSetStreamColorSpace(
                    &processor,
                    slot,
                    &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 2 },
                );
                if slot != 0 {
                    vc.VideoProcessorSetStreamAlpha(&processor, slot, true, 1.);
                }
            }
            let mut output = Vec::with_capacity(POOL);
            let mut buffers = Vec::with_capacity(POOL);
            let view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            let surface = |bind| -> Result<_> {
                let td = texture_desc(q.width, q.height, DXGI_FORMAT_NV12, bind);
                let mut tex = None;
                device.CreateTexture2D(&td, None, Some(&mut tex))?;
                let tex = tex.ok_or(E_FAIL)?;
                let mut view = None;
                vd.CreateVideoProcessorOutputView(&tex, &enumerator, &view_desc, Some(&mut view))?;
                let buf = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &tex, 0, false)?;
                buf.SetCurrentLength(q.width * q.height * 3 / 2)?;
                Ok((view.ok_or(E_FAIL)?, buf))
            };
            // Some drivers accept the texture but reject the combined flags
            // when the video processor or Media Foundation opens the surface.
            let mut bind = D3D11_BIND_RENDER_TARGET | D3D11_BIND_VIDEO_ENCODER;
            for _ in 0..POOL {
                let (view, buf) = match surface(bind) {
                    Err(_) if bind != D3D11_BIND_RENDER_TARGET => {
                        bind = D3D11_BIND_RENDER_TARGET;
                        surface(bind)?
                    }
                    result => result?,
                };
                output.push(view);
                buffers.push(buf);
            }
            Ok(Self {
                context,
                live: [None, None],
                device: device.clone(),
                vd,
                rotation: caps.FeatureCaps & D3D11_VIDEO_PROCESSOR_FEATURE_CAPS_ROTATION.0 as u32
                    != 0,
                mirror: if caps.FeatureCaps & D3D11_VIDEO_PROCESSOR_FEATURE_CAPS_MIRROR.0 as u32
                    != 0
                {
                    vc.cast().ok()
                } else {
                    None
                },
                orientations: [Orientation::IDENTITY; MAX_INPUTS],
                vc,
                enumerator,
                processor,
                cache: Vec::with_capacity(MAX_VIDEOS * 3),
                layers: Vec::with_capacity(MAX_LAYERS),
                black: None,
                max_inputs,
                cursor_disabled: false,
                output,
                inputs: Inputs::new(buffers)?,
                frame: 0,
                q,
            })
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

    pub fn scene(&mut self, scene: &[Artwork]) -> Result<()> {
        // Reject unsupported transforms before replacing a running scene.
        for layer in scene {
            if let Artwork::Video(_, pos) | Artwork::Live(_, pos) = layer {
                let (turns, horizontal, vertical) = pos.orientation.video_operations();
                if (turns != 0 && !self.rotation)
                    || ((horizontal || vertical) && self.mirror.is_none())
                {
                    return Err(windows::core::Error::new(E_NOTIMPL, "This GPU cannot rotate or flip this source. Reset its transform before capture."));
                }
            }
        }
        self.layers.clear();
        self.live = [None, None];
        self.cache.clear();
        if self.black.is_none() {
            let mut black = Pixmap::new(
                self.q.width / BACKDROP_SCALE,
                self.q.height / BACKDROP_SCALE,
            )
            .ok_or(E_FAIL)?;
            black.fill(tiny_skia::Color::BLACK);
            self.black = Some(self.upload(
                &black,
                RECT {
                    right: self.q.width as i32,
                    bottom: self.q.height as i32,
                    ..Default::default()
                },
            )?);
        }
        for layer in scene {
            let view = match layer {
                Artwork::Static(image) => {
                    let dest = RECT {
                        left: 0,
                        top: 0,
                        right: self.q.width as i32,
                        bottom: self.q.height as i32,
                    };
                    Some(self.upload(image, dest)?)
                }
                Artwork::Live(..) | Artwork::Video(..) => None,
            };
            self.layers.push(view);
        }
        Ok(())
    }
    pub fn audience(&mut self, scene: &[Artwork], tiles: Option<&Tiles>) -> Result<()> {
        // Clear all previous live pixels even if an upload subsequently fails.
        for (view, layer) in self.layers.iter_mut().zip(scene) {
            if matches!(layer, Artwork::Live(..)) {
                *view = None;
            }
        }
        let Some(tiles) = tiles else { return Ok(()) };
        let mut used = self.layers.iter().flatten().count()
            + scene
                .iter()
                .filter(|l| matches!(l, Artwork::Video(..)))
                .count();
        if !matches!(scene.first(), Some(Artwork::Video(..))) {
            used += 1;
        }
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
                if used >= self.max_inputs as usize {
                    return Err(E_NOTIMPL.into());
                }
                let rect = |[left, top, right, bottom]: [i32; 4]| RECT {
                    left,
                    top,
                    right,
                    bottom,
                };
                let view = self.live_view(*feed, &tile.bitmap)?;
                self.layers[i] = Some(LayerView {
                    view,
                    source: rect(source),
                    dest: rect(dest),
                    orientation: position.orientation,
                });
                used += 1;
            }
        }
        Ok(())
    }
    // A name animation only changes the pixels. Reuse the default-usage
    // texture and video processor view until the tile changes dimensions.
    fn live_view(&mut self, feed: Feed, layer: &Pixmap) -> Result<ID3D11VideoProcessorInputView> {
        let index = feed as usize;
        let size = (layer.width(), layer.height());
        unsafe {
            if self.live[index].as_ref().is_none_or(|t| t.size != size) {
                let mut texture = None;
                self.device.CreateTexture2D(
                    &bgra_input_desc(size.0, size.1),
                    None,
                    Some(&mut texture),
                )?;
                let texture = texture.ok_or(E_FAIL)?;
                let view = self.view(&texture)?;
                self.live[index] = Some(LiveTexture {
                    texture,
                    view,
                    size,
                });
            }
            let tile = self.live[index].as_ref().ok_or(E_FAIL)?;
            self.context.UpdateSubresource(
                &tile.texture,
                0,
                None,
                layer.data().as_ptr().cast(),
                size.0 * 4,
                0,
            );
            Ok(tile.view.clone())
        }
    }

    fn upload(&self, layer: &Pixmap, dest: RECT) -> Result<LayerView> {
        unsafe {
            let td = bgra_input_desc(layer.width(), layer.height());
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
                orientation: Orientation::IDENTITY,
            })
        }
    }

    fn set_stream(&mut self, slot: u32, layer: &LayerView) {
        let (src, dest) = (&layer.source, &layer.dest);
        unsafe {
            // Slots can change when an input disconnects or a pointer vanishes.
            let previous = &mut self.orientations[slot as usize];
            if *previous != layer.orientation {
                let (turns, horizontal, vertical) = layer.orientation.video_operations();
                if self.rotation {
                    self.vc.VideoProcessorSetStreamRotation(
                        &self.processor,
                        slot,
                        turns != 0,
                        D3D11_VIDEO_PROCESSOR_ROTATION(turns as i32),
                    );
                }
                if let Some(vc) = &self.mirror {
                    vc.VideoProcessorSetStreamMirror(
                        &self.processor,
                        slot,
                        horizontal || vertical,
                        horizontal,
                        vertical,
                    );
                }
                *previous = layer.orientation;
            }
            self.vc
                .VideoProcessorSetStreamSourceRect(&self.processor, slot, true, Some(src));
            self.vc
                .VideoProcessorSetStreamDestRect(&self.processor, slot, true, Some(dest));
        }
    }

    fn cached(&mut self, texture: &ID3D11Texture2D) -> Result<ID3D11VideoProcessorInputView> {
        let address = texture.as_raw() as usize;
        if let Some((_, view)) = self.cache.iter().find(|(ptr, _)| *ptr == address) {
            return Ok(view.clone());
        }
        let view = self.view(texture)?;
        if self.cache.len() == self.cache.capacity() {
            self.cache.remove(0);
        }
        self.cache.push((address, view.clone()));
        Ok(view)
    }

    pub fn convert(
        &mut self,
        scene: &[Artwork],
        tracks: &[Track<Option<Screen>>],
    ) -> Result<Option<IMFSample>> {
        let Some((index, sample)) = self.inputs.take()? else {
            return Ok(None);
        };
        let mut images: [Option<LayerView>; MAX_INPUTS] = std::array::from_fn(|_| None);
        let mut count = 0;
        let mut cursors = [false; MAX_INPUTS];
        let bounds = |r: RECT| [r.left, r.top, r.right, r.bottom];
        let rect = |[left, top, right, bottom]: [i32; 4]| RECT {
            left,
            top,
            right,
            bottom,
        };
        let canvas = capture_studio::draw::rect(0., 0., self.q.width as f32, self.q.height as f32);
        for (i, layer) in scene.iter().enumerate() {
            let Artwork::Video(id, position) = layer else {
                if let Some(view) = &self.layers[i] {
                    if count == 0 {
                        images[count] = self.black.clone();
                        count += 1;
                    }
                    images[count] = Some(view.clone());
                    count += 1;
                }
                continue;
            };
            let Some(screen) = tracks
                .iter()
                .find(|t| t.layers.contains(id))
                .and_then(|t| t.value.as_ref())
            else {
                continue;
            };
            let Some(texture) = &screen.texture else {
                continue;
            };
            let size = screen.size;
            let frame = position.video_frame(canvas, size.Width as f32 / size.Height as f32);
            let (mut src, dst) =
                frame.oriented_rects(canvas, size.Width, size.Height, position.orientation);
            if screen.video_device() {
                for axis in 0..2 {
                    src[axis] &= !1;
                    src[axis + 2] = (src[axis + 2] & !1).max(src[axis] + 2);
                }
            }
            let (source, dest) = (rect(src), rect(dst));
            images[count] = Some(LayerView {
                view: self.cached(texture)?,
                source,
                dest,
                orientation: position.orientation,
            });
            count += 1;
            if !self.cursor_disabled {
                if let Some(p) = screen.pointer() {
                    if let (Some(tex), Some((crop, to))) = (
                        &p.texture,
                        p.sprite.map_oriented(
                            p.x,
                            p.y,
                            bounds(source),
                            bounds(dest),
                            position.orientation,
                        ),
                    ) {
                        if let Ok(view) = self.cached(tex) {
                            images[count] = Some(LayerView {
                                view,
                                source: rect(crop),
                                dest: rect(to),
                                orientation: position.orientation,
                            });
                            cursors[count] = true;
                            count += 1;
                        }
                    }
                }
            }
        }
        // An empty scene or a disconnected input never exposes another display.
        if count == 0 {
            images[0] = self.black.clone();
            count = 1;
        }
        let mut cursor = count <= self.max_inputs as usize;
        loop {
            let stream = |s| D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: TRUE,
                pInputSurface: ManuallyDrop::new(s),
                ..Default::default()
            };
            let mut streams: [_; MAX_INPUTS] = std::array::from_fn(|_| stream(None));
            let mut slots = 0;
            for (i, image) in images[..count].iter().flatten().enumerate() {
                if !cursor && cursors[i] {
                    continue;
                }
                if slots < self.max_inputs as usize {
                    self.set_stream(slots as u32, image);
                    streams[slots] = stream(Some(image.view.clone()));
                }
                slots += 1;
            }
            let result = unsafe {
                let result = if slots > self.max_inputs as usize {
                    Err(E_NOTIMPL.into())
                } else {
                    self.vc.VideoProcessorBlt(
                        &self.processor,
                        &self.output[index],
                        self.frame,
                        &streams[..slots],
                    )
                };
                for s in &mut streams {
                    ManuallyDrop::drop(&mut s.pInputSurface);
                }
                result
            };
            if result.is_err() && cursor && cursors.contains(&true) {
                self.cursor_disabled = true;
                cursor = false;
                continue;
            }
            result?;
            break;
        }
        self.frame = self.frame.wrapping_add(1);
        Ok(Some(sample))
    }
}

#[test]
fn backdrop_artwork_and_pointer_are_valid_video_processor_inputs() {
    let cursor = capture_studio::cursor::EDGE as u32;
    for (w, h) in [(320, 180), (1920, 1080), (1080, 1920), (cursor, cursor)] {
        let desc = bgra_input_desc(w, h);
        assert_eq!((desc.Width, desc.Height), (w, h));
        assert_eq!(desc.Format, DXGI_FORMAT_B8G8R8A8_UNORM);
        assert_eq!(desc.Usage, D3D11_USAGE_DEFAULT);
        assert_eq!(desc.SampleDesc.Count, 1);
        assert_eq!(desc.BindFlags, 0);
    }
}
