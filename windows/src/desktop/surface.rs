//! Desktop composition only. Keep the editor HWND and its preview visual
//! independent. No layered window alpha, desktop readback or CPU blur.
use super::*;
use capture_studio::studio::Backdrop;
use windows::Win32::UI::Controls::{
    BeginBufferedPaint, BufferedPaintInit, BufferedPaintSetAlpha, BufferedPaintUnInit,
    EndBufferedPaint, GetBufferedPaintBits, BPBF_TOPDOWNDIB,
};

use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

pub(super) unsafe fn edit_brush(dc: HDC) -> HBRUSH {
    let background = COLORREF(0x001b1614); // BGR for the field interior, #14161b
    SetTextColor(dc, COLORREF(0x00f3eeee));
    SetBkMode(dc, OPAQUE);
    SetBkColor(dc, background);
    SetDCBrushColor(dc, background);
    HBRUSH(GetStockObject(DC_BRUSH).0)
}

pub(super) unsafe fn install_edit(edit: HWND) -> Result<()> {
    SetWindowSubclass(edit, Some(edit_proc), 1, 0).ok()
}

// A native EDIT paints through GDI, which clears alpha even with an opaque
// brush. Let Windows render the selection, password glyphs and scrolled text,
// then restore alpha for just the control, leaving the editor backdrop alone.
unsafe fn paint_edit(edit: HWND, dc: HDC, bounds: &RECT) {
    let mut target = HDC::default();
    let buffer = BeginBufferedPaint(dc, bounds, BPBF_TOPDOWNDIB, None, &mut target);
    let draw = |dc: HDC| {
        FillRect(dc, bounds, edit_brush(dc));
        SendMessageW(
            edit,
            WM_PRINTCLIENT,
            WPARAM(dc.0 as _),
            LPARAM(PRF_CLIENT as _),
        );
    };
    if buffer != 0 {
        draw(target);
        let opaque = BufferedPaintSetAlpha(buffer, None, 255).is_ok();
        if EndBufferedPaint(buffer, opaque).is_ok() && opaque {
            return;
        }
    }
    draw(dc);
}

unsafe extern "system" fn edit_proc(
    edit: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT if w.0 == 0 => {
            let mut bounds = RECT::default();
            if GetClientRect(edit, &mut bounds).is_ok() {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(edit, &mut paint);
                paint_edit(edit, dc, &bounds);
                let _ = EndPaint(edit, &paint);
                return LRESULT(0);
            }
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(edit, Some(edit_proc), id);
        }
        _ => {}
    }
    let result = DefSubclassProc(edit, msg, w, l);
    // Native edits can also paint directly during input, outside WM_PAINT.
    if matches!(
        msg,
        WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_CHAR
            | WM_KEYDOWN
            | WM_PASTE
            | WM_CUT
            | WM_CLEAR
            | WM_UNDO
            | WM_SETTEXT
            | EM_SETSEL
            | WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_LBUTTONUP
            | WM_MOUSEWHEEL
            | WM_VSCROLL
            | WM_HSCROLL
    ) || (msg == WM_MOUSEMOVE && GetCapture() == edit)
    {
        let _ = InvalidateRect(edit, None, false);
    }
    result
}

pub(super) struct PaintSession;
impl PaintSession {
    pub(super) unsafe fn start() -> Option<Self> {
        BufferedPaintInit().ok().map(|_| Self)
    }
}
impl Drop for PaintSession {
    fn drop(&mut self) {
        unsafe {
            let _ = BufferedPaintUnInit();
        }
    }
}

// A window accent stays live when another window has keyboard focus.
// The transient DWM backdrop instead fades to a solid colour on deactivation.
#[repr(C)]
#[derive(Default)]
struct AccentPolicy {
    state: i32,
    flags: u32,
    color: u32,
    animation: u32,
}

impl AccentPolicy {
    const FROSTED: Self = Self {
        state: 4, // ACCENT_ENABLE_ACRYLICBLURBEHIND
        flags: 0,
        color: 0x151b1614, // Light tint (AABBGGRR) under the editor's own dark tint.
        animation: 0,
    };

