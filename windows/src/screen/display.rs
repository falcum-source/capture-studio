//! Use the adapter driving the monitor for idle preview. During recording
//! the encoder chooses the adapter, so a different one may own the monitor.
use super::{CursorMode, Pointer, Target};
use crate::display_access::{classify_update, damage, direct_preview, Update};
use windows::{
    core::{Interface, Result},
    Graphics::SizeInt32,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::HMONITOR,
        },
        System::{StationsAndDesktops::*, Threading::GetCurrentThreadId},
    },
};

// Query our own thread's borrowed desktop handle. Never open or switch to
// the secure desktop. If the query is unavailable, rely on capture errors.
pub(super) fn active() -> bool {
    unsafe {
        let mut input = FALSE;
        GetThreadDesktop(GetCurrentThreadId())
            .and_then(|desktop| {
                GetUserObjectInformationW(
                    HANDLE(desktop.0),
                    UOI_IO,
                    Some(std::ptr::addr_of_mut!(input).cast()),
                    std::mem::size_of::<BOOL>() as u32,
                    None,
                )
            })
            .is_err()
            || input.as_bool()
    }
}

pub(super) fn interrupted(error: &windows::core::Error) -> bool {
    matches!(
        error.code(),
        DXGI_ERROR_ACCESS_LOST
            | DXGI_ERROR_ACCESS_DENIED
            | DXGI_ERROR_SESSION_DISCONNECTED
            | E_ACCESSDENIED
    )
}

unsafe fn find(adapter: &IDXGIAdapter, monitor: HMONITOR) -> Option<IDXGIOutput> {
    for index in 0..64 {
        let output = adapter.EnumOutputs(index).ok()?;
        if let Ok(desc) = output.GetDesc() {
            if desc.AttachedToDesktop.as_bool() && desc.Monitor == monitor {
                return Some(output);
            }
        }
    }
    None
}

pub(super) fn preview_device(target: &Target) -> Result<ID3D11Device> {
    unsafe {
        let factory = CreateDXGIFactory1::<IDXGIFactory1>()?;
        let mut fallback = None;
        let display = target.display();
        // A camera may be added later to a running display preview.
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        for index in 0..32 {
            let Ok(adapter) = factory.EnumAdapters1(index) else {
                break;
            };
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            if display.is_some_and(|m| find(&adapter, m).is_none()) {
                fallback.get_or_insert(adapter);
                continue;
            }
            if let Ok(device) = device(&adapter, flags)
                .or_else(|_| device(&adapter, D3D11_CREATE_DEVICE_BGRA_SUPPORT))
            {
                return Ok(device);
            }
        }
        device(&fallback.ok_or(E_NOINTERFACE)?, flags)
    }
}
unsafe fn device(adapter: &IDXGIAdapter1, flags: D3D11_CREATE_DEVICE_FLAG) -> Result<ID3D11Device> {
    let mut dev = None;
    D3D11CreateDevice(
        adapter,
        D3D_DRIVER_TYPE_UNKNOWN,
        HMODULE::default(),
        flags,
        None,
        D3D11_SDK_VERSION,
        Some(&mut dev),
        None,
        None,
    )?;
    let dev = dev.ok_or(E_FAIL)?;
    if let Ok(multithread) = dev.GetImmediateContext()?.cast::<ID3D11Multithread>() {
        let _ = multithread.SetMultithreadProtected(true);
    }
    Ok(dev)
}

