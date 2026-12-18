//! Visible idle editor, including when another app has focus. One captured GPU surface feeds both canvases.
//! A changing screen commits a DirectComposition surface, never a WM_PAINT.
//! Only the little editor's own static artwork travels from RAM to the GPU.
use crate::screen::{CursorMode, Screen, Target};
use capture_studio::{
    draw::{Canvas, Rect},
    editor::Editor,
    studio::Layer,
};
use std::time::{Duration, Instant};
use windows::{
    core::{Interface, Result},
    Foundation::Numerics::Matrix3x2,
    Graphics::SizeInt32,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D11::*,
            DirectComposition::*,
            Dxgi::{Common::*, *},
        },
    },
};

#[derive(PartialEq)]
struct Layout {
    areas: [[u32; 4]; 2],
    layers: Vec<Layer>,
    selected: Option<usize>,
    side: usize,
    scale: f32,
}

struct PointerVisual {
    visual: IDCompositionVisual,
    dest: Rect,
}

#[derive(Clone, Copy, PartialEq)]
struct PointerState {
    x: i32,
    y: i32,
    buffer: usize,
    revision: u64,
}

pub struct Preview {
    device: IDCompositionDevice,
    target: IDCompositionTarget,
    root: IDCompositionVisual,
    context: ID3D11DeviceContext,
    screen: Screen,
    lines: u32,
    scaler: Option<Scaler>,

    frame: Option<(IDCompositionSurface, SizeInt32)>,
    layout: Option<Layout>,
    cursors: Vec<PointerVisual>,
    pointer_image: Option<(IDCompositionSurface, i32, i32)>,
    pointer: Option<PointerState>,
    opened: Instant,
    pub clock: capture_studio::pacing::Clock,
    last: Option<Instant>,
}

// BeginDraw can return a different subresource and drawing offset every time.
// Release the update view before EndDraw even when the update fails.
unsafe fn update(
    surface: &IDCompositionSurface,
    write: impl FnOnce(&ID3D11Texture2D, u32, u32, u32),
) -> Result<()> {
    let mut origin = POINT::default();
    let dxgi: IDXGISurface = surface.BeginDraw(None, &mut origin)?;
    let result = (|| -> Result<()> {
        if origin.x < 0 || origin.y < 0 {
            return Err(E_INVALIDARG.into());
        }
        let mut subresource = 0;
        let texture: ID3D11Texture2D = match dxgi.cast::<IDXGISurface2>() {
            Ok(view) => view.GetResource(&mut subresource)?,
            Err(_) => dxgi.cast()?,
        };
        write(&texture, subresource, origin.x as u32, origin.y as u32);
        Ok(())
    })();
    drop(dxgi);
    surface.EndDraw()?;
    result
}

impl Preview {
    pub fn open(h: HWND, target: &Target, fps: u32, show_cursor: bool, lines: u32) -> Result<Self> {
        unsafe {
            let dev = Screen::preview_device(target)?;
            let device: IDCompositionDevice =
                DCompositionCreateDevice(&dev.cast::<IDXGIDevice>()?)?;
            let context = dev.GetImmediateContext()?;
            let root = device.CreateVisual()?;
            let visual = device.CreateTargetForHwnd(h, false)?;
            visual.SetRoot(&root)?;
            let cursor = if show_cursor {
                CursorMode::Preview
            } else {
                CursorMode::Hidden
            };
            let screen = Screen::open(&dev, target, fps, cursor)?;
            Ok(Self {
                device,
                context,
                root,
                target: visual,
                screen,
                lines,
                scaler: None,
                frame: None,
                layout: None,
                cursors: Vec::with_capacity(2),
                pointer_image: None,
                pointer: None,
                opened: Instant::now(),
                clock: capture_studio::pacing::Clock::new(Instant::now(), fps),
                last: None,
            })
        }
    }

    /// True only when the editor needs to recalculate the canvas geometry.
    pub fn tick(
        &mut self,
        stats: &mut capture_studio::pacing::Stats,
        focused: bool,
        missed: u64,
    ) -> Result<bool> {
        let now = Instant::now();
        let pointer = self.pointer;
        let result = self.present();
        if let Some(previous) = self.last.replace(now) {
            stats.add(
                focused,
                now - previous,
                missed,
                self.screen.presented(),
                (pointer != self.pointer).then(|| now.elapsed()),
            );
        }
        stats.source = self.screen.backend();
        stats.lines = self
            .scaler
            .as_ref()
            .map_or(self.screen.size.Height, |s| s.size.Height);
        self.screen.release_preview();
        result
    }

