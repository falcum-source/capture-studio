//! Desktop duplication for local displays, Windows.Graphics.Capture for
//! individual windows and displays that cannot be duplicated by this GPU.
//! Camera inputs supply NV12 or YUY2 and browser visuals use Windows.Graphics.Capture.
//! All sources leave the frame on the same D3D11 device as the consumer.
use crate::display_access::{Action, DisplayAccess};
use capture_studio::{editor::SourceList, studio::VideoSource, transition::Switch};
use std::time::Instant;
mod camera;
mod display;
mod pointer;
pub use pointer::{CursorMode, Pointer};

/// Logical layers can reference the same exclusive camera or DXGI output.
/// During capture the preview borrows GPU snapshots from these same inputs.
#[derive(Default)]
pub struct Plan {
    pub targets: Vec<(usize, Target)>,
    pub missing: Vec<usize>,
}
impl Plan {
    pub fn audio_pid(&self, doc: &capture_studio::studio::Studio) -> u32 {
        // Match the exact layer shown in Sound. If it's gone, don't start
        // capturing the next window in the scene in its place.
        let Some((index, _)) = doc.visible_videos().find(|(_, v)| v.kind.app_audio()) else {
            return 0;
        };
        self.targets
            .iter()
            .find(|(i, _)| *i == index)
            .map_or(0, |(_, t)| t.pid)
    }

    pub fn reconcile<T>(
        self,
        tracks: &mut Vec<Track<T>>,
        switch: Option<&mut Switch>,
        mut open: impl FnMut(&Target) -> T,
    ) {
        let mut old = std::mem::take(tracks);
        for (index, target) in self.targets {
            if let Some(track) = tracks.iter_mut().find(|t| t.target.same_source(&target)) {
                track.layers.push(index);
                continue;
            }
            let (value, previous) =
                if let Some(i) = old.iter().position(|t| t.target.same_source(&target)) {
                    let t = old.swap_remove(i);
                    (t.value, if switch.is_some() { t.layers } else { vec![] })
                } else {
                    (open(&target), vec![])
                };
            tracks.push(Track {
                target,
                layers: vec![index],
                previous,
                value,
            });
        }
        if let Some(switch) = switch {
            // Old-only readers survive just this mix. Never carry a third scene.
            for mut t in old {
                if !t.layers.is_empty() {
                    t.previous = std::mem::take(&mut t.layers);
                    tracks.push(t);
                }
            }
            switch.match_sources(|from, to| {
                tracks
                    .iter()
                    .any(|t| t.previous.contains(&from) && t.layers.contains(&to))
            });
        }
    }
}

pub struct Track<T> {
    pub target: Target,
    pub layers: Vec<usize>,
    pub previous: Vec<usize>,
    pub value: T,
}

impl<T> Track<T> {
    pub fn contains(&self, scene: usize, layer: usize) -> bool {
        if scene == 0 {
            &self.previous
        } else {
            &self.layers
        }
        .contains(&layer)
    }

    pub fn finish(tracks: &mut Vec<Self>) {
        tracks.retain_mut(|t| {
            t.previous.clear();
            !t.layers.is_empty()
        });
    }
}
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    Arc,
};
use windows::{
    core::{factory, Interface, Result},
    Foundation::{
        AsyncOperationCompletedHandler, EventRegistrationToken, TimeSpan, TypedEventHandler,
    },
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus,
    Win32::{
        Foundation::*,
        Graphics::{Direct3D11::*, Dwm::*, Dxgi::IDXGIDevice, Gdi::*},
        System::WinRT::{Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop},
        UI::WindowsAndMessaging::*,
    },
};

#[derive(Clone, Debug)]
enum Input {
    Display(isize),
    Window(isize),
    Video {
        id: String,
        webcam: bool,
    },
    Browser {
        item: GraphicsCaptureItem,
        fps: Option<u32>,
    },
}
#[derive(Clone, Debug)]
pub struct Target {
    pub name: String,
    pub pid: u32,
    input: Input,
}
impl Default for Target {
    fn default() -> Self {
        Self {
            name: "Primary display".into(),
            pid: 0,
            input: Input::Display(0),
        }
    }
}
impl Target {
    fn display_name(&self) -> Option<String> {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        unsafe { GetMonitorInfoW(self.display()?, &mut info.monitorInfo) }
            .ok()
            .ok()?;
        if info.monitorInfo.dwFlags & 1 != 0 {
            return Some(String::new());
        }
        let n = info.szDevice.iter().position(|&x| x == 0)?;
        String::from_utf16(&info.szDevice[..n]).ok()
    }

