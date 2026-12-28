//! Owned top-level Settings window. Only the editor owns a capture surface.
//! Windows handles moving the window, including dragging between monitors.
use super::*;

pub(super) struct Dialog {
    pub h: HWND,
    pub canvas: Option<Canvas>,
    editor_fields: [HWND; FIELDS.len()],
    visibility: WindowVisibility,
}

const WIDTH: f32 = 756.;
const HEIGHT: f32 = 512.;

pub(super) fn scale(w: i32, h: i32) -> f32 {
    (w as f32 / WIDTH).min(h as f32 / HEIGHT)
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
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(
            MonitorFromWindow(self.h, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .ok()?;
        let work = monitor.rcWork;
        let size = (GetDpiForWindow(self.h) as f32 / 96. * self.ui.doc.appearance.scale as f32
            / 100.)
            .min(scale(work.right - work.left, work.bottom - work.top));
        let width = (WIDTH * size).round() as i32;
        let height = (HEIGHT * size).round() as i32;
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

    pub(super) unsafe fn sync_settings(&mut self) {
        if self.ui.draft.is_some() == self.settings.is_some() {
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
        WM_NCHITTEST => {
            let mut pt = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            let mut bounds = RECT::default();
            if ScreenToClient(h, &mut pt).as_bool() && GetClientRect(h, &mut bounds).is_ok() {
                let s = scale(bounds.right, bounds.bottom);
                if (pt.y as f32) < 44. * s && (pt.x as f32) < (WIDTH - 52.) * s {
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
        | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_CAPTURECHANGED
        | 0x02a3 /* WM_MOUSELEAVE */ | WM_ACTIVATE => return procedure(h, msg, w, l),
        _ => return default_proc(h, msg, w, l),
    }
    LRESULT(0)
}