    fn present(&mut self) -> Result<bool> {
        let screen = &mut self.screen;
        if screen.closed() {
            return Err(E_ABORT.into());
        }
        if !screen.acquire_with_cache(self.layout.is_some())? {
            if self.frame.is_none() && self.opened.elapsed() > Duration::from_secs(5) {
                return Err(E_FAIL.into());
            }
            return Ok(false);
        }
        if !screen.presented() {
            if self.frame.is_some() && self.layout.is_some() {
                unsafe {
                    self.move_pointer()?;
                    self.device.Commit()?;
                }
            }
            return Ok(false);
        }
        let src = screen.texture.as_ref().ok_or(E_FAIL)?;
        let size = screen.size;
        let mut resize = self.frame.as_ref().is_none_or(|(_, s)| *s != size);
        unsafe {
            if resize {
                self.scaler = if self.lines > 0 && self.lines < size.Height as u32 {
                    Scaler::new(&self.context, size, self.lines).ok()
                } else {
                    None
                };
            }
            if self.scaler.as_ref().is_some_and(|s| s.scale(src).is_err()) {
                // Older GPUs can reject RGB-to-RGB scaling. Retry at native resolution.
                self.lines = 0;
                self.scaler = None;
                resize = true;
            }
            if resize {
                let output = self.scaler.as_ref().map_or(size, |s| s.size);
                let frame = self.device.CreateSurface(
                    output.Width as u32,
                    output.Height as u32,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_IGNORE,
                )?;
                self.frame = Some((frame, size));
                self.layout = None;
            }
            {
                let src = self.scaler.as_ref().map_or(src, |s| &s.image);
                let surface = &self.frame.as_ref().unwrap().0;
                update(surface, |to, sub, x, y| {
                    self.context
                        .CopySubresourceRegion(to, sub, x, y, 0, src, 0, None)
                })?;
            }
            if !resize {
                self.move_pointer()?;
                self.device.Commit()?;
            }
        }
        Ok(resize)
    }

