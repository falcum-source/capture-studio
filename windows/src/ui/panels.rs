use super::*;
use crate::panels::{Bounds, Command, Panel, Position};

impl Editor {
    /// Floating windows share the editor state, but their client coordinates,
    /// keyboard navigation and meter pixels belong to their own window.
    pub fn render_panel(&mut self, panel: Panel, c: &mut Canvas) {
        let bounds = c.bounds();
        c.style = self.appearance();
        c.clear(BASE);
        let mut hits = std::mem::take(&mut self.panel_hits[panel as usize]);
        hits.clear();
        let mut view = View {
            c,
            popup: None,
            hits,
            hover: self.hover,
            focus: self.focus,
            pressed: self.pressed,
        };
        view.workspace_panel(self, panel, bounds, true);
        self.panel_hits[panel as usize] = view.hits;
    }
}

impl View<'_> {
    fn title_button(&mut self, right: &mut f32, y: f32, icon: Icon, action: Action) {
        *right -= 22.;
        let r = rect(*right, y + 3., 22., 24.);
        let colour = if self.over(action) {
            self.c
                .round(r, if icon == Icon::Close { RED } else { LIGHT }, 5.);
            WHITE
        } else if icon == Icon::Plus {
            ACCENT
        } else {
            MUTED
        };
        self.c.icon(icon, r.cx(), r.cy(), 15., colour);
        self.hit(r, action);
    }

    pub(super) fn workspace_panel(
        &mut self,
        ui: &mut Editor,
        panel: Panel,
        r: Rect,
        floating: bool,
    ) {
        use Action::{Open, PanelCommand};
        use Panel::*;
        let drag = PanelCommand(Command::Drag(panel));
        self.c.border(r, CARD, BORDER);
        self.c.round_alpha(
            rect(r.x + 1., r.y + 1., r.w - 2., 28.),
            RAIL,
            0.,
            self.c.opacity(RAIL),
            true,
        );
        self.c.fill(rect(r.x + 1., r.y + 29., r.w - 2., 1.), BORDER);

        let mut right = r.r() - 3.;
        self.title_button(
            &mut right,
            r.y,
            Icon::Close,
            PanelCommand(Command::Toggle(panel)),
        );
        let (icon, command) = if floating {
            (Icon::Dock, Command::Dock(panel))
        } else {
            (Icon::PopOut, Command::Float(panel, Bounds::default()))
        };
        self.title_button(&mut right, r.y, icon, PanelCommand(command));
        let primary = match panel {
            Scenes if ui.can_edit_sources() => Some((Icon::Plus, Open(Page::AddScene))),
            Sources if ui.can_edit_sources() => Some((Icon::Plus, Open(Page::AddSource))),
            Mixer if ui.doc.routing.apps_only => {
                Some((Icon::Sliders, Action::Mixer(crate::editor::APP_MIXER)))
            }
            Mixer => Some((
                Icon::Sliders,
                Open(if ui.live.is_some() {
                    Page::LiveAudio
                } else {
                    Page::Audio
                }),
            )),
            Controls => Some((Icon::Folder, Action::Recordings)),
            _ => None,
        };
        if let Some((icon, action)) = primary {
            self.title_button(&mut right, r.y, icon, action);
        }

        let mut list = r;
        if panel == Sources && ui.doc.vertical {
            self.segments(
                rect(r.x + 3., r.y + 32., r.w - 6., 30.),
                if r.w < 156. {
                    &["16:9", "9:16"]
                } else {
                    &["Horizontal", "Vertical"]
                },
                ui.side,
                Action::CanvasSide,
            );
            list.y += 32.;
            list.h -= 32.;
        }
        if panel.feed().is_some() && !floating {
            for (delta, label) in [(40, "+"), (-40, "−")] {
                right -= 20.;
                let slot = rect(right, r.y + 3., 20., 24.);
                let action = PanelCommand(Command::Width(panel, delta));
                self.c.centre(
                    slot,
                    label,
                    16.,
                    true,
                    if self.over(action) { ACCENT } else { MUTED },
                );
                self.hit(slot, action);
            }
        }
        if matches!(panel, Scenes | Sources) {
            let scenes = panel == Scenes;
            let rows = (((list.h - LIST_TOP - 2.) / LIST_ROW).floor() as usize).max(1);
            // Keep a visible selection in view when docking a tall list.
            let (old_rows, first, selected) = if scenes {
                (ui.scene_rows, ui.scene_offset, Some(ui.doc.active))
            } else {
                (
                    ui.rows,
                    ui.source_offset,
                    ui.selected
                        .and_then(|id| ui.doc.scene().order(ui.side).position(|i| i == id.index())),
                )
            };
            let (total, offset) = if scenes {
                ui.scene_rows = rows;
                (ui.doc.scenes.len(), &mut ui.scene_offset)
            } else {
                ui.rows = rows;
                (ui.doc.scene().order(ui.side).len(), &mut ui.source_offset)
            };
            if let Some(selected) =
                selected.filter(|i| (first + rows..first + old_rows).contains(i))
            {
                *offset = selected + 1 - rows;
            }
            let max = total.saturating_sub(rows);
            *offset = (*offset).min(max);
            if *offset < max {
                self.title_button(&mut right, r.y, Icon::Down, Action::Scroll(scenes, 1));
            }
            if *offset > 0 {
                self.title_button(&mut right, r.y, Icon::Up, Action::Scroll(scenes, -1));
            }
            if !scenes && ui.can_edit_sources() && ui.selection().count_ones() > 1 {
                let (action, label) = if ui.can_group() {
                    (Action::Group, "Group")
                } else {
                    (Action::Ungroup, "Ungroup")
                };
                if right - r.x >= 142. {
                    right -= 74.;
                    self.button(rect(right, r.y + 3., 72., 24.), None, label, action, false);
                } else {
                    self.title_button(&mut right, r.y, Icon::Layers, action);
                }
            }
        }
        let title = rect(r.x + 1., r.y + 1., right - r.x - 1., 28.);
        let colour = if self.over(drag) || self.pressed == Some(drag) {
            ACCENT
        } else {
            WHITE
        };
        let label = panel.title();
        let font = (13. * (title.w - 10.) / self.c.measure(label, 13., true)).clamp(11., 13.);
        self.c.fit_text(
            rect(title.x + 7., title.y, title.w - 9., title.h),
            label,
            font,
            true,
            colour,
        );
        self.hit(title, drag);
        match panel {
            Scenes | Sources => self.list(ui, list, panel == Scenes),
            Mixer => self.mixer(ui, r),
            Controls => self.controls(ui, r),
            Transitions => self.transitions(ui, r),
            Stats => self.stats_window(ui, r),
            _ => self.feed_window(ui, panel, r),
        }
    }

    fn transitions(&mut self, ui: &Editor, r: Rect) {
        let height = ((r.h - 70.) / 3.).min(40.);
        for (i, (mode, label, icon)) in [
            (Transition::Cut, "Cut", Icon::Cut),
            (Transition::Fade, "Fade", Icon::Fade),
            (Transition::Move, "Move", Icon::Move),
        ]
        .into_iter()
        .enumerate()
        {
            let slot = rect(
                r.x + 5.,
                r.y + 34. + height * i as f32,
                r.w - 10.,
                height - 2.,
            );
            let action = Action::SetTransition(mode);
            let active = mode == ui.doc.transition;
            let colour = if active { ACCENT } else { WHITE };
            if active || self.over(action) {
                self.c
                    .round(slot, if active { SELECTED } else { LIGHT }, 6.);
            }
            self.c.icon(
                icon,
                slot.x + 17.,
                slot.cy(),
                17.,
                if active { ACCENT } else { MUTED },
            );
            self.c
                .text(slot.x + 34., slot.cy(), label, 13.5, active, colour);
            if active {
                self.c
                    .icon(Icon::Check, slot.r() - 16., slot.cy(), 16., ACCENT);
            }
            self.hit(slot, action);
        }
        let top = r.y + 37. + 3. * height;
        self.c.fill(rect(r.x + 7., top, r.w - 14., 1.), BORDER);
        let y = top + 16.;
        self.c.icon(Icon::Clock, r.x + 17., y, 14., MUTED);
        let timing = if ui.doc.transition == Transition::Cut {
            "Instant".to_owned()
        } else {
            format!(
                "Ease in-out  ·  {} ms",
                crate::transition::DURATION.as_millis()
            )
        };
        self.c.fit_text(
            rect(r.x + 30., y - 10., r.w - 35., 20.),
            &timing,
            12.,
            false,
            MUTED,
        );
    }

    pub(super) fn windows_menu(&mut self, ui: &Editor, x: f32) {
        let width = 196.;
        let height = (crate::panels::COUNT + 3) as f32 * 28. + 24.;
        self.popup(rect(x, MENU_HEIGHT, width, height));
        let mut y = MENU_HEIGHT + 3.;
        let mut item = |label: &str, action, icon: Option<Icon>, divider| {
            if divider {
                self.c.fill(rect(x + 9., y + 2., width - 18., 1.), BORDER);
                y += 6.;
            }
            let r = rect(x + 3., y, width - 6., 28.);
            if self.over(action) {
                self.c.round(r, LIGHT, 5.);
            }
            if let Some(icon) = icon {
                let colour = if matches!(icon, Icon::Check | Icon::PopOut)
                    && !matches!(action, Action::FeedControl(..))
                {
                    ACCENT
                } else {
                    MUTED
                };
                self.c.icon(icon, r.x + 15., r.cy(), 15., colour);
            }
            self.c.text(r.x + 31., r.cy(), label, 13., false, WHITE);
            self.hit(r, action);
            y += 28.;
        };
        for panel in crate::panels::windows() {
            let icon = match ui.doc.panels.position(panel) {
                Position::Hidden if panel == Panel::Stats => Some(Icon::Chart),
                Position::Hidden if panel == Panel::Chat => Some(Icon::Chat),
                Position::Hidden if panel == Panel::Events => Some(Icon::Heart),
                Position::Hidden => None,
                Position::Docked => Some(Icon::Check),
                Position::Floating(_) => Some(Icon::PopOut),
            };
            item(
                panel.title(),
                match panel {
                    Panel::Chat => Action::Chat,
                    Panel::Events => Action::Events,
                    _ => Action::PanelCommand(Command::Toggle(panel)),
                },
                icon,
                panel == Panel::Chat,
            );
        }
        use crate::audience::controls::Control;
        item(
            "Styled chat popout",
            Action::FeedControl(Panel::Chat, Control::Styled),
            Some(Icon::PopOut),
            true,
        );
        item(
            "Alert popout",
            Action::FeedControl(Panel::Events, Control::Styled),
            Some(Icon::PopOut),
            false,
        );
        item(
            "Reset layout",
            Action::PanelCommand(Command::Reset),
            Some(Icon::Replay),
            true,
        );
    }
}
