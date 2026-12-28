use crate::transform::{Handle, SourceId};
mod audience;
mod obs;
mod performance;
mod updater;
use crate::{draw::*, editor::*, live::Mode, studio::*};

const GUTTER: f32 = 4.;
const MENU_HEIGHT: f32 = 26.;
const LIST_TOP: f32 = 33.;
const LIST_ROW: f32 = 28.;
mod appearance;
mod audio;
mod menu;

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
        let stop = matches!(action, Action::Stop | Action::Delete);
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
    fn dock(&mut self, r: Rect, label: &str) {
        self.c.border(r, CARD, BORDER);
        self.c.round_alpha(
            rect(r.x + 1., r.y + 1., r.w - 2., 28.),
            RAIL,
            0.,
            self.c.opacity(RAIL),
            true,
        );
        self.c.text(r.x + 9., r.y + 15., label, 13., true, WHITE);
        self.c.fill(rect(r.x + 1., r.y + 29., r.w - 2., 1.), BORDER);
    }
    fn panel(&mut self, r: Rect, label: &str, action: Action, icon: Icon) {
        self.dock(r, label);
        self.small(
            r.r() - 17.,
            r.y + 15.,
            icon,
            action,
            if icon == Icon::Plus { ACCENT } else { MUTED },
        );
    }
    fn stage(&mut self, ui: &mut Editor, r: Rect) {
        if let Some(live) = &ui.live {
            ui.stages = [Rect::default(); 2];
            let line = |y: f32, h: f32| rect(r.x + 18., r.cy() + y - h / 2., r.w - 36., h);
            self.c
                .centre(line(-75., 27.), &ui.doc.scene().name, 17., true, ACCENT);
            self.c
                .centre(line(-24., 60.), &live.elapsed(), 44., true, WHITE);
            let mut info = format!("{:.2} Mbps", live.kbps as f32 / 1000.);
            if live.outputs > 0 {
                info.push_str(&format!(
                    "    ·    {} of {} connected",
                    live.connected, live.outputs
                ));
            }
            if live.mode == Mode::Stream {
                if let Some(total) = ui.audience.snapshot.viewers() {
                    info.push_str(&format!("    ·    {total} watching"));
                }
            }
            if ui.doc.replay > 0 && !live.replay_failed && !live.disk_failed {
                info.push_str(&format!("    ·    Replay  {} s", live.buffered));
            }
            self.c.centre(line(27., 27.), &info, 16., false, MUTED);
            if let Some(warning) = ui.visibility.warning().or_else(|| live.warning()) {
                self.c.centre(line(67., 25.), warning, 14., true, RED);
            } else if live.hot {
                self.c.centre(
                    line(67., 25.),
                    "Cooling down  ·  30 fps  ·  Noise filters paused",
                    14.,
                    true,
                    RED,
                );
            } else {
                self.c.centre(
                    line(67., 25.),
                    &if live.file_count() > 1 {
                        format!(
                            "Saving {} MP4 files  ·  {} encoders",
                            live.file_count(),
                            live.groups.len()
                        )
                    } else {
                        "Preview paused during capture".to_owned()
                    },
                    14.,
                    false,
                    DIM,
                );
            }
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
        if x - r.x > 142. {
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
                    ["Wide 16:9", "Vertical 9:16"][side],
                    12.5,
                    side == ui.side,
                    if side == ui.side { WHITE } else { MUTED },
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
                _ if !ui.doc.preview => "Preview off",
                Preview::Starting => "Opening preview…",
                Preview::Failed => "Preview unavailable",
                _ => "Preview paused",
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
            } else if ui.doc.preview {
                (Action::Open(Page::AddSource), "Add source")
            } else {
                (Action::TogglePreview, "Show preview")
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
        for i in (0..n).rev() {
            let frame = ui.draw_layer(self.c, stage, i, side);
            ui.layer_frames[side][i] = frame;
            if ui.doc.scene().layers[i].visible {
                self.hit(
                    frame.clip(stage),
                    Action::Select(ui.doc.scene().layers[i].id(i)),
                );
            }
        }
        if side != ui.side {
            return;
        }
        let Some(id) = ui.selected else { return };
        let Some((frame, pos)) = ui.editable(id, side) else {
            return;
        };
        let r = frame.visible;
        let clip = frame.clip(stage);
        let crop = pos.map(|p| p.crop).unwrap_or_default();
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
        let n = if scenes {
            doc.scenes.len()
        } else {
            layers.len()
        };
        let offset = if scenes {
            &mut ui.scene_offset
        } else {
            &mut ui.source_offset
        };
        let max = n.saturating_sub(ui.rows);
        *offset = (*offset).min(max);
        if ui.live.is_some() {
            self.dock(r, if scenes { "Scenes" } else { "Sources" });
        } else {
            self.panel(
                r,
                if scenes { "Scenes" } else { "Sources" },
                if scenes {
                    Action::Open(Page::AddScene)
                } else {
                    Action::Open(Page::AddSource)
                },
                Icon::Plus,
            );
        }
        if max > 0 {
            if *offset > 0 {
                self.small(
                    r.r() - 73.,
                    r.y + 15.,
                    Icon::Up,
                    Action::Scroll(scenes, -1),
                    MUTED,
                );
            }
            if *offset < max {
                self.small(
                    r.r() - 45.,
                    r.y + 15.,
                    Icon::Down,
                    Action::Scroll(scenes, 1),
                    MUTED,
                );
            }
        }
        for (k, i) in (*offset..n).take(ui.rows).enumerate() {
            let row = rect(
                r.x + 3.,
                r.y + LIST_TOP + k as f32 * LIST_ROW,
                r.w - 6.,
                LIST_ROW,
            );
            let id = if scenes {
                SourceId::Layer(i)
            } else {
                layers[i].id(i)
            };
            let selected = if scenes {
                i == doc.active
            } else {
                ui.selected == Some(id)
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
                && layers[i].visible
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
                &doc.scenes[i].name
            } else {
                layers[i].name()
            };
            self.c.icon(
                icon,
                row.x + 19.,
                row.cy(),
                17.,
                if selected { ACCENT } else { MUTED },
            );
            let reserve = if scenes || ui.live.is_some() {
                35.
            } else {
                95.
            };
            self.c.fit_text(
                rect(row.x + 37., row.y, row.w - 37. - reserve, row.h),
                label,
                13.5,
                selected,
                colour,
            );
            if ui.live.is_some() {
                if scenes {
                    self.hit(row, action);
                } else {
                    self.small(
                        row.r() - 17.,
                        row.cy(),
                        if layers[i].visible {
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
            self.hit(row, action);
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
                    if layers[i].visible {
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
                    if layers[i].locked {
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
        if ui.live.is_none() && n < ui.rows && n < if scenes { MAX_SCENES } else { MAX_LAYERS } {
            let area = rect(
                r.x + 3.,
                r.y + LIST_TOP + n as f32 * LIST_ROW,
                r.w - 6.,
                LIST_ROW,
            );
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
    }
    fn mixer(&mut self, ui: &Editor, r: Rect) {
        let doc = &ui.doc;
        self.panel(
            r,
            "Audio mixer",
            Action::Open(if ui.live.is_some() {
                Page::LiveAudio
            } else {
                Page::Audio
            }),
            Icon::Sliders,
        );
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
                    if doc.scene().app_audio().is_some() && !doc.desktop_for_window {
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
            self.hit(rect(r.x + 32., y - 13., r.w - 110., 26.), properties);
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
            let meter = rect(r.x + 12., y + 15., r.w - 67., 7.);
            let db = self.level(meter, peak);
            let reading = if peak == 0 {
                "−∞ dB".to_owned()
            } else {
                format!("{} dB", db.round() as i32)
            };
            self.c.right(
                r.r() - 8.,
                meter.cy(),
                &reading,
                11.,
                false,
                if peak >= 32767 { RED } else { MUTED },
            );
            let track = rect(r.x + 12., y + 33., r.w - 24., 4.);
            self.slider(track, doc.gains[i] as f32 / 100., on, Action::Gain(i));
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
        if let Some(live) = &ui.live {
            self.panel(r, "Controls", Action::Recordings, Icon::Folder);
            if live.stopping {
                self.c.centre(row(0.), "Finishing files…", 14., true, MUTED);
                return;
            }
            let label = match live.mode {
                Mode::Record => "Stop recording",
                Mode::Stream => "End stream",
                Mode::Buffer => "Stop replay buffer",
            };
            self.button(row(0.), Some(Icon::Record), label, Action::Stop, true);
            if doc.replay == 0
                || live.replay_failed
                || live.disk_failed
                || live.saving
                || live.buffered == 0
            {
                self.c.centre(
                    row(1.),
                    if doc.replay == 0 {
                        "Replay off"
                    } else if live.replay_failed || live.disk_failed {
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
                    row(1.),
                    Some(Icon::Replay),
                    "Save replay",
                    Action::SaveReplay,
                    false,
                );
            }
            self.button(
                row(2.),
                Some(Icon::Sliders),
                "Audio settings",
                Action::Open(Page::LiveAudio),
                false,
            );
        } else {
            self.panel(r, "Controls", Action::Recordings, Icon::Folder);
            self.button(
                row(0.),
                Some(Icon::Record),
                "Start recording",
                Action::Start(Mode::Record),
                true,
            );
            if doc.outputs.active().next().is_some() {
                self.button(
                    row(1.),
                    Some(Icon::Stream),
                    "Start streaming",
                    Action::Start(Mode::Stream),
                    false,
                );
            } else {
                self.button(
                    row(1.),
                    Some(Icon::Stream),
                    "Stream setup",
                    Action::Open(Page::Output),
                    false,
                );
            }
            if doc.replay == 0 {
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
        }
        let last = row(3.);
        let mut x = last.x;
        if ui.live.is_none() {
            let width = last.w * 0.38;
            self.button(
                rect(x, last.y, width, last.h),
                None,
                "Settings",
                Action::Open(Page::View),
                false,
            );
            x += width + 4.;
        }
        let width = (last.r() - x - 4.) / 2.;
        self.button(
            rect(x, last.y, width, last.h),
            None,
            "Chat",
            Action::Chat,
            false,
        );
        self.button(
            rect(x + width + 4., last.y, width, last.h),
            None,
            "Events",
            Action::Events,
            false,
        );
    }
    fn status(&mut self, b: Rect, ui: &Editor) {
        let y = b.b() - 18.;
        let q = ui.doc.quality();
        self.c.icon(Icon::Display, 24., y, 16., MUTED);
        self.c.text(
            41.,
            y,
            &format!(
                "{} × {}   ·   {} fps   ·   {}",
                q.width,
                q.height,
                q.fps,
                q.rate()
            ),
            12.5,
            false,
            MUTED,
        );
        self.c.fill(rect(273., y - 7., 1., 14.), BORDER);
        self.c.text(289., y, TIERS[ui.doc.tier], 12.5, true, ACCENT);
        self.button(
            rect(b.r() - 148., y - 14., 136., 28.),
            Some(Icon::Chart),
            "Performance",
            Action::Open(Page::Performance),
            false,
        );
        let warning = ui.visibility.warning().filter(|_| ui.message.is_empty());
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
            && ui.live.is_none()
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
                "Alt-drag a handle to crop",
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

impl Page {
    fn dims_preview(self) -> bool {
        !matches!(self, Page::Studio | Page::Menu(_) | Page::Appearance)
    }
}

impl Editor {
    pub fn preview_overlays(&self, c: &Canvas) -> [Option<PreviewOverlay>; 2] {
        if self.preview != Preview::Visible || self.preview_config().is_none() {
            return [None; 2];
        }
        let dimmed = self.draft.is_none() && self.page.dims_preview();
        let has_art = self.selected.is_some()
            || self.doc.scene().layers.iter().enumerate().any(|(i, l)| {
                l.visible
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

        let bar = if self.live.is_none() { MENU_HEIGHT } else { 0. };
        if self.doc.preview || self.live.is_some() {
            let h = (b.h * 0.22).clamp(176., 204.);
            let dock_y = b.b() - h - 36.;
            self.rows = ((h - LIST_TOP - 2.) / LIST_ROW).floor() as usize;
            v.stage(self, rect(GUTTER, bar, b.w - 2. * GUTTER, dock_y - bar));
            let width = b.w - GUTTER * 5.;
            let w1 = (width * 0.19).max(168.);
            let w2 = width * 0.28;
            let w4 = (width * 0.23).max(198.);
            let w3 = width - w1 - w2 - w4;
            v.list(self, rect(GUTTER, dock_y, w1, h), true);
            v.list(self, rect(2. * GUTTER + w1, dock_y, w2, h), false);
            v.mixer(self, rect(3. * GUTTER + w1 + w2, dock_y, w3, h));
            v.controls(self, rect(b.w - GUTTER - w4, dock_y, w4, h));
        } else {
            self.stages = [Rect::default(); 2];
            self.layer_frames.iter_mut().for_each(Vec::clear);
            let top = GUTTER + bar;
            let h = b.h - top - 36.;
            self.rows = ((h - LIST_TOP - 2.) / LIST_ROW).floor() as usize;
            let width = b.w - 4. * GUTTER;
            let left = width * 0.26;
            let right = width * 0.34;
            let mid = width - left - right;
            let x = b.w - GUTTER - right;
            let mix = (h - GUTTER) * 0.5;
            v.list(self, rect(GUTTER, top, left, h), true);
            v.list(self, rect(2. * GUTTER + left, top, mid, h), false);
            v.mixer(self, rect(x, top, right, mix));
            v.controls(self, rect(x, top + mix + GUTTER, right, mix));
        }
        v.status(b, self);
        if editing {
            v.menu(self, b, None);
            self.popup = None;
            return;
        }
        if self.page != Page::Studio {
            v.hits.clear();
            if self.page.dims_preview() {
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
        if self.page == Page::Studio && self.live.is_none() {
            v.menu(self, b, None);
        }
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
        self.hit(
            rect(r.x + 12., r.cy() - 11., r.w - 24., 22.),
            Action::Field(field),
        );
    }
    fn dialog(&mut self, ui: &Editor, b: Rect) {
        use Page::*;
        let (title, height) = match ui.page {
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
            AddSource => ("Add source", 534.),
            Browser => ("Browser", 276.),
            AddScene => ("New scene", 220.),
            Rename => ("Rename scene", 220.),
            SceneOptions => ("Scene options", 358.),
            RemoveScene => ("Delete scene?", 196.),
            RemoveLayer(_) => ("Remove source?", 196.),
            LayerOptions(i) => {
                let layer = &ui.doc.scene().layers[i];
                let extra = matches!(layer.source, Source::Audience(_))
                    || (layer.video().is_some()
                        && matches!(ui.video_status[i], VideoStatus::Failed(_)));
                ("Source options", if extra { 416. } else { 362. })
            }
            EditText(_) => ("Edit text", 220.),
            AddText => ("Add text", 220.),
            Studio | Menu(_) | Obs(_) | Performance | Updates | Audience(_) => return,
        };
        let rail = if ui.draft.is_some() { 190. } else { 0. };
        let w = if ui.draft.is_some() || ui.page == LiveAudio {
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
        if let Some(doc) = &ui.draft {
            let tabs = [
                ("Preview", Page::View),
                ("Recording", Profile(crate::outputs::RECORDING)),
                ("Streaming", Output),
                ("Audio", Audio),
                ("Replay", Replay),
                ("Keybinds", Keys),
                ("Appearance", Page::Appearance),
                ("PC check", Hardware),
                ("OBS import", Obs(crate::obs::Tab::Home)),
                ("Updates", Updates),
            ];
            let active = match ui.page {
                Profile(n) if n < crate::outputs::SLOTS => Output,
                SceneKeys(_) => Keys,
                p => p,
            };
            self.c.fill(
                rect(dialog.x + rail, dialog.y + 1., 1., dialog.h - 2.),
                BORDER,
            );
            for (i, (label, page)) in tabs.iter().enumerate() {
                let r = rect(
                    dialog.x + 10.,
                    y + i as f32 * 36. + if i >= 8 { 10. } else { 0. },
                    rail - 20.,
                    33.,
                );
                let a = Action::Open(*page);
                let selected = *page == active;
                let icon = [
                    Icon::Display,
                    Icon::Record,
                    Icon::Stream,
                    Icon::Speaker,
                    Icon::Replay,
                    Icon::Grid,
                    Icon::Sliders,
                    Icon::Chart,
                    Icon::Folder,
                    Icon::Down,
                ][i];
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
                if *page == Updates && matches!(ui.updates, crate::updates::State::Ready(_)) {
                    self.c.right(r.r() - 10., r.cy(), "Ready", 12., true, MINT);
                }
                self.hit(r, a);
            }
            self.c
                .fill(rect(dialog.x + 20., y + 291., rail - 40., 1.), BORDER);
            if let Profile(slot) = ui.page {
                let out = &doc.outputs;
                let local = slot == crate::outputs::RECORDING;
                let site = if local { 0 } else { out.streams[slot].site };
                let p = out.get(slot);
                self.button(
                    rect(x, y, 116., 37.),
                    Some(Icon::Back),
                    "Outputs",
                    Action::Open(Output),
                    false,
                );
                let label = if local {
                    "Recording & replays".to_string()
                } else {
                    format!("Output {}", slot + 1)
                };
                self.c.text(x + 134., y + 18., &label, 16., true, WHITE);
                self.c.right(right, y + 18., &p.label(), 13., false, ACCENT);
                let mut editable = true;
                if local {
                    use crate::outputs::RecordingSet::*;
                    self.c.text(x, y + 64., "Main file", 13., true, WHITE);
                    let mut labels = vec!["Custom".to_owned()];
                    let mut values = vec![None];
                    for (i, _) in out.active() {
                        labels.push(format!("Output {}", i + 1));
                        values.push(Some(i));
                    }
                    let choices: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                    self.segments(
                        rect(x + 95., y + 44., width - 95., 40.),
                        &choices,
                        values
                            .iter()
                            .position(|v| *v == out.followed())
                            .unwrap_or(0),
                        |i| Action::Follow(values[i]),
                    );
                    editable = out.followed().is_none();
                    self.c.text(x, y + 110., "Save", 13., true, WHITE);
                    self.segments(
                        rect(x + 95., y + 90., width - 95., 40.),
                        &["Main only", "Wide + vertical", "Each format"],
                        out.files as usize,
                        |i| Action::RecordingSet([Single, BothCanvases, EachFormat][i]),
                    );
                    let files = out.recordings();
                    let limited = doc.tier == 0 && files.len() > 1;
                    let info = if limited {
                        "Multiple formats need Normal or Strong mode. See PC check.".to_owned()
                    } else {
                        let description = match out.files {
                            Single if editable => "Replay uses the main file quality",
                            Single => "Shares the selected stream encoder",
                            BothCanvases => "One MP4 per canvas",
                            EachFormat => "Main plus distinct stream formats",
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
                    if !editable {
                        for (i, profile) in files.iter().enumerate() {
                            let dy = 190. + 32. * i as f32;
                            let name = if i == 0 {
                                "Main & replay".into()
                            } else {
                                format!("File {}", i + 1)
                            };
                            self.c.text(x, y + dy, &name, 14., true, WHITE);
                            self.c
                                .right(right, y + dy, &profile.label(), 13., false, ACCENT);
                        }
                    }
                    if out.active().next().is_some() {
                        self.switch(
                            rect(x, bottom, 238., 42.),
                            "Record while streaming",
                            doc.full,
                            Action::Toggle(Toggle::Full),
                            true,
                        );
                    }
                } else {
                    self.segments(
                        small(53.),
                        &["Off", "Twitch", "YouTube", "Custom"],
                        site,
                        Action::Site,
                    );
                    if site != 0 {
                        let space = if site == 3 { width / 2. + 8. } else { 0. };
                        if site == 3 {
                            self.c
                                .text(x, y + 117., "Server URL without key", 13., false, MUTED);
                            self.field(rect(x, y + 132., width / 2. - 8., 38.), Field::Server);
                        }
                        self.c.text(
                            x + space,
                            y + 117.,
                            "Stream key · leave blank to keep",
                            13.,
                            false,
                            MUTED,
                        );
                        self.field(rect(x + space, y + 132., width - space, 38.), Field::Key);
                    } else {
                        editable = false;
                        self.c.centre(
                            mid(120., 60.),
                            "Select a service to turn on this output.",
                            14.,
                            false,
                            MUTED,
                        );
                    }
                }
                if editable {
                    self.c.text(x, y + 196., "Canvas", 13., false, MUTED);
                    self.segments(
                        rect(x + 122., y + 178., width - 122., 36.),
                        &["Wide 16:9", "Vertical 9:16"],
                        p.vertical as usize,
                        |i| Action::Orientation(i == 1),
                    );
                    self.c.text(x, y + 239., "Resolution", 13., false, MUTED);
                    let res = ["720p", "1080p", "1440p"];
                    self.segments(
                        rect(x + 122., y + 221., width - 122., 36.),
                        &res[..if site == 1 { 2 } else { 3 }],
                        (p.lines / 360 - 2) as usize,
                        |i| Action::Resolution(720 + 360 * i as u32),
                    );
                    self.c.text(x, y + 282., "Frame rate", 13., false, MUTED);
                    self.segments(
                        rect(x + 122., y + 264., width - 122., 36.),
                        &["30 fps", "60 fps"],
                        (p.fps == 60) as usize,
                        |i| Action::Fps(30 + 30 * i as u32),
                    );
                    self.c.text(x, y + 325., "Bitrate", 13., false, MUTED);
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
                    self.c.text(
                        x,
                        y + 361.,
                        if site == 1 {
                            "Twitch limit · 1080p at 6,000 kbps"
                        } else if p.automatic {
                            "Using device defaults"
                        } else {
                            "Custom quality"
                        },
                        13.,
                        false,
                        MUTED,
                    );
                    self.button(
                        rect(right - 144., y + 348., 144., 32.),
                        None,
                        "Use defaults",
                        Action::Automatic,
                        false,
                    );
                }
            } else {
                if !matches!(ui.page, Page::View | Page::Appearance | Audio) {
                    let sub = match ui.page {
                        Output => "Set the device mode and choose each stream’s video quality.",
                        Hardware => "Test these settings on this PC before recording.",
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
                        self.switch(
                            small(53.),
                            "Show editor preview",
                            doc.preview,
                            Action::TogglePreview,
                            true,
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
                        self.c.text(x, y + 179., "Frame rate", 14., true, WHITE);
                        self.segments(
                            rect(x + 152., y + 160., width - 152., 38.),
                            &["Auto", "15 fps", "30 fps", "60 fps"],
                            [0, 15, 30, 60]
                                .iter()
                                .position(|v| *v == doc.preview_fps)
                                .unwrap_or(0),
                            |i| Action::PreviewRate([0, 15, 30, 60][i]),
                        );
                        self.c.text(x,y+222.,&format!("Up to {} fps in the editor. Set saved video quality under Recording.",doc.editor_fps()),13.,false,MUTED);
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
                    Output => {
                        self.c.text(x, y + 74., "Device tier", 14., true, WHITE);
                        self.segments(
                            rect(x + 96., y + 55., width - 96., 38.),
                            &TIERS,
                            doc.tier,
                            Action::Tier,
                        );
                        for i in 0..=crate::outputs::RECORDING {
                            let row = mid(107. + i as f32 * 49., 45.);
                            let a = Action::Open(Profile(i));
                            let local = i == crate::outputs::RECORDING;
                            let enabled = local || doc.outputs.streams[i].site != 0;
                            let name = if local {
                                match doc.outputs.recordings().len() {
                                    1 => "Recording".to_owned(),
                                    n => format!("Recording · {n} files"),
                                }
                            } else if !enabled {
                                format!("Output {}", i + 1)
                            } else {
                                format!("{}  ·  {}", i + 1, SITES[doc.outputs.streams[i].site])
                            };
                            self.c
                                .round(row, if self.over(a) { LIGHT } else { CARD }, 8.);
                            self.c.icon(
                                if local { Icon::Record } else { Icon::Stream },
                                x + 21.,
                                row.cy(),
                                17.,
                                if enabled { ACCENT } else { MUTED },
                            );
                            self.c.text(x + 40., row.cy(), &name, 14., true, WHITE);
                            self.c.right(
                                right - 46.,
                                row.cy(),
                                &if enabled {
                                    doc.outputs.get(i).label()
                                } else {
                                    "Add destination".into()
                                },
                                13.,
                                false,
                                if enabled { MUTED } else { ACCENT },
                            );
                            self.c.icon(
                                if enabled { Icon::Edit } else { Icon::Plus },
                                right - 22.,
                                row.cy(),
                                16.,
                                ACCENT,
                            );
                            self.hit(row, a);
                        }
                        let groups = doc.groups();
                        let count = groups.len();
                        let limited = doc.tier == 0 && count > 1;
                        let info = if limited {
                            "Potato supports one profile. Match quality and canvas.".into()
                        } else {
                            format!(
                                "{} video {}   ·   {:.2} Mbps upload before overhead",
                                count,
                                if count == 1 { "encoder" } else { "encoders" },
                                doc.upload_kbps() as f32 / 1000.
                            )
                        };
                        self.c.text(
                            x,
                            y + 322.,
                            &info,
                            13.,
                            false,
                            if limited { RED } else { MUTED },
                        );
                        if doc.outputs.active().next().is_none() {
                            self.button(
                                rect(x, y + 343., 244., 36.),
                                None,
                                "Try three-output example",
                                Action::Example,
                                false,
                            );
                        } else if groups.iter().enumerate().any(|(i, g)| {
                            groups[..i].iter().any(|other| {
                                (g.quality.width > g.quality.height)
                                    == (other.quality.width > other.quality.height)
                            })
                        }) {
                            self.button(
                                rect(x, y + 343., 300., 36.),
                                None,
                                "Share encoders · match lowest quality",
                                Action::MatchQuality,
                                false,
                            );
                        }
                        self.button(
                            rect(right - 186., y + 343., 186., 36.),
                            Some(Icon::Chart),
                            "Check my PC",
                            if ui.checking {
                                Action::Open(Hardware)
                            } else {
                                Action::CheckPc
                            },
                            false,
                        );
                    }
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
                            self.c.fit_text(
                                rect(x + 118., y + 58., width - 208., 34.),
                                &scene.name,
                                15.,
                                true,
                                WHITE,
                            );
                            let count = doc.scenes.len();
                            if count > 1 {
                                self.small(
                                    right - 55.,
                                    y + 76.,
                                    Icon::Up,
                                    Action::Open(SceneKeys((index + count - 1) % count)),
                                    ACCENT,
                                );
                                self.small(
                                    right - 16.,
                                    y + 76.,
                                    Icon::Down,
                                    Action::Open(SceneKeys((index + 1) % count)),
                                    ACCENT,
                                );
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
                        if ui.checking {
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
                                        &format!("{} · {}", i + 1, SITES[d.site]),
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
                                self.c.text(x,y+311.,"Tests encoder startup only. Upload speed and game FPS can vary.",13.,false,MUTED);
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
                        } else {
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
                        self.switch(
                            small(253.),
                            "Full recording",
                            doc.full,
                            Action::Toggle(Toggle::Full),
                            doc.outputs.active().next().is_some() || doc.replay != 0,
                        );
                        self.c.text(
                            x + 8.,
                            y + 318.,
                            &format!(
                                "Full recordings use about {} MB per minute in total.",
                                doc.outputs.recording_mb_per_minute(doc.tier)
                            ),
                            13.,
                            false,
                            MUTED,
                        );
                        if doc.outputs.active().next().is_none() && doc.replay == 0 {
                            self.c.text(
                                x + 8.,
                                y + 348.,
                                "Enable replay to record clips only.",
                                13.,
                                false,
                                ACCENT,
                            );
                        }
                    }
                    _ => {}
                }
            }
            if ui.audio_list.is_some() {
                return;
            }
            self.button(
                rect(right - 146., bottom, 146., 42.),
                None,
                if ui.page == Hardware {
                    "Back to outputs"
                } else {
                    "Save settings"
                },
                if ui.page == Hardware {
                    Action::Open(Output)
                } else {
                    Action::Apply
                },
                ui.page != Hardware,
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
                    let r = mid(4. + i * 54., 50.);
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
                    self.c.text(x, y + 13., "Web address", 14., true, WHITE);
                    if ui.finding_sources {
                        self.c
                            .centre(mid(32., 42.), "Opening web page…", 14., false, MUTED);
                    } else {
                        self.field(mid(32., 42.), Field::Name);
                        self.button(
                            rect(right - 135., bottom - 21., 135., 40.),
                            None,
                            "Use web page",
                            Action::Apply,
                            true,
                        );
                    }
                    self.c.text(
                        x,
                        y + 95.,
                        "Loads a live web page into this layer.",
                        13.,
                        false,
                        MUTED,
                    );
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
                    if !ui.source_list.video_device() {
                        self.switch(
                            rect(x + 126., bottom, width - 252., 37.),
                            "Show cursor",
                            ui.doc.cursor,
                            Action::ToggleCursor,
                            true,
                        );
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
                AddSource => {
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
                        (SourceList::Browser, "Load a web page from a URL"),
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
                        let row = mid(0. + i as f32 * 47., 46.);
                        let added =
                            matches!(a, Action::AddFeed(feed) if ui.doc.scene().has_feed(feed));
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
                    let layer = &ui.doc.scene().layers[i];
                    use crate::audience::Tab;
                    if layer.video().is_some() {
                        if let VideoStatus::Failed(code) = ui.video_status[i] {
                            option(
                                self,
                                4.,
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
                            "Chat & accounts",
                            Action::Open(Audience(Tab::Chat)),
                        ),
                        Source::Audience(Feed::Alerts) => (
                            Icon::Heart,
                            "Alert designer",
                            Action::Open(Audience(Tab::Overlay)),
                        ),
                        _ => (Icon::Edit, "Edit text", Action::Open(EditText(i))),
                    };
                    option(
                        self,
                        0.,
                        icon,
                        label,
                        action,
                        !matches!(layer.source, Source::Picture(_)) && !layer.locked,
                    );
                    let extra = if matches!(layer.source, Source::Audience(_)) {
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
                            layer.visible,
                        );
                        1.
                    } else {
                        0.
                    };
                    option(
                        self,
                        1. + extra,
                        Icon::Up,
                        "Move forward",
                        Action::Move(i, true),
                        i > 0 && !layer.locked,
                    );
                    option(
                        self,
                        2. + extra,
                        Icon::Down,
                        "Move backward",
                        Action::Move(i, false),
                        i + 1 < ui.doc.scene().layers.len() && !layer.locked,
                    );
                    option(
                        self,
                        3. + extra,
                        Icon::Trash,
                        "Remove source",
                        Action::Open(RemoveLayer(i)),
                        !layer.locked,
                    );
                }
                RemoveScene | RemoveLayer(_) => {
                    self.c.text(
                        x,
                        y + 16.,
                        "This removes the layout item. Your files stay on disk.",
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
                    if ui.draft.is_some() {
                        bottom - 19.
                    } else {
                        dialog.b() - 34.
                    },
                    width,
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
