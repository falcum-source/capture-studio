//! Use the adapter driving the monitor for idle preview. During recording
//! the encoder chooses the adapter, so a different one may own the monitor.
use super::{CursorMode, Pointer, Target};
use crate::display_access::{classify_update, Update};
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
    pub image: ID3D11Texture2D,
    pub size: SizeInt32,
    has_image: bool,
    bounds: RECT,
    pub pointer: Option<Pointer>,
    pub presented: bool,
}
impl Desktop {
    pub fn new(device: &ID3D11Device, target: &Target, cursor: CursorMode) -> Result<Self> {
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
            let mut image = None;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: mode.Width,
                    Height: mode.Height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: mode.Format,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut image),
            )?;
            Ok(Self {
                frames,
                context: device.GetImmediateContext()?,
                image: image.ok_or(E_FAIL)?,
                size: SizeInt32 {
                    Width: mode.Width as i32,
                    Height: mode.Height as i32,
                },
                has_image: false,
                bounds: rect,
                pointer: Pointer::new(device, cursor).unwrap_or(None),
                presented: false,
            })
        }
    }
    pub fn acquire(&mut self) -> Result<bool> {
        self.presented = false;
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
            // Duplication invalidates its surface on ReleaseFrame. Retain one
            // GPU texture across idle ticks for keyframes and scene switches.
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
                self.context.CopyResource(&self.image, &src);
                self.has_image = true;
                self.presented = true;
                Ok(true)
            })();
            self.frames.ReleaseFrame()?;
            update
        }
    }
}
