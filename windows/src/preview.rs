//! Visible studio, including when another app has focus. Each captured GPU surface feeds both canvases.
//! A changing screen commits a DirectComposition surface, never a WM_PAINT.
//! Only scene artwork and overlapping editor controls travel from RAM to the GPU.
mod feed;
mod transition;
use crate::scaler::Scaler;
use crate::screen::{CursorMode, Plan, Screen, Target, Track};
use capture_studio::transition::Switch;
use capture_studio::{
    draw::{Canvas, Rect},
    editor::{Editor, VideoStatus},
    studio::{Effects, Layer, Source},
    transform::Orientation,
    ui::PreviewOverlay,
};
pub use feed::Feed;
use std::sync::{atomic::Ordering::Relaxed, Arc};
use std::time::{Duration, Instant};
use transition::Animation;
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
    overlays: [Option<PreviewOverlay>; 2],
    accent: usize,
    layers: Vec<Layer>,
    underlays: [u16; 2],
    selected: u16,
    overlay_frame: (u64, u64, Option<u64>),
    side: usize,
    scale: f32,
}

struct ArtSurface {
    side: usize,
    index: usize,
    origin: [u32; 2],
    tile: Canvas,
    surface: IDCompositionSurface,
}

impl ArtSurface {
    fn refresh(&mut self, ui: &Editor, context: &ID3D11DeviceContext) -> Result<()> {
        ui.paint_art_tile(
            &mut self.tile,
            ui.stages[self.side],
            self.index,
            self.side,
            self.origin,
        );
        for pixel in self.tile.pixels.data_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let pixels = &self.tile.pixels;
        unsafe {
            Preview::write_sprite(
                context,
                &self.surface,
                pixels.width(),
                pixels.height(),
                pixels.data(),
            )
        }
    }
}

// Opacity is applied to the clipped group so it includes the cursor. Colour
// processing stays on the GPU and never mutates the shared reader surface.
unsafe fn apply_effects(
    device: &IDCompositionDevice,
    image: &IDCompositionVisual,
    clipped: &IDCompositionVisual,
    fx: Effects,
    size: (f32, f32),
) -> Result<()> {
    let saturation = if fx.saturation != 100 {
        let filter = device
            .cast::<IDCompositionDevice3>()?
            .CreateSaturationEffect()?;
        filter.SetSaturation2(f32::from(fx.saturation) / 100.)?;
        Some(filter)
    } else {
        None
    };
    if fx.blur != 0 {
        let blur = device
            .cast::<IDCompositionDevice3>()?
            .CreateGaussianBlurEffect()?;
        blur.SetStandardDeviation2(fx.blur_sigma(size.0, size.1))?;
        blur.SetBorderMode(windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD)?;
        if let Some(filter) = saturation {
            blur.SetInput(0, &filter, 0)?;
        }
        image.SetEffect(&blur)?;
    } else if let Some(filter) = saturation {
        image.SetEffect(&filter)?;
    }
    if fx.opacity != 100 {
        let group = device.CreateEffectGroup()?;
        group.SetOpacity2(f32::from(fx.opacity) / 100.)?;
        clipped.SetEffect(&group)?;
    }
    Ok(())
}

struct PointerVisual {
    visual: IDCompositionVisual,
    dest: Rect,
    orientation: Orientation,
}

fn image_matrix(orientation: Orientation, width: f32, height: f32, dest: Rect) -> Matrix3x2 {
    let [a, b, c, d, x, y] = orientation.matrix(width, height, dest);
    Matrix3x2 {
        M11: a,
        M12: b,
        M21: c,
        M22: d,
        M31: x,
        M32: y,
    }
}

#[derive(Clone, Copy, PartialEq)]
struct PointerState {
    x: i32,
    y: i32,
    buffer: usize,
    revision: u64,
}

impl From<&crate::screen::Pointer> for PointerState {
    fn from(pointer: &crate::screen::Pointer) -> Self {
        Self {
            x: pointer.x,
            y: pointer.y,
            buffer: pointer.sprite.pixels.as_ptr() as usize,
            revision: pointer.sprite.revision,
        }
    }
}

