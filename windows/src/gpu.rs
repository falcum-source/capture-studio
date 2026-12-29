//! One D3D11 video processor per distinct output. The only CPU upload here
//! is for static artwork or a new chat/alert tile. A separate desktop pointer
//! texture is shared across outputs. Screen pixels never leave the GPU.
mod blur;
mod detail;
#[cfg(test)]
mod test_device;
use crate::{
    samples::Inputs,
    screen::{Screen, Track},
};
use blur::{Blur, Kind, Slot};
use capture_studio::{
    audience::Tiles,
    editor::Artwork,
    studio::{Effects, Feed, Quality, Source, MAX_LAYERS, MAX_VIDEOS},
    transform::{Frame, Orientation},
    transition::{Snapshot, Switch},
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
    alpha: f32,
    saturation: u8,
}

// Opaque NV12 intermediate for a transition or an extra compositing pass.
struct Surface {
    input: LayerView,
    output: ID3D11VideoProcessorOutputView,
    artwork: Vec<Option<LayerView>>,
}

struct Mix {
    surfaces: [Surface; 2],
    tiles: crate::watch::Banner,
}

struct Batch {
    images: [Option<LayerView>; MAX_INPUTS],
    cursors: [bool; MAX_INPUTS],
    count: usize,
}

impl Batch {
    fn new() -> Self {
        Self {
            images: std::array::from_fn(|_| None),
            cursors: [false; MAX_INPUTS],
            count: 0,
        }
    }

    fn push(&mut self, view: LayerView, cursor: bool) {
        self.images[self.count] = Some(view);
        self.cursors[self.count] = cursor;
        self.count += 1;
    }
}

fn rect([left, top, right, bottom]: [i32; 4]) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

type CachedView = (usize, ID3D11VideoProcessorInputView);

struct LiveTexture {
    size: (u32, u32),
    texture: ID3D11Texture2D,
    view: ID3D11VideoProcessorInputView,
}

pub(crate) struct PreparedScene(Vec<Option<LayerView>>);

pub struct Processor {
    context: ID3D11DeviceContext,
    live: [Option<LiveTexture>; 2],
    blur: Blur,
    detail: detail::Downscale,
    device: ID3D11Device,
    vd: ID3D11VideoDevice,
    vc: ID3D11VideoContext,
    mirror: Option<ID3D11VideoContext1>,
    rotation: bool,
    orientations: [Orientation; MAX_INPUTS],
    regions: [Option<(RECT, RECT)>; MAX_INPUTS],
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    cache: Vec<CachedView>,
    layers: Vec<Option<LayerView>>,
    black: Option<LayerView>,
    max_inputs: u32,
    can_mix: bool,
    saturation: Option<D3D11_VIDEO_PROCESSOR_FILTER_RANGE>,
    filters: [(f32, u8); MAX_INPUTS],
    mix: Option<Mix>,
    scratch: [Option<Surface>; 2],
    pub(crate) overlay_failed: bool,
    cursor_disabled: bool,
    output: Vec<ID3D11VideoProcessorOutputView>,
    inputs: Inputs,
    // A bit is valid until the scene changes. The tracked sample allocator
    // still owns access to the corresponding NV12 surface.
    current: [bool; POOL],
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
                blur: Blur::default(),
                detail: Default::default(),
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
                regions: [None; MAX_INPUTS],
                vc,
                saturation: enumerator
                    .GetVideoProcessorFilterRange(D3D11_VIDEO_PROCESSOR_FILTER_SATURATION)
                    .ok()
                    .filter(|r| r.Minimum < r.Default),
                filters: [(1., 100); MAX_INPUTS],
                enumerator,
                processor,
                cache: Vec::with_capacity(MAX_VIDEOS * 3),
                layers: Vec::new(),
                black: None,
                max_inputs,
                can_mix: max_inputs >= 2
                    && caps.FeatureCaps & D3D11_VIDEO_PROCESSOR_FEATURE_CAPS_ALPHA_STREAM.0 as u32
                        != 0,
                mix: None,
                scratch: [None, None],
                overlay_failed: false,
                cursor_disabled: false,
                output,
                inputs: Inputs::new(buffers)?,
                current: [false; POOL],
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