    pub fn description(&self, session: usize) -> Option<VideoSource> {
        let mut input = VideoSource {
            kind: self.kind(),
            name: self.name.clone(),
            device: String::new(),
            session: None,
        };
        match &self.input {
            Input::Display(_) => input.device = self.display_name()?,
            Input::Video { id, .. } => input.device.clone_from(id),
            _ => input.session = Some((session, std::mem::take(&mut input.name))),
        }
        Some(input)
    }

    pub fn restore(input: &VideoSource) -> Option<Self> {
        match input.kind {
            SourceList::Displays if input.device.is_empty() => Some(Self::default()),
            SourceList::Displays => Self::choices(input.kind)
                .into_iter()
                .find(|t| t.display_name().as_ref() == Some(&input.device)),
            SourceList::Webcams | SourceList::Devices
                if !input.device.is_empty() && !input.device.contains('\0') =>
            {
                Some(Self {
                    name: input.name.clone(),
                    pid: 0,
                    input: Input::Video {
                        id: input.device.clone(),
                        webcam: input.kind == SourceList::Webcams,
                    },
                })
            }
            _ => None,
        }
    }

    pub fn browser(label: &str, pid: u32, item: GraphicsCaptureItem, fps: Option<u32>) -> Self {
        Self {
            name: format!("Browser · {label}"),
            pid,
            input: Input::Browser { item, fps },
        }
    }
    pub fn kind(&self) -> SourceList {
        match self.input {
            Input::Display(_) => SourceList::Displays,
            Input::Window(_) => SourceList::Windows,
            Input::Video { webcam: true, .. } => SourceList::Webcams,
            Input::Video { webcam: false, .. } => SourceList::Devices,
            Input::Browser { .. } => SourceList::Browser,
        }
    }
    pub fn same_source(&self, other: &Self) -> bool {
        match (&self.input, &other.input) {
            (Input::Display(_), Input::Display(_)) => self.display() == other.display(),
            (Input::Window(a), Input::Window(b)) => a == b && self.pid == other.pid,
            (Input::Video { id: a, .. }, Input::Video { id: b, .. }) => a == b,
            (Input::Browser { item: a, .. }, Input::Browser { item: b, .. }) => a == b,
            _ => false,
        }
    }

    // Reject cheap, common non-sources before asking Windows to create an item.
    // No capture session or frame pool is started in the picker.
    unsafe fn candidate(w: HWND, interop: &IGraphicsCaptureItemInterop) -> Option<Self> {
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == 0
            || pid == std::process::id()
            || !IsWindowVisible(w).as_bool()
            || IsIconic(w).as_bool()
            || w == GetShellWindow()
            || GetWindowLongW(w, GWL_STYLE) as u32 & WS_CHILD.0 != 0
            || GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
        {
            return None;
        }
        let mut bounds = RECT::default();
        GetClientRect(w, &mut bounds).ok()?;
        let mut cloaked = 0u32;
        let mut affinity = 0;
        if bounds.right <= bounds.left
            || bounds.bottom <= bounds.top
            || (DwmGetWindowAttribute(w, DWMWA_CLOAKED, std::ptr::addr_of_mut!(cloaked).cast(), 4)
                .is_ok()
                && cloaked != 0)
            || (GetWindowDisplayAffinity(w, &mut affinity).is_ok() && affinity != 0)
        {
            return None;
        }
        let mut title = [0u16; 256];
        let length = GetWindowTextW(w, &mut title);
        if length <= 0 {
            return None;
        }
        let name = String::from_utf16_lossy(&title[..length as usize]);
        if name.trim().is_empty() {
            return None;
        }
        let item: GraphicsCaptureItem = interop.CreateForWindow(w).ok()?;
        let size = item.Size().ok()?;
        (size.Width > 0 && size.Height > 0).then_some(Self {
            name,
            pid,
            input: Input::Window(w.0 as isize),
        })
    }

