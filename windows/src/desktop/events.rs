//! An independent, read-only view of the existing audience board. No extra
//! network connections or polling quota. Refresh only when the page changes.
use super::*;
use capture_studio::{
    audience::{Snapshot, ORIGINS, ROWS},
    draw::{rect, BASE, BORDER, CARD, MUTED, WHITE},
};
use std::cell::Cell;

thread_local! {
    static HANDLE: Cell<HWND> = Cell::new(HWND::default());
    static DATA: RefCell<Feed> = RefCell::new(Feed::default());
}
#[derive(Default)]
struct Feed {
    page: Snapshot,
    style: capture_studio::studio::Appearance,
    offset: usize,
    hide: Option<bool>,
}
pub(super) unsafe fn close() {
    let h = HANDLE.get();
    if !h.is_invalid() {
        let _ = DestroyWindow(h);
    }
}
pub(super) unsafe fn show() {
    let old = HANDLE.get();
    if !old.is_invalid() {
        let _ = ShowWindow(old, SW_RESTORE);
        let _ = SetForegroundWindow(old);
        return;
    }
    let Ok(module) = GetModuleHandleW(None) else {
        return;
    };
    let instance = HINSTANCE(module.0);
    let class = w!("app.capturestudio.events");
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        lpszClassName: class,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    });
    if let Ok(h) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        w!("Stream events · Capture Studio"),
        WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        540,
        530,
        None,
        None,
        instance,
        None,
    ) {
        HANDLE.set(h);
        for (attr, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1i32),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0),
        ] {
            let _ = DwmSetWindowAttribute(h, attr, (&value as *const i32).cast(), 4);
        }
        SetTimer(h, 1, 1000, None);
        let _ = PostMessageW(h, WM_TIMER, WPARAM(1), LPARAM(0));
        let _ = ShowWindow(h, SW_SHOW);
    }
}
unsafe fn refresh(h: HWND, delta: i32) {
    with_window(|window| {
        let hide = window.ui.doc.hide_on_primary
            && MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)
                == MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        DATA.with_borrow_mut(|data| {
            if data.style != window.ui.doc.appearance {
                data.style = window.ui.doc.appearance;
                let corner = if data.style.rounded {
                    DWMWCP_ROUND
                } else {
                    DWMWCP_DONOTROUND
                };
                let _ = DwmSetWindowAttribute(
                    h,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    std::ptr::addr_of!(corner).cast(),
                    4,
                );
                let _ = InvalidateRect(h, None, false);
            }
            if data.hide != Some(hide)
                && SetWindowDisplayAffinity(
                    h,
                    if hide {
                        WDA_EXCLUDEFROMCAPTURE
                    } else {
                        WDA_NONE
                    },
                )
                .is_ok()
            {
                data.hide = Some(hide);
                let _ = InvalidateRect(h, None, false);
            }
            if let Ok(board) = window.ui.audience.board.try_lock() {
                let next = data.offset.saturating_add_signed(delta as isize);
                if next < board.alerts.len() {
                    data.offset = next;
                }
                if data.offset >= board.alerts.len() {
                    data.offset = 0;
                }
                let page = board.page(true, data.offset);
                if page != data.page {
                    data.page = page;
                    let _ = InvalidateRect(h, None, false);
                }
            }
        });
    });
}

unsafe fn paint(h: HWND, dc: HDC, data: &Feed) {
    let mut bounds = RECT::default();
    if GetClientRect(h, &mut bounds).is_err() {
        return;
    }
    let (w, t) = (bounds.right, bounds.bottom);
    if w < 1 || t < 1 {
        return;
    }
    let scale = (GetDpiForWindow(h) as f32 / 96. * data.style.scale as f32 / 100.)
        .min(w as f32 / 400.)
        .min(t as f32 / 374.);
    let mut c = Canvas::new(w as u32, t as u32, scale);
    c.style = data.style;
    c.clear(BASE);
    let b = c.bounds();
    let page = &data.page;
    c.text(18., 26., "Stream events", 18., true, WHITE);
    let label = page
        .viewers()
        .map_or_else(|| "All channels".into(), |n| format!("{n} watching"));
    c.right(b.w - 18., 26., &label, 13., true, ACCENT);
    c.fill(rect(0., 51., b.w, 1.), BORDER);
    let statuses = page
        .subscriber_status
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.is_empty())
        .map(|(i, s)| format!("YouTube subs {} · {s}", i + 1))
        .collect::<Vec<_>>()
        .join("     ");
    let extra = if statuses.is_empty() { 0. } else { 23. };
    if extra > 0. {
        c.fit_text(rect(17., 55., b.w - 34., 20.), &statuses, 12., false, MUTED);
    }
    let height = (b.h - 110. - extra) / ROWS as f32;
    if page.lines.is_empty() {
        c.centre(
            rect(0., b.cy() - 36., b.w, 34.),
            "No events yet",
            17.,
            true,
            WHITE,
        );
        c.centre(
            rect(0., b.cy(), b.w, 26.),
            "Connect channels in Settings  ›  Chat & events.",
            13.,
            false,
            MUTED,
        );
    }
    for (i, line) in page.lines.iter().enumerate() {
        let y = 57. + extra + height * i as f32;
        c.round(rect(10., y, b.w - 20., height - 4.), CARD, 8.);
        c.text(
            20.,
            y + height * 0.45,
            ORIGINS[line.source],
            12.,
            true,
            if line.source == 0 { 0xc6a7ff } else { 0xff9696 },
        );
        let title = format!("{} {}", line.name, line.alert);
        let text_y = if line.text.is_empty() {
            height / 2.
        } else {
            height * 0.31
        };
        c.fit_text(
            rect(100., y + text_y - 12., b.w - 126., 24.),
            &title,
            14.,
            true,
            WHITE,
        );
        c.fit_text(
            rect(100., y + height * 0.69 - 10., b.w - 126., 20.),
            &line.text,
            13.,
            false,
            MUTED,
        );
    }
    let detail = if page.total == 0 {
        "Twitch and YouTube".to_string()
    } else {
        format!(
            "{}–{} of {}   ·   Scroll for history",
            data.offset + 1,
            data.offset + page.lines.len(),
            page.total
        )
    };
    c.text(17., b.h - 37., &detail, 12., false, MUTED);
    c.text(
        17.,
        b.h - 16.,
        if data.hide == Some(true) {
            "Windows capture exclusion requested"
        } else {
            "Keep this window off the captured display."
        },
        12.,
        false,
        MUTED,
    );
    for p in c.pixels.data_mut().chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -t,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    SetDIBitsToDevice(
        dc,
        0,
        0,
        w as _,
        t as _,
        0,
        0,
        0,
        t as _,
        c.pixels.data().as_ptr().cast(),
        &bmi,
        DIB_RGB_COLORS,
    );
}
unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            DATA.with_borrow(|d| paint(h, dc, d));
            let _ = EndPaint(h, &p);
        }
        WM_TIMER | WM_MOVE | WM_SIZE => {
            if !IsIconic(h).as_bool() {
                refresh(h, 0);
            }
        }
        WM_MOUSEWHEEL => refresh(h, if (w.0 >> 16) as i16 > 0 { -1 } else { 1 }),
        WM_GETMINMAXINFO => {
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 370, y: 350 };
        }
        WM_DESTROY => {
            HANDLE.set(HWND::default());
            DATA.replace(Feed::default());
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    LRESULT(0)
}