    // User32's accent policy isn't in the SDK. Resolve the entry point
    // dynamically and keep the editor opaque if it is unavailable.
    unsafe fn apply(mut self, h: HWND) -> bool {
        const WCA_ACCENT_POLICY: i32 = 19;
        #[repr(C)]
        struct Attribute {
            kind: i32,
            policy: *mut AccentPolicy,
            size: usize,
        }
        type CompositionAttribute = unsafe extern "system" fn(HWND, *mut Attribute) -> BOOL;
        let Ok(user) = GetModuleHandleW(w!("user32.dll")) else {
            return false;
        };
        let Some(proc) = GetProcAddress(user, windows::core::s!("SetWindowCompositionAttribute"))
        else {
            return false;
        };
        // User32 is already loaded for this window. The policy and its
        // descriptor live through this synchronous call.
        let call =
            std::mem::transmute::<unsafe extern "system" fn() -> isize, CompositionAttribute>(proc);
        let mut data = Attribute {
            kind: WCA_ACCENT_POLICY,
            policy: &mut self,
            size: size_of::<AccentPolicy>(),
        };
        call(h, &mut data).as_bool()
    }
}

fn effects_allowed() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::UI::ViewManagement::{AccessibilitySettings, UISettings};
    let mut power = SYSTEM_POWER_STATUS::default();
    UISettings::new().and_then(|s| s.AdvancedEffectsEnabled()) == Ok(true)
        && AccessibilitySettings::new().and_then(|s| s.HighContrast()) == Ok(false)
        && unsafe { GetSystemPowerStatus(&mut power) }.is_ok()
        && power.SystemStatusFlag == 0
}

pub(super) unsafe fn configure(h: HWND, mode: Backdrop) -> Backdrop {
    // Reset both modes before switching, including when cancelling edits.
    AccentPolicy::default().apply(h);
    let _ = DwmEnableBlurBehindWindow(
        h,
        &DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE,
            ..Default::default()
        },
    );
    // An extended frame paints over the accent on Windows 11. Leave the
    // title bar to Windows so it can still indicate the active window.
    let frame_reset = DwmExtendFrameIntoClientArea(h, &MARGINS::default()).is_ok();
    let kind = DWMSBT_NONE;
    let supports_backdrops = DwmSetWindowAttribute(
        h,
        DWMWA_SYSTEMBACKDROP_TYPE,
        std::ptr::addr_of!(kind).cast(),
        std::mem::size_of_val(&kind) as u32,
    )
    .is_ok();
    if mode == Backdrop::Opaque || !DwmIsCompositionEnabled().is_ok_and(|v| v.as_bool()) {
        return Backdrop::Opaque;
    }
    // A clear fallback would expose the desktop behind the controls, even
    // at 100% transparency where the editor contributes no background.
    if mode == Backdrop::Acrylic {
        return if frame_reset
            && supports_backdrops
            && effects_allowed()
            && AccentPolicy::FROSTED.apply(h)
        {
            Backdrop::Acrylic
        } else {
            Backdrop::Opaque
        };
    }
    // On Windows 10/11 this legacy composition API enables per-pixel alpha.
    // The region lies entirely outside the client. No blur material is set.
    let region = CreateRectRgn(-1, -1, 0, 0);
    if region.is_invalid() {
        return Backdrop::Opaque;
    }
    let enabled = DwmEnableBlurBehindWindow(
        h,
        &DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: TRUE,
            hRgnBlur: region,
            ..Default::default()
        },
    )
    .is_ok();
    let _ = DeleteObject(region);
    if enabled {
        Backdrop::Clear
    } else {
        Backdrop::Opaque
    }
}

// Update the window from just the dirty part of its backing pixels. Other
// regions may already be in BGRA or punched out for DirectComposition.
pub(super) fn bgra(canvas: &mut Canvas, [l, t, r, b]: [u32; 4]) {
    let stride = canvas.pixels.width() as usize * 4;
    for y in t..b {
        let start = y as usize * stride + l as usize * 4;
        for pixel in canvas.pixels.data_mut()[start..start + (r - l) as usize * 4]
            .as_chunks_mut::<4>()
            .0
        {
            pixel.swap(0, 2);
        }
    }
}

pub(super) unsafe fn region(
    hwnd: HWND,
    canvas: &Canvas,
    bounds: [u32; 4],
    pixels: &mut Vec<u8>,
    composed: bool,
) -> bool {
    let dc = GetDC(hwnd);
    if dc.is_invalid() {
        return false;
    }
    let ok = copy_region(dc, canvas, bounds, pixels, composed);
    ReleaseDC(hwnd, dc);
    ok
}

unsafe fn copy_region(
    dc: HDC,
    canvas: &Canvas,
    [l, t, r, b]: [u32; 4],
    pixels: &mut Vec<u8>,
    composed: bool,
) -> bool {
    let bounds = RECT {
        left: l as i32,
        top: t as i32,
        right: r as i32,
        bottom: b as i32,
    };
    let stride = canvas.pixels.width() as usize * 4;
    let width = (r - l) as usize * 4;
    pixels.clear();
    pixels.reserve(width * (b - t) as usize);
    for y in t..b {
        let pos = y as usize * stride + l as usize * 4;
        pixels.extend_from_slice(&canvas.pixels.data()[pos..pos + width]);
    }
    if composed {
        present(dc, &bounds, pixels)
    } else {
        opaque(dc, &bounds, pixels)
    }
}