    pub fn available(&self) -> bool {
        unsafe {
            if let Some(m) = self.display() {
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                return GetMonitorInfoW(m, &mut info).as_bool();
            }
            if let Input::Video { ref id, .. } = self.input {
                return camera::available(id);
            }
            let Input::Window(window) = self.input else {
                return false;
            };
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .ok()
                .and_then(|f| Self::candidate(HWND(window as _), &f))
                .is_some_and(|t| self.same_source(&t))
        }
    }

    pub fn choices(list: SourceList) -> Vec<Self> {
        unsafe extern "system" fn display(m: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
            let targets = &mut *(p.0 as *mut Vec<Target>);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(m, &mut info).as_bool() {
                let r = info.rcMonitor;
                let primary = info.dwFlags & 1 != 0;
                let name = if primary {
                    "Primary display".into()
                } else {
                    format!("Display at {}, {}", r.left, r.top)
                };
                let target = Target {
                    name: format!("{name} · {} × {}", r.right - r.left, r.bottom - r.top),
                    input: Input::Display(m.0 as isize),
                    ..Target::default()
                };
                if primary {
                    targets.insert(0, target);
                } else {
                    targets.push(target);
                }
            }
            TRUE
        }
        unsafe extern "system" fn window(w: HWND, p: LPARAM) -> BOOL {
            (*(p.0 as *mut Vec<HWND>)).push(w);
            TRUE
        }
        unsafe {
            match list {
                SourceList::Devices | SourceList::Webcams => {
                    camera::choices(list == SourceList::Webcams).unwrap_or_default()
                }
                SourceList::Browser => Vec::new(), // Configured by URL.
                SourceList::Displays => {
                    let mut targets = Vec::<Target>::new();
                    let _ = EnumDisplayMonitors(
                        None,
                        None,
                        Some(display),
                        LPARAM(&mut targets as *mut _ as isize),
                    );
                    targets
                }
                SourceList::Windows => {
                    if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
                        return vec![];
                    }
                    let Ok(interop) = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                    else {
                        return vec![];
                    };
                    let mut handles = Vec::<HWND>::new();
                    let _ = EnumWindows(Some(window), LPARAM(&mut handles as *mut _ as isize));
                    handles
                        .into_iter()
                        .filter_map(|w| Self::candidate(w, &interop))
                        .collect()
                }
            }
        }
    }
    fn display(&self) -> Option<HMONITOR> {
        let Input::Display(monitor) = self.input else {
            return None;
        };
        Some(if monitor != 0 {
            HMONITOR(monitor as _)
        } else {
            unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
        })
    }
    unsafe fn item(&self) -> Result<GraphicsCaptureItem> {
        if let Input::Browser { item, .. } = &self.input {
            return Ok(item.clone());
        }
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        if let Input::Window(window) = self.input {
            let window = HWND(window as _);
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == 0 || self.pid != pid {
                return Err(E_INVALIDARG.into());
            }
            interop.CreateForWindow(window)
        } else {
            interop.CreateForMonitor(self.display().ok_or(E_INVALIDARG)?)
        }
    }
}

const BGRA: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// Both retained copies use the same coordinates as the source. Only DXGI
/// provides a validated dirty rectangle. A new texture always needs a full copy.
pub(crate) unsafe fn copy_retained(
    context: &ID3D11DeviceContext,
    dst: &ID3D11Texture2D,
    src: &ID3D11Texture2D,
    dirty: Option<RECT>,
) {
    if let Some(r) = dirty {
        let region = D3D11_BOX {
            left: r.left as u32,
            top: r.top as u32,
            right: r.right as u32,
            bottom: r.bottom as u32,
            back: 1,
            ..Default::default()
        };
        context.CopySubresourceRegion(dst, 0, region.left, region.top, 0, src, 0, Some(&region));
    } else {
        context.CopyResource(dst, src);
    }
}

