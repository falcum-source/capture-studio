//! Owned tool windows. Only the main window runs preview and capture.
//! A drag owns mouse capture until release, even when crossing monitors.
use super::*;
use capture_studio::panels::{Bounds, Command, Panel, Position};

pub(super) struct Floating {
    pub h: HWND,
    pub canvas: Option<Canvas>,
    surface: Option<Backdrop>,
    backdrop: Backdrop,
    visibility: WindowVisibility,
}

#[derive(Clone, Copy)]
pub(super) struct Dragging {
    panel: Panel,
    start: POINT,
    original: Bounds,
    moved: bool,
}

unsafe fn bounds(h: HWND) -> Result<Bounds> {
    let mut r = RECT::default();
    GetWindowRect(h, &mut r)?;
    Ok(Bounds {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    })
}

// A saved monitor might be disconnected or its usable area may have changed.
unsafe fn on_screen(mut b: Bounds) -> Bounds {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let saved = RECT {
        left: b.x,
        top: b.y,
        right: b.x.saturating_add(b.w.max(1)),
        bottom: b.y.saturating_add(b.h.max(1)),
    };
    let monitor = MonitorFromRect(&saved, MONITOR_DEFAULTTONEAREST);
    if GetMonitorInfoW(monitor, &mut info).as_bool() {
        let r = info.rcWork;
        b.w = b.w.max(236).min(r.right - r.left);
        b.h = b.h.max(208).min(r.bottom - r.top);
        b.x = b.x.clamp(r.left, r.right - b.w);
        b.y = b.y.clamp(r.top, r.bottom - b.h);
    }
    b
}

unsafe fn place(h: HWND, b: Bounds) {
    let _ = SetWindowPos(h, None, b.x, b.y, b.w, b.h, SWP_NOACTIVATE | SWP_NOZORDER);
}

impl Floating {
    unsafe fn create(owner: HWND, panel: Panel, b: Bounds) -> Result<Self> {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("app.capturestudio.panel");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(panel_proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            &HSTRING::from(format!("{} · Capture Studio", panel.title())),
            WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN,
            b.x,
            b.y,
            b.w,
            b.h,
            owner,
            None,
            instance,
            None,
        )?;
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast(),
            4,
        );
        Ok(Self {
            h,
            canvas: None,
            surface: None,
            backdrop: Backdrop::Opaque,
            visibility: WindowVisibility::Visible,
        })
    }

    unsafe fn sync_visibility(&mut self, hide_primary: bool, force: bool) {
        let hide = hide_primary
            && MonitorFromWindow(self.h, MONITOR_DEFAULTTONEAREST)
                == MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        self.visibility
            .sync(hide, force, std::time::Instant::now(), |hide| {
                SetWindowDisplayAffinity(
                    self.h,
                    if hide {
                        WDA_EXCLUDEFROMCAPTURE
                    } else {
                        WDA_NONE
                    },
                )
                .is_ok()
            });
    }
}

impl Window {
    pub(super) fn panel_for(&self, h: HWND) -> Option<Panel> {
        capture_studio::panels::windows()
            .find(|&p| self.panels[p as usize].as_ref().is_some_and(|f| f.h == h))
    }

    pub(super) unsafe fn focused(&self) -> bool {
        let h = GetForegroundWindow();
        h == self.input_window() || self.panel_for(h).is_some()
    }

    pub(super) fn panel_scale(&self, panel: Option<Panel>) -> f32 {
        panel
            .and_then(|p| self.panels[p as usize].as_ref()?.canvas.as_ref())
            .map_or(self.scale, |c| c.scale)
    }

    pub(super) unsafe fn panel_wheel(&mut self, h: HWND, w: WPARAM, l: LPARAM) {
        use capture_studio::audience::controls::Control;
        use capture_studio::panels::FEEDS;

        if self.ui.page != Page::Studio || self.panel_drag.is_some() {
            return;
        }
        let mut cursor = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        if !ScreenToClient(h, &mut cursor).as_bool() {
            return;
        }
        let window = self.panel_for(h);
        let scale = self.panel_scale(window);
        let x = cursor.x as f32 / scale;
        let y = cursor.y as f32 / scale;
        let delta = (w.0 >> 16) as i16;
        if self.ui.scroll_sources(window, x, y, delta) {
            let _ = InvalidateRect(h, None, false);
            return;
        }
        let panel = window.or_else(|| {
            FEEDS.into_iter().find(|&p| {
                let slot = self.ui.panel_row.slots[p as usize];
                slot.is_some_and(|r| r.contains(x, y))
            })
        });
        if let Some(p) = panel.filter(|p| *p != Panel::Stats && p.feed().is_some()) {
            self.act(Action::FeedControl(
                p,
                Control::Scroll(if delta > 0 { 2 } else { -2 }),
            ));
        }
    }

