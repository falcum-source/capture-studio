use super::*;
use crate::{live::CameraLayout, panels::CAMERA_MENU};

impl View<'_> {
    fn camera_menu(&mut self, ui: &Editor, x: f32, active: bool) {
        let layout = ui.live.as_ref().and_then(|l| l.camera);
        let button = if active {
            Action::Close
        } else {
            Action::Open(Page::Menu(CAMERA_MENU))
        };
        let tab = rect(x, 1., 130., 24.);
        let ink = if layout.is_some() { ACCENT } else { WHITE };
        if active || self.over(button) {
            self.c.round(tab, LIGHT, 6.);
        }
        let title = match layout {
            None => "Virtual camera",
            Some(CameraLayout::Horizontal) => "Camera on · 16:9",
            Some(CameraLayout::Vertical) => "Camera on · 9:16",
        };
        self.c.icon(Icon::Camera, x + 12., 13., 15., ink);
        self.c.text(x + 24., 13., title, 12.5, false, ink);
        self.hit(tab, button);
        if !active {
            return;
        }
        let panel = rect(x, MENU_HEIGHT, 286., 126.);
        self.popup(panel);
        let row = |i: f32| rect(x + 8., panel.y + 8. + i * 36., panel.w - 16., 32.);
        if !ui.can_edit_sources() {
            self.c
                .centre(row(0.), "Updating outputs…", 13., false, MUTED);
        } else if let Some(layout) = layout {
            self.button(
                row(0.),
                Some(Icon::Stop),
                "Stop virtual camera",
                ui.output_action(Mode::Camera(layout)),
                false,
            );
            self.c.centre(
                row(1.),
                "Stop before changing the layout.",
                13.,
                false,
                MUTED,
            );
        } else {
            self.button(
                row(0.),
                None,
                "Start horizontal  ·  1280 × 720",
                Action::Start(Mode::Camera(CameraLayout::Horizontal)),
                false,
            );
            if ui.doc.vertical {
                self.button(
                    row(1.),
                    None,
                    "Start vertical  ·  720 × 1280",
                    Action::Start(Mode::Camera(CameraLayout::Vertical)),
                    false,
                );
            } else {
                self.button(
                    row(1.),
                    None,
                    "Enable vertical in Preview settings",
                    Action::Open(Page::View),
                    false,
                );
            }
        }
        self.c.centre(
            row(2.),
            "Select OBS Virtual Camera in the other app.",
            12.,
            false,
            MUTED,
        );
    }

    pub(super) fn menu(&mut self, ui: &Editor, b: Rect, active: Option<usize>) {
        use Action::Open;
        use Page::*;
        if active.is_some() {
            self.hit(b, Action::Close);
        }
        let windows = crate::panels::WINDOWS_MENU;
        let x = 309.;
        let r = rect(x, 1., 78., 24.);
        let button = if active == Some(windows) {
            Action::Close
        } else {
            Open(Menu(windows))
        };
        let version = if !ui.auto_updates {
            concat!("Backup copy  ·  v", env!("CARGO_PKG_VERSION"))
        } else if matches!(ui.updates, crate::updates::State::Ready(_)) {
            concat!("Update ready  ·  v", env!("CARGO_PKG_VERSION"))
        } else {
            crate::updates::BUILD_LABEL
        };

        self.c.round_alpha(
            rect(0., 0., b.w, MENU_HEIGHT),
            RAIL,
            0.,
            self.c.opacity(RAIL),
            true,
        );
        self.c.icon(Icon::Logo, 15., 13., 16., ACCENT);
        self.c.right(b.r() - 12., 13., version, 12., false, MUTED);
        for (i, label) in ["File", "Edit", "View", "Tools", "Settings"]
            .iter()
            .enumerate()
        {
            let x = 29. + i as f32 * 52.;
            let r = rect(x, 1., if i == 4 { 72. } else { 52. }, 24.);
            let a = if active == Some(i) {
                Action::Close
            } else {
                Open(Menu(i))
            };
            if self.over(a) || active == Some(i) {
                self.c.round(r, LIGHT, 7.);
            }
            self.c.centre(r, label, 12.5, false, WHITE);
            self.hit(r, a);
        }
        if active == Some(windows) || self.over(button) {
            self.c.round(r, LIGHT, 6.);
        }
        self.c.centre(r, "Windows", 12.5, false, WHITE);
        self.hit(r, button);
        if ui.simulation.is_none() {
            self.camera_menu(ui, r.r() + 2., active == Some(CAMERA_MENU));
            if active == Some(CAMERA_MENU) {
                return;
            }
        }
        if active == Some(windows) {
            self.windows_menu(ui, x);
            return;
        }
        let Some(index) = active else {
            if ui.live.is_some() {
                return;
            }
            let right = b.r() - 24. - self.c.measure(version, 12., false);
            if let Some(sim) = &ui.simulation {
                let width = ((right - r.r() - 8.) / 3.).clamp(101., 142.);
                let mut x = right - width;
                self.button(
                    rect(x, 2., width, 22.),
                    Some(Icon::Stop),
                    "Stop simulation",
                    Action::StopSimulation,
                    true,
                );
                for (show, icon, label, feed) in [
                    (sim.has_alerts(), Icon::Heart, "Next alert", Feed::Alerts),
                    (sim.has_chat(), Icon::Chat, "New message", Feed::Chat),
                ] {
                    if show {
                        x -= width;
                        self.button(
                            rect(x, 2., width - 4., 22.),
                            Some(icon),
                            label,
                            Action::Sample(feed),
                            false,
                        );
                    }
                }
                if x - 12. - self.c.measure("Preview only", 12.5, true) > r.r() {
                    self.c
                        .right(x - 12., 13., "Preview only", 12.5, true, ACCENT);
                }
            } else if right - 166. >= r.r() + 136.
                && ui
                    .doc
                    .scene()
                    .layers
                    .iter()
                    .any(|l| matches!(l.source, Source::Audience(_)))
            {
                self.button(
                    rect(right - 166., 2., 166., 22.),
                    Some(Icon::Layers),
                    "Simulate overlays",
                    Action::Simulate,
                    false,
                );
            }
            return;
        };
        let settings = SETTINGS.map(|(label, page, _)| (label, Open(page)));
        let items: &[(&str, Action)] = match index {
            0 => &[
                ("Open recordings", Action::Recordings),
                ("Import from OBS", Open(Obs(crate::obs::Tab::Home))),
                ("Settings", Open(Page::View)),
                ("Get latest update", Open(Updates)),
            ],
            1 => &[
                ("Undo", Action::Undo),
                ("Redo", Action::Redo),
                ("Group", Action::Group),
                ("Ungroup", Action::Ungroup),
                ("New scene", Open(AddScene)),
                ("Scene options", Open(SceneOptions)),
                ("Add source", Open(AddSource)),
                ("Keybinds", Open(Keys)),
            ],
            2 => &[
                ("Preview settings", Open(Page::View)),
                ("Appearance", Open(Page::Appearance)),
                ("Stream events", Action::Events),
                ("Performance", Open(Performance)),
            ],
            3 => &[
                ("PC check", Open(Hardware)),
                ("Audio mixer", Open(Audio)),
                (
                    "Chat and events",
                    Open(Audience(crate::audience::Tab::Chat)),
                ),
                (
                    "Chat designer",
                    Open(Audience(crate::audience::Tab::ChatDesign)),
                ),
                (
                    "Alert designer",
                    Open(Audience(crate::audience::Tab::Overlay)),
                ),
            ],
            _ => &settings,
        };
        let x = 29. + index as f32 * 52.;
        self.popup(rect(x, MENU_HEIGHT, 196., items.len() as f32 * 27. + 6.));
        for (n, (label, a)) in items.iter().enumerate() {
            let r = rect(x + 3., MENU_HEIGHT + 3. + n as f32 * 27., 190., 27.);
            let (enabled, shortcut) = match a {
                Open(Updates | Obs(_)) if ui.live.is_some() => (false, ""),
                Action::Group => (ui.can_group(), "Ctrl+G"),
                Action::Ungroup => (ui.can_ungroup(), "Ctrl+Shift+G"),
                Action::Undo => (ui.has_edit(false), "Ctrl+Z"),
                Action::Redo => (ui.has_edit(true), "Shift+Z"),
                _ => (true, ""),
            };
            if enabled && self.over(*a) {
                self.c.round(r, LIGHT, 7.);
            }
            self.c.text(
                r.x + 12.,
                r.cy(),
                label,
                13.,
                false,
                if enabled { WHITE } else { DIM },
            );
            if !shortcut.is_empty() {
                self.c.right(
                    r.r() - 12.,
                    r.cy(),
                    shortcut,
                    12.,
                    false,
                    if enabled { MUTED } else { DIM },
                );
            }
            if enabled {
                self.hit(r, *a);
            }
        }
    }
}