struct CaptureItem {
    device: IDirect3DDevice,
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    browser_fps: Option<u32>,
    browser_clock: Option<capture_studio::pacing::Clock>,
    requested: bool,
    pointer: Option<Pointer>,
    presented: bool,
    revision: u64,
    frame: Option<Direct3D11CaptureFrame>,
    pub texture: Option<ID3D11Texture2D>,
    pub size: SizeInt32,
    ready: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    arrived_token: EventRegistrationToken,
    closed_token: EventRegistrationToken,
}
impl CaptureItem {
    pub fn open(dev: &ID3D11Device, target: &Target, fps: u32, cursor: CursorMode) -> Result<Self> {
        unsafe {
            if !GraphicsCaptureSession::IsSupported()? {
                return Err(E_NOTIMPL.into());
            }
            let item = target.item()?;
            let device: IDirect3DDevice =
                CreateDirect3D11DeviceFromDXGIDevice(&dev.cast::<IDXGIDevice>()?)?.cast()?;
            let size = item.Size()?;
            if size.Width <= 0 || size.Height <= 0 {
                return Err(E_INVALIDARG.into());
            }
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, BGRA, 2, size)?;
            let session = pool.CreateCaptureSession(&item)?;
            // Window capture can omit the OS pointer, especially over a static
            // window. Use one explicit plane only if Windows can disable its own.
            let mut pointer =
                if matches!(target.input, Input::Window(_)) && cursor != CursorMode::Hidden {
                    Pointer::new(dev, cursor).ok().flatten()
                } else {
                    None
                };
            if pointer.is_some()
                && (session.SetIsCursorCaptureEnabled(false).is_err()
                    || session.IsCursorCaptureEnabled().unwrap_or(true))
            {
                pointer = None;
            }
            let browser = target.kind() == SourceList::Browser;
            if pointer.is_none() {
                let _ = session.SetIsCursorCaptureEnabled(!browser && cursor != CursorMode::Hidden);
            }
            let requested = browser || request_borderless(&session);
            let ready = Arc::new(AtomicBool::new(false));
            let flag = ready.clone();
            let arrived_token = pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
                flag.store(true, Relaxed);
                Ok(())
            }))?;
            let closed = Arc::new(AtomicBool::new(false));
            let flag = closed.clone();
            let closed_token = item.Closed(&TypedEventHandler::new(move |_, _| {
                flag.store(true, Relaxed);
                Ok(())
            }))?;
            let mut source = Self {
                device,
                item,
                pool,
                session,
                browser_clock: None,
                browser_fps: match target.input {
                    Input::Browser { fps, .. } => fps,
                    _ => None,
                },
                requested,
                pointer,
                presented: false,
                revision: 0,
                frame: None,
                texture: None,
                size,
                ready,
                closed,
                arrived_token,
                closed_token,
            };
            source.fps(fps);
            source.session.StartCapture()?;
            Ok(source)
        }
    }
    pub fn fps(&mut self, fps: u32) {
        let rate = self.browser_fps.map_or(fps, |limit| limit.min(fps));
        // A window can present just early enough to miss WGC's minimum
        // interval by a fraction of a millisecond and lose a whole refresh.
        // The output clock and explicitly limited browser inputs stay exact.
        let duration = match (rate, self.browser_fps) {
            (60, None) => 160_000,
            (30, None) => 326_667,
            _ => 10_000_000 / rate as i64,
        };
        let applied = self
            .session
            .SetMinUpdateInterval(TimeSpan { Duration: duration });
        // Windows 10 can lack the session control. Limit just this input
        // using the existing deadline clock without slowing the output.
        self.browser_clock = (applied.is_err() && rate < fps)
            .then(|| capture_studio::pacing::Clock::new(Instant::now(), rate));
    }
    pub fn closed(&self) -> bool {
        self.closed.load(Relaxed)
    }
    fn release(&mut self) {
        self.texture = None;
        if let Some(frame) = self.frame.take() {
            let _ = frame.Close();
        }
    }
    pub fn acquire(&mut self) -> Result<bool> {
        if !self.requested && ALLOWED.load(Relaxed) {
            let _ = self.session.SetIsBorderRequired(false);
            self.requested = true;
        }
        if self
            .browser_clock
            .as_mut()
            .is_some_and(|clock| clock.take(Instant::now()).is_none())
        {
            return Ok(false);
        }
        if !self.ready.swap(false, Relaxed) {
            return Ok(false);
        }
        let mut update = false;
        for _ in 0..2 {
            let frame = match self.pool.TryGetNextFrame() {
                Ok(frame) => frame,
                Err(e) if e.code() == E_POINTER || e.code().0 == 0 => break,
                Err(e) => return Err(e),
            };
            let size = frame.ContentSize()?;
            if size.Width <= 0 || size.Height <= 0 {
                let _ = frame.Close();
                break;
            }
            self.release();
            if size != self.size {
                frame.Close()?;
                self.size = size;
                self.pool.Recreate(&self.device, BGRA, 2, size)?;
                return Ok(false);
            }
            self.frame = Some(frame);
            update = true;
        }
        // After a late poll the two-slot pool can contain an obsolete frame.
        // Resolve just the newest texture, returning the older slot above.
        if update {
            let frame = self.frame.as_ref().ok_or(E_FAIL)?;
            let surface: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            self.texture = Some(unsafe { surface.GetInterface()? });
            // WGC recycles the same pool slots. A fresh frame must be
            // distinguishable even after a skipped tick or a pool reopen.
            static NEXT_FRAME: AtomicU64 = AtomicU64::new(1);
            self.revision = NEXT_FRAME.fetch_add(1, Relaxed);
        }
        Ok(update)
    }
}
impl Drop for CaptureItem {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.arrived_token);
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        self.release();
        let _ = self.pool.Close();
        let _ = self.device.Close();
    }
}