pub(super) unsafe fn meters(
    hwnd: HWND,
    canvas: &mut Canvas,
    peaks: impl IntoIterator<Item = u16>,
    pixels: &mut Vec<u8>,
    composed: bool,
) -> bool {
    // Share one display context across all changed strips this tick. If no
    // visible strip changed, avoid both the GDI calls and the pixel copies.
    let mut dc = HDC::default();
    let mut ok = true;
    for (i, peak) in peaks.into_iter().enumerate() {
        if let Some(bounds) = canvas.repaint_meter(i, peak) {
            bgra(canvas, bounds);
            if dc.is_invalid() {
                dc = GetDC(hwnd);
                if dc.is_invalid() {
                    return false;
                }
            }
            if !copy_region(dc, canvas, bounds, pixels, composed) {
                ok = false;
                break;
            }
        }
    }
    if !dc.is_invalid() {
        ReleaseDC(hwnd, dc);
    }
    ok
}

pub(super) unsafe fn opaque(dc: HDC, bounds: &RECT, pixels: &[u8]) -> bool {
    let (w, h) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
    if w <= 0 || h <= 0 || pixels.len() != 4 * w as usize * h as usize {
        return false;
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    SetDIBitsToDevice(
        dc,
        bounds.left,
        bounds.top,
        w as _,
        h as _,
        0,
        0,
        0,
        h as _,
        pixels.as_ptr().cast(),
        &bmi,
        DIB_RGB_COLORS,
    ) > 0
}

/// Write premultiplied BGRA directly into the top-down paint buffer. Ordinary
/// GDI colour operations can clear the high byte. Respect row padding.
pub(super) unsafe fn present(dc: HDC, bounds: &RECT, pixels: &[u8]) -> bool {
    let (width, height) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
    if width <= 0 || height <= 0 || pixels.len() != 4 * width as usize * height as usize {
        return false;
    }
    let mut target = HDC::default();
    let buffer = BeginBufferedPaint(dc, bounds, BPBF_TOPDOWNDIB, None, &mut target);
    if buffer == 0 {
        return false;
    }
    let mut bits = std::ptr::null_mut();
    let mut stride = 0;
    let valid = GetBufferedPaintBits(buffer, &mut bits, &mut stride).is_ok()
        && !bits.is_null()
        && stride >= width;
    if valid {
        let pitch = 4 * stride as usize;
        let dest = bits.cast::<u8>();
        if width == stride {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), dest, pixels.len());
        } else {
            for (y, row) in pixels.chunks_exact(4 * width as usize).enumerate() {
                std::ptr::copy_nonoverlapping(row.as_ptr(), dest.add(y * pitch), row.len());
            }
        }
    }
    EndBufferedPaint(buffer, valid).is_ok() && valid
}

// Check the native editor on a desktop that supports Acrylic. A transient
// backdrop would pass a test of the saved Appearance value alone.
#[cfg(test)]
#[test]
#[ignore = "Requires Windows 11 22H2+ with transparency effects enabled"]
fn frost_survives_deactivation_and_clears_on_mode_change() -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            0,
            0,
            320,
            200,
            None,
            None,
            None,
            None,
        )?;
        let mut window = Window::new(h, Studio::default())?;
        window.ui.doc.appearance.transparency = 76;
        window.ui.doc.appearance.frosted = true;
        window.sync_surface();
        assert_eq!(window.backdrop, Backdrop::Acrylic);
        WINDOW.with(|slot| slot.replace(Some(window)));
        procedure(h, WM_ACTIVATE, WPARAM(WA_INACTIVE as usize), LPARAM(0));
        let mut window = WINDOW.with(|slot| slot.take()).unwrap();
        window.sync_surface();
        assert_eq!(window.backdrop, Backdrop::Acrylic);
        let mut kind = DWMSBT_AUTO;
        DwmGetWindowAttribute(
            h,
            DWMWA_SYSTEMBACKDROP_TYPE,
            std::ptr::addr_of_mut!(kind).cast(),
            size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )?;
        assert_eq!(kind, DWMSBT_NONE);
        window.ui.doc.appearance.frosted = false;
        window.sync_surface();
        assert_eq!(window.backdrop, Backdrop::Clear);
        window.ui.doc.appearance.frosted = true;
        window.sync_surface();
        assert_eq!(window.backdrop, Backdrop::Acrylic);
        window.ui.doc.appearance.transparency = 0;
        window.sync_surface();
        assert_eq!(window.backdrop, Backdrop::Opaque);
        drop(window);
        DestroyWindow(h)?;
        RoUninitialize();
        Ok(())
    }
}

