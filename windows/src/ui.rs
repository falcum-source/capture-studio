use crate::transform::{Handle, SourceId};
mod audience;
mod dropdown;
mod multistream;
mod obs;
mod output_profile;
mod performance;
mod updater;
use crate::{draw::*, editor::*, live::Mode, studio::*};

use crate::panels::GAP as GUTTER;
const MENU_HEIGHT: f32 = 26.;
const LIST_TOP: f32 = 33.;
mod appearance;
mod audio;
mod context;
pub use context::TRANSFORMS;
mod feeds;
mod menu;
mod panels;
mod sources;
mod stats;

// Keep the Settings menu and the dialog sidebar in the same order.
const SETTINGS: [(&str, Page, Icon); 10] = [
    ("Preview", Page::View, Icon::Display),
    (
        "Recording",
        Page::Profile(crate::outputs::RECORDING),
        Icon::Record,
    ),
    ("Multistream", Page::Output, Icon::Stream),
    ("Audio", Page::Audio, Icon::Speaker),
    ("Replay", Page::Replay, Icon::Replay),
    ("Keybinds", Page::Keys, Icon::Grid),
    ("Appearance", Page::Appearance, Icon::Sliders),
    ("PC check", Page::Hardware, Icon::Chart),
    ("OBS import", Page::Obs(crate::obs::Tab::Home), Icon::Folder),
    ("Updates", Page::Updates, Icon::Down),
];