// On supported Windows versions, permission is requested once on the UI
// thread. The OS may keep the border for policy or another capture session.
pub const BORDER_PERMISSION: u32 = WM_APP + 11;
static OWNER: AtomicUsize = AtomicUsize::new(0);
static ASKED: AtomicBool = AtomicBool::new(false);
static ALLOWED: AtomicBool = AtomicBool::new(false);
pub fn owner(hwnd: HWND) {
    OWNER.store(hwnd.0 as usize, Relaxed);
}
fn request_borderless(session: &GraphicsCaptureSession) -> bool {
    if session.SetIsBorderRequired(false).is_err() {
        return true;
    }
    if !ASKED.swap(true, Relaxed) {
        let owner = OWNER.load(Relaxed);
        if owner != 0 {
            unsafe {
                let _ = PostMessageW(HWND(owner as _), BORDER_PERMISSION, WPARAM(0), LPARAM(0));
            }
        }
    }
    ALLOWED.load(Relaxed)
}
pub fn ask_permission() {
    if let Ok(request) =
        GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
    {
        let _ = request.SetCompleted(&AsyncOperationCompletedHandler::new(|result, _| {
            if result.and_then(|r| r.GetResults().ok()) == Some(AppCapabilityAccessStatus::Allowed)
            {
                ALLOWED.store(true, Relaxed);
            }
            Ok(())
        }));
    }
}

enum Source {
    Display(display::Desktop),
    Item(CaptureItem),
    Camera(camera::Camera),
    Waiting,
}
impl Source {
    fn open(
        dev: &ID3D11Device,
        target: &Target,
        fps: u32,
        cursor: CursorMode,
        preview_lines: Option<u32>,
    ) -> Result<(Self, SizeInt32)> {
        if let Input::Video { id, .. } = &target.input {
            let camera = camera::Camera::open(dev, id, fps)?;
            let size = camera.size;
            return Ok((Self::Camera(camera), size));
        }
        match display::Desktop::new(dev, target, cursor, preview_lines) {
            Ok(output) => {
                let size = output.size;
                Ok((Self::Display(output), size))
            }
            // Don't start a fallback session on a protected desktop.
            Err(e) if display::interrupted(&e) => Err(e),
            Err(_) => {
                let item = CaptureItem::open(dev, target, fps, cursor)?;
                let size = item.size;
                Ok((Self::Item(item), size))
            }
        }
    }
}
/// A retained desktop is identified by its texture and local revision.
/// A pooled frame has a unique serial and must be released after drawing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScaleRevision {
    Desktop(u64),
    Pooled(u64),
}

