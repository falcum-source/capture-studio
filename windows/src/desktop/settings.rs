//! Owned top-level Settings window. Only the editor owns a capture surface.
//! Windows handles moving the window, including dragging between monitors.
use super::*;

pub(super) struct Dialog {
    pub h: HWND,
    pub canvas: Option<Canvas>,
    wide: bool,
    editor_fields: [HWND; FIELDS.len()],
    visibility: WindowVisibility,
}

const WIDTH: f32 = 756.;
const HEIGHT: f32 = 512.;

pub(super) fn scale(w: i32, h: i32, requested: f32) -> f32 {
    requested.min(w as f32 / WIDTH).min(h as f32 / HEIGHT)
}

// Preserve the OS text scale while giving Multistream additional layout
// space. On smaller monitors use the compact layout before shrinking text.
fn size(work: RECT, requested: f32, wide: bool) -> (i32, i32) {
    let (w, h) = (work.right - work.left, work.bottom - work.top);
    let factor = scale(w, h, requested);
    let (width, height) = if wide { (960., 648.) } else { (WIDTH, HEIGHT) };
    (
        ((width * factor).round() as i32).min(w),
        ((height * factor).round() as i32).min(h),
    )
}

unsafe fn work_area(h: HWND) -> Result<RECT> {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut monitor).ok()?;
    Ok(monitor.rcWork)
}

impl Window {
    unsafe fn open_settings(&mut self) -> Result<()> {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("app.capturestudio.settings");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(settings_proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let mut owner = RECT::default();
        GetWindowRect(self.h, &mut owner)?;
        let work = work_area(self.h)?;
        let wide = self.ui.multistream();
        let (width, height) = size(work, self.settings_scale(self.h), wide);
        let h = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Settings · Capture Studio"),
            WS_POPUP | WS_CLIPCHILDREN,
            ((owner.left + owner.right - width) / 2).clamp(work.left, work.right - width),
            ((owner.top + owner.bottom - height) / 2).clamp(work.top, work.bottom - height),
            width,
            height,
            self.h,
            None,
            instance,
            None,
        )?;
        let fields = match Self::create_fields(h) {
            Ok(fields) => fields,
            Err(e) => {
                let _ = DestroyWindow(h);
                return Err(e);
            }
        };
        self.settings = Some(Dialog {
            h,
            canvas: None,
            wide,
            editor_fields: std::mem::replace(&mut self.fields, fields),
            visibility: WindowVisibility::Visible,
        });
        self.sync_settings_visibility(true);
        let _ = EnableWindow(self.h, false);
        let _ = ShowWindow(h, SW_SHOW);
        let _ = SetForegroundWindow(h);
        Ok(())
    }

    unsafe fn sync_settings_visibility(&mut self, force: bool) {
        let Some(dialog) = &mut self.settings else {
            return;
        };
        let hide = self.ui.doc.hide_on_primary
            && MonitorFromWindow(dialog.h, MONITOR_DEFAULTTONEAREST)
                == MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        dialog
            .visibility
            .sync(hide, force, std::time::Instant::now(), |hide| {
                SetWindowDisplayAffinity(
                    dialog.h,
                    if hide {
                        WDA_EXCLUDEFROMCAPTURE
                    } else {
                        WDA_NONE
                    },
                )
                .is_ok()
            });
        if let Some(warning) = dialog.visibility.warning() {
            self.ui.notice(warning, true);
            self.redraw();
        }
    }

    pub(super) unsafe fn settings_scale(&self, h: HWND) -> f32 {
        GetDpiForWindow(h) as f32 / 96. * self.ui.doc.appearance.scale as f32 / 100.
    }

    unsafe fn fit_settings(&mut self) -> Result<()> {
        let wide = self.ui.multistream();
        let Some(dialog) = self.settings.as_ref().filter(|d| d.wide != wide) else {
            return Ok(());
        };
        let h = dialog.h;
        let work = work_area(h)?;
        let (width, height) = size(work, self.settings_scale(h), wide);
        let mut previous = RECT::default();
        GetWindowRect(h, &mut previous)?;
        SetWindowPos(
            h,
            None,
            previous.left.clamp(work.left, work.right - width),
            previous.top.clamp(work.top, work.bottom - height),
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
        if let Some(dialog) = &mut self.settings {
            dialog.wide = wide;
        }
        Ok(())
    }

    pub(super) unsafe fn sync_settings(&mut self) {
        if self.ui.draft.is_some() == self.settings.is_some() {
            let _ = self.fit_settings();
            return;
        }
        if let Some(dialog) = self.settings.take() {
            self.fields = dialog.editor_fields;
            let _ = EnableWindow(self.h, true);
            let _ = DestroyWindow(dialog.h);
            let _ = SetForegroundWindow(self.h);
        } else if self.open_settings().is_err() {
            self.ui.open(Page::Studio);
            self.ui.notice("Windows couldn’t open Settings.", true);
        }
        self.scale = 0.;
        self.field_bounds = [None; FIELDS.len()];
        let _ = InvalidateRect(self.h, None, false);
        self.timer(GetForegroundWindow() == self.input_window());
    }
}

unsafe extern "system" fn settings_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => with_window(|window| window.act(Action::Close)),
        WM_COMMAND if (w.0 >> 16) as u32 == EN_CHANGE => with_window(|window| {
            // Keep the highlighted preset in sync while typing a custom delay.
            // Navigation and Save still validate incomplete input.
            if l.0 == window.fields[Field::StreamDelay as usize].0 as isize
                && window.ui.set_stream_delay(&window.read(Field::StreamDelay)).is_ok()
            {
                window.redraw();
            }
        }),
        WM_NCHITTEST => {
            let mut pt = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            let mut bounds = RECT::default();
            if ScreenToClient(h, &mut pt).as_bool() && GetClientRect(h, &mut bounds).is_ok() {
                let mut s = 1.;
                with_window(|window| s = scale(bounds.right, bounds.bottom, window.settings_scale(h)));
                if (pt.y as f32) < 44. * s && (pt.x as f32) < bounds.right as f32 - 52. * s {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            return LRESULT(HTCLIENT as isize);
        }
        WM_MOVE | WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED => {
            with_window(|window| window.sync_settings_visibility(msg != WM_MOVE));
        }
        WM_SIZE => { let _ = InvalidateRect(h, None, false); }
        WM_ERASEBKGND | WM_PAINT | WM_DPICHANGED | WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_SETCURSOR
        | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_CAPTURECHANGED | WM_MOUSEWHEEL
        | 0x02a3 /* WM_MOUSELEAVE */ | WM_ACTIVATE => return procedure(h, msg, w, l),
        _ => return default_proc(h, msg, w, l),
    }
    LRESULT(0)
}