struct View<'a> {
    c: &'a mut Canvas,
    popup: Option<Rect>,
    hits: Vec<Hit>,
    hover: Option<Action>,
    focus: Option<Action>,
    pressed: Option<Action>,
}
impl View<'_> {
    fn popup(&mut self, area: Rect) {
        self.popup = Some(area);
        self.c.border(area, DIALOG, BORDER);
    }

    fn hit(&mut self, area: Rect, action: Action) {
        self.hits.push(Hit { area, action });
        if self.focus == Some(action) {
            self.c.line(
                &[(area.x + 4., area.b() - 1.), (area.r() - 4., area.b() - 1.)],
                2.,
                ACCENT,
            );
        }
    }
    fn over(&self, a: Action) -> bool {
        self.hover == Some(a)
    }
    fn button(&mut self, r: Rect, icon: Option<Icon>, label: &str, action: Action, primary: bool) {
        let stop = matches!(
            action,
            Action::Stop | Action::StopOutput(_) | Action::Delete
        );
        let mut bg = if stop {
            RED
        } else if primary {
            self.c.ink(ACCENT)
        } else {
            0x292b31
        };
        if self.pressed == Some(action) {
            bg = mix(bg, 0, 14);
        } else if self.over(action) {
            bg = mix(bg, 0xffffff, 7);
        }
        let fg = if primary || stop { 0x111215 } else { WHITE };
        let face = rect(r.x, r.cy() - r.h.min(34.) / 2., r.w, r.h.min(34.));
        self.c.round(face, bg, 8.);
        let reserve = if icon.is_some() { 26. } else { 0. };
        let size = 14. * ((r.w - reserve - 10.) / self.c.measure(label, 14., true)).clamp(0.73, 1.);
        if let Some(icon) = icon {
            let x = (r.w - self.c.measure(label, size, true) - 26.).max(6.) / 2. + r.x;
            self.c.icon(icon, x + 9., r.cy(), 18., fg);
            self.c.fit_text(
                rect(x + 26., r.y, r.r() - x - 28., r.h),
                label,
                size,
                true,
                fg,
            );
        } else {
            self.c.centre(r, label, size, true, fg);
        }
        self.hit(r, action);
    }
    fn small(&mut self, x: f32, y: f32, icon: Icon, action: Action, colour: Ink) {
        let area = rect(x - 14., y - 14., 28., 28.);
        let colour = if self.over(action) {
            self.c.round_alpha(area, WHITE, 14., 17, false);
            WHITE
        } else {
            colour
        };
        self.c.icon(icon, x, y, 18., colour);
        self.hit(area, action)
    }
    fn segments(
        &mut self,
        r: Rect,
        labels: &[&str],
        selected: usize,
        action: impl Fn(usize) -> Action,
    ) {
        self.c.round(r, RAIL, 9.);
        let w = (r.w - 6.) / labels.len() as f32;
        for (i, t) in labels.iter().enumerate() {
            let slot = rect(r.x + 3. + i as f32 * w, r.y + 3., w, r.h - 6.);
            let a = action(i);
            let ink = if i == selected {
                self.c.round_alpha(slot, 0x5b5e66, 7., 191, false);
                WHITE
            } else if self.over(a) {
                self.c.round_alpha(slot, WHITE, 7., 17, false);
                WHITE
            } else {
                MUTED
            };
            self.c.centre(slot, t, 13., i == selected, ink);
            self.hit(slot, a);
        }
    }
    fn switch(&mut self, r: Rect, label: &str, value: bool, action: Action, enabled: bool) {
        if enabled && self.over(action) {
            self.c.round_alpha(r, WHITE, 8., 17, false);
        }
        self.c.fit_text(
            rect(r.x + 8., r.y, r.w - 61., r.h),
            label,
            14.,
            false,
            if enabled { WHITE } else { MUTED },
        );
        let box_area = rect(r.r() - 28., r.cy() - 8., 16., 16.);
        self.c
            .fill(box_area, if enabled && value { ACCENT } else { DIM });
        if value {
            self.c
                .icon(Icon::Check, box_area.cx(), box_area.cy(), 14., RAIL);
        } else {
            self.c.fill(box_area.inset(1.), RAIL);
        }
        if enabled {
            self.hit(r, action);
        }
    }
    fn capture_bar(&mut self, ui: &Editor, live: &crate::live::Live, b: Rect) {
        let bar = rect(b.x, b.y + MENU_HEIGHT, b.w, MENU_HEIGHT);
        self.c.fill(bar, RAIL);
        let y = bar.cy();
        let recording = live.active(Mode::Record);
        let icon = if recording {
            Icon::Record
        } else if live.active(Mode::Stream) {
            Icon::Stream
        } else if live.camera.is_some() {
            Icon::Camera
        } else {
            Icon::Replay
        };
        self.c.icon(icon, 17., y, 14., RED);
        let state = format!("{}   {}", live.label(), live.elapsed());
        self.c.text(32., y, &state, 13., true, WHITE);
        let rate = if live.outputs > 0 { "Upload" } else { "Video" };
        let mut info = format!("{rate}  {:.2} Mbps", live.kbps as f32 / 1000.);
        if matches!(live.mode, Mode::Camera(_)) {
            info = "OBS Virtual Camera  ·  30 fps".into();
        }
        if live.outputs > 0 {
            info.push_str(&format!(
                "    ·    {} of {} connected",
                live.connected, live.outputs
            ));
            if live.delay_left > 0 {
                info.push_str(&format!("    ·    Delay {} s left", live.delay_left));
            }
        }
        if live.active(Mode::Stream) {
            if let Some(total) = ui.audience.snapshot.viewers() {
                info.push_str(&format!("    ·    {total} watching"));
            }
        }
        if recording {
            if live.file_count() > 1 {
                info.push_str(&format!("    ·    {} MP4 files", live.file_count()));
            } else if live.active(Mode::Stream) {
                info.push_str("    ·    Recording");
            }
        }
        if live.replay > 0 && !live.replay_failed {
            info.push_str(&format!("    ·    Replay  {} s", live.buffered));
        }
        let x = 58. + self.c.measure(&state, 13., true);
        let mut right = bar.r() - 12.;
        if live.active(Mode::Stream) {
            // Keep the private feed reachable even if the user closed Controls.
            let filtered = ui.doc.audience_options().chat
                && !ui.doc.audience.overlay.simulcast
                && ui.simulcast();
            right -= 76.;
            self.button(
                rect(right, bar.y + 2., 76., bar.h - 4.),
                Some(Icon::Chat),
                "Chat",
                Action::Chat,
                false,
            );
            if filtered {
                right -= 184.;
                self.button(
                    rect(right, bar.y + 2., 178., bar.h - 4.),
                    None,
                    if ui.youtube_chat() {
                        "Chat on YouTube · Filtering"
                    } else {
                        "Chat preview only · Filtering"
                    },
                    Action::Audience(crate::audience::Command::ChatFilters),
                    false,
                );
            }
            right -= 10.;
        }
        if self.c.measure(&info, 12.5, false) > right - x {
            info = info.replace("    ·    ", " · ").replace(" of ", "/");
        }
        let info_width = self.c.measure(&info, 12.5, false).min(right - x);
        self.c.fit_text(
            rect(right - info_width, bar.y, info_width, bar.h),
            &info,
            12.5,
            false,
            MUTED,
        );
        let w = right - info_width - x - 18.;
        if w >= 48. {
            self.c.fit_text(
                rect(x, bar.y, w, bar.h),
                &ui.doc.scene().name,
                13.,
                true,
                ACCENT,
            );
        }
    }

    fn stage(&mut self, ui: &mut Editor, r: Rect) {
        ui.preview_area = r;
        if !ui.doc.preview {
            ui.stages = [Rect::default(); 2];
            ui.layer_frames.iter_mut().for_each(Vec::clear);
            self.c.fill(r, DIALOG);
            self.c.centre(
                rect(r.x, r.cy() - 25., r.w, 20.),
                "Preview is currently disabled",
                13.,
                false,
                WHITE,
            );
            let button = rect(r.cx() - 65., r.cy() - 3., 130., 28.);
            let action = Action::TogglePreview;
            let bg = if self.over(action) {
                0x4b5060
            } else {
                0x3c404d
            };
            self.c.round(button, bg, 4.);
            self.c.centre(button, "Enable Preview", 13., false, WHITE);
            self.hit(button, action);
            return;
        }
        let wide = 16. / 9.;
        let portrait = 9. / 16.;
        let both = ui.preview_doc().vertical;
        let gap = if both { 16. } else { 0. };
        let aspect = if both { wide + portrait } else { wide };
        let h = (r.h - if both { 40. } else { 20. }).min((r.w - 48. - gap) / aspect);
        let x = r.cx() - (h * aspect + gap) / 2.;
        let y = r.cy() - h / 2. - if both { 9. } else { 0. };
        ui.stages[0] = rect(x, y, h * wide, h);
        ui.stages[1] = if both {
            rect(x + h * wide + gap, y, h * portrait, h)
        } else {
            Rect::default()
        };
        if ui.live.is_none() && x - r.x > 142. {
            self.c.icon(Icon::Layers, r.x + 20., r.y + 29., 17., MUTED);
            self.c.fit_text(
                rect(r.x + 36., r.y + 16., x - r.x - 50., 26.),
                &ui.doc.scene().name,
                14.,
                true,
                WHITE,
            );
            let q = ui.doc.quality();
            self.c.right(
                r.r() - 14.,
                r.y + 29.,
                &format!("{} × {}", q.width, q.height),
                13.,
                false,
                MUTED,
            );
        }
        for side in 0..=both as usize {
            let stage = ui.stages[side];
            if both {
                self.c.centre(
                    rect(stage.x, stage.b() + 2., stage.w, 30.),
                    ["Horizontal 16:9", "Vertical 9:16"][side],
                    12.5,
                    side == ui.side,
                    if side == ui.side { WHITE } else { MUTED },
                );
            }
            if both && ui.can_edit_sources() {
                self.hit(
                    rect(stage.x, stage.y, stage.w, stage.h + 30.),
                    Action::CanvasSide(side),
                );
            }
            self.draw_stage(ui, stage, side);
        }
    }
    fn draw_stage(&mut self, ui: &mut Editor, stage: Rect, side: usize) {
        let c = &mut self.c;
        if ui.preview == Preview::Visible && ui.preview_config().is_some() {
            // Exposed canvas is black even with a transparent editor.
            c.fill(stage, 0);
        } else {
            c.fill(stage, 0x0d0e10);
            let name = match ui.preview {
                Preview::Failed => "Preview unavailable",
                _ => "Opening preview…",
            };
            c.icon(Icon::Layers, stage.cx(), stage.cy() - 28., 34., DIM);
            c.centre(
                rect(stage.x + 4., stage.cy() - 5., stage.w - 8., 28.),
                name,
                if stage.w < 160. { 11. } else { 14. },
                true,
                MUTED,
            );
            let area = rect(stage.cx() - 67., stage.cy() + 25., 134., 31.);
            let (action, label) = if ui.preview == Preview::Failed {
                (Action::RetryPreview, "Retry preview")
            } else if ui.live.is_some() {
                ui.layer_frames[side].clear();
                return;
            } else {
                (Action::AddOnCanvas(side), "Add source")
            };
            let colour = if self.over(action) { WHITE } else { ACCENT };
            self.c.centre(area, label, 13., true, colour);
            self.hit(area, action);
            if ui.preview == Preview::Failed && ui.simulation.is_none() {
                ui.layer_frames[side].clear();
                return;
            }
        }
        let n = ui.doc.scene().layers.len();
        ui.layer_frames[side].resize(n, Default::default());
        ui.layer_frames[side].fill(Default::default());
        let separate = ui.preview_underlays(side);
        if separate != 0 {
            self.c.erase(stage);
        }
        for i in ui.doc.scene().order(side).rev() {
            let frame = if separate & (1 << i) != 0 {
                ui.art_frame(self.c, stage, i, side)
            } else {
                ui.draw_layer(self.c, stage, i, side)
            };
            ui.layer_frames[side][i] = frame;
            if ui.can_edit_sources() && ui.doc.scene().layers[i].shown(side) {
                self.hit(
                    frame.clip(stage),
                    Action::Select(ui.doc.scene().layers[i].id(i)),
                );
            }
        }
        if !ui.can_edit_sources() || side != ui.side {
            return;
        }
        let Some(r) = ui.selection_bounds(side) else {
            return;
        };
        for (i, layer) in ui.doc.scene().layers.iter().enumerate().rev() {
            if !ui.is_selected(i) {
                continue;
            }
            let id = layer.id(i);
            let Some((frame, _)) = ui.editable(id, side) else {
                continue;
            };
            let clip = frame.clip(stage);
            let crop = layer.positions[side].crop;
            let (x, y, u, v) = (clip.x, clip.y, clip.r(), clip.b());
            for (a, b, trimmed) in [
                ((x, y), (u, y), crop.top),
                ((u, y), (u, v), crop.right),
                ((u, v), (x, v), crop.bottom),
                ((x, v), (x, y), crop.left),
            ] {
                self.c
                    .line(&[a, b], 1.5, if trimmed > 0. { 0xffb358 } else { ACCENT });
            }
            // A source selected in the list may be covered by another.
            // Its outline stays draggable without taking over the interior.
            let d = 4_f32.min(clip.w).min(clip.h);
            for area in [
                rect(x, y, clip.w, d),
                rect(x, v - d, clip.w, d),
                rect(x, y, d, clip.h),
                rect(u - d, y, d, clip.h),
            ] {
                self.hits.push(Hit {
                    area,
                    action: Action::Select(id),
                });
            }
        }
        if ui.selection().count_ones() > 1 {
            let frame = crate::transform::Frame {
                full: r,
                visible: r,
            };
            let clip = frame.clip(stage);
            let (x, y, u, v) = (clip.x, clip.y, clip.r(), clip.b());
            self.c
                .line(&[(x, y), (u, y), (u, v), (x, v), (x, y)], 1., ACCENT);
        }
        // Leave a move target in the centre of small captions.
        let hx = (r.w * 0.22).min(8.);
        let hy = (r.h * 0.22).min(8.);
        for handle in Handle::ALL {
            let (x, y) = handle.point(r);
            if !stage.inset(-1.).contains(x, y) {
                continue;
            }
            let action = Action::Resize(handle);
            let size = (r.w.min(r.h) * 0.4).clamp(4., 9.);
            let square = rect(x - size / 2., y - size / 2., size, size);
            self.c.fill(square.inset(-1.), 0x101212);
            self.c.fill(square, ACCENT);
            self.hit(rect(x - hx, y - hy, 2. * hx, 2. * hy), action);
        }
    }
    fn list(&mut self, ui: &mut Editor, r: Rect, scenes: bool) {
        let doc = &ui.doc;
        let layers = &doc.scene().layers;
        let order = doc.scene().order(ui.side);
        let n = if scenes {
            doc.scenes.len()
        } else {
            order.len()
        };
        let (rows, offset) = if scenes {
            (ui.scene_rows, ui.scene_offset)
        } else {
            (ui.rows, ui.source_offset)
        };
        let mut body = rect(r.x + 3., r.y + LIST_TOP, r.w - 6., r.h - LIST_TOP);
        if !scenes {
            let track = rect(body.r() - 14., body.y + 1., 14., body.h - 5.);
            if let Some(thumb) = ui.source_thumb(track, n) {
                body.w -= track.w;
                let action = Action::SourceScrollbar;
                let colour = if self.pressed == Some(action) {
                    ACCENT
                } else if self.over(action) {
                    MUTED
                } else {
                    DIM
                };
                self.c.round(track, RAIL, 5.);
                self.c.round(thumb, colour, 3.5);
                self.hit(track, action);
            }
            ui.source_rows = body;
        }
        let row_at = |k: usize| rect(body.x, body.y + k as f32 * LIST_ROW, body.w, LIST_ROW);
        for (k, i) in (offset..n).take(rows).enumerate() {
            let row = row_at(k);
            let i = if scenes {
                i
            } else {
                order.clone().nth(i).unwrap()
            };
            let id = if scenes {
                SourceId::Layer(i)
            } else {
                layers[i].id(i)
            };
            let selected = if scenes {
                i == doc.active
            } else {
                ui.is_selected(i)
            };
            let action = if scenes {
                Action::SelectScene(i)
            } else {
                Action::Select(id)
            };
            if selected || self.over(action) {
                self.c
                    .round(row, if selected { SELECTED } else { LIGHT }, 8.);
            }
            let failed = !scenes
                && layers[i].shown(ui.side)
                && layers[i].video().is_some()
                && matches!(ui.video_status[i], VideoStatus::Failed(_));
            let colour = if failed {
                RED
            } else if selected {
                ACCENT
            } else {
                WHITE
            };
            let icon = if scenes {
                crate::keys::ICONS[doc.scenes[i].icon].0
            } else {
                match layers[i].source {
                    Source::Video(ref input) => input.kind.icon(),
                    Source::Text(_) => Icon::Text,
                    Source::Audience(Feed::Chat) => Icon::Chat,
                    Source::Audience(Feed::Alerts) => Icon::Heart,
                    Source::Picture(_) => Icon::Photo,
                }
            };
            let label = if scenes {
                std::borrow::Cow::Borrowed(doc.scenes[i].name.as_str())
            } else {
                layers[i].label()
            };
            self.c.icon(
                icon,
                row.x + 19.,
                row.cy(),
                17.,
                if selected { ACCENT } else { MUTED },
            );
            let editable = ui.can_edit_sources();
            let reserve = if scenes || !editable { 35. } else { 95. };
            let mut start = row.x + 37.;
            if !scenes && doc.vertical && layers[i].linked() {
                self.c
                    .icon(Icon::Layers, row.x + 28., row.cy() + 6., 12., ACCENT);
            }
            if let Some(group) = layers
                .get(i)
                .and_then(|l| l.row(ui.side).group)
                .filter(|_| !scenes)
            {
                let badge = rect(start - 3., row.cy() - 9., 25., 18.);
                self.c.round(badge, RAIL, 4.);
                self.c
                    .centre(badge, &format!("G{group}"), 11., true, ACCENT);
                start += 27.;
            }
            self.c.fit_text(
                rect(start, row.y, row.r() - start - reserve, row.h),
                &label,
                13.5,
                selected,
                colour,
            );
            if !editable {
                if scenes {
                    self.hit(row, action);
                } else {
                    self.small(
                        row.r() - 17.,
                        row.cy(),
                        if layers[i].shown(ui.side) {
                            Icon::Eye
                        } else {
                            Icon::Hidden
                        },
                        Action::Visible(i),
                        MUTED,
                    );
                }
                continue;
            }
            let buttons = if !scenes {
                91.
            } else if selected {
                31.
            } else {
                0.
            };
            self.hit(rect(row.x, row.y, row.w - buttons, row.h), action);
            if scenes && selected {
                self.small(
                    row.r() - 17.,
                    row.cy(),
                    Icon::More,
                    Action::Open(Page::SceneOptions),
                    ACCENT,
                );
            } else if !scenes {
                self.small(
                    row.r() - 77.,
                    row.cy(),
                    if layers[i].shown(ui.side) {
                        Icon::Eye
                    } else {
                        Icon::Hidden
                    },
                    Action::Visible(i),
                    MUTED,
                );
                self.small(
                    row.r() - 47.,
                    row.cy(),
                    if layers[i].row(ui.side).locked {
                        Icon::Lock
                    } else {
                        Icon::Unlock
                    },
                    Action::Lock(i),
                    MUTED,
                );
                self.small(
                    row.r() - 17.,
                    row.cy(),
                    Icon::More,
                    Action::Open(Page::LayerOptions(i)),
                    MUTED,
                );
            }
        }
        if ui.can_edit_sources() && n < rows && n < if scenes { MAX_SCENES } else { MAX_LAYERS } {
            let area = row_at(n);
            let a = Action::Open(if scenes {
                Page::AddScene
            } else {
                Page::AddSource
            });
            if self.over(a) {
                self.c.fill(area, LIGHT);
            }
            self.c
                .icon(Icon::Plus, area.x + 18., area.cy(), 16., ACCENT);
            self.c.text(
                area.x + 36.,
                area.cy(),
                if scenes { "New scene" } else { "Add source" },
                13.,
                true,
                ACCENT,
            );
            self.hit(area, a);
        }
        if !scenes {
            if let Some((_, y)) = ui.source_drop() {
                self.c
                    .fill(rect(body.x + 5., y - 1., body.w - 10., 2.), ACCENT);
                self.c.dot(body.x + 5., y, 3., ACCENT);
                self.c.dot(body.r() - 5., y, 3., ACCENT);
            }
        }
    }
    fn mixer(&mut self, ui: &Editor, r: Rect) {
        let doc = &ui.doc;
        let h = (r.h - 34.) / 2.;
        for (i, on) in [doc.device, doc.mic].into_iter().enumerate() {
            let y = r.y + 32. + i as f32 * h + 15.;
            let a = Action::Toggle(if i == 0 { Toggle::Device } else { Toggle::Mic });
            let icon = match (i, on) {
                (0, true) => Icon::Speaker,
                (0, false) => Icon::Silent,
                (_, true) => Icon::Mic,
                (_, false) => Icon::Muted,
            };
            self.small(r.x + 17., y, icon, a, if on { ACCENT } else { RED });
            self.c.fit_text(
                rect(r.x + 34., y - 12., r.w - 111., 24.),
                if i == 0 {
                    if doc.routing.apps_only {
                        "App mixer"
                    } else if doc.app_audio().is_some() && !doc.desktop_for_window {
                        "App audio"
                    } else if doc.desktop_output.is_empty() {
                        "Desktop audio"
                    } else {
                        ui.endpoint_label(doc, AudioEndpoint::Desktop)
                    }
                } else if doc.microphone.is_empty() {
                    "Microphone"
                } else {
                    ui.microphone_label(doc)
                },
                13.5,
                true,
                WHITE,
            );
            let properties = Action::Mixer(i);
            let label_action = if i == 0 && doc.routing.apps_only {
                Action::Mixer(crate::editor::APP_MIXER)
            } else {
                properties
            };
            self.hit(rect(r.x + 32., y - 13., r.w - 110., 26.), label_action);
            self.small(
                r.r() - 17.,
                y,
                Icon::Settings,
                properties,
                if self.over(properties) { ACCENT } else { MUTED },
            );
            self.c.right(
                r.r() - 36.,
                y,
                &format!("{}%", doc.gains[i]),
                13.,
                false,
                MUTED,
            );
            let peak = if on { ui.peaks[i] } else { 0 };
            let meter = rect(r.x + 12., y + 15., r.w - 78., 7.);
            let track = rect(r.x + 12., y + 33., r.w - 24., 4.);
            self.slider(track, doc.gains[i] as f32 / 100., on, Action::Gain(i));
            self.c.meter(
                i,
                meter,
                peak,
                on && (ui.page == Page::Studio
                    || matches!(ui.page, Page::PreviewMenu(menu) if menu.preview && !menu.expanded)),
            );
            self.c.right(
                r.r() - 8.,
                meter.cy(),
                &audio::gain_label(doc.gains[i]),
                11.,
                false,
                MUTED,
            );
            if i == 0 {
                self.c
                    .fill(rect(r.x + 6., r.y + 32. + h, r.w - 12., 1.), BORDER);
            }
        }
    }
    fn controls(&mut self, ui: &Editor, r: Rect) {
        let doc = &ui.doc;
        let h = ((r.h - 37.) / 4.).min(36.);
        let row = |i: f32| rect(r.x + 6., r.y + 35. + i * h, r.w - 12., h - 3.);
        let live = ui.live.as_ref();
        if live.is_some_and(|l| l.stopping) {
            self.c.centre(row(0.), "Finishing…", 14., true, MUTED);
            return;
        }
        let changing = live.is_some_and(|l| l.changing);
        let record = ui.output_action(Mode::Record);
        let stream = ui.output_action(Mode::Stream);
        if changing {
            self.c
                .centre(row(0.), "Updating outputs…", 14., true, MUTED);
        } else {
            self.button(
                row(0.),
                Some(Icon::Record),
                if matches!(record, Action::Start(_)) {
                    "Start recording"
                } else {
                    "Stop recording"
                },
                record,
                live.is_none(),
            );
            if doc.outputs.active().next().is_some() || !matches!(stream, Action::Start(_)) {
                self.button(
                    row(1.),
                    Some(Icon::Stream),
                    if matches!(stream, Action::Start(_)) {
                        "Start streaming"
                    } else {
                        "End stream"
                    },
                    stream,
                    false,
                );
            } else if ui.can_edit_sources() {
                self.button(
                    row(1.),
                    Some(Icon::Stream),
                    "Multistream",
                    Action::Open(Page::Output),
                    false,
                );
            } else {
                self.c
                    .centre(row(1.), "No stream configured", 13., false, MUTED);
            }
        }
        if let Some(live) = live {
            if live.replay == 0 || live.replay_failed || live.saving || live.buffered == 0 {
                self.c.centre(
                    row(2.),
                    if live.replay == 0 {
                        "Replay off"
                    } else if live.replay_failed {
                        "Replay unavailable"
                    } else if live.saving {
                        "Saving replay…"
                    } else {
                        "Buffering…"
                    },
                    14.,
                    false,
                    MUTED,
                );
            } else {
                self.button(
                    row(2.),
                    Some(Icon::Replay),
                    "Save replay",
                    Action::SaveReplay,
                    false,
                );
            }
        } else if doc.replay == 0 {
            self.button(
                row(2.),
                Some(Icon::Replay),
                "Set up replay",
                Action::Open(Page::Replay),
                false,
            );
        } else {
            self.button(
                row(2.),
                Some(Icon::Replay),
                &format!("Start replay  ·  {}", TIMES[doc.replay]),
                Action::Start(Mode::Buffer),
                false,
            );
        }
        let last = row(3.);
        let (label, action) = if live.is_none() {
            ("Settings", Action::Open(Page::View))
        } else if live.is_some_and(|l| matches!(l.mode, Mode::Camera(_))) {
            ("Stop virtual camera", Action::Stop)
        } else if changing
            || live.is_some_and(|l| l.camera.is_some())
            || matches!(record, Action::StopOutput(_))
            || matches!(stream, Action::StopOutput(_))
        {
            ("Stop all", Action::Stop)
        } else if live.is_some_and(|l| l.active(Mode::Buffer)) {
            ("Stop replay", Action::Stop)
        } else if ui.can_edit_sources() {
            ("Settings", Action::Open(Page::View))
        } else {
            ("Audio", Action::Open(Page::LiveAudio))
        };
        self.button(last, None, label, action, false);
    }
    fn status(&mut self, b: Rect, ui: &Editor) {
        let y = b.b() - 18.;
        let q = ui
            .live
            .as_ref()
            .and_then(|live| {
                live.groups
                    .first()
                    .map(|g| g.quality)
                    .or_else(|| live.camera.map(|layout| layout.quality()))
            })
            .unwrap_or_else(|| ui.doc.quality());
        self.c.icon(Icon::Display, 24., y, 16., MUTED);
        self.c.text(
            41.,
            y,
            &format!(
                "{} × {}   ·   {} fps   ·   {}",
                q.width,
                q.height,
                q.fps,
                if q.bitrate == 0 {
                    "Camera".into()
                } else {
                    q.rate()
                }
            ),
            12.5,
            false,
            MUTED,
        );
        self.c.fill(rect(273., y - 7., 1., 14.), BORDER);
        self.c.text(
            289.,
            y,
            TIERS[ui.live.as_ref().map_or(ui.doc.tier, |l| l.tier)],
            12.5,
            true,
            ACCENT,
        );
        self.button(
            rect(b.r() - 148., y - 14., 136., 28.),
            Some(Icon::Chart),
            "Performance",
            Action::Open(Page::Performance),
            false,
        );
        let live = ui.live.as_ref();
        let detail = live.and_then(|l| l.failure_detail().or_else(|| l.retry_detail()));
        let warning = ui
            .visibility
            .warning()
            .or(detail.as_deref())
            .or_else(|| live.and_then(|l| l.warning()))
            .or_else(|| {
                live.filter(|l| l.hot)
                    .map(|_| "Cooling down  ·  30 fps  ·  Noise filters paused")
            })
            .filter(|_| ui.message.is_empty() || live.is_some());
        if (warning.is_some() || !ui.message.is_empty()) && ui.page == Page::Studio {
            self.c.fit_text(
                rect(369., y - 12., b.w - 528., 24.),
                warning.unwrap_or(&ui.message),
                13.,
                false,
                if ui.error || warning.is_some() {
                    RED
                } else {
                    MINT
                },
            );
        } else if ui.page == Page::Studio
            && matches!(ui.pressed.or(ui.hover),
                Some(Action::PanelCommand(crate::panels::Command::Drag(p))) if p.feed().is_some()
            )
        {
            self.c.fit_text(
                rect(369., y - 12., b.w - 528., 24.),
                "Drag to the top or bottom to stack · Drag to a side for a column",
                12.5,
                false,
                MUTED,
            );
        } else if ui.page == Page::Studio
            && matches!(ui.pressed.or(ui.hover), Some(Action::Divider(_)))
        {
            self.c.fit_text(
                rect(369., y - 12., b.w - 528., 24.),
                "Drag to resize · Esc to cancel",
                12.5,
                false,
                MUTED,
            );
        } else if matches!(ui.drag, Some(Drag::SourceRow { .. })) {
            self.c.fit_text(
                rect(369., y - 12., b.w - 528., 24.),
                "Drag to reorder · Top source is in front · Esc to cancel",
                12.5,
                false,
                MUTED,
            );
        } else if ui.page == Page::Studio
            && ui.can_edit_sources()
            && ui.selection().count_ones() > 1
        {
            let count = ui.selection().count_ones();
            let hint = if ui.can_group() {
                "Ctrl+G to group"
            } else {
                "Ctrl+Shift+G to ungroup"
            };
            self.c.fit_text(
                rect(369., y - 12., b.w - 528., 24.),
                &format!("{count} selected  ·  {hint}"),
                12.5,
                false,
                MUTED,
            );
        } else if ui.page == Page::Studio
            && ui.can_edit_sources()
            && ui.doc.preview
            && ui
                .selected
                .and_then(|id| ui.editable(id, ui.side))
                .is_some()
        {
            let reset = matches!(ui.selected, Some(SourceId::Video(i)) if ui.doc.scene().layers[i].positions[ui.side] != Placement::FIT);
            if reset {
                self.button(
                    rect(b.r() - 268., y - 14., 110., 28.),
                    None,
                    "Fit to canvas",
                    Action::ResetCapture,
                    false,
                );
            }
            self.c.fit_text(
                rect(369., y - 12., b.w - if reset { 646. } else { 528. }, 24.),
                "Arrows to move  ·  Alt-drag to crop  ·  Shift-click to add",
                12.5,
                false,
                MUTED,
            );
        } else {
            self.c.right(
                b.r() - 164.,
                y,
                &ui.doc.outputs.summary(),
                12.5,
                false,
                MUTED,
            );
            self.c.icon(
                if ui.doc.outputs.active().next().is_none() {
                    Icon::Record
                } else {
                    Icon::Stream
                },
                b.r() - 177. - self.c.measure(&ui.doc.outputs.summary(), 12.5, false),
                y,
                16.,
                MUTED,
            );
        }
    }
}
/// Physical window coordinates for the premultiplied pixels painted above
/// one preview canvas. Only the popup can change on an ordinary UI repaint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PreviewOverlay {
    pub bounds: [u32; 4],
    pub popup: Option<[u32; 4]>,
    dimmed: bool,
}