    fn supports(&self, orientation: Orientation) -> bool {
        let (turns, horizontal, vertical) = orientation.video_operations();
        (turns == 0 || self.rotation) && (!(horizontal || vertical) || self.mirror.is_some())
    }

    pub fn scene(&mut self, scene: &[Artwork]) -> Result<()> {
        let prepared = self.prepare_scene(scene)?;
        self.apply_scene(prepared);
        Ok(())
    }

    pub(crate) fn prepare_edit(
        &mut self,
        scene: &[Artwork],
        plan: &crate::screen::Plan,
    ) -> Result<PreparedScene> {
        // Stream zero must be opaque. Browser, translucent and artwork bases
        // need a black input behind them. Reserve space for chat even when
        // the next message hasn't arrived yet. The cursor is optional.
        let opaque_base = matches!(scene.first(), Some(Artwork::Video(i, _, fx))
            if fx.opacity == 100 && plan.targets.iter().any(|(index, target)|
                index == i && target.kind() != capture_studio::editor::SourceList::Browser));
        let required = scene.len() + usize::from(!opaque_base);
        let limit = self.max_inputs as usize;
        if required > limit {
            let live = scene
                .iter()
                .filter(|l| matches!(l, Artwork::Live(..)))
                .count();
            if limit < 2 || required - live > limit {
                return Err(E_NOTIMPL.into());
            }
            // Preflight extra passes before committing the new scene.
            for pass in crate::visual_stack::passes(required, limit).filter(|p| !p.last) {
                self.scratch_surface(pass.index)?;
            }
        }
        self.prepare_scene(scene)
    }