impl PointerState {
    fn same_image(self, other: Self) -> bool {
        self.buffer == other.buffer && self.revision == other.revision
    }
}

pub struct Preview {
    feed: Option<Arc<Feed>>,
    live_frame: u64,
    device: IDCompositionDevice,
    target: IDCompositionTarget,
    root: IDCompositionVisual,
    context: ID3D11DeviceContext,
    dev: ID3D11Device,
    tracks: Vec<Track<Picture>>,
    fps: u32,
    lines: u32,
    cursor: CursorMode,
    layout: Option<Layout>,
    pending: Option<Switch>,
    animation: Option<Animation>,
    overlays: [Option<IDCompositionSurface>; 2],
    feeds: Vec<ArtSurface>,
    last: Option<Instant>,
}

struct Picture {
    device: IDCompositionDevice,
    context: ID3D11DeviceContext,
    screen: Option<Screen>,
    browser: bool,
    lines: u32,
    scaler: Option<Scaler>,
    frame: Option<(IDCompositionSurface, SizeInt32)>,
    status: VideoStatus,
    retries: usize,
    cursors: Vec<PointerVisual>,
    pointer_image: Option<(IDCompositionSurface, i32, i32)>,
    pointer: Option<PointerState>,
    opened: Instant,
}

// BeginDraw can return a different subresource and drawing offset every time.
// Release the update view before EndDraw even when the update fails.
unsafe fn update(
    surface: &IDCompositionSurface,
    dirty: Option<RECT>,
    write: impl FnOnce(&ID3D11Texture2D, u32, u32, u32),
) -> Result<()> {
    let mut origin = POINT::default();
    let dxgi: IDXGISurface =
        surface.BeginDraw(dirty.as_ref().map(std::ptr::from_ref), &mut origin)?;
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
    pub fn open(
        h: HWND,
        plan: &Plan,
        fps: u32,
        show_cursor: bool,
        lines: u32,
        feed: Option<Arc<Feed>>,
    ) -> Result<Self> {
        unsafe {
            let monitor = plan
                .targets
                .iter()
                .find(|(_, t)| t.kind() == capture_studio::editor::SourceList::Displays);
            let dev = match &feed {
                Some(feed) => feed.device.get().ok_or(E_FAIL)?.clone(),
                None => Screen::preview_device(monitor.map_or(&Target::default(), |(_, t)| t))?,
            };
            let dxgi = dev.cast::<IDXGIDevice>()?;
            let device: IDCompositionDevice =
                DCompositionCreateDevice3(&dxgi).or_else(|_| DCompositionCreateDevice(&dxgi))?;
            let context = dev.GetImmediateContext()?;
            let root = device.CreateVisual()?;
            let visual = device.CreateTargetForHwnd(h, false)?;
            visual.SetRoot(&root)?;
            let cursor = if show_cursor {
                CursorMode::Preview
            } else {
                CursorMode::Hidden
            };
            if let Some(feed) = &feed {
                feed.enabled.store(true, Relaxed);
            }
            Ok(Self {
                feed,
                live_frame: 0,
                device,
                context,
                root,
                target: visual,
                dev,
                tracks: vec![],
                fps,
                cursor,
                lines,
                layout: None,
                pending: None,
                animation: None,
                overlays: [None, None],
                feeds: Vec::new(),
                last: None,
            })
        }
    }

    pub fn release_inputs(&mut self) {
        // Keep the composed image on screen until the recording device is ready.
        for track in &mut self.tracks {
            track.value.screen = None;
        }
    }

    pub fn is_live(&self) -> bool {
        self.feed.is_some()
    }

    pub fn needs_poll(&self) -> bool {
        self.is_live() || self.animation.is_some() || !self.tracks.is_empty()
    }

    pub fn retry_failed(&mut self) {
        if !self.is_live() {
            self.tracks.retain(|t| t.value.screen.is_some());
        }
    }

    pub fn sync(&mut self, plan: Plan, ui: &mut Editor) {
        // A static scene may have slept for minutes. Start a new sampling
        // interval rather than charging the next input for that time.
        self.last = None;
        let previous = self.animation.take();
        let mut switch = self.pending.take();
        ui.video_status.fill(VideoStatus::Opening);
        for &i in &plan.missing {
            ui.video_status[i] = VideoStatus::Failed(E_INVALIDARG.0);
        }
        let (dev, fps, cursor, lines) = (&self.dev, self.fps, self.cursor, self.lines);
        plan.reconcile(&mut self.tracks, switch.as_mut(), |target| {
            let mut picture = Picture {
                device: self.device.clone(),
                context: self.context.clone(),
                screen: None,
                browser: target.kind() == capture_studio::editor::SourceList::Browser,
                lines,
                scaler: None,
                frame: None,
                status: VideoStatus::Opening,
                retries: 0,
                cursors: Vec::with_capacity(2),
                pointer_image: None,
                pointer: None,
                opened: Instant::now(),
            };
            if self.feed.is_none() {
                picture.open(dev, target, fps, cursor);
            }
            picture
        });
        if let Some(feed) = &self.feed {
            feed.subscribe(self.tracks.iter().map(|t| t.target.clone()));
        }
        for track in &self.tracks {
            for &i in &track.layers {
                ui.video_status[i] = track.value.status;
            }
        }
        self.layout = None;
        self.animation = switch.map(|s| Animation::new(s, previous.as_ref()));
    }

    /// Keep updating healthy inputs while an unavailable input backs off.
    pub fn tick(&mut self, ui: &mut Editor, focused: bool, missed: u64) -> Result<bool> {
        let now = Instant::now();
        let mut redraw = false;
        let mut updated = false;
        let mut moved = false;
        let mut lines = 0;
        let mut source = "Scene";
        let mut frames = match &self.feed {
            Some(feed) => match feed.frames.try_lock() {
                Ok(frames) => Some(frames),
                Err(_) => return Ok(false),
            },
            None => None,
        };
        for (index, track) in self.tracks.iter_mut().enumerate() {
            let picture = &mut track.value;
            let previous = picture.status;
            if let Some(frames) = frames.as_mut() {
                let frame = &mut frames[index];
                let pointer = picture.pointer;
                if frame.failed {
                    picture.failed(E_FAIL.0);
                } else if let Some(src) = &frame.texture {
                    use crate::display_access::PendingDamage;
                    let update = std::mem::take(&mut frame.damage);
                    if update != PendingDamage::Clean || picture.frame.is_none() {
                        let dirty = match update {
                            PendingDamage::Patch([left, top, right, bottom]) => Some(RECT {
                                left,
                                top,
                                right,
                                bottom,
                            }),
                            _ => None,
                        };
                        redraw |= picture.copy_frame(src, frame.size, frame.camera, dirty)?;
                        picture.status =
                            VideoStatus::Ready(frame.size.Width as f32 / frame.size.Height as f32);
                        updated = true;
                    }
                    unsafe {
                        picture.move_pointer(Some(frame))?;
                    }
                    moved |= pointer != picture.pointer;
                    source = "Capture";
                    lines = lines.max(
                        picture
                            .scaler
                            .as_ref()
                            .map_or(frame.size.Height, |s| s.size.Height),
                    );
                }
            } else {
                if picture.screen.is_none() {
                    let Some(&delay) = [400, 1200, 3000].get(picture.retries) else {
                        continue;
                    };
                    if picture.opened.elapsed() < Duration::from_millis(delay) {
                        continue;
                    }
                    picture.retries += 1;
                    picture.open(&self.dev, &track.target, self.fps, self.cursor);
                }
                if picture.screen.is_some() {
                    let pointer = picture.pointer;
                    match picture.present() {
                        Ok(resize) => {
                            let screen = picture.screen.as_mut().unwrap();
                            updated |= screen.presented();
                            moved |= pointer != picture.pointer;
                            source = screen.backend();
                            lines = lines.max(
                                picture
                                    .scaler
                                    .as_ref()
                                    .map_or(screen.size.Height, |s| s.size.Height),
                            );
                            if resize {
                                picture.status = VideoStatus::Ready(
                                    screen.size.Width as f32 / screen.size.Height as f32,
                                );
                                picture.retries = 0;
                                redraw = true;
                            }
                        }
                        Err(e) => picture.failed(e.code().0),
                    }
                }
            }
            if picture.status != previous {
                for &i in &track.layers {
                    ui.video_status[i] = picture.status;
                }
                redraw = true;
            }
        }
        drop(frames);
        let ready = self.animation.is_some() && self.ready();
        if let Some(animation) = &mut self.animation {
            if redraw {
                animation.invalidate();
            } else if animation.tick(now, ready).unwrap_or(false) {
                updated = true;
            } else {
                self.end_animation();
                redraw = true;
            }
        }
        let chat_changed = ui.chat_preview_tick(now);
        let mut changes = [false; 2];
        if let Some(feed) = &self.feed {
            if let Ok(tiles) = feed.tiles.try_lock() {
                if ui.live_tiles.as_ref().map(Arc::as_ptr) != tiles.as_ref().map(Arc::as_ptr) {
                    changes = capture_studio::audience::Tiles::changes(
                        ui.live_tiles.as_deref(),
                        tiles.as_deref(),
                    );
                    ui.live_tiles.clone_from(&tiles);
                    self.live_frame = self.live_frame.wrapping_add(1);
                }
            }
        }
        changes[capture_studio::studio::Feed::Chat as usize] |= chat_changed;
        let feed_changed = changes.contains(&true);
        // Never hold the capture feed mutex while rasterising a preview.
        // Keep the existing fallback to a full layout on geometry changes.
        if feed_changed && !redraw && self.animation.is_none() {
            redraw = self.refresh_feeds(ui, changes).is_err();
        }
        if redraw {
            self.layout = None;
        } else if updated || moved || feed_changed {
            unsafe {
                self.device.Commit()?;
            }
        }
        let stats = &mut ui.preview_stats;
        stats.target = self.fps;
        if let Some(previous) = self.last.replace(now) {
            stats.add(
                focused,
                now - previous,
                missed,
                updated,
                moved.then(|| now.elapsed()),
            );
        }
        stats.source = if self.tracks.len() > 1 {
            "Scene"
        } else {
            source
        };
        stats.lines = lines;
        Ok(redraw)
    }
}