impl Editor {
    fn dims_preview(&self) -> bool {
        !matches!(self.drag, Some(Drag::Blur { .. }))
            && !matches!(
                self.page,
                Page::Studio | Page::Menu(_) | Page::PreviewMenu(..) | Page::Appearance
            )
    }

    pub fn preview_overlays(&self, c: &Canvas) -> [Option<PreviewOverlay>; 2] {
        if self.preview != Preview::Visible || self.preview_config().is_none() {
            return [None; 2];
        }
        let dimmed = self.draft.is_none() && self.dims_preview();
        let has_art = (self.can_edit_sources() && self.selected.is_some())
            || self.doc.scene().layers.iter().enumerate().any(|(i, l)| {
                (l.shown(0) || l.shown(1))
                    && (l.video().is_none()
                        || !matches!(self.video_status[i], VideoStatus::Ready(_)))
            });
        // Include antialiased edges when a popup falls between physical pixels.
        let panel = self.popup.map(|r| c.bounds_px(r.inset(-2.)));
        std::array::from_fn(|side| {
            let stage = self.stages[side];
            let bounds @ [x, y, right, bottom] = c.bounds_px(stage);
            if x >= right || y >= bottom {
                return None;
            }
            let popup = panel.and_then(|[l, t, r, b]| {
                let clip = [l.max(x), t.max(y), r.min(right), b.min(bottom)];
                (clip[0] < clip[2] && clip[1] < clip[3]).then_some(clip)
            });
            // A plain dropdown only needs the part that overlaps the video.
            let bounds = if has_art || dimmed { bounds } else { popup? };
            Some(PreviewOverlay {
                bounds,
                popup,
                dimmed,
            })
        })
    }