// Memory-to-memory only. No window creation, desktop DC or user input.
#[cfg(test)]
#[test]
fn buffered_paint_preserves_alpha_in_a_private_bitmap() {
    unsafe {
        let _session = PaintSession::start().expect("UxTheme buffered paint");
        let dc = CreateCompatibleDC(HDC::default());
        assert!(!dc.is_invalid());
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 3,
                biHeight: -2,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut dest = std::ptr::null_mut();
        let image =
            CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut dest, HANDLE::default(), 0).unwrap();
        let previous = SelectObject(dc, image);
        let bounds = RECT {
            right: 3,
            bottom: 2,
            ..Default::default()
        };
        let pixels = [
            0, 0, 0, 0, 1, 2, 3, 128, 12, 13, 14, 255, 7, 8, 9, 64, 10, 11, 12, 192, 3, 2, 1, 16,
        ];
        assert!(!present(dc, &bounds, &pixels[..20]));
        assert!(present(dc, &bounds, &pixels));
        assert!(GdiFlush().as_bool());
        let written = std::slice::from_raw_parts(dest.cast::<u8>(), pixels.len()).to_owned();
        assert_eq!(written, pixels);
        let patch = RECT {
            left: 1,
            top: 1,
            right: 3,
            bottom: 2,
        };
        let replacement = [3u8, 4, 5, 96, 7, 8, 9, 255];
        assert!(present(dc, &patch, &replacement));
        assert!(GdiFlush().as_bool());
        let written = std::slice::from_raw_parts(dest.cast::<u8>(), pixels.len()).to_owned();
        SelectObject(dc, previous);
        let _ = DeleteObject(image);
        let _ = DeleteDC(dc);
        assert_eq!(&written[..16], &pixels[..16]);
        assert_eq!(&written[16..], &replacement);
    }
}

#[cfg(test)]
#[test]
fn native_fields_keep_text_and_an_opaque_background() -> Result<()> {
    unsafe {
        let _session = PaintSession::start().expect("UxTheme buffered paint");
        let class = w!("CaptureStudioEditTest");
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: class,
            lpfnWndProc: Some(procedure),
            ..Default::default()
        });
        // A message-only window has no drawable children. Match the real
        // Settings hierarchy and show each EDIT off-screen without activation
        // so Windows lays out the text, including centred numeric fields.
        let owner = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            GetSystemMetrics(SM_XVIRTUALSCREEN) - 1024,
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            200,
            32,
            None,
            None,
            instance,
            None,
        )?;
        let fields = Window::create_fields(owner)?;
        let _ = ShowWindow(owner, SW_SHOWNOACTIVATE);
        let dc = CreateCompatibleDC(HDC::default());
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 200,
                biHeight: -32,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut dest = std::ptr::null_mut();
        let image = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut dest, HANDLE::default(), 0)?;
        let previous = SelectObject(dc, image);
        let bounds = RECT {
            right: 200,
            bottom: 32,
            ..Default::default()
        };
        for (field, edit) in FIELDS.into_iter().zip(fields) {
            SendMessageW(
                edit,
                WM_SETFONT,
                WPARAM(GetStockObject(DEFAULT_GUI_FONT).0 as _),
                LPARAM(0),
            );
            SetWindowPos(
                edit,
                None,
                0,
                0,
                200,
                32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            let value = if matches!(field, Field::Bitrate | Field::StreamDelay) {
                w!("24000")
            } else {
                w!("Test")
            };
            for text in [w!(""), value] {
                SetWindowTextW(edit, text)?;
                assert_eq!(
                    GetWindowTextLengthW(edit) == 0,
                    text.is_empty(),
                    "{field:?}"
                );
                paint_edit(edit, dc, &bounds);
                assert!(GdiFlush().as_bool());
                let pixels = std::slice::from_raw_parts(dest.cast::<u32>(), 200 * 32);
                assert!(pixels.iter().all(|p| p >> 24 == 255));
                assert_eq!(pixels.last(), Some(&0xff14161b));
                assert_eq!(
                    pixels.iter().any(|&p| p != 0xff14161b),
                    !text.is_empty(),
                    "{field:?}"
                );
            }
            let _ = ShowWindow(edit, SW_HIDE);
        }
        SelectObject(dc, previous);
        let _ = DeleteObject(image);
        let _ = DeleteDC(dc);
        DestroyWindow(owner)
    }
}
