//! Desktop composition only. Keep the editor HWND and its preview visual
//! independent. No layered window alpha, desktop readback or CPU blur.
use super::*;
use capture_studio::studio::Backdrop;
use windows::Win32::UI::Controls::{
    BeginBufferedPaint, BufferedPaintInit, BufferedPaintUnInit, EndBufferedPaint,
    GetBufferedPaintBits, BPBF_TOPDOWNDIB,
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
// brush. OR in a single stretched BGRA pixel (0, 0, 0, 255) after Windows
// paints. This changes only the alpha byte. The original glyphs, selection
// and password masking survive, with no screen readback or text re-render.
unsafe fn restore_edit_alpha(dc: HDC, bounds: &RECT) {
    let pixel = 0xff000000u32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 1,
            biHeight: 1,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    StretchDIBits(
        dc,
        bounds.left,
        bounds.top,
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
        0,
        0,
        1,
        1,
        Some(std::ptr::addr_of!(pixel).cast()),
        &info,
        DIB_RGB_COLORS,
        SRCPAINT,
    );
}

unsafe extern "system" fn edit_proc(
    edit: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(edit, Some(edit_proc), id);
    }
    let result = DefSubclassProc(edit, msg, w, l);
    // Native edits can also paint directly during input, outside WM_PAINT.
    if matches!(
        msg,
        WM_PAINT
            | WM_ERASEBKGND
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_IME_COMPOSITION
            | WM_CONTEXTMENU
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
        let mut bounds = RECT::default();
        if IsWindowVisible(edit).as_bool() && GetClientRect(edit, &mut bounds).is_ok() {
            let dc = GetDC(edit);
            if !dc.is_invalid() {
                restore_edit_alpha(dc, &bounds);
                ReleaseDC(edit, dc);
            }
        }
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

unsafe fn material(h: HWND, kind: DWM_SYSTEMBACKDROP_TYPE) -> bool {
    DwmSetWindowAttribute(
        h,
        DWMWA_SYSTEMBACKDROP_TYPE,
        std::ptr::addr_of!(kind).cast(),
        std::mem::size_of_val(&kind) as u32,
    )
    .is_ok()
}

pub(super) unsafe fn configure(h: HWND, mode: Backdrop) -> Backdrop {
    // Undo both paths before switching, including when cancelling edits.
    let _ = DwmEnableBlurBehindWindow(
        h,
        &DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE,
            ..Default::default()
        },
    );
    let _ = DwmExtendFrameIntoClientArea(h, &MARGINS::default());
    material(h, DWMSBT_NONE);
    if mode == Backdrop::Opaque || !DwmIsCompositionEnabled().is_ok_and(|v| v.as_bool()) {
        return Backdrop::Opaque;
    }
    // A clear fallback would expose the desktop behind the controls, even
    // at 100% transparency where the editor contributes no background.
    if mode == Backdrop::Acrylic {
        if !material(h, DWMSBT_TRANSIENTWINDOW) {
            return Backdrop::Opaque;
        }
        if DwmExtendFrameIntoClientArea(
            h,
            &MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            },
        )
        .is_ok()
        {
            return Backdrop::Acrylic;
        }
        material(h, DWMSBT_NONE);
        return Backdrop::Opaque;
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
    let dc = GetDC(hwnd);
    if dc.is_invalid() {
        return false;
    }
    let ok = if composed {
        present(dc, &bounds, pixels)
    } else {
        opaque(dc, &bounds, pixels)
    };
    ReleaseDC(hwnd, dc);
    ok
}

pub(super) unsafe fn meters(
    hwnd: HWND,
    canvas: &mut Canvas,
    peaks: [u16; 2],
    pixels: &mut Vec<u8>,
    composed: bool,
) -> bool {
    for (i, peak) in peaks.into_iter().enumerate() {
        if let Some(bounds) = canvas.repaint_meter(i, peak) {
            bgra(canvas, bounds);
            if !region(hwnd, canvas, bounds, pixels, composed) {
                return false;
            }
        }
    }
    true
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
        use windows::Win32::UI::Shell::GetWindowSubclass;

        // A message-only parent is never displayed. Check all real controls
        // install the hook, including password and multiline edits.
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            None,
            None,
        )?;
        for edit in Window::create_fields(owner)? {
            let mut data = 0;
            GetWindowSubclass(edit, Some(edit_proc), 1, Some(&mut data)).ok()?;
            SetWindowTextW(edit, w!("Test"))?;
            assert_eq!(GetWindowTextLengthW(edit), 4);
        }
        DestroyWindow(owner)?;

        // Test the same operation on a private bitmap. Hidden EDIT controls
        // need not support WM_PRINTCLIENT, so draw real GDI glyphs here.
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
        FillRect(dc, &bounds, edit_brush(dc));
        assert!(TextOutW(dc, 6, 4, &"Test".encode_utf16().collect::<Vec<_>>()).as_bool());
        assert!(GdiFlush().as_bool());
        let snapshot = || std::slice::from_raw_parts(dest.cast::<u32>(), 200 * 32).to_vec();
        let before = snapshot();
        assert!(before.iter().any(|p| p & 0x00ffffff != 0x14161b));
        assert!(before.iter().any(|p| p >> 24 == 0));
        restore_edit_alpha(dc, &bounds);
        assert!(GdiFlush().as_bool());
        let after = snapshot();
        assert!(after
            .iter()
            .zip(&before)
            .all(|(&a, &b)| a == b | 0xff000000));
        assert_eq!(after.last(), Some(&0xff14161b));
        SelectObject(dc, previous);
        let _ = DeleteObject(image);
        let _ = DeleteDC(dc);
        Ok(())
    }
}