pub struct Screen {
    source: Source,
    access: DisplayAccess,
    device: ID3D11Device,
    target: Target,
    fps: u32,
    cursor: CursorMode,
    preview_lines: Option<u32>,
    pub size: SizeInt32,
    pub texture: Option<ID3D11Texture2D>,
}
impl Screen {
    #[cfg(test)]
    pub(crate) fn still_frame(device: ID3D11Device, texture: ID3D11Texture2D) -> Self {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            texture.GetDesc(&mut desc);
        }
        Self {
            source: Source::Waiting,
            access: DisplayAccess::new(Instant::now()),
            device,
            target: Target::default(),
            fps: 30,
            cursor: CursorMode::Hidden,
            preview_lines: None,
            size: SizeInt32 {
                Width: desc.Width as i32,
                Height: desc.Height as i32,
            },
            texture: Some(texture),
        }
    }
    pub fn browser(&self) -> bool {
        self.target.kind() == SourceList::Browser
    }
    pub fn video_device(&self) -> bool {
        matches!(self.source, Source::Camera(_))
    }
    pub fn backend(&self) -> &'static str {
        match &self.source {
            Source::Display(_) => "DXGI",
            Source::Item(_) if self.target.kind() == SourceList::Displays => "Display WGC",
            Source::Item(_) | Source::Camera(_) => self.target.kind().label(),
            Source::Waiting => "Waiting for desktop",
        }
    }
    /// Only opaque BGRA inputs on the capture device may be prefiltered.
    /// Browser alpha, camera formats and preview surfaces have their own paths.
    pub(crate) fn scale_revision(&self) -> Option<ScaleRevision> {
        if self.preview_lines.is_some() {
            return None;
        }
        match &self.source {
            Source::Display(d) => Some(ScaleRevision::Desktop(d.revision)),
            Source::Item(w) if !self.browser() => Some(ScaleRevision::Pooled(w.revision)),
            _ => None,
        }
    }
    pub fn dirty_rect(&self) -> Option<RECT> {
        match &self.source {
            Source::Display(d) => d.dirty,
            _ => None,
        }
    }
    /// Once the compositor has submitted its copy, return borrowed frames
    /// to DXGI or the WGC pool. Capture keeps its own repeatable image.
    pub fn release_preview(&mut self) -> Result<()> {
        match &mut self.source {
            Source::Item(w) => {
                self.texture = None;
                w.release();
            }
            Source::Display(d) => {
                self.texture = None;
                if let Err(e) = d.release_preview() {
                    if !display::interrupted(&e) {
                        return Err(e);
                    }
                    self.suspend();
                    self.access.lost(Instant::now());
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub fn preview_device(target: &Target) -> Result<ID3D11Device> {
        display::preview_device(target)
    }
    pub fn open(
        dev: &ID3D11Device,
        target: &Target,
        fps: u32,
        cursor: CursorMode,
        preview_lines: Option<u32>,
    ) -> Result<Self> {
        let mut target = target.clone();
        if let Some(monitor) = target.display() {
            // Resolve "primary" once so recovery stays on this monitor.
            target.input = Input::Display(monitor.0 as isize);
        }
        let (source, size) = Source::open(dev, &target, fps, cursor, preview_lines)?;
        Ok(Self {
            source,
            access: DisplayAccess::new(Instant::now()),
            size,
            texture: None,
            device: dev.clone(),
            target,
            cursor,
            preview_lines,
            fps,
        })
    }
    pub fn pointer(&self) -> Option<&Pointer> {
        match &self.source {
            Source::Display(display) => display.pointer.as_ref(),
            Source::Item(w) => w.pointer.as_ref(),
            Source::Camera(_) | Source::Waiting => None,
        }
        .filter(|p| p.shown())
    }
    pub fn presented(&self) -> bool {
        match &self.source {
            Source::Display(display) => display.presented,
            Source::Item(w) => w.presented,
            Source::Camera(camera) => camera.presented,
            Source::Waiting => false,
        }
    }
    pub fn fps(&mut self, fps: u32) {
        if let Source::Item(w) = &mut self.source {
            w.fps(fps);
        }
        self.fps = fps;
    }
    pub fn closed(&self) -> bool {
        self.target.kind() != SourceList::Displays
            && matches!(&self.source,Source::Item(w) if w.closed())
    }
    pub fn recovering(&self) -> bool {
        matches!(self.source, Source::Waiting) || self.access.awaiting_frame()
    }
    fn suspend(&mut self) {
        // DXGI's last good image is our own copy, usable for encoder repeat
        // samples. A WGC texture belongs to its frame pool and must go first.
        if matches!(self.source, Source::Item(_)) {
            self.texture = None;
        }
        self.source = Source::Waiting;
    }
    pub fn acquire(&mut self) -> Result<bool> {
        // A WGC pool resize or suspension can remove a texture without
        // delivering another frame. Invalidate retained encoder pixels too.
        let had_texture = self.texture.is_some();
        let changed = self.acquire_with_cache(false)?;
        Ok(changed || (had_texture && self.texture.is_none()))
    }
    pub fn acquire_with_cache(&mut self, cached: bool) -> Result<bool> {
        if self.target.kind() != SourceList::Displays {
            return self.read_frame(cached);
        }
        let now = Instant::now();
        let running = !matches!(self.source, Source::Waiting);
        match self.access.poll(now, running, display::active) {
            Action::Pause => {
                if running {
                    self.suspend();
                }
                return Ok(false);
            }
            Action::Reopen => {
                // Release duplication before requesting the same output again.
                self.suspend();
                match Source::open(
                    &self.device,
                    &self.target,
                    self.fps,
                    self.cursor,
                    self.preview_lines,
                ) {
                    Ok((source, _)) => self.source = source,
                    Err(e) if display::interrupted(&e) => return Ok(false),
                    Err(e) => return Err(e),
                }
            }
            Action::Failed => return Err(E_FAIL.into()),
            Action::Capture => {}
        }
        match self.read_frame(cached) {
            Ok(got) => {
                if self.presented() {
                    self.access.presented();
                }
                Ok(got)
            }
            Err(e) if display::interrupted(&e) => {
                self.suspend();
                self.access.lost(now);
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }
    fn read_frame(&mut self, cached: bool) -> Result<bool> {
        match &mut self.source {
            Source::Camera(camera) => {
                let got = camera.acquire()?;
                if got {
                    self.size = camera.size;
                    self.texture.clone_from(&camera.texture);
                }
                Ok(got)
            }
            Source::Waiting => Ok(false),
            Source::Item(w) => {
                if self.target.kind() == SourceList::Displays && w.closed() {
                    return Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_ACCESS_LOST.into());
                }
                let got = w.acquire()?;
                self.size = w.size;
                self.texture.clone_from(&w.texture);
                w.presented = got;
                let moved = match (&mut w.pointer, &self.target.input) {
                    (Some(p), Input::Window(hwnd)) => {
                        p.track_window(HWND(*hwnd as _), self.size, &self.device)
                    }
                    _ => false,
                };
                Ok(got || (moved && (cached || self.texture.is_some())))
            }
            Source::Display(d) => {
                let got = d.acquire()?;
                if d.presented && self.texture != d.image {
                    self.size = d.size;
                    self.texture.clone_from(&d.image);
                }
                Ok(got)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_reader_per_device_survives_reordering_and_duplicate_inputs() {
        let camera = |webcam| Target {
            name: "Cam Link 4K".into(),
            pid: 0,
            input: Input::Video {
                id: "capture".into(),
                webcam,
            },
        };
        let mut tracks = Vec::new();
        let mut opened = 0;
        let mut open = |_: &Target| {
            opened += 1;
            opened
        };
        Plan {
            targets: vec![(0, camera(true)), (2, camera(false))],
            missing: vec![],
        }
        .reconcile(&mut tracks, None, &mut open);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].layers, [0, 2]);
        Plan {
            targets: vec![(1, camera(false))],
            missing: vec![],
        }
        .reconcile(&mut tracks, None, &mut open);
        assert_eq!(tracks[0].value, 1);
        assert_eq!(tracks[0].layers, [1]);
        // A shared camera moves to a different index while an outgoing
        // camera yields its last frames. It is released at the end of the mix.
        let mut other = camera(false);
        other.input = Input::Video {
            id: "other".into(),
            webcam: false,
        };
        Plan {
            targets: vec![(1, camera(true)), (0, other)],
            missing: vec![],
        }
        .reconcile(&mut tracks, None, &mut open);
        use capture_studio::transition::{Snapshot, Transition};
        let mut switch = Switch {
            mode: Transition::Move,
            scenes: [0, 1].map(|scene| Snapshot {
                scene,
                planes: vec![],
                order: Default::default(),
            }),
        };
        Plan {
            targets: vec![(0, camera(false))],
            missing: vec![],
        }
        .reconcile(&mut tracks, Some(&mut switch), &mut open);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].value, 1);
        assert!(tracks[0].contains(0, 1) && tracks[0].contains(1, 0));
        assert!(tracks[1].contains(0, 0) && !tracks[1].contains(1, 0));
        Track::finish(&mut tracks);
        assert_eq!(tracks.len(), 1);
        assert!(!tracks[0].contains(0, 1) && tracks[0].contains(1, 0));
        Plan::default().reconcile(&mut tracks, None, open);
        assert!(tracks.is_empty());
    }
}