    pub fn render(&mut self, c: &mut Canvas) {
        if self.draft.is_none() {
            return self.render_workspace(c);
        }
        let b = c.bounds();
        c.style = self.appearance();
        // Keep dialog panels readable independently of the editor tint.
        c.style.darkness = 0;
        c.clear(DIALOG);
        let mut hits = std::mem::take(&mut self.hits);
        hits.clear();
        let mut v = View {
            c,
            popup: None,
            hits,
            hover: self.hover,
            focus: self.focus,
            pressed: self.pressed,
        };
        v.dialog(self, b);
        v.choice_list(self);
        self.hits = v.hits;
    }

    /// The main HWND stays visible while Settings owns input and its own hit map.
    pub fn render_workspace(&mut self, c: &mut Canvas) {
        let b = c.bounds();
        c.style = self.appearance();
        c.clear(BASE);
        let editing = self.draft.is_some();
        let mut hits = if editing {
            Vec::new()
        } else {
            std::mem::take(&mut self.hits)
        };
        hits.clear();
        let mut v = View {
            c,
            popup: None,
            hits,
            hover: self.hover.filter(|_| !editing),
            focus: self.focus.filter(|_| !editing),
            pressed: self.pressed.filter(|_| !editing),
        };

        let mut bar = MENU_HEIGHT;
        if let Some(live) = &self.live {
            v.capture_bar(self, live, b);
            bar += MENU_HEIGHT;
        }
        self.panel_row = self.doc.panels.row(b);
        v.stage(
            self,
            rect(
                self.panel_row.area.x + GUTTER,
                bar,
                self.panel_row.area.w - 2. * GUTTER,
                self.panel_row.top() - bar,
            ),
        );
        for panel in crate::panels::windows() {
            if let Some(r) = self.panel_row.slots[panel as usize] {
                v.workspace_panel(self, panel, r, false);
            }
        }
        for (divider, r) in self.panel_row.dividers() {
            let action = Action::Divider(divider);
            let active = v.over(action) || v.pressed == Some(action);
            let colour = if active { ACCENT } else { MUTED };
            let grip = if r.w > r.h {
                rect(r.cx() - 16., r.cy() - 1., 32., 2.)
            } else {
                rect(r.cx() - 1., r.cy() - 16., 2., 32.)
            };
            if active {
                v.c.fill(r.inset(2.), SELECTED);
            }
            v.c.round(grip, colour, 1.);
            v.hit(r, action);
        }
        if let Some(guide) = self.dock_hint {
            v.c.fill(guide, ACCENT);
            if guide.w > guide.h {
                v.c.dot(guide.x + 4., guide.cy(), 4., ACCENT);
                v.c.dot(guide.r() - 4., guide.cy(), 4., ACCENT);
            } else {
                v.c.dot(guide.cx(), guide.y + 4., 4., ACCENT);
                v.c.dot(guide.cx(), guide.b() - 4., 4., ACCENT);
            }
        }
        v.status(b, self);
        if editing {
            v.menu(self, b, None);
            self.popup = None;
            return;
        }
        if let Page::PreviewMenu(menu) = self.page {
            v.menu(self, b, None);
            v.hits.clear();
            v.hit(b, Action::Close);
            v.context_menu(self, menu, b);
        } else if self.page != Page::Studio {
            v.hits.clear();
            if self.dims_preview() {
                v.c.tint(b, 0x030407, 165);
            }
            if let Page::Menu(i) = self.page {
                v.menu(self, b, Some(i));
            } else if let Page::Audience(t) = self.page {
                v.audience_dialog(self, b, t);
            } else if let Page::Obs(t) = self.page {
                v.obs_dialog(self, b, t);
            } else if self.page == Page::Updates {
                v.updates(self, b);
            } else if self.page == Page::Performance {
                v.performance(self, b);
            } else {
                v.dialog(self, b);
            }
        }
        if self.page == Page::Studio {
            v.menu(self, b, None);
        }
        v.choice_list(self);
        self.popup = v.popup;
        self.hits = v.hits;
    }
}
impl View<'_> {
    fn field(&mut self, r: Rect, field: Field) {
        self.c.border(
            r,
            0x14161b,
            if self.focus == Some(Action::Field(field)) {
                ACCENT
            } else {
                0x3e424e
            },
        );
        let area = if field == Field::BrowserCss {
            r.inset(8.)
        } else {
            rect(r.x + 12., r.cy() - 11., r.w - 24., 22.)
        };
        self.hit(area, Action::Field(field));
    }
    fn dialog(&mut self, ui: &Editor, b: Rect) {
        use Page::*;
        let (title, height) = match ui.page {
            Output | Profile(_) if ui.multistream() => ("Settings", b.h.clamp(512., 648.)),
            Output
            | Audio
            | Replay
            | Profile(_)
            | Hardware
            | Keys
            | SceneKeys(_)
            | Page::View
            | Page::Appearance => ("Settings", 512.),
            Targets => (
                ui.source_list.label(),
                199. + 44. * ui.targets.len().clamp(4, TARGET_PAGE_SIZE) as f32,
            ),
            LiveAudio => ("Live audio", 498.),
            AddSource => (
                if ui.side == 1 {
                    "Add vertical source"
                } else if ui.doc.vertical {
                    "Add horizontal source"
                } else {
                    "Add source"
                },
                534.,
            ),
            HorizontalSources(_) => ("Use from Horizontal", 440.),
            SourceEffects(_) => ("Source effects", 414.),
            Browser => ("Browser", 526.),
            AddScene => ("New scene", 220.),
            Rename => ("Rename scene", 220.),
            SceneOptions => ("Scene options", 358.),
            RemoveScene => ("Delete scene?", 196.),
            RemoveLayer(_) => ("Remove source?", 196.),
            LayerOptions(i) => {
                let layer = &ui.doc.scene().layers[i];
                let refresh = layer
                    .video()
                    .is_some_and(|v| v.kind == SourceList::Browser && v.session.is_some());
                let retry =
                    layer.video().is_some() && matches!(ui.video_status[i], VideoStatus::Failed(_));
                let extra = usize::from(
                    (ui.live.is_none() && matches!(layer.source, Source::Audience(_))) || refresh,
                ) + usize::from(retry);
                (
                    if layer.linked() && ui.doc.vertical {
                        "Source options · Linked"
                    } else {
                        "Source options"
                    },
                    140. + 42. * (6 + extra + usize::from(layer.linked())) as f32,
                )
            }
            EditText(_) => ("Edit text", 220.),
            EditTransform => ("Edit Transform", 438.),
            AddText => ("Add text", 220.),
            Studio | Menu(_) | PreviewMenu(..) | Obs(_) | Performance | Updates | Audience(_) => {
                return
            }
        };
        let settings = ui.draft.as_ref();
        let rail = if settings.is_some() { 190. } else { 0. };
        let w = if ui.multistream() {
            b.w.clamp(756., 960.)
        } else if ui.page == Browser {
            600.
        } else if settings.is_some() || ui.page == LiveAudio {
            566. + rail
        } else {
            454.
        };
        let dialog = rect(b.cx() - w / 2., b.cy() - height / 2., w, height);
        let x = dialog.x + 24. + rail;
        let y = dialog.y + if rail > 0. { 54. } else { 76. };
        let width = w - 48. - rail;
        let right = x + width;
        let bottom = dialog.b() - 64.;
        let mid = |dy: f32, h: f32| rect(x, y + dy, width, h);
        let small = |dy: f32| rect(x, y + dy, width, 42.);
        // Keep the track under the pointer while revealing the undimmed
        // canvas for fine adjustments. Restore the full panel on release.
        if let Some(Drag::Blur { index, .. }) = ui.drag {
            self.blur_slider(ui, index, mid);
            return;
        }
        self.popup(dialog);
        if rail > 0. {
            self.c.fill(
                rect(dialog.x + 1., dialog.y + 1., rail - 1., dialog.h - 2.),
                RAIL,
            );
        }
        self.c.text(
            dialog.x + 24.,
            dialog.y + if rail > 0. { 24. } else { 35. },
            title,
            16.,
            true,
            WHITE,
        );
        self.small(
            right - 8.,
            dialog.y + if rail > 0. { 24. } else { 35. },
            Icon::Close,
            Action::Close,
            MUTED,
        );
        if ui.page == AddSource {
            self.c.right(
                right - 40.,
                dialog.y + 35.,
                crate::updates::BUILD_LABEL,
                13.,
                false,
                MUTED,
            );
        }
        self.c
            .fill(rect(dialog.x + 1., y - 10., w - 2., 1.), BORDER);
        if let Some(doc) = settings {
            let active = match ui.page {
                Profile(n) if n < crate::outputs::SLOTS => Output,
                SceneKeys(_) => Keys,
                p => p,
            };
            self.c.fill(
                rect(dialog.x + rail, dialog.y + 1., 1., dialog.h - 2.),
                BORDER,
            );
            for (i, (label, page, icon)) in SETTINGS.into_iter().enumerate() {
                if ui.live.is_some() && matches!(page, Updates | Obs(_)) {
                    continue;
                }
                let r = rect(
                    dialog.x + 10.,
                    y + i as f32 * 36. + if i >= 8 { 10. } else { 0. },
                    rail - 20.,
                    33.,
                );
                let a = Action::Open(page);
                let selected = page == active;
                if selected {
                    self.c.round_alpha(r, 0x5b5e66, 8., 148, false);
                    let progress = ui
                        .marker_started
                        .map_or(1., |start| (start.elapsed().as_secs_f32() / 0.12).min(1.));
                    let h = 16. - 12. * (1. - progress).powi(2);
                    self.c
                        .round(rect(r.x + 1., r.cy() - h / 2., 3., h), WHITE, 1.5);
                    self.c.text(x, dialog.y + 24., label, 16., true, WHITE);
                } else if self.over(a) {
                    self.c.round_alpha(r, WHITE, 8., 17, false);
                }
                let ink = if selected { WHITE } else { MUTED };
                self.c.icon(icon, r.x + 21., r.cy(), 17., ink);
                self.c.fit_text(
                    rect(r.x + 39., r.y, r.w - 41., r.h),
                    label,
                    14.,
                    selected,
                    ink,
                );
                if page == Updates && matches!(ui.updates, crate::updates::State::Ready(_)) {
                    self.c.right(r.r() - 10., r.cy(), "Ready", 12., true, MINT);
                }
                self.hit(r, a);
            }
            self.c
                .fill(rect(dialog.x + 20., y + 291., rail - 40., 1.), BORDER);
            if let Some(slot) = ui.slot() {
                if !self.output_profile(ui, doc, slot, rect(x, y, width, bottom - y)) {
                    return;
                }
            } else if let Profile(slot) = ui.page {
                use crate::codec::Codec;
                let out = &doc.outputs;
                let codec = out.local_codec();
                let p = out.get(slot);
                self.c
                    .text(x, y + 18., "Recording & replay", 16., true, WHITE);
                self.c.right(
                    right,
                    y + 18.,
                    &format!("{}  ·  {}", codec.label(), p.label()),
                    13.,
                    false,
                    ACCENT,
                );
                let followed = out.followed();
                {
                    use crate::outputs::RecordingSet::*;
                    self.c.text(x, y + 64., "Main file", 13., true, WHITE);
                    let mut labels = vec!["Custom".to_owned()];
                    let mut values = vec![None];
                    for (i, d) in out.active() {
                        let name = match d.site {
                            3 => "RTMP",
                            TIKTOK => "TikTok",
                            _ => SITES[d.site],
                        };
                        labels.push(format!("{} · {name}", i + 1));
                        values.push(Some(i));
                    }
                    let choices: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                    self.segments(
                        rect(x + 95., y + 44., width - 95., 40.),
                        &choices,
                        values.iter().position(|v| *v == followed).unwrap_or(0),
                        |i| Action::Follow(values[i]),
                    );
                    self.c.text(x, y + 110., "Save", 13., true, WHITE);
                    self.segments(
                        rect(x + 95., y + 90., width - 95., 40.),
                        &["Main only", "Wide + vertical", "Each format"],
                        out.files as usize,
                        |i| Action::RecordingSet([Single, BothCanvases, EachFormat][i]),
                    );
                    let files = out.recording_formats();
                    let limited = doc.tier == 0 && files.len() > 1;
                    let info = if limited {
                        "Multiple formats need Normal or Strong mode. See PC check.".to_owned()
                    } else {
                        let shared = followed.or_else(|| {
                            out.active()
                                .find(|(_, d)| {
                                    d.video_codec() == codec
                                        && p.quality(doc.tier) == d.profile.quality(doc.tier)
                                })
                                .map(|(i, _)| i)
                        });
                        let description = if let Some(i) = shared {
                            format!("Main file shares an encoder with Output {}", i + 1)
                        } else if out.active().next().is_some() {
                            "Main file uses a separate encoder when live".to_owned()
                        } else {
                            "Replay uses the main file settings".to_owned()
                        };
                        format!(
                            "{description}  ·  {} MP4{}  ·  ~{} MB/min",
                            files.len(),
                            if files.len() == 1 { "" } else { "s" },
                            out.recording_mb_per_minute(doc.tier)
                        )
                    };
                    self.c.fit_text(
                        mid(135., 30.),
                        &info,
                        13.,
                        false,
                        if limited { RED } else { MUTED },
                    );
                    if followed.is_some() {
                        for (i, (profile, file_codec)) in files.iter().enumerate() {
                            let dy = 190. + 32. * i as f32;
                            let name = if i == 0 {
                                "Main & replay".into()
                            } else {
                                format!("File {}", i + 1)
                            };
                            self.c.text(x, y + dy, &name, 14., true, WHITE);
                            self.c.right(
                                right,
                                y + dy,
                                &format!("{}  ·  {}", file_codec.label(), profile.label()),
                                13.,
                                false,
                                ACCENT,
                            );
                        }
                        self.c.fit_text(
                            mid(327., 24.),
                            "Choose Custom to change the codec or quality for recording and replay.",
                            13.,
                            false,
                            MUTED,
                        );
                        self.c.fit_text(
                            mid(352., 24.),
                            "Start and stop recording separately in Controls.",
                            13.,
                            false,
                            MUTED,
                        );
                    }
                }
                if followed.is_none() {
                    let col = (width - 16.) / 2.;
                    let second = right - col;
                    self.c.text(x, y + 178., "Canvas", 13., true, MUTED);
                    self.segments(
                        rect(x, y + 190., col, 36.),
                        &["Wide 16:9", "Vertical 9:16"],
                        p.vertical as usize,
                        |i| Action::Orientation(i == 1),
                    );
                    self.c
                        .text(second, y + 178., "Video codec", 13., true, MUTED);
                    let codecs = [Codec::H264, Codec::Hevc, Codec::Av1];
                    self.segments(
                        rect(second, y + 190., col, 36.),
                        &codecs.map(Codec::label),
                        codecs.iter().position(|v| *v == codec).unwrap_or(0),
                        |i| Action::Codec(codecs[i]),
                    );
                    self.c.text(x, y + 242., "Resolution", 13., true, MUTED);
                    self.resolutions(rect(x, y + 254., col, 36.), p.lines, false);
                    self.c
                        .text(second, y + 242., "Frame rate", 13., true, MUTED);
                    self.segments(
                        rect(second, y + 254., col, 36.),
                        &["30 fps", "60 fps"],
                        (p.fps == 60) as usize,
                        |i| Action::Fps(30 + 30 * i as u32),
                    );
                    self.c.text(x, y + 325., "Bitrate", 13., true, MUTED);
                    for (offset, change) in [(0., -1000), (54., -250), (292., 250), (346., 1000)] {
                        self.button(
                            rect(x + 122. + offset, y + 307., 50., 36.),
                            None,
                            &format!("{change:+}"),
                            Action::Bitrate(change),
                            false,
                        );
                    }
                    self.c.centre(
                        rect(x + 230., y + 307., 181., 36.),
                        &format!("{} kbps", p.kbps),
                        14.,
                        true,
                        ACCENT,
                    );
                    let suggested =
                        (p.lines == 1440).then(|| crate::outputs::recommended_1440_kbps(0, codec));
                    if let Some(rate) = suggested.filter(|&rate| rate != p.kbps) {
                        self.c
                            .text(x, y + 364., "Suggested for 1440p", 13., false, MUTED);
                        self.button(
                            rect(right - 296., y + 348., 144., 32.),
                            None,
                            &format!("Use {} Mbps", rate / 1000),
                            Action::SuggestedBitrate,
                            false,
                        );
                    } else {
                        self.c.text(
                            x,
                            y + 364.,
                            if suggested.is_some() {
                                "Using the suggested bitrate for 1440p"
                            } else if p.automatic {
                                "Using device defaults"
                            } else {
                                "Custom quality"
                            },
                            13.,
                            false,
                            MUTED,
                        );
                    }
                    self.button(
                        rect(right - 144., y + 348., 144., 32.),
                        None,
                        "Use defaults",
                        Action::Automatic,
                        false,
                    );
                }
            } else {
                if !matches!(
                    ui.page,
                    Page::View | Page::Appearance | Audio | Output | Hardware
                ) {
                    let sub = match ui.page {
                        Replay => "Save recent video or recover an interrupted recording.",
                        _ => "Set global shortcuts for capture and scene changes.",
                    };
                    self.c.text(x, y + 21., sub, 14., false, MUTED);
                }
                match ui.page {
                    Page::Appearance => self.appearance(doc.appearance, x, y, width),
                    Page::View => {
                        self.c.text(x, y + 21., "Canvas layout", 14., true, WHITE);
                        self.segments(
                            rect(x + 152., y, width - 152., 40.),
                            &["Wide 16:9", "Wide + 9:16"],
                            doc.vertical as usize,
                            |i| Action::Layout(i == 1),
                        );
                        self.c.text(
                            x,
                            y + 72.,
                            "Right-click the preview to disable or enable it.",
                            13.,
                            false,
                            MUTED,
                        );
                        self.c.text(x, y + 129., "Resolution", 14., true, WHITE);
                        self.segments(
                            rect(x + 152., y + 110., width - 152., 38.),
                            &["Source", "1080p", "720p", "540p"],
                            [0, 1080, 720, 540]
                                .iter()
                                .position(|v| *v == doc.preview_lines)
                                .unwrap_or(0),
                            |i| Action::PreviewSize([0, 1080, 720, 540][i]),
                        );
                        self.c
                            .text(x, y + 179., "Preview and mixer", 14., true, WHITE);
                        self.c.right(
                            right,
                            y + 179.,
                            &format!("{} fps", crate::pacing::EDITOR_FPS),
                            14.,
                            true,
                            ACCENT,
                        );
                        self.c.text(
                            x,
                            y + 218.,
                            "Set recording and streaming frame rates separately.",
                            13.,
                            false,
                            MUTED,
                        );
                        self.c.fill(mid(246., 1.), BORDER);
                        self.switch(
                            small(256.),
                            "Show cursor in preview and capture",
                            doc.cursor,
                            Action::ToggleCursor,
                            true,
                        );
                        self.switch(
                            small(304.),
                            "Hide studio on primary display",
                            doc.hide_on_primary,
                            Action::HideOnPrimary,
                            true,
                        );
                        self.c.text(
                            x,
                            y + 365.,
                            "Ask Windows to exclude this window from screenshots and recordings.",
                            13.,
                            false,
                            MUTED,
                        );
                    }
                    Output => self.multistream(ui, doc, rect(x, y, width, bottom - y)),
                    Keys | SceneKeys(_) => {
                        use crate::keys::*;
                        let row = |v: &mut Self, i: usize, r: Rect, name: &str| {
                            let b = doc.bindings().nth(i).flatten();
                            let a = Action::Listen(i);
                            let capture = ui.listening == Some(i);
                            let label = if capture {
                                "Press keys…".into()
                            } else {
                                b.map_or_else(|| "Set shortcut".into(), Binding::label)
                            };
                            let pad = rect(r.r() - 243., r.y + 2., 208., r.h - 4.);
                            v.c.fit_text(
                                rect(r.x + 5., r.y, r.w - 260., r.h),
                                name,
                                14.,
                                false,
                                WHITE,
                            );
                            v.c.fill(
                                pad,
                                if capture {
                                    SELECTED
                                } else if v.over(a) {
                                    LIGHT
                                } else {
                                    CARD
                                },
                            );
                            v.c.centre(
                                pad,
                                &label,
                                13.,
                                true,
                                if capture || b.is_none() {
                                    ACCENT
                                } else {
                                    WHITE
                                },
                            );
                            v.hit(pad, a);
                            if b.is_some() || capture {
                                v.small(r.r() - 14., r.cy(), Icon::Close, Action::Clear(i), MUTED);
                            }
                        };
                        if let SceneKeys(index) = ui.page {
                            let scene = &doc.scenes[index];
                            self.button(
                                rect(x, y + 58., 103., 34.),
                                Some(Icon::Back),
                                "All keys",
                                Action::Open(Keys),
                                false,
                            );
                            let area = rect(x + 118., y + 58., width - 118., 34.);
                            if doc.scenes.len() > 1 {
                                self.choice_field(ui, area, Dropdown::Scene);
                            } else {
                                self.c.fit_text(area, &scene.name, 15., true, WHITE);
                            }
                            row(self, SCENES + index, mid(108., 42.), "Switch to this scene");
                            self.c.text(x, y + 178., "Scene icon", 14., true, WHITE);
                            let w = (width + 6.) / 4.;
                            for (i, (icon, label)) in ICONS.iter().enumerate() {
                                let r = rect(
                                    x + w * (i % 4) as f32,
                                    y + 198. + 68. * (i / 4) as f32,
                                    w - 6.,
                                    62.,
                                );
                                let a = Action::SceneIcon(i);
                                let ink = if scene.icon == i { ACCENT } else { MUTED };
                                self.c.fill(
                                    r,
                                    if scene.icon == i {
                                        SELECTED
                                    } else if self.over(a) {
                                        LIGHT
                                    } else {
                                        CARD
                                    },
                                );
                                self.c.icon(*icon, r.cx(), r.y + 20., 21., ink);
                                self.c.centre(
                                    rect(r.x, r.y + 34., r.w, 22.),
                                    label,
                                    12.5,
                                    true,
                                    ink,
                                );
                                self.hit(r, a);
                            }
                            if ui.message.is_empty() {
                                self.c.text(
                                    x,
                                    y + 356.,
                                    "Select a scene to give it a shortcut and an icon.",
                                    13.,
                                    false,
                                    MUTED,
                                );
                            }
                        } else {
                            self.switch(
                                rect(x, y + 57., 248., 38.),
                                "Global shortcuts",
                                doc.shortcuts.enabled,
                                Action::EnableKeys,
                                true,
                            );
                            self.button(
                                rect(right - 229., y + 57., 229., 38.),
                                Some(Icon::Layers),
                                "Scene keys & icons",
                                Action::Open(SceneKeys(doc.active)),
                                false,
                            );
                            for (i, label) in ACTIONS.iter().enumerate() {
                                row(self, i, mid(105. + i as f32 * 36., 36.), label);
                            }
                            if ui.message.is_empty() {
                                self.c.text(
                                    x,
                                    y + 372.,
                                    "Click a shortcut, then press the keys. Use × to clear.",
                                    13.,
                                    false,
                                    MUTED,
                                );
                            }
                        }
                    }
                    Hardware => {
                        self.c.text(x, y + 20., "Device tier", 14., true, WHITE);
                        self.segments(
                            rect(x + 122., y, width - 122., 40.),
                            &TIERS,
                            doc.tier,
                            Action::Tier,
                        );
                        if ui.live.is_some() {
                            self.c.centre(
                                mid(143., 32.),
                                "Run the PC check after capture ends.",
                                14.,
                                false,
                                MUTED,
                            );
                        } else if ui.checking {
                            self.c.centre(
                                mid(105., 42.),
                                "Checking your graphics card and video encoder…",
                                16.,
                                true,
                                ACCENT,
                            );
                            self.c.centre(
                                mid(154., 36.),
                                "Your screen stays private. No stream will start.",
                                13.,
                                false,
                                MUTED,
                            );
                        } else if let Some(report) = &ui.report {
                            let hw = &report.hardware;
                            self.c.fit_text(mid(56.,25.),&format!("{} CPU cores    ·    {:.1} GB RAM    ·    {:.1} GB video memory",hw.cores,hw.ram_mb as f32/1024.,hw.vram_mb as f32/1024.),14.,true,WHITE);
                            self.c.fit_text(mid(85., 22.), &hw.gpu, 13., false, MUTED);
                            self.c
                                .fit_text(mid(109., 22.), &hw.encoder, 13., false, MUTED);
                            if !report.reason.is_empty() {
                                self.c
                                    .fit_text(mid(178., 36.), &report.reason, 14., false, RED);
                            }
                            if let Some(plan) = &report.suggestion {
                                self.c.text(
                                    x,
                                    y + 156.,
                                    &format!("Suggested · {}", TIERS[plan.tier]),
                                    15.,
                                    true,
                                    ACCENT,
                                );
                                self.c.right(
                                    right,
                                    y + 156.,
                                    if report.current_passed {
                                        "Current settings also passed"
                                    } else {
                                        "Current settings need changes"
                                    },
                                    12.5,
                                    false,
                                    if report.current_passed { MINT } else { MUTED },
                                );
                                let mut dy = 180.;
                                for (i, d) in plan.outputs.active() {
                                    self.c.text(
                                        x,
                                        y + dy,
                                        &format!(
                                            "{} · {} · {}",
                                            i + 1,
                                            SITES[d.site],
                                            d.codec.label()
                                        ),
                                        13.,
                                        true,
                                        WHITE,
                                    );
                                    self.c.right(
                                        right,
                                        y + dy,
                                        &d.profile.label(),
                                        13.,
                                        false,
                                        WHITE,
                                    );
                                    dy += 24.;
                                }
                                if doc.full || doc.replay != 0 {
                                    self.c.text(
                                        x,
                                        y + dy,
                                        if doc.full && plan.outputs.recordings().len() > 1 {
                                            "Main file & replay"
                                        } else {
                                            "Recording & replay"
                                        },
                                        13.,
                                        true,
                                        WHITE,
                                    );
                                    self.c.right(
                                        right,
                                        y + dy,
                                        &plan.outputs.local().label(),
                                        13.,
                                        false,
                                        WHITE,
                                    );
                                }
                                self.c.text(
                                    x,
                                    y + 285.,
                                    &format!(
                                        "{} hardware {} · {:.2} Mbps upload before overhead",
                                        plan.sessions,
                                        if plan.sessions == 1 {
                                            "encoder"
                                        } else {
                                            "encoders"
                                        },
                                        plan.upload_kbps as f32 / 1000.
                                    ),
                                    13.,
                                    false,
                                    MUTED,
                                );
                                self.c.text(x,y+311.,"Tests GPU and encoder setup. Upload speed and game FPS can vary.",13.,false,MUTED);
                                self.button(
                                    rect(right - 238., y + 337., 238., 40.),
                                    Some(Icon::Check),
                                    "Use suggested settings",
                                    Action::Recommend,
                                    true,
                                );
                            }
                            self.button(
                                rect(x, y + 337., 156., 40.),
                                None,
                                "Run again",
                                Action::CheckPc,
                                false,
                            );
                        } else {
                            self.c.centre(
                                mid(91., 42.),
                                "Find settings for this PC",
                                18.,
                                true,
                                WHITE,
                            );
                            self.c.centre(
                                mid(143., 32.),
                                "Check CPU cores, memory and graphics, then try your outputs",
                                14.,
                                false,
                                MUTED,
                            );
                            self.c.centre(
                                mid(170., 32.),
                                "together. Nothing is recorded, uploaded or changed.",
                                14.,
                                false,
                                MUTED,
                            );
                            self.button(
                                rect(x + (width - 190.) / 2., y + 239., 190., 44.),
                                Some(Icon::Chart),
                                "Check my PC",
                                Action::CheckPc,
                                true,
                            );
                        }
                    }
                    Audio => self.audio_properties(ui, doc, x, y, width),
                    Replay => {
                        let fix = rect(x, bottom, 213., 42.);
                        if let Some(percent) = ui.repairing {
                            self.button(
                                fix,
                                None,
                                &format!("Cancel repair · {percent}%"),
                                Action::Repair,
                                false,
                            );
                        } else if ui.live.is_none() {
                            self.button(
                                fix,
                                Some(Icon::Clock),
                                "Fix MP4 timeline",
                                Action::Repair,
                                false,
                            );
                        }
                        self.c.text(x, y + 78., "Replay length", 14., true, WHITE);
                        for (i, label) in TIMES.iter().enumerate().take(LIMIT[doc.tier] + 1) {
                            let slot = rect(
                                x + (i % 4) as f32 * (width + 8.) / 4.,
                                y + 98. + (i / 4) as f32 * 49.,
                                (width - 24.) / 4.,
                                41.,
                            );
                            self.button(slot, None, label, Action::Replay(i), i == doc.replay);
                        }
                        self.c.text(
                            x,
                            y + 212.,
                            &format!(
                                "{} supports up to {} of replay on disk.",
                                TIERS[doc.tier], TIMES[LIMIT[doc.tier]]
                            ),
                            13.,
                            false,
                            MUTED,
                        );
                        self.c.fill(mid(241., 1.), BORDER);
                        self.c.text(
                            x,
                            y + 277.,
                            "Replays use the main file quality in Recording.",
                            13.,
                            false,
                            MUTED,
                        );
                        self.c.text(
                            x,
                            y + 305.,
                            "Use Start replay to save clips without a full recording.",
                            13.,
                            false,
                            MUTED,
                        );
                    }
                    _ => {}
                }
            }
            if ui.audio_list.is_some() {
                return;
            }
            if ui.multistream() {
                self.c.fill(rect(x, bottom - 5., width, 1.), BORDER);
            }
            if let Some(live) = &ui.live {
                let info = match ui.page {
                    Profile(_) | Output => "Formats and destinations apply next start.",
                    Hardware => "PC mode applies next capture.",
                    Replay if live.mode == Mode::Buffer => "Use Stop replay to end this buffer.",
                    Audio if ui.audio_tab == 3 => "VOD on or off applies next stream.",
                    _ => "",
                };
                self.c
                    .fit_text(rect(x, bottom, width - 266., 42.), info, 12., false, MUTED);
            }
            self.button(
                rect(right - 146., bottom, 146., 42.),
                None,
                "Save settings",
                Action::Apply,
                true,
            );
            self.button(
                rect(right - 257., bottom, 100., 42.),
                None,
                "Cancel",
                Action::Close,
                false,
            );
        } else {
            let option =
                |v: &mut Self, i: f32, icon: Icon, name: &str, a: Action, enabled: bool| {
                    let r = if matches!(ui.page, LayerOptions(_)) {
                        mid(i * 42., 40.)
                    } else {
                        mid(4. + i * 54., 50.)
                    };
                    if enabled {
                        if v.over(a) {
                            v.c.round(r, LIGHT, 8.);
                        }
                        v.hit(r, a);
                    }
                    let ink = if !enabled {
                        DIM
                    } else if icon == Icon::Trash {
                        RED
                    } else {
                        WHITE
                    };
                    v.c.icon(
                        icon,
                        x + 19.,
                        r.cy(),
                        19.,
                        if ink == WHITE { ACCENT } else { ink },
                    );
                    v.c.text(x + 44., r.cy(), name, 14., false, ink);
                };
            match ui.page {
                Browser => {
                    let b = &ui.browser;
                    if ui.finding_sources {
                        self.c
                            .centre(mid(145., 42.), "Opening browser source…", 14., true, MUTED);
                        self.button(
                            rect(right - 100., bottom - 20., 100., 40.),
                            None,
                            "Cancel",
                            Action::Close,
                            false,
                        );
                    } else {
                        let command = Action::Browser;
                        self.c.text(
                            x,
                            y + 15.,
                            if b.local { "Local HTML file" } else { "URL" },
                            14.,
                            true,
                            WHITE,
                        );
                        self.switch(
                            rect(right - 132., y, 132., 30.),
                            "Local file",
                            b.local,
                            command(BrowserAction::Local),
                            true,
                        );
                        self.field(rect(x, y + 33., width - 122., 40.), Field::Name);
                        self.button(
                            rect(right - 112., y + 33., 112., 40.),
                            Some(Icon::Folder),
                            "Browse",
                            command(BrowserAction::Browse),
                            false,
                        );
                        self.c.text(
                            x,
                            y + 89.,
                            if b.local {
                                "Choose an HTML file or paste its full path."
                            } else {
                                "Paste an http://, https:// or file:/// address."
                            },
                            13.,
                            false,
                            MUTED,
                        );
                        let col = (width - 24.) / 3.;
                        for (i, label, field) in [
                            (0., "Width", Field::BrowserWidth),
                            (1., "Height", Field::BrowserHeight),
                            (2., "FPS (blank for auto)", Field::BrowserFps),
                        ] {
                            let left = x + i * (col + 12.);
                            self.c.text(left, y + 119., label, 13., true, WHITE);
                            self.field(rect(left, y + 135., col, 38.), field);
                        }
                        self.c.text(x, y + 195., "Custom CSS", 13., true, WHITE);
                        self.field(mid(211., 72.), Field::BrowserCss);
                        self.switch(
                            rect(x, y + 289., width / 2., 32.),
                            "Pause when hidden",
                            b.pause_hidden,
                            command(BrowserAction::PauseHidden),
                            true,
                        );
                        self.switch(
                            rect(x + width / 2., y + 289., width / 2., 32.),
                            "Refresh when shown",
                            b.refresh_visible,
                            command(BrowserAction::RefreshVisible),
                            true,
                        );
                        self.switch(
                            rect(x, y + 323., width / 2., 32.),
                            "Mute page audio",
                            b.mute,
                            command(BrowserAction::Mute),
                            true,
                        );
                        self.switch(
                            rect(x + width / 2., y + 323., width / 2., 32.),
                            "Reopen on startup",
                            b.remember,
                            command(BrowserAction::Remember),
                            true,
                        );
                        self.button(
                            rect(right - 246., bottom - 21., 100., 40.),
                            None,
                            "Cancel",
                            Action::Close,
                            false,
                        );
                        self.button(
                            rect(right - 136., bottom - 21., 136., 40.),
                            None,
                            if ui.editing_video.is_some() {
                                "Apply"
                            } else {
                                "Add browser"
                            },
                            Action::Apply,
                            true,
                        );
                    }
                }
                Targets => {
                    let page = ui.target_page();
                    if ui.finding_sources {
                        self.c.centre(
                            mid(95., 42.),
                            if ui.source_list.video_device() {
                                "Looking for video devices…"
                            } else {
                                "Checking available windows…"
                            },
                            14.,
                            true,
                            MUTED,
                        );
                    } else if ui.targets.is_empty() {
                        self.c.centre(
                            mid(95., 42.),
                            match ui.source_list {
                                SourceList::Devices => {
                                    "Connect a video capture device, then refresh."
                                }
                                SourceList::Webcams => "Connect a webcam, then refresh.",
                                _ => "No matching sources found.",
                            },
                            14.,
                            true,
                            WHITE,
                        );
                        self.button(
                            mid(155., 40.),
                            None,
                            "Refresh",
                            Action::Browse(ui.source_list),
                            false,
                        );
                    }
                    if !page.is_empty() {
                        if !ui.message.is_empty() {
                            self.c.fit_text(
                                rect(x, y, width - 108., 26.),
                                &ui.message,
                                13.,
                                false,
                                RED,
                            );
                        } else {
                            self.c.text(
                                x,
                                y + 13.,
                                &format!("{}–{} of {}", page.start + 1, page.end, ui.targets.len()),
                                14.,
                                false,
                                MUTED,
                            );
                        }
                        self.button(
                            rect(right - 100., y - 4., 100., 34.),
                            None,
                            "Refresh",
                            Action::Browse(ui.source_list),
                            false,
                        );
                    }
                    for (n, id) in page.enumerate() {
                        let name = &ui.targets[id];
                        let row = mid(38. + n as f32 * 44., 41.);
                        if self.over(Action::Target(id)) {
                            self.c.round(row, LIGHT, 8.);
                        }
                        self.c
                            .icon(ui.source_list.icon(), x + 16., row.cy(), 18., ACCENT);
                        self.c.fit_text(
                            rect(x + 38., row.y, width - 46., row.h),
                            name,
                            14.,
                            false,
                            if Some(id) == ui.current_target {
                                ACCENT
                            } else {
                                WHITE
                            },
                        );
                        self.hit(row, Action::Target(id));
                    }
                    if ui.target_offset > 0 {
                        self.button(
                            rect(x, bottom, 104., 37.),
                            None,
                            "Previous",
                            Action::MoreTargets(false),
                            false,
                        );
                    }
                    if ui.target_page().end < ui.targets.len() {
                        self.button(
                            rect(right - 104., bottom, 104., 37.),
                            None,
                            "Next",
                            Action::MoreTargets(true),
                            false,
                        );
                    }
                }
                LiveAudio => self.audio_properties(ui, &ui.doc, x, y, width),
                HorizontalSources(offset) => self.horizontal_sources(ui, mid, offset),
                SourceEffects(i) => self.source_effects(ui, mid, i),
                AddSource => {
                    if ui.side == 1 {
                        self.button(
                            mid(-4., 38.),
                            Some(Icon::Layers),
                            "Use from Horizontal",
                            Action::Open(HorizontalSources(0)),
                            true,
                        );
                    }
                    let room = ui.doc.scene().overlay_room();
                    let video_room = ui.doc.scene().videos().count() < MAX_VIDEOS;
                    let inputs = [
                        (SourceList::Displays, "Add a monitor to this scene"),
                        (SourceList::Windows, "Choose a game or another open app"),
                        (SourceList::Devices, "Choose a capture card or video input"),
                        (
                            SourceList::Webcams,
                            "Choose a built-in, USB or virtual camera",
                        ),
                        (SourceList::Browser, "Show a web page or local HTML overlay"),
                    ]
                    .into_iter()
                    .map(|(list, desc)| (list.icon(), list.label(), desc, Action::Browse(list)));
                    for (i, (icon, label, desc, a)) in inputs
                        .chain([
                            (
                                Icon::Photo,
                                "Picture",
                                "Choose a PNG logo or frame",
                                Action::Picture,
                            ),
                            (
                                Icon::Text,
                                "Text",
                                "A caption or channel name",
                                Action::Open(AddText),
                            ),
                            (
                                Icon::Chat,
                                Feed::Chat.label(),
                                "Show Twitch and YouTube messages",
                                Action::AddFeed(Feed::Chat),
                            ),
                            (
                                Icon::Heart,
                                Feed::Alerts.label(),
                                "Show follows, subscriptions and tips",
                                Action::AddFeed(Feed::Alerts),
                            ),
                        ])
                        .enumerate()
                    {
                        let row = if ui.side == 1 {
                            mid(39. + i as f32 * 43., 42.)
                        } else {
                            mid(i as f32 * 47., 46.)
                        };
                        let added = matches!(a, Action::AddFeed(feed) if ui.doc.scene().has_feed_on(feed, ui.side));
                        let room = !added
                            && if matches!(a, Action::Browse(_)) {
                                video_room
                            } else {
                                room
                            };
                        if room {
                            self.hit(row, a);
                            if self.over(a) {
                                self.c.round(row, LIGHT, 8.);
                            }
                        }
                        self.c.icon(
                            icon,
                            x + 20.,
                            row.cy(),
                            22.,
                            if room { ACCENT } else { DIM },
                        );
                        self.c.text(
                            x + 48.,
                            row.cy() - 9.,
                            label,
                            15.,
                            true,
                            if room { WHITE } else { DIM },
                        );
                        self.c
                            .text(x + 48., row.cy() + 10., desc, 13., false, MUTED);
                        self.c.icon(
                            if added { Icon::Check } else { Icon::Plus },
                            right - 13.,
                            row.cy(),
                            18.,
                            if added { ACCENT } else { MUTED },
                        );
                    }
                    if !room || !video_room {
                        self.c.text(
                            x,
                            bottom + 45.,
                            if video_room {
                                "Overlay limit reached."
                            } else {
                                "Video input limit reached."
                            },
                            13.,
                            false,
                            MUTED,
                        );
                    }
                }
                EditTransform => self.transform_fields(x, y, width, bottom),
                SceneOptions => {
                    option(self, 0., Icon::Edit, "Rename", Action::Open(Rename), true);
                    option(
                        self,
                        1.,
                        Icon::Copy,
                        "Duplicate scene",
                        Action::Duplicate,
                        ui.doc.scenes.len() < MAX_SCENES,
                    );
                    option(
                        self,
                        2.,
                        Icon::Gamepad,
                        "Shortcut & icon",
                        Action::Open(SceneKeys(ui.doc.active)),
                        true,
                    );
                    option(
                        self,
                        3.,
                        Icon::Trash,
                        "Delete scene",
                        Action::Open(RemoveScene),
                        ui.doc.scenes.len() > 1,
                    );
                }
                LayerOptions(i) => {
                    let scene = ui.doc.scene();
                    let layer = &scene.layers[i];
                    let row = layer.row(ui.side);
                    use crate::audience::Tab;
                    let refresh = layer
                        .video()
                        .is_some_and(|v| v.kind == SourceList::Browser && v.session.is_some());
                    if layer.video().is_some() {
                        if let VideoStatus::Failed(code) = ui.video_status[i] {
                            option(
                                self,
                                6. + f32::from(refresh) + f32::from(layer.linked()),
                                Icon::Display,
                                &format!("Retry preview  ·  0x{code:08X}"),
                                Action::RetryPreview,
                                true,
                            );
                        }
                    }
                    let (icon, label, action) = match &layer.source {
                        Source::Video(v) => {
                            (v.kind.icon(), "Change source", Action::ChangeSource(i))
                        }
                        Source::Audience(Feed::Chat) => (
                            Icon::Chat,
                            "Chat designer",
                            Action::Open(Audience(Tab::ChatDesign)),
                        ),
                        Source::Audience(Feed::Alerts) => (
                            Icon::Heart,
                            "Alert designer",
                            Action::Open(Audience(Tab::Overlay)),
                        ),
                        Source::Text(_) => (Icon::Edit, "Edit text", Action::Open(EditText(i))),
                        Source::Picture(_) => {
                            (Icon::Photo, "Picture", Action::Open(LayerOptions(i)))
                        }
                    };
                    option(
                        self,
                        0.,
                        icon,
                        label,
                        action,
                        !matches!(layer.source, Source::Picture(_)) && !row.locked,
                    );
                    let extra = if refresh {
                        option(
                            self,
                            1.,
                            Icon::Replay,
                            "Refresh browser",
                            Action::RefreshBrowser(i),
                            true,
                        );
                        1.
                    } else if ui.live.is_none() && matches!(layer.source, Source::Audience(_)) {
                        let running = ui.simulation.is_some();
                        option(
                            self,
                            1.,
                            if running { Icon::Stop } else { Icon::Layers },
                            if running {
                                "Stop simulation"
                            } else {
                                "Simulate overlays"
                            },
                            if running {
                                Action::StopSimulation
                            } else {
                                Action::Simulate
                            },
                            row.visible,
                        );
                        1.
                    } else {
                        0.
                    };
                    option(
                        self,
                        1. + extra,
                        Icon::Copy,
                        "Duplicate",
                        Action::DuplicateSource(i),
                        ui.can_duplicate(i),
                    );
                    option(
                        self,
                        2. + extra,
                        Icon::Sliders,
                        "Effects",
                        Action::Open(SourceEffects(i)),
                        !row.locked,
                    );
                    if layer.linked() {
                        option(
                            self,
                            3. + extra,
                            Icon::Layers,
                            "Make independent",
                            Action::MakeIndependent(i),
                            ui.can_duplicate(i),
                        );
                    }
                    let extra = extra + 2. + f32::from(layer.linked());
                    option(
                        self,
                        1. + extra,
                        Icon::Up,
                        "Move forward",
                        Action::Move(i, true),
                        scene.neighbour(i, true, ui.side).is_some() && !row.locked,
                    );
                    option(
                        self,
                        2. + extra,
                        Icon::Down,
                        "Move backward",
                        Action::Move(i, false),
                        scene.neighbour(i, false, ui.side).is_some() && !row.locked,
                    );
                    option(
                        self,
                        3. + extra,
                        Icon::Trash,
                        "Remove source",
                        Action::Open(RemoveLayer(i)),
                        !row.locked,
                    );
                }
                RemoveScene | RemoveLayer(_) => {
                    self.c.text(
                        x,
                        y + 16.,
                        if matches!(ui.page, RemoveLayer(i) if ui.doc.scene().layers[i].linked()) {
                            "The linked source stays on the other canvas."
                        } else {
                            "This removes the layout item. Your files stay on disk."
                        },
                        14.,
                        false,
                        MUTED,
                    );
                    self.button(
                        rect(right - 109., bottom, 109., 42.),
                        None,
                        "Remove",
                        Action::Delete,
                        true,
                    );
                    self.button(
                        rect(right - 220., bottom, 100., 42.),
                        None,
                        "Cancel",
                        Action::Close,
                        false,
                    );
                }
                _ => {
                    self.field(mid(4., 42.), Field::Name);
                    let room = ui.page != AddScene || ui.doc.scenes.len() < MAX_SCENES;
                    if room {
                        self.button(
                            rect(right - 105., bottom, 105., 42.),
                            None,
                            "Done",
                            Action::Apply,
                            true,
                        );
                    } else {
                        self.c
                            .text(x, y + 65., "Up to 48 scenes per studio.", 13., false, MUTED);
                    }
                }
            }
        }
        if !ui.message.is_empty() && ui.page != Page::Targets {
            self.c.fit_text(
                rect(
                    x,
                    if ui.multistream() {
                        bottom + 11.
                    } else if ui.draft.is_some() || ui.page == EditTransform {
                        bottom - 19.
                    } else {
                        dialog.b() - 34.
                    },
                    if ui.multistream() {
                        width - 268.
                    } else {
                        width
                    },
                    20.,
                ),
                &ui.message,
                12.5,
                false,
                if ui.error { RED } else { MINT },
            );
        }
    }
}