    fn prepare_scene(&mut self, scene: &[Artwork]) -> Result<PreparedScene> {
        // Reject unsupported transforms before replacing a running scene.
        for layer in scene {
            if let Artwork::Video(_, pos, fx) | Artwork::Live(_, pos, fx) = layer {
                if (fx.opacity != 100 && !self.can_mix)
                    || (fx.saturation != 100 && self.saturation.is_none())
                {
                    return Err(windows::core::Error::new(
                        E_NOTIMPL,
                        "This GPU cannot apply these source effects. Reset them before capture.",
                    ));
                }
                if !self.supports(pos.orientation) {
                    return Err(windows::core::Error::new(E_NOTIMPL, "This GPU cannot rotate or flip this source. Reset its transform before capture."));
                }
            }
        }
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
        // A live output change can reuse this encoder. Stage all uploads
        // before replacing the old views so that a failed allocation leaves
        // the running scene and its artwork indices intact.
        let mut layers = Vec::with_capacity(scene.len());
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
            layers.push(view);
        }
        Ok(PreparedScene(layers))
    }

    pub(crate) fn apply_scene(&mut self, prepared: PreparedScene) {
        self.blur.clear();
        self.detail.reset();
        self.layers = prepared.0;
        self.overlay_failed = false;
        self.live = [None, None];
        self.cache.clear();
        self.current.fill(false);
    }
    pub fn audience(
        &mut self,
        scene: &[Artwork],
        tiles: Option<&Tiles>,
        changes: [bool; 2],
    ) -> Result<()> {
        // Clear all replaced or revoked pixels before any fallible upload.
        for (view, layer) in self.layers.iter_mut().zip(scene) {
            if matches!(layer, Artwork::Live(feed, ..) if changes[*feed as usize]) {
                *view = None;
            }
        }
        let Some(tiles) = tiles else { return Ok(()) };
        for (i, layer) in scene.iter().enumerate() {
            let Artwork::Live(feed, position, fx) = layer else {
                continue;
            };
            if self.layers[i].is_some() {
                continue;
            }
            if let Some(tile) = tiles.get(*feed) {
                let Some((source, dest)) =
                    tile.regions(*feed, *position, self.q.width, self.q.height)
                else {
                    continue;
                };
                let view = self.live_view(*feed, &tile.bitmap)?;
                let mut layer = LayerView {
                    view,
                    source: rect(source),
                    dest: rect(dest),
                    orientation: position.orientation,
                    alpha: f32::from(fx.opacity) / 100.,
                    saturation: fx.saturation,
                };
                self.blur_tile(Slot::Live(i), &mut layer, &tile.bitmap, *fx)?;
                self.layers[i] = Some(layer);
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
                alpha: 1.,
                saturation: 100,
            })
        }
    }

    fn set_stream(&mut self, slot: u32, layer: &LayerView) {
        let (src, dest) = (&layer.source, &layer.dest);
        unsafe {
            // Slots can change when an input disconnects or a pointer vanishes.
            let (alpha, saturation) = &mut self.filters[slot as usize];
            if *alpha != layer.alpha {
                self.vc
                    .VideoProcessorSetStreamAlpha(&self.processor, slot, true, layer.alpha);
                *alpha = layer.alpha;
            }
            if *saturation != layer.saturation {
                if let Some(range) = self.saturation {
                    let level = range.Minimum
                        + ((range.Default - range.Minimum) as f32 * f32::from(layer.saturation)
                            / 100.)
                            .round() as i32;
                    self.vc.VideoProcessorSetStreamFilter(
                        &self.processor,
                        slot,
                        D3D11_VIDEO_PROCESSOR_FILTER_SATURATION,
                        layer.saturation != 100,
                        level,
                    );
                }
                *saturation = layer.saturation;
            }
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
            // Rectangles are persistent state on the processor, independent
            // of the rotating textures and output surfaces.
            let region = &mut self.regions[slot as usize];
            if *region != Some((*src, *dest)) {
                self.vc
                    .VideoProcessorSetStreamSourceRect(&self.processor, slot, true, Some(src));
                self.vc
                    .VideoProcessorSetStreamDestRect(&self.processor, slot, true, Some(dest));
                *region = Some((*src, *dest));
            }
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

    pub fn finish_switch(&mut self) {
        self.blur.finish_switch();
        self.mix = None;
        self.cache.clear();
    }

    fn surface(&self) -> Result<Surface> {
        let td = texture_desc(
            self.q.width,
            self.q.height,
            DXGI_FORMAT_NV12,
            D3D11_BIND_RENDER_TARGET,
        );
        let mut tex = None;
        let mut output = None;
        let desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        unsafe {
            self.device.CreateTexture2D(&td, None, Some(&mut tex))?;
            let tex = tex.as_ref().ok_or(E_FAIL)?;
            self.vd.CreateVideoProcessorOutputView(
                tex,
                &self.enumerator,
                &desc,
                Some(&mut output),
            )?;
        }
        let full = rect([0, 0, self.q.width as i32, self.q.height as i32]);
        let input = LayerView {
            view: self.view(&tex.ok_or(E_FAIL)?)?,
            source: full,
            dest: full,
            orientation: Orientation::IDENTITY,
            alpha: 1.,
            saturation: 100,
        };
        Ok(Surface {
            input,
            output: output.ok_or(E_FAIL)?,
            artwork: Vec::new(),
        })
    }

    fn scratch_surface(&mut self, pass: usize) -> Result<&Surface> {
        // Alternate targets so a pass never samples its own output.
        let slot = pass % 2;
        if self.scratch[slot].is_none() {
            self.scratch[slot] = Some(self.surface()?);
        }
        Ok(self.scratch[slot].as_ref().unwrap())
    }

    pub fn begin_switch(&mut self, switch: &Switch, tiles: crate::watch::Banner) -> Result<()> {
        self.mix = None;
        if !self.can_mix {
            return Err(E_NOTIMPL.into());
        }
        let surface = |snapshot: &Snapshot| -> Result<Surface> {
            let mut surface = self.surface()?;
            let full = surface.input.dest;
            let mut artwork = Vec::with_capacity(snapshot.planes.len());
            let side = usize::from(self.q.width < self.q.height);
            for (p, plane) in snapshot.planes.iter().enumerate() {
                if !snapshot.order[side].contains(&p) {
                    artwork.push(None);
                    continue;
                }
                if !self.supports(plane.orientation(side)) {
                    return Err(E_NOTIMPL.into());
                }
                let bitmap = plane.art.as_ref().map(|(p, _)| p);
                artwork.push(bitmap.map(|p| self.upload(p, full)).transpose()?);
            }
            surface.artwork = artwork;
            Ok(surface)
        };
        let surfaces = [surface(&switch.scenes[0])?, surface(&switch.scenes[1])?];
        self.mix = Some(Mix {
            surfaces,
            tiles: None,
        });
        self.switch_tiles(switch, tiles)
    }

    pub fn switch_tiles(&mut self, switch: &Switch, tiles: crate::watch::Banner) -> Result<()> {
        let Some(mut mix) = self.mix.take() else {
            return Ok(());
        };
        let changes = Tiles::changes(mix.tiles.as_deref(), tiles.as_deref());
        let side = usize::from(self.q.width < self.q.height);
        for (n, (surface, scene)) in mix.surfaces.iter_mut().zip(&switch.scenes).enumerate() {
            for &i in &scene.order[side] {
                let plane = &scene.planes[i];
                if let Source::Audience(feed) = plane.source {
                    if mix.tiles.is_some() && !changes[feed as usize] {
                        continue;
                    }
                    surface.artwork[i] =
                        if let Some(tile) = tiles.as_ref().and_then(|t| t.get(feed)) {
                            let mut view = self.upload(&tile.bitmap, surface.input.dest)?;
                            self.blur_tile(
                                Slot::Transition(n, i),
                                &mut view,
                                &tile.bitmap,
                                plane.effects,
                            )?;
                            Some(view)
                        } else {
                            None
                        };
                }
            }
        }
        mix.tiles = tiles;
        self.mix = Some(mix);
        Ok(())
    }

    fn canvas(&self) -> capture_studio::draw::Rect {
        capture_studio::draw::rect(0., 0., self.q.width as f32, self.q.height as f32)
    }

    fn video(
        &mut self,
        batch: &mut Batch,
        screen: &Screen,
        slot: Slot,
        orientation: Orientation,
        fx: Effects,
        resolve: impl FnOnce(f32) -> Frame,
    ) -> Result<()> {
        let Some(texture) = &screen.texture else {
            return Ok(());
        };
        let canvas = self.canvas();
        let bounds = |r: RECT| [r.left, r.top, r.right, r.bottom];
        let size = screen.size;
        let frame = resolve(size.Width as f32 / size.Height as f32);
        let (mut src, dst) = frame.oriented_rects(canvas, size.Width, size.Height, orientation);
        if screen.video_device() {
            for axis in 0..2 {
                src[axis] &= !1;
                src[axis + 2] = (src[axis + 2] & !1).max(src[axis] + 2);
            }
        }
        let (source, dest) = (rect(src), rect(dst));
        let detail = if self.detail.enabled()
            && batch.count == 0
            && matches!(slot, Slot::Video(_))
            && fx.blur == 0
            && fx.opacity == 100
            && orientation == Orientation::IDENTITY
        {
            self.downscale(screen, texture, src, dst)
        } else {
            None
        };
        let (view, region) = if let Some(scaled) = detail {
            scaled
        } else if fx.blur == 0 {
            (self.cached(texture)?, source)
        } else {
            let kind = if screen.browser() {
                Kind::Browser
            } else {
                Kind::Opaque
            };
            let (view, small) = self.blurred(slot, kind, texture, size, fx)?;
            let (crop, _) = frame.oriented_rects(canvas, small.Width, small.Height, orientation);
            (view, rect(crop))
        };
        let image = LayerView {
            view,
            source: region,
            dest,
            orientation,
            alpha: f32::from(fx.opacity) / 100.,
            saturation: fx.saturation,
        };
        if screen.browser() || fx.opacity < 100 {
            // Stream zero is the opaque base. Use the same alpha-capable
            // slots as artwork, including for a browser-only scene.
            self.overlay(batch, image);
        } else {
            batch.push(image, false);
        }
        if !self.cursor_disabled {
            if let Some(p) = screen.pointer() {
                if let (Some(tex), Some((crop, to))) = (
                    &p.texture,
                    p.sprite
                        .map_oriented(p.x, p.y, bounds(source), bounds(dest), orientation),
                ) {
                    if let Ok(view) = self.cached(tex) {
                        batch.push(
                            LayerView {
                                view,
                                source: rect(crop),
                                dest: rect(to),
                                orientation,
                                alpha: f32::from(fx.opacity) / 100.,
                                saturation: fx.saturation,
                            },
                            true,
                        );
                    }
                }
            }
        }

        Ok(())
    }

    fn overlay(&self, batch: &mut Batch, view: LayerView) {
        if batch.count == 0 {
            batch.push(self.black.clone().unwrap(), false);
        }
        batch.push(view, false);
    }

    fn transition(
        &mut self,
        mix: &Mix,
        switch: &Switch,
        t: f32,
        tracks: &[Track<Option<Screen>>],
        output: &ID3D11VideoProcessorOutputView,
    ) -> Result<()> {
        let canvas = self.canvas();
        let side = usize::from(self.q.width < self.q.height);
        let mut pair = Batch::new();
        for (i, surface) in mix.surfaces.iter().enumerate() {
            let mut batch = Batch::new();
            for &p in switch.scenes[i].order[side].iter().rev() {
                let plane = &switch.scenes[i].planes[p];
                let view = &surface.artwork[p];
                let frame = |aspect| plane.frame(side, canvas, aspect, t);
                let orientation = plane.orientation(side);
                if matches!(plane.source, Source::Video(_)) {
                    if let Some(screen) = tracks
                        .iter()
                        .find(|track| track.contains(i, plane.index))
                        .and_then(|track| track.value.as_ref())
                    {
                        self.video(
                            &mut batch,
                            screen,
                            Slot::Transition(i, p),
                            orientation,
                            plane.effects,
                            frame,
                        )?;
                    }
                } else if let Some(view) = view {
                    let frame = match plane.source {
                        Source::Audience(feed) => {
                            let Some(tile) = mix.tiles.as_ref().and_then(|tiles| tiles.get(feed))
                            else {
                                continue;
                            };
                            tile.content_frame(frame(feed.aspect()), feed, orientation)
                        }
                        _ => frame(plane.art.as_ref().unwrap().1),
                    };
                    if frame.visible.w <= 0. || frame.visible.h <= 0. {
                        continue;
                    }
                    let (src, dst) = frame.oriented_rects(
                        canvas,
                        view.source.right,
                        view.source.bottom,
                        orientation,
                    );
                    // Static artwork has already been filtered before upload.
                    let fx = if matches!(plane.source, Source::Audience(_)) {
                        plane.effects
                    } else {
                        Effects::default()
                    };
                    self.overlay(
                        &mut batch,
                        LayerView {
                            view: view.view.clone(),
                            source: rect(src),
                            dest: rect(dst),
                            orientation,
                            alpha: f32::from(fx.opacity) / 100.,
                            saturation: fx.saturation,
                        },
                    );
                }
            }
            self.blit(batch, &surface.output)?;
            let mut input = surface.input.clone();
            if i == 1 {
                input.alpha = t;
            }
            pair.push(input, false);
        }
        self.blit_nv12(pair, output, 2)
    }

    // Intermediates are already video-range 709. Restore the normal input
    // settings even if the driver rejects the pass.
    fn blit_nv12(
        &mut self,
        batch: Batch,
        output: &ID3D11VideoProcessorOutputView,
        inputs: u32,
    ) -> Result<()> {
        unsafe {
            let set = |this: &Self, space| {
                for slot in 0..inputs {
                    this.vc.VideoProcessorSetStreamColorSpace(
                        &this.processor,
                        slot,
                        &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: space },
                    );
                }
            };
            set(self, (1 << 2) | (1 << 4));
            let result = self.blit(batch, output);
            set(self, 1 << 2);
            result
        }
    }

    pub fn convert(
        &mut self,
        scene: &[Artwork],
        tracks: &[Track<Option<Screen>>],
        switch: Option<(&Switch, f32)>,
        redraw: bool,
    ) -> Result<Option<IMFSample>> {
        if redraw || switch.is_some() {
            self.current.fill(false);
        }
        let Some((index, sample)) = self.inputs.take()? else {
            return Ok(None);
        };
        // An unchanged desktop still needs timestamps at 60 fps. Reuse
        // pixels only after the hardware releases this specific surface.
        // Never modify an in-flight sample or copy through system memory.
        if self.current[index] {
            return Ok(Some(sample));
        }
        let output = self.output[index].clone();
        if let (Some((switch, t)), Some(mix)) = (switch, self.mix.take()) {
            if self.transition(&mix, switch, t, tracks, &output).is_ok() {
                self.mix = Some(mix);
                return Ok(Some(sample));
            }
            // Too many layers or unsupported blending: cut on this output
            // instead of stopping the encoder, recording or other outputs.
        }
        let canvas = self.canvas();
        let mut batch = Batch::new();
        let mut live = [false; MAX_INPUTS];
        for (i, layer) in scene.iter().enumerate() {
            if let Artwork::Video(id, position, fx) = layer {
                if let Some(screen) = tracks
                    .iter()
                    .find(|track| track.layers.contains(id))
                    .and_then(|track| track.value.as_ref())
                {
                    self.video(
                        &mut batch,
                        screen,
                        Slot::Video(*id),
                        position.orientation,
                        *fx,
                        |aspect| position.video_frame(canvas, aspect),
                    )?;
                }
            } else if let Some(view) = &self.layers[i] {
                self.overlay(&mut batch, view.clone());
                live[batch.count - 1] = matches!(layer, Artwork::Live(..));
            }
        }
        use crate::visual_stack::{compose, Composition};
        match compose(
            self.max_inputs as usize,
            &batch.cursors[..batch.count],
            &live[..batch.count],
            || !self.overlay_failed && self.blit_layers(&batch, &output).is_ok(),
        ) {
            Composition::SinglePass => self.blit(batch, &output)?,
            Composition::Composited => {}
            Composition::WithoutOverlays => {
                self.overlay_failed = true;
                let mut base = Batch::new();
                for (i, image) in batch.images.into_iter().flatten().enumerate() {
                    if !live[i] {
                        base.push(image, batch.cursors[i]);
                    }
                }
                self.blit(base, &output)?;
            }
        }
        self.current[index] = true;
        Ok(Some(sample))
    }

    /// Only needed when even dropping optional pointer sprites cannot fit
    /// the visible layers. Never read a captured pixel back to the CPU.
    fn blit_layers(
        &mut self,
        batch: &Batch,
        output: &ID3D11VideoProcessorOutputView,
    ) -> Result<()> {
        let mut images = batch
            .images
            .iter()
            .zip(&batch.cursors)
            .filter_map(|(image, cursor)| image.as_ref().filter(|_| !*cursor));
        let count = images.clone().count();
        let mut previous = None;
        for pass in crate::visual_stack::passes(count, self.max_inputs as usize) {
            let mut layers = Batch::new();
            if let Some(base) = previous.take() {
                layers.push(base, false);
            }
            for image in images.by_ref().take(pass.layers) {
                layers.push(image.clone(), false);
            }
            let target = if pass.last {
                output.clone()
            } else {
                let surface = self.scratch_surface(pass.index)?;
                previous = Some(surface.input.clone());
                surface.output.clone()
            };
            if pass.index == 0 {
                self.blit(layers, &target)?;
            } else {
                self.blit_nv12(layers, &target, 1)?;
            }
        }
        Ok(())
    }

    fn blit(&mut self, mut batch: Batch, output: &ID3D11VideoProcessorOutputView) -> Result<()> {
        // An empty scene or a disconnected input never exposes another display.
        if batch.count == 0 {
            batch.push(self.black.clone().ok_or(E_FAIL)?, false);
        }
        let Batch {
            images,
            cursors,
            count,
        } = batch;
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
                        output,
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
        Ok(())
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