    unsafe fn move_pointer(&mut self) -> Result<()> {
        let screen = &self.screen;
        let Some(pointer) = screen.pointer() else {
            if self.pointer.take().is_some() {
                for cursor in &self.cursors {
                    cursor.visual.SetContent(None)?;
                }
            }
            return Ok(());
        };
        let sprite = &pointer.sprite;
        let next = PointerState {
            x: pointer.x,
            y: pointer.y,
            buffer: sprite.pixels.as_ptr() as usize,
            revision: sprite.revision,
        };
        if self.pointer == Some(next) {
            return Ok(());
        }
        let upload = self
            .pointer
            .is_none_or(|p| p.buffer != next.buffer || p.revision != next.revision);
        let (w, h) = (sprite.width, sprite.height);
        if self
            .pointer_image
            .as_ref()
            .is_none_or(|(_, width, height)| (*width, *height) != (w, h))
        {
            self.pointer_image = Some((
                self.device.CreateSurface(
                    w as u32,
                    h as u32,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?,
                w,
                h,
            ));
        }
        let image = &self.pointer_image.as_ref().unwrap().0;
        if upload {
            update(image, |to, sub, x, y| {
                let dst = D3D11_BOX {
                    left: x,
                    top: y,
                    right: x + w as u32,
                    bottom: y + h as u32,
                    front: 0,
                    back: 1,
                };
                self.context.UpdateSubresource(
                    to,
                    sub,
                    Some(&dst),
                    sprite.pixels.as_ptr().cast(),
                    capture_studio::cursor::STRIDE as u32,
                    0,
                );
            })?;
        }
        for cursor in &self.cursors {
            let sx = cursor.dest.w / screen.size.Width as f32;
            let sy = cursor.dest.h / screen.size.Height as f32;
            if upload {
                cursor.visual.SetContent(image)?;
            }
            cursor.visual.SetTransform2(&Matrix3x2 {
                M11: sx,
                M22: sy,
                M12: 0.,
                M21: 0.,
                M31: cursor.dest.x + next.x as f32 * sx,
                M32: cursor.dest.y + next.y as f32 * sy,
            })?;
        }
        self.pointer = Some(next);
        Ok(())
    }

    /// Called only on an editor repaint, with premultiplied BGRA UI pixels.
    pub fn layout(&mut self, ui: &Editor, c: &Canvas) -> Result<()> {
        let areas = ui.stages.map(|r| c.bounds_px(r));
        let layers = &ui.doc.scene().layers;
        if self.layout.as_ref().is_some_and(|s| {
            s.areas == areas
                && s.selected == ui.selected
                && s.side == ui.side
                && s.layers == *layers
                && s.scale == c.scale
        }) {
            return Ok(());
        }
        let (screen, size) = self.frame.as_ref().ok_or(E_FAIL)?;
        let has_art = layers.iter().any(|layer| layer.visible);
        unsafe {
            self.root.RemoveAllVisuals()?;
            self.cursors.clear();
            self.pointer = None;
            for [left, top, right, bottom] in areas {
                if right <= left || bottom <= top {
                    continue;
                }
                let (w, h) = (right - left, bottom - top);
                let image = self.device.CreateVisual()?;
                image.SetContent(screen)?;
                let dest = capture_studio::draw::rect(left as f32, top as f32, w as f32, h as f32)
                    .fit(size.Width as f32 / size.Height as f32);
                image.SetTransform2(&Matrix3x2 {
                    M11: dest.w / self.scaler.as_ref().map_or(*size, |s| s.size).Width as f32,
                    M22: dest.h / self.scaler.as_ref().map_or(*size, |s| s.size).Height as f32,
                    M31: dest.x,
                    M32: dest.y,
                    M12: 0.,
                    M21: 0.,
                })?;
                let clipped = self.device.CreateVisual()?;
                let clip = self.device.CreateRectangleClip()?;
                clip.SetLeft2(dest.x)?;
                clip.SetTop2(dest.y)?;
                clip.SetRight2(dest.r())?;
                clip.SetBottom2(dest.b())?;
                clipped.SetClip(&clip)?;
                clipped.AddVisual(&image, true, None)?;
                if ui.doc.cursor {
                    let visual = self.device.CreateVisual()?;
                    clipped.AddVisual(&visual, true, &image)?;
                    self.cursors.push(PointerVisual { visual, dest });
                }
                self.root.AddVisual(&clipped, true, None)?;
                if !has_art {
                    continue;
                }
                let surface = self.device.CreateSurface(
                    w,
                    h,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?;
                let stride = c.pixels.width() * 4;
                let data = &c.pixels.data()[(top as usize * stride as usize + left as usize * 4)..];
                update(&surface, |to, sub, x, y| {
                    let dst = D3D11_BOX {
                        left: x,
                        top: y,
                        right: x + w,
                        bottom: y + h,
                        front: 0,
                        back: 1,
                    };
                    self.context.UpdateSubresource(
                        to,
                        sub,
                        Some(&dst),
                        data.as_ptr().cast(),
                        stride,
                        0,
                    );
                })?;
                let overlay = self.device.CreateVisual()?;
                overlay.SetContent(&surface)?;
                overlay.SetOffsetX2(left as f32)?;
                overlay.SetOffsetY2(top as f32)?;
                self.root.AddVisual(&overlay, true, None)?;
            }
            self.move_pointer()?;
            self.device.Commit()?;
        }
        self.layout = Some(Layout {
            areas,
            layers: layers.clone(),
            selected: ui.selected,
            side: ui.side,
            scale: c.scale,
        });
        Ok(())
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            let _ = self.target.SetRoot(None);
            let _ = self.device.Commit();
        }
    }
}

// Independent preview resolution. Keep a single reusable BGRA output on
// the capture adapter, never allocate an encoder or read a frame back.
struct Scaler {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    output: ID3D11VideoProcessorOutputView,
    image: ID3D11Texture2D,
    size: SizeInt32,
}

impl Scaler {
    unsafe fn new(context: &ID3D11DeviceContext, src: SizeInt32, lines: u32) -> Result<Self> {
        let dev = context.GetDevice()?;
        let device: ID3D11VideoDevice = dev.cast()?;
        let context: ID3D11VideoContext = context.cast()?;
        let height = lines;
        let width = ((src.Width as u32 * height / src.Height as u32) & !1).max(2);
        let rate = DXGI_RATIONAL {
            Numerator: 60,
            Denominator: 1,
        };
        let enumerator =
            device.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                OutputFrameRate: rate,
                InputWidth: src.Width as u32,
                InputHeight: src.Height as u32,
                OutputWidth: width,
                OutputHeight: height,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            })?;
        let processor = device.CreateVideoProcessor(&enumerator, 0)?;
        context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
        let mut image = None;
        dev.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                ArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut image),
        )?;
        let image = image.ok_or(E_FAIL)?;
        let mut output = None;
        device.CreateVideoProcessorOutputView(
            &image,
            &enumerator,
            &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            },
            Some(&mut output),
        )?;
        Ok(Self {
            device,
            context,
            processor,
            enumerator,
            output: output.ok_or(E_FAIL)?,
            image,
            size: SizeInt32 {
                Width: width as i32,
                Height: height as i32,
            },
        })
    }
    unsafe fn scale(&self, src: &ID3D11Texture2D) -> Result<()> {
        use std::mem::ManuallyDrop;
        let mut view = None;
        self.device.CreateVideoProcessorInputView(
            src,
            &self.enumerator,
            &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                ..Default::default()
            },
            Some(&mut view),
        )?;
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: TRUE,
            pInputSurface: ManuallyDrop::new(view),
            ..Default::default()
        };
        let result = self.context.VideoProcessorBlt(
            &self.processor,
            &self.output,
            0,
            std::slice::from_ref(&stream),
        );
        ManuallyDrop::drop(&mut stream.pInputSurface);
        result
    }
}
