//! Desktop composition only. Keep the editor HWND and its preview visual
//! independent. No layered window alpha, desktop readback or CPU blur.
use super::*;
use capture_studio::studio::Backdrop;
use windows::Win32::UI::Controls::{
    BeginBufferedPaint, BufferedPaintInit, BufferedPaintUnInit, EndBufferedPaint,
    GetBufferedPaintBits, BPBF_TOPDOWNDIB,
};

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