    unsafe fn initial_bounds(&self, panel: Panel) -> Bounds {
        let scale = self.scale.max(0.75);
        let slot = self.ui.panel_row.slots[panel as usize].unwrap_or_default();
        let mut origin = POINT::default();
        let _ = ClientToScreen(self.h, &mut origin);
        if panel.feed().is_some() {
            return Bounds {
                x: origin.x + ((slot.x + 40.) * scale) as i32,
                y: origin.y + (64. * scale) as i32,
                w: (slot.w.clamp(370., 640.) * scale) as i32,
                h: (if panel == Panel::Stats { 306. } else { 600. } * scale) as i32,
            };
        }
        let w = (slot.w.clamp(266., 470.) * scale) as i32;
        let h = (226. * scale) as i32;
        Bounds {
            x: origin.x + (slot.cx() * scale) as i32 - w / 2,
            y: origin.y + (slot.y * scale) as i32 - h - 8,
            w,
            h,
        }
    }

    unsafe fn show_panel(&mut self, panel: Panel, b: Bounds) -> Result<()> {
        let slot = &mut self.panels[panel as usize];
        if slot.is_none() {
            *slot = Some(Floating::create(self.h, panel, b)?);
        }
        let window = slot.as_mut().unwrap();
        window.sync_visibility(self.ui.doc.hide_on_primary, false);
        if let Some(message) = window.visibility.warning() {
            self.ui.notice(message, true);
        }
        if !IsWindowVisible(window.h).as_bool() {
            let _ = ShowWindow(window.h, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(window.h, None, false);
        }
        Ok(())
    }

    pub(super) unsafe fn sync_panels(&mut self) {
        if self.panel_drag.is_some() || IsIconic(self.h).as_bool() {
            return;
        }
        let workspace = matches!(
            self.ui.page,
            Page::Studio | Page::Menu(_) | Page::PreviewMenu(..)
        );
        for panel in capture_studio::panels::windows() {
            let slot = &mut self.panels[panel as usize];
            if let Position::Floating(saved) = self.ui.doc.panels.position(panel) {
                if !workspace {
                    if let Some(f) = slot.as_ref().filter(|f| IsWindowVisible(f.h).as_bool()) {
                        let _ = ShowWindow(f.h, SW_HIDE);
                    }
                    continue;
                }
                let b = if saved.w == 0 {
                    self.initial_bounds(panel)
                } else {
                    saved
                };
                let b = if self.panels[panel as usize].is_none() {
                    on_screen(b)
                } else {
                    b
                };
                if self.show_panel(panel, b).is_err() {
                    self.ui.doc.panels.apply(Command::Dock(panel));
                    self.ui.notice(
                        "Couldn’t open a separate window. The panel is docked.",
                        true,
                    );
                    let _ = InvalidateRect(self.h, None, false);
                } else if saved != b {
                    self.ui.doc.panels.apply(Command::Float(panel, b));
                }
            } else if let Some(f) = slot.take() {
                let _ = DestroyWindow(f.h);
            }
        }
    }

    pub(super) unsafe fn paint_panel(&mut self, panel: Panel, dc: HDC) {
        let Some(f) = &mut self.panels[panel as usize] else {
            return;
        };
        let mut r = RECT::default();
        if GetClientRect(f.h, &mut r).is_err() || r.right <= 0 || r.bottom <= 0 {
            return;
        }
        let (w, h) = (r.right as u32, r.bottom as u32);
        let scale = (GetDpiForWindow(f.h) as f32 / 96. * self.ui.doc.appearance.scale as f32
            / 100.)
            .min(w as f32 / if panel.feed().is_some() { 218. } else { 208. })
            .min(
                h as f32
                    / match panel {
                        Panel::Stats => 210.,
                        p if p.feed().is_some() => 275.,
                        _ => 176.,
                    },
            )
            .max(0.25);
        if f.canvas
            .as_ref()
            .is_none_or(|c| c.pixels.width() != w || c.pixels.height() != h)
        {
            f.canvas = Some(Canvas::new(w, h, scale));
        }
        if matches!(panel, Panel::Chat | Panel::Twitch | Panel::YouTube)
            && self.paint_session.is_some()
        {
            let wanted = self.ui.appearance().backdrop();
            if f.surface != Some(wanted) {
                f.surface = Some(wanted);
                f.backdrop = surface::configure(f.h, wanted);
            }
        }
        let c = f.canvas.as_mut().unwrap();
        c.scale = scale;
        c.backdrop = f.backdrop;
        self.ui.render_panel(panel, c);
        surface::bgra(c, [0, 0, w, h]);
        if f.backdrop != Backdrop::Opaque {
            if surface::present(dc, &r, c.pixels.data()) {
                return;
            }
            // A plain GDI blit loses alpha. Repaint solid if composition failed.
            f.backdrop = surface::configure(f.h, Backdrop::Opaque);
            c.backdrop = f.backdrop;
            self.ui.render_panel(panel, c);
            surface::bgra(c, [0, 0, w, h]);
        }
        surface::opaque(dc, &r, c.pixels.data());
    }

    pub(super) unsafe fn begin_panel_drag(&mut self, h: HWND, panel: Panel) {
        let mut start = POINT::default();
        if GetCursorPos(&mut start).is_err() {
            return;
        }
        let original = if h == self.h {
            let b = self.initial_bounds(panel);
            let slot = self.ui.panel_row.slots[panel as usize].unwrap_or_default();
            let mut cursor = start;
            let _ = ScreenToClient(self.h, &mut cursor);
            let dx = (cursor.x - (slot.x * self.scale) as i32).clamp(0, b.w - 30);
            Bounds {
                x: start.x - dx,
                y: start.y - (20. * self.scale) as i32,
                ..b
            }
        } else if let Ok(b) = bounds(h) {
            b
        } else {
            return;
        };
        self.panel_drag = Some(Dragging {
            panel,
            start,
            original,
            moved: false,
        });
        SetCapture(h);
    }

    pub(super) unsafe fn drag_panel(&mut self, release: bool) {
        let Some(mut drag) = self.panel_drag else {
            return;
        };
        let mut cursor = POINT::default();
        if GetCursorPos(&mut cursor).is_err() {
            self.cancel_panel_drag();
            return;
        }
        let (dx, dy) = (cursor.x - drag.start.x, cursor.y - drag.start.y);
        drag.moved |= dx.abs().max(dy.abs()) as f32 >= 5. * self.scale;
        self.panel_drag = Some(drag);
        if !drag.moved {
            if release {
                self.cancel_panel_drag();
            }
            return;
        }
        let panel = drag.panel;
        let mut b = drag.original;
        b.x += dx;
        b.y += dy;
        let _ = ScreenToClient(self.h, &mut cursor);
        let target = self.ui.panel_row.drop_at(
            panel,
            cursor.x as f32 / self.scale,
            cursor.y as f32 / self.scale,
        );
        let hint = target.map(|(command, edge)| self.ui.panel_row.guide(command, edge));
        if self.ui.dock_hint != hint {
            self.ui.dock_hint = hint;
            let _ = InvalidateRect(self.h, None, false);
        }
        if release {
            self.panel_drag = None;
            self.ui.dock_hint = None;
            self.ui.pressed = None;
            let _ = ReleaseCapture();
            let command = if let Some((command, _)) = target {
                command
            } else {
                let final_bounds = on_screen(b);
                if let Some(f) = &self.panels[panel as usize] {
                    place(f.h, final_bounds);
                }
                Command::Float(panel, final_bounds)
            };
            self.act(Action::PanelCommand(command));
        } else if target.is_some() {
            if let Some(f) = &self.panels[panel as usize] {
                if self.ui.doc.panels.position(panel) == Position::Docked {
                    let _ = ShowWindow(f.h, SW_HIDE);
                } else {
                    // Leave the pointer and the top of the insertion mark visible.
                    b.y += (40. * self.scale) as i32;
                    place(f.h, b);
                    self.sync_panel_visibility(false);
                }
            }
        } else if self.show_panel(panel, b).is_ok() {
            let f = self.panels[panel as usize].as_mut().unwrap();
            place(f.h, b);
            f.sync_visibility(self.ui.doc.hide_on_primary, false);
        }
    }

    pub(super) unsafe fn cancel_panel_drag(&mut self) {
        if let Some(drag) = self.panel_drag.take() {
            self.ui.dock_hint = None;
            self.ui.pressed = None;
            if let Some(f) = &self.panels[drag.panel as usize] {
                place(f.h, drag.original);
            }
            if GetCapture() == self.h || self.panel_for(GetCapture()).is_some() {
                let _ = ReleaseCapture();
            }
            self.sync_panels();
            self.redraw();
        }
    }

    pub(super) unsafe fn sync_panel_visibility(&mut self, force: bool) {
        for f in self.panels.iter_mut().flatten() {
            f.sync_visibility(self.ui.doc.hide_on_primary, force);
            if let Some(message) = f.visibility.warning() {
                self.ui.notice(message, true);
            }
        }
    }
}

// A detached Sources window can be smaller than either menu, or on another
// monitor. Let Windows position the same commands across the client boundary.
unsafe fn source_popup(h: HWND, l: LPARAM) {
    let mut popup = None;
    with_window(|window| {
        if window.panel_for(h).is_some_and(|p| p.feed().is_some()) {
            window.mouse(h, WM_RBUTTONUP, l);
            return;
        }
        if window.panel_for(h) != Some(Panel::Sources)
            || window.panel_drag.is_some()
            || window.ui.page != Page::Studio
        {
            return;
        }
        window.finish_nudge();
        let scale = window.panel_scale(Some(Panel::Sources));
        let x = (l.0 as i16) as f32 / scale;
        let y = ((l.0 >> 16) as i16) as f32 / scale;
        let ui = &mut window.ui;
        let Some(context) = ui.source_context(Some(Panel::Sources), x, y) else {
            return;
        };
        let transforms = capture_studio::ui::TRANSFORMS
            .map(|(command, label, key)| (command, label, key, ui.can_transform(command)));
        popup = Some((context.rows(ui), transforms, ui.doc.active, ui.selection()));
        window.redraw();
    });
    let Some((rows, transforms, scene, selection)) = popup else {
        return;
    };
    let Ok(menu) = CreatePopupMenu() else { return };
    let mut actions = Vec::new();
    let mut add = |menu: HMENU, label: &str, action, enabled| {
        actions.push(action);
        AppendMenuW(
            menu,
            if enabled { MF_STRING } else { MF_GRAYED },
            actions.len(),
            &HSTRING::from(label),
        )
    };
    let build = || -> Result<()> {
        let sub = CreatePopupMenu()?;
        if let Err(e) = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Transform")) {
            let _ = DestroyMenu(sub);
            return Err(e);
        }
        for (i, (cmd, label, key, enabled)) in transforms.into_iter().enumerate() {
            if matches!(i, 4 | 7 | 9) {
                AppendMenuW(sub, MF_SEPARATOR, 0, w!(""))?;
            }
            add(
                sub,
                &format!("{label}\t{key}"),
                Action::Transform(cmd),
                enabled,
            )?;
        }
        for (label, action, enabled) in rows {
            if action != Action::TransformMenu {
                add(menu, label, action, enabled)?;
            }
        }
        Ok(())
    };
    let mut cursor = POINT::default();
    // TrackPopupMenu pumps messages. Release the window borrow while it runs.
    let id = if build().is_ok() && GetCursorPos(&mut cursor).is_ok() {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            h,
            None,
        )
        .0
    } else {
        0
    };
    let _ = DestroyMenu(menu);
    if let Some(&action) = actions.get((id - 1) as usize) {
        with_window(|window| {
            if window.ui.page == Page::Studio
                && window.ui.doc.active == scene
                && window.ui.selection() == selection
            {
                window.act(action);
            }
        });
    }
}