impl Picture {
    fn open(&mut self, dev: &ID3D11Device, target: &Target, fps: u32, cursor: CursorMode) {
        self.opened = Instant::now();
        match Screen::open(dev, target, fps, cursor, Some(self.lines)) {
            Ok(screen) => {
                self.screen = Some(screen);
                self.status = VideoStatus::Opening;
            }
            Err(e) => self.failed(e.code().0),
        }
    }

    fn failed(&mut self, code: i32) {
        self.screen = None;
        self.frame = None;
        self.scaler = None;
        self.status = VideoStatus::Failed(code);
        self.opened = Instant::now();
        if code == E_ACCESSDENIED.0 {
            self.retries = 3;
        }
    }

    fn present(&mut self) -> Result<bool> {
        let screen = self.screen.as_mut().ok_or(E_FAIL)?;
        if screen.closed() {
            return Err(E_ABORT.into());
        }
        if !screen.acquire_with_cache(self.frame.is_some())? {
            if self.frame.is_none()
                && !screen.recovering()
                && self.opened.elapsed() > Duration::from_secs(10)
            {
                return Err(E_FAIL.into());
            }
            return Ok(false);
        }
        if !screen.presented() {
            if self.frame.is_some() {
                unsafe {
                    self.move_pointer(None)?;
                }
            }
            return Ok(false);
        }
        let src = screen.texture.take().ok_or(E_FAIL)?;
        let size = screen.size;
        let yuv = screen.video_device();
        let dirty = screen.dirty_rect();
        let resize = self.copy_frame(&src, size, yuv, dirty);
        drop(src);
        self.screen.as_mut().unwrap().release_preview()?;
        let resize = resize?;
        unsafe {
            self.move_pointer(None)?;
        }
        Ok(resize)
    }