pub(super) struct Desktop {
    frames: IDXGIOutputDuplication,
    context: ID3D11DeviceContext,
    // Direct previews borrow the acquired surface only until the compositor
    // has submitted its copy. Other consumers own a reusable texture.
    pub image: Option<ID3D11Texture2D>,
    direct: bool,
    pub dirty: Option<RECT>,
    pub size: SizeInt32,
    has_image: bool,
    bounds: RECT,
    pub pointer: Option<Pointer>,
    pub presented: bool,
    pub revision: u64,
}
impl Desktop {
    pub fn new(
        device: &ID3D11Device,
        target: &Target,
        cursor: CursorMode,
        preview_lines: Option<u32>,
    ) -> Result<Self> {
        unsafe {
            let monitor = target.display().ok_or(E_INVALIDARG)?;
            let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
            let output: IDXGIOutput1 = find(&adapter, monitor).ok_or(E_NOINTERFACE)?.cast()?;
            let frames = output.DuplicateOutput(device)?;
            let desc = frames.GetDesc();
            let mode = desc.ModeDesc;
            // Windows presents rotated monitors upright through WGC.
            let rect = output.GetDesc()?.DesktopCoordinates;
            let upright = desc.Rotation == DXGI_MODE_ROTATION_IDENTITY
                || (desc.Rotation == DXGI_MODE_ROTATION_UNSPECIFIED
                    && rect.right - rect.left == mode.Width as i32
                    && rect.bottom - rect.top == mode.Height as i32);
            if !upright
                || mode.Format != DXGI_FORMAT_B8G8R8A8_UNORM
                || mode.Width == 0
                || mode.Height == 0
                || desc.DesktopImageInSystemMemory.as_bool()
            {
                return Err(E_NOTIMPL.into());
            }
            let direct = direct_preview(preview_lines, mode.Height);
            let mut image = None;
            if !direct {
                device.CreateTexture2D(
                    &D3D11_TEXTURE2D_DESC {
                        BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
                        ..crate::gpu::bgra_input_desc(mode.Width, mode.Height)
                    },
                    None,
                    Some(&mut image),
                )?;
                if image.is_none() {
                    return Err(E_FAIL.into());
                }
            }
            Ok(Self {
                frames,
                context: device.GetImmediateContext()?,
                image,
                direct,
                dirty: None,
                size: SizeInt32 {
                    Width: mode.Width as i32,
                    Height: mode.Height as i32,
                },
                has_image: false,
                bounds: rect,
                pointer: Pointer::new(device, cursor).unwrap_or(None),
                presented: false,
                revision: 0,
            })
        }
    }
    unsafe fn dirty_rect(&self, bytes: u32) -> Option<RECT> {
        // The metadata total includes move rectangles. A mismatch means
        // scrolling or incomplete data, so refresh the entire image.
        let stride = std::mem::size_of::<RECT>() as u32;
        if !self.has_image || bytes == 0 || bytes > 64 * stride || !bytes.is_multiple_of(stride) {
            return None;
        }
        let mut rects = [RECT::default(); 64];
        let mut written = 0;
        self.frames
            .GetFrameDirtyRects(bytes, rects.as_mut_ptr(), &mut written)
            .ok()?;
        if written != bytes {
            return None;
        }
        let [left, top, right, bottom] = damage(
            [self.size.Width, self.size.Height],
            rects[..(bytes / stride) as usize]
                .iter()
                .map(|r| [r.left, r.top, r.right, r.bottom]),
        )?;
        Some(RECT {
            left,
            top,
            right,
            bottom,
        })
    }

    pub fn release_preview(&mut self) -> Result<()> {
        if self.direct && self.image.take().is_some() {
            unsafe { self.frames.ReleaseFrame()? };
        }
        Ok(())
    }

    pub fn acquire(&mut self) -> Result<bool> {
        self.presented = false;
        self.dirty = None;
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        unsafe {
            if let Err(e) = self.frames.AcquireNextFrame(0, &mut info, &mut resource) {
                if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    // A quiet desktop can still have a moving hardware cursor.
                    // Keep the retained surface and only commit pointer changes.
                    return Ok(self.has_image
                        && self.pointer.as_mut().is_some_and(|p| {
                            p.idle_display(self.bounds, self.size, &self.context)
                        }));
                }
                return Err(e);
            }
            let update = (|| -> Result<bool> {
                let moved = self.pointer.as_mut().is_some_and(|p| {
                    p.update(&self.frames, &info, &self.context, self.bounds, self.size)
                });
                match classify_update(info.LastPresentTime, self.has_image, moved) {
                    Update::None => return Ok(false),
                    Update::Pointer => return Ok(true),
                    Update::Image => {}
                }
                let src: ID3D11Texture2D = resource.ok_or(E_FAIL)?.cast()?;
                self.dirty = self.dirty_rect(info.TotalMetadataBufferSize);
                if self.direct {
                    self.image = Some(src);
                } else {
                    super::copy_retained(
                        &self.context,
                        self.image.as_ref().ok_or(E_FAIL)?,
                        &src,
                        self.dirty,
                    );
                }
                self.has_image = true;
                self.revision = self.revision.wrapping_add(1);
                self.presented = true;
                Ok(true)
            })();
            if !self.direct || !self.presented {
                self.frames.ReleaseFrame()?;
            }
            update
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        // A failed surface update can tear down the reader mid-frame.
        let _ = self.release_preview();
    }
}