unsafe extern "system" fn panel_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_RBUTTONUP => source_popup(h,l),
        WM_CLOSE => with_window(|window| {
            if let Some(panel) = window.panel_for(h) {
                window.cancel_panel_drag();
                window.act(Action::PanelCommand(Command::Toggle(panel)));
            }
        }),
        WM_GETMINMAXINFO => {
            let size = &mut *(l.0 as *mut MINMAXINFO);
            size.ptMinTrackSize = POINT {x:236,y:208};
        }
        WM_SIZE => {let _ = InvalidateRect(h,None,false);}
        WM_MOVE => with_window(|window| window.sync_panel_visibility(false)),
        WM_POWERBROADCAST => {
            if matches!(w.0 as u32, PBT_APMPOWERSTATUSCHANGE | PBT_APMRESUMEAUTOMATIC) {
                with_window(|window| {
                    if let Some(f) = window.panels.iter_mut().flatten().find(|f| f.h == h) {
                        if f.surface == Some(Backdrop::Acrylic) {
                            f.surface = None;
                            let _ = InvalidateRect(h, None, false);
                        }
                    }
                });
            }
            return default_proc(h, msg, w, l);
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED => with_window(|window| {
            if let Some(f) = window.panels.iter_mut().flatten().find(|f| f.h == h) {
                f.surface = None;
                let _ = InvalidateRect(h, None, false);
            }
            if matches!(msg, WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED) {
                if let Ok(b) = bounds(h) {place(h,on_screen(b));}
                window.sync_panel_visibility(true);
            }
        }),
        WM_EXITSIZEMOVE => with_window(|window| {
            if let (Some(panel),Ok(rect)) = (window.panel_for(h),bounds(h)) {
                window.ui.doc.panels.apply(Command::Float(panel,rect));
                window.persist();
            }
        }),
        WM_CTLCOLOREDIT | WM_MOUSEWHEEL | WM_ERASEBKGND | WM_PAINT | WM_DPICHANGED | WM_SETCURSOR
        | WM_KEYUP | WM_SYSKEYUP | WM_KILLFOCUS
        | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_CAPTURECHANGED
        | 0x02a3 /* WM_MOUSELEAVE */ | WM_ACTIVATE => return procedure(h,msg,w,l),
        _ => return default_proc(h,msg,w,l),
    }
    LRESULT(0)
}