    fn copy_frame(
        &mut self,
        src: &ID3D11Texture2D,
        size: SizeInt32,
        yuv: bool,
        dirty: Option<RECT>,
    ) -> Result<bool> {
        let mut resize = self.frame.as_ref().is_none_or(|(_, s)| *s != size);
        unsafe {
            if resize {
                self.scaler = if yuv {
                    // A camera's YUV texture must be converted to BGRA even at native size.
                    let height = size.Height as u32;
                    let lines = if self.lines == 0 {
                        height
                    } else {
                        height.min(self.lines)
                    };
                    Some(Scaler::new(&self.context, size, lines)?)
                } else if !self.browser && self.lines > 0 && self.lines < size.Height as u32 {
                    Scaler::new(&self.context, size, self.lines).ok()
                } else {
                    None
                };
            }
            if self.scaler.as_ref().is_some_and(|s| s.scale(src).is_err()) {
                if yuv {
                    return Err(E_FAIL.into());
                }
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
                    // Preserve the composition visual's alpha. The optional
                    // video scaler above would replace it with opaque pixels.
                    if self.browser {
                        DXGI_ALPHA_MODE_PREMULTIPLIED
                    } else {
                        DXGI_ALPHA_MODE_IGNORE
                    },
                )?;
                self.frame = Some((frame, size));
            }
            {
                let src = self.scaler.as_ref().map_or(src, |s| &s.image);
                let surface = &self.frame.as_ref().unwrap().0;
                // BeginDraw returns the destination origin of the update,
                // which need not match the source rectangle's coordinates.
                if let Some(r) = dirty.filter(|_| !resize && self.scaler.is_none()) {
                    let region = D3D11_BOX {
                        left: r.left as u32,
                        top: r.top as u32,
                        right: r.right as u32,
                        bottom: r.bottom as u32,
                        back: 1,
                        ..Default::default()
                    };
                    if update(surface, Some(r), |to, sub, x, y| {
                        self.context
                            .CopySubresourceRegion(to, sub, x, y, 0, src, 0, Some(&region))
                    })
                    .is_ok()
                    {
                        return Ok(false);
                    }
                    // Some drivers accept only full-surface updates.
                }
                update(surface, None, |to, sub, x, y| {
                    self.context
                        .CopySubresourceRegion(to, sub, x, y, 0, src, 0, None)
                })?;
            }
        }
        Ok(resize)
    }

    unsafe fn move_pointer(&mut self, live: Option<&feed::Frame>) -> Result<()> {
        let cursor = match live {
            Some(frame) => frame.pointer.zip(frame.sprite.as_ref()),
            None => self
                .screen
                .as_ref()
                .and_then(Screen::pointer)
                .map(|p| (PointerState::from(p), &p.sprite)),
        };
        let Some((next, sprite)) = cursor else {
            if self.pointer.take().is_some() {
                for cursor in &self.cursors {
                    cursor.visual.SetContent(None)?;
                }
            }
            return Ok(());
        };
        if self.pointer == Some(next) {
            return Ok(());
        }
        let upload = self.pointer.is_none_or(|p| !p.same_image(next));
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
            update(image, None, |to, sub, x, y| {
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
        self.pointer = Some(next);
        self.position_pointer(upload)
    }

    unsafe fn position_pointer(&self, upload: bool) -> Result<()> {
        let (Some(next), Some((image, _, _)), Some((_, size))) =
            (self.pointer, &self.pointer_image, &self.frame)
        else {
            return Ok(());
        };
        for cursor in &self.cursors {
            if upload {
                cursor.visual.SetContent(image)?;
            }
            let mut transform = image_matrix(
                cursor.orientation,
                size.Width as f32,
                size.Height as f32,
                cursor.dest,
            );
            transform.M31 += next.x as f32 * transform.M11 + next.y as f32 * transform.M21;
            transform.M32 += next.x as f32 * transform.M12 + next.y as f32 * transform.M22;
            cursor.visual.SetTransform2(&transform)?;
        }
        Ok(())
    }
}

impl Preview {
    fn refresh_feeds(&mut self, ui: &Editor, changes: [bool; 2]) -> Result<()> {
        let layout = self.layout.as_mut().ok_or(E_FAIL)?;
        if self.pending.is_some()
            || ui.simulation.is_some()
            || layout.layers != ui.doc.scene().layers
            || layout.underlays != [0, 1].map(|side| ui.preview_underlays(side))
        {
            return Err(E_FAIL.into());
        }
        for surface in &mut self.feeds {
            if let Source::Audience(feed) = layout.layers[surface.index].source {
                if changes[feed as usize] {
                    surface.refresh(ui, &self.context)?;
                }
            }
        }
        layout.overlay_frame.0 = self.live_frame;
        layout.overlay_frame.2 = ui.audience.chat_frame();
        Ok(())
    }

    // The composition tree is above the HWND bitmap. Upload just the UI
    // covering video, with window-relative source and surface-relative damage.
    unsafe fn paint_overlay(
        &self,
        c: &Canvas,
        surface: &IDCompositionSurface,
        bounds: [u32; 4],
        dirty: Option<[u32; 4]>,
    ) -> Result<()> {
        let [left, top, right, bottom] = dirty.unwrap_or(bounds);
        let region = dirty.map(|_| RECT {
            left: (left - bounds[0]) as i32,
            top: (top - bounds[1]) as i32,
            right: (right - bounds[0]) as i32,
            bottom: (bottom - bounds[1]) as i32,
        });
        let stride = c.pixels.width() * 4;
        let data = &c.pixels.data()[top as usize * stride as usize + left as usize * 4..];
        update(surface, region, |to, sub, x, y| {
            let dst = D3D11_BOX {
                left: x,
                top: y,
                right: x + (right - left),
                bottom: y + (bottom - top),
                front: 0,
                back: 1,
            };
            self.context
                .UpdateSubresource(to, sub, Some(&dst), data.as_ptr().cast(), stride, 0);
        })
    }

    // A cached dialog frame is valid only between full paints. Update its
    // intersection with each video surface before erasing those HWND pixels.
    pub unsafe fn chat_patch(&self, c: &mut Canvas, [l, t, r, b]: [u32; 4]) -> Result<()> {
        let layout = self.layout.as_ref().ok_or(E_FAIL)?;
        let mut changed = false;
        for (area, surface) in layout.overlays.iter().zip(&self.overlays) {
            let (Some(area), Some(surface)) = (area, surface) else {
                continue;
            };
            let [x, y, right, bottom] = area.bounds;
            let clip = [x.max(l), y.max(t), right.min(r), bottom.min(b)];
            if clip[0] < clip[2] && clip[1] < clip[3] {
                self.paint_overlay(c, surface, area.bounds, Some(clip))?;
                c.erase_px(clip);
                changed = true;
            }
        }
        if changed {
            self.device.Commit()?;
        }
        Ok(())
    }

    /// Called only on an editor repaint, with premultiplied BGRA UI pixels.
    pub fn layout(&mut self, ui: &Editor, c: &mut Canvas) -> Result<()> {
        if self.animation.is_some() {
            if self.animation_layout(ui, c).unwrap_or(false) {
                for area in ui.stages {
                    c.erase(area);
                }
                return Ok(());
            }
            self.end_animation();
        }
        let overlays = ui.preview_overlays(c);
        self.compose(ui, c, overlays)?;
        // Avoid drawing translucent artwork twice. On failure the regular
        // window bitmap still has the menu and can be presented as-is.
        for area in overlays.into_iter().flatten() {
            c.erase_px(area.bounds);
        }
        Ok(())
    }

    fn compose(
        &mut self,
        ui: &Editor,
        c: &Canvas,
        overlays: [Option<PreviewOverlay>; 2],
    ) -> Result<()> {
        let areas = ui.stages.map(|r| c.bounds_px(r));
        let accent = ui.appearance().accent;
        let layers = &ui.doc.scene().layers;
        // Handles hide during output changes even if the selection stays put.
        let selected = if ui.can_edit_sources() {
            ui.selection()
        } else {
            0
        };
        // Local chat also changes while the scene geometry is stationary,
        // including during record-only capture and after a simulation ends.
        let overlay_frame = (
            self.live_frame,
            ui.simulation_frame(),
            ui.audience.chat_frame(),
        );
        let underlays = [0, 1].map(|side| ui.preview_underlays(side));
        if self.layout.as_ref().is_some_and(|s| {
            (s.overlay_frame == overlay_frame || underlays == [0, 0])
                && s.underlays == underlays
                && s.areas == areas
                && s.overlays == overlays
                && s.accent == accent
                && s.selected == selected
                && s.side == ui.side
                && s.layers == *layers
                && s.scale == c.scale
        }) {
            // Hover, typing, live meters and settings edits change the panel
            // even when scene geometry is unchanged. Reuse its existing surface.
            let refresh = self
                .layout
                .as_ref()
                .is_some_and(|s| s.overlay_frame != overlay_frame);
            unsafe {
                let mut changed = false;
                for (area, surface) in overlays.iter().zip(&self.overlays) {
                    if let (Some(area), Some(surface)) = (area, surface) {
                        if refresh {
                            self.paint_overlay(c, surface, area.bounds, None)?;
                            changed = true;
                        } else if let Some(popup) = area.popup {
                            if self
                                .paint_overlay(c, surface, area.bounds, Some(popup))
                                .is_err()
                            {
                                // Some drivers only accept a full-surface update.
                                self.paint_overlay(c, surface, area.bounds, None)?;
                            }
                            changed = true;
                        }
                    }
                }
                if changed {
                    self.device.Commit()?;
                }
            }
            if let Some(layout) = &mut self.layout {
                layout.overlay_frame = overlay_frame;
            }
            return Ok(());
        }
        unsafe {
            self.root.RemoveAllVisuals()?;
            self.overlays = [None, None];
            self.feeds.clear();
            for t in &mut self.tracks {
                t.value.cursors.clear();
            }
            for (i, [left, top, right, bottom]) in areas.into_iter().enumerate() {
                if right <= left || bottom <= top {
                    continue;
                }
                let stack = self.device.CreateVisual()?;
                if underlays[i] != 0
                    || layers.iter().any(|l| {
                        l.shown(i) && l.video().is_some() && (1..100).contains(&l.effects.opacity)
                    })
                {
                    let black = self.sprite(1, 1, &[0, 0, 0, 255])?;
                    let base = self.device.CreateVisual()?;
                    base.SetContent(&black)?;
                    base.SetBitmapInterpolationMode(
                        DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    )?;
                    let canvas = capture_studio::draw::rect(
                        left as f32,
                        top as f32,
                        (right - left) as f32,
                        (bottom - top) as f32,
                    );
                    base.SetTransform2(&image_matrix(Orientation::IDENTITY, 1., 1., canvas))?;
                    stack.AddVisual(&base, false, None)?;
                }
                for index in ui.doc.scene().order(i).rev() {
                    let layer = &layers[index];
                    if !layer.shown(i) || layer.effects.opacity == 0 {
                        continue;
                    }
                    if layer.video().is_none() {
                        if underlays[i] & (1 << index) != 0 {
                            let stage = ui.stages[i];
                            let [x, y, r, b] = c.bounds_px(ui.layer_frames[i][index].clip(stage));
                            if x >= r || y >= b {
                                continue;
                            }
                            let mut art = ArtSurface {
                                side: i,
                                index,
                                origin: [x, y],
                                tile: Canvas::new(r - x, b - y, c.scale),
                                surface: self.device.CreateSurface(
                                    r - x,
                                    b - y,
                                    DXGI_FORMAT_B8G8R8A8_UNORM,
                                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                                )?,
                            };
                            art.refresh(ui, &self.context)?;
                            let visual = self.device.CreateVisual()?;
                            visual.SetContent(&art.surface)?;
                            visual.SetOffsetX2(x as f32)?;
                            visual.SetOffsetY2(y as f32)?;
                            stack.AddVisual(&visual, false, None)?;
                            if matches!(layer.source, Source::Audience(_)) {
                                self.feeds.push(art);
                            }
                        }
                        continue;
                    }
                    let Some(track) = self.tracks.iter_mut().find(|t| t.layers.contains(&index))
                    else {
                        continue;
                    };
                    let picture = &mut track.value;
                    let Some((screen, size)) = &picture.frame else {
                        continue;
                    };
                    let image = self.device.CreateVisual()?;
                    image.SetContent(screen)?;
                    let frame = ui.layer_frames[i][index];
                    let px = |area: Rect| Rect {
                        x: area.x * c.scale,
                        y: area.y * c.scale,
                        w: area.w * c.scale,
                        h: area.h * c.scale,
                    };
                    let dest = px(frame.full);
                    let visible = px(frame.clip(ui.stages[i]));
                    let output = picture.scaler.as_ref().map_or(*size, |s| s.size);
                    let orientation = layers[index].positions[i].orientation;
                    image.SetTransform2(&image_matrix(
                        orientation,
                        output.Width as f32,
                        output.Height as f32,
                        dest,
                    ))?;
                    let clipped = self.device.CreateVisual()?;
                    let clip = self.device.CreateRectangleClip()?;
                    clip.SetLeft2(visible.x)?;
                    clip.SetTop2(visible.y)?;
                    clip.SetRight2(visible.r())?;
                    clip.SetBottom2(visible.b())?;
                    clipped.SetClip(&clip)?;
                    let cursor = ui
                        .doc
                        .cursor
                        .then(|| self.device.CreateVisual())
                        .transpose()?;
                    crate::visual_stack::attach(
                        &image,
                        cursor.as_ref(),
                        |child, above, reference| clipped.AddVisual(child, above, reference),
                    )?;
                    if let Some(visual) = cursor {
                        picture.cursors.push(PointerVisual {
                            visual,
                            dest,
                            orientation,
                        });
                    }
                    apply_effects(
                        &self.device,
                        &image,
                        &clipped,
                        layer.effects,
                        (output.Width as f32, output.Height as f32),
                    )?;
                    stack.AddVisual(&clipped, false, None)?;
                }
                let foreground = if let Some(area) = overlays[i] {
                    let [left, top, right, bottom] = area.bounds;
                    let surface = self.device.CreateSurface(
                        right - left,
                        bottom - top,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )?;
                    self.paint_overlay(c, &surface, area.bounds, None)?;
                    let overlay = self.device.CreateVisual()?;
                    overlay.SetContent(&surface)?;
                    overlay.SetOffsetX2(left as f32)?;
                    overlay.SetOffsetY2(top as f32)?;
                    self.overlays[i] = Some(surface);
                    Some(overlay)
                } else {
                    None
                };
                crate::visual_stack::attach(
                    &stack,
                    foreground.as_ref(),
                    |child, above, reference| self.root.AddVisual(child, above, reference),
                )?;
            }
            for track in &mut self.tracks {
                track.value.position_pointer(true)?;
            }
            self.device.Commit()?;
        }
        self.layout = Some(Layout {
            areas,
            overlays,
            accent,
            layers: layers.clone(),
            underlays,
            overlay_frame,
            selected,
            side: ui.side,
            scale: c.scale,
        });
        Ok(())
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(feed) = &self.feed {
            feed.enabled.store(false, Relaxed);
            feed.subscribe(std::iter::empty());
        }
        unsafe {
            let _ = self.target.SetRoot(None);
            let _ = self.device.Commit();
        }
    }
}
