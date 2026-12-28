//! Settings for the studio's single capture session. A tab filters the
//! destination list only. It never switches sources or starts a preview.
use super::*;
use crate::outputs::{Destination, SLOTS};

impl View<'_> {
    fn canvas_tab(&mut self, r: Rect, vertical: bool, selected: bool, count: usize) {
        let action = Action::StreamCanvas(vertical);
        let accent = self.c.ink(ACCENT);
        let (icon, label) = if vertical {
            (Icon::Mobile, "Vertical canvas   9:16")
        } else {
            (Icon::Display, "Main canvas   16:9")
        };
        let ink = if selected { ACCENT } else { MUTED };
        self.c.round(
            r,
            if selected {
                mix(RAIL, accent, 12)
            } else if self.over(action) {
                LIGHT
            } else {
                RAIL
            },
            8.,
        );
        let cx = r.cx() - self.c.measure(label, 14., true) / 2. - 10.;
        self.c.icon(icon, cx - 18., r.cy(), 19., ink);
        self.c.text(cx, r.cy(), label, 14., true, ink);
        let dot = rect(
            cx + self.c.measure(label, 14., true) + 10.,
            r.cy() - 10.,
            22.,
            20.,
        );
        self.c.round(
            dot,
            if selected {
                mix(RAIL, accent, 22)
            } else {
                LIGHT
            },
            6.,
        );
        self.c.centre(dot, &count.to_string(), 12., true, ink);
        self.hit(r, action);
    }

    fn source_card(&mut self, ui: &Editor, r: Rect) {
        let scene = ui.preview_doc().scene();
        let source = scene.stream_source().map(|(_, v)| v);
        let shared = match source {
            Some(v) if v.kind == SourceList::Windows && v.session.is_none() => {
                "Choose a game or window to reconnect".into()
            }
            Some(v) => format!("Shared source  ·  {}", v.label()),
            None if scene.visible_videos().next().is_some() => {
                format!("Shared scene  ·  {}", scene.name)
            }
            None => "Choose a source for both canvases".into(),
        };
        let accent = self.c.ink(ACCENT);
        let bg = mix(RAIL, accent, 7);
        self.c.round(r, mix(RAIL, accent, 20), 10.);
        self.c.round(r.inset(1.), bg, 9.);
        let x = r.x + 16.;
        let top = r.y + (r.h - 80.) * 0.32;
        self.c.icon(Icon::Stream, x + 10., top + 11., 21., ACCENT);
        self.c.text(
            x + 29.,
            top + 11.,
            if ui.stream_vertical {
                "Vertical stream"
            } else {
                "Main stream"
            },
            16.,
            true,
            WHITE,
        );
        let line = rect(x, top + 22., r.w - 205., 22.);
        self.c.fit_text(line, &shared, 13., false, MUTED);
        let y = r.b() - 34. - ((r.h - 80.) * 0.32);
        for (area, list, label) in [
            (rect(x, y, 104., 31.), SourceList::Displays, "Screen"),
            (
                rect(x + 112., y, 165., 31.),
                SourceList::Windows,
                "Game or window",
            ),
        ] {
            let action = Action::Browse(list);
            let current = source.is_some_and(|v| v.kind == list);
            let ink = if current { ACCENT } else { WHITE };
            let colour = if self.over(action) {
                mix(bg, accent, 21)
            } else if current {
                mix(bg, accent, 11)
            } else {
                LIGHT
            };
            self.c.round(area, colour, 6.);
            self.c.icon(
                if list == SourceList::Windows {
                    Icon::Gamepad
                } else {
                    Icon::Display
                },
                area.x + 19.,
                area.cy(),
                17.,
                ink,
            );
            self.c.text(area.x + 35., area.cy(), label, 13., true, ink);
            self.hit(area, action);
        }
        // Static canvas diagram. No captured pixels in the settings window.
        let scale = (r.h / 138.).min(1.);
        let cx = r.r() - 118. * scale;
        let cy = r.cy();
        for col in -10..=8 {
            for row in -5..=5 {
                let colour = mix(bg, accent, ((col + 10) * 2).min(20) as u32);
                self.c.dot(
                    cx + col as f32 * 13. * scale,
                    cy + row as f32 * 12. * scale,
                    0.8,
                    colour,
                );
            }
        }
        let trace = mix(bg, accent, 45);
        for side in [-1., 1.] {
            for branch in [-1., 1.] {
                let x = |dx: f32| cx + side * dx * scale;
                let y = cy + branch * 23. * scale;
                self.c.line(
                    &[(x(42.), cy), (x(70.), cy), (x(92.), y), (x(103.), y)],
                    1.,
                    trace,
                );
                self.c.dot(x(103.), y, 2., mix(bg, accent, 82));
            }
        }
        let (w, h) = if ui.stream_vertical {
            (26., 40.)
        } else {
            (40., 26.)
        };
        let project =
            |x: f32, y: f32, z: f32| (cx + (x - y) * scale, cy + ((x + y) * 0.51 + z) * scale);
        for (z, luminance, stroke) in [(18., 5, 28), (3., 14, 55), (-12., 25, 100)] {
            let polygon = [
                project(-w, -h, z),
                project(w, -h, z),
                project(w, h, z),
                project(-w, h, z),
                project(-w, -h, z),
            ];
            self.c.line(&polygon, 0., mix(bg, accent, luminance));
            self.c.line(&polygon, 1.35, mix(bg, accent, stroke));
        }
        self.c.line(
            &[
                project(-8., -13., -12.),
                project(16., 0., -12.),
                project(-8., 13., -12.),
            ],
            0.,
            accent,
        );
    }

    fn service_icon(&mut self, x: f32, y: f32, site: usize) {
        self.c.round(
            rect(x - 14., y - 14., 28., 28.),
            match site {
                1 => 0x9146ff,
                2 => 0xff2439,
                _ => 0x344964,
            },
            7.,
        );
        match site {
            1 => {
                self.c.line(
                    &[
                        (x - 8., y - 8.),
                        (x + 8., y - 8.),
                        (x + 8., y + 3.),
                        (x + 4., y + 7.),
                        (x, y + 7.),
                        (x - 4., y + 10.),
                        (x - 4., y + 7.),
                        (x - 8., y + 7.),
                        (x - 8., y - 8.),
                    ],
                    1.8,
                    WHITE,
                );
                for dx in [-2., 3.] {
                    self.c.fill(rect(x + dx, y - 4., 2., 6.), WHITE);
                }
            }
            2 => {
                self.c.round(rect(x - 10., y - 7., 20., 14.), WHITE, 4.);
                self.c.line(
                    &[(x - 2., y - 4.), (x + 4., y), (x - 2., y + 4.)],
                    0.,
                    0xff2439,
                );
            }
            _ => self.c.icon(Icon::Stream, x, y, 20., WHITE),
        }
    }

    pub(super) fn choose_service(&mut self, r: Rect, vertical: bool) {
        let canvas = if vertical {
            "Vertical canvas   9:16"
        } else {
            "Main canvas   16:9"
        };
        self.c.right(r.r(), r.y - 36., canvas, 13., true, ACCENT);
        self.c
            .text(r.x, r.y + 21., "Choose a destination", 16., true, WHITE);
        for (index, (label, hint)) in [
            ("Twitch", "Use a stream key from the Creator Dashboard"),
            ("YouTube", "Use a stream key from YouTube Studio"),
            ("Custom RTMP", "Enter a server URL and stream key"),
        ]
        .into_iter()
        .enumerate()
        {
            let site = index + 1;
            let row = rect(r.x, r.y + 49. + index as f32 * 80., r.w, 70.);
            let action = Action::Site(site);
            self.c
                .round(row, if self.over(action) { LIGHT } else { CARD }, 8.);
            self.service_icon(row.x + 32., row.cy(), site);
            self.c
                .text(row.x + 64., row.cy() - 11., label, 15., true, WHITE);
            self.c
                .text(row.x + 64., row.cy() + 11., hint, 13., false, MUTED);
            self.c
                .icon(Icon::Plus, row.r() - 28., row.cy(), 18., ACCENT);
            self.hit(row, action);
        }
        self.c.text(
            r.x,
            r.b() - 4.,
            "Each output uses the same capture. Give each broadcast its own key.",
            13.,
            false,
            MUTED,
        );
    }

    fn output_row(&mut self, r: Rect, i: usize, d: &Destination, confirming: bool) {
        let edit = Action::Open(Page::Profile(i));
        self.c
            .round(r, if self.over(edit) { LIGHT } else { CARD }, 8.);
        let y = r.cy();
        self.service_icon(r.x + 24., y, d.site);
        let label = format!("{}  ·  {}", i + 1, SITES[d.site]);
        let stacked = r.h >= 50. && !confirming;
        self.c.text(
            r.x + 48.,
            if stacked { y - 10. } else { y },
            &label,
            14.,
            true,
            WHITE,
        );
        if confirming {
            self.c
                .text(r.x + 168., y, "Remove this output?", 13., false, WHITE);
            self.button(
                rect(r.r() - 196., y - 15., 90., 30.),
                None,
                "Keep",
                Action::ConfirmRemoval(None),
                false,
            );
            let remove = rect(r.r() - 99., y - 15., 90., 30.);
            self.c.round(remove, RED, 6.);
            self.c.centre(remove, "Remove", 13., true, WHITE);
            self.hit(remove, Action::RemoveOutput(i));
            return;
        }
        let p = d.profile;
        let quality = format!("{}p{}  ·  {} Mbps", p.lines, p.fps, p.kbps as f32 / 1000.);
        if stacked {
            let protocol = if d.site == 3 && !valid_server(d.address()) {
                "Check server URL"
            } else if d.address().starts_with("rtmps://") {
                "RTMPS"
            } else {
                "RTMP"
            };
            self.c.text(
                r.x + 48.,
                y + 10.,
                &format!("{protocol}  ·  {quality}"),
                12.5,
                false,
                MUTED,
            );
        } else {
            self.c.fit_text(
                rect(r.x + 166., r.y, r.w - 336., r.h),
                &quality,
                13.,
                false,
                MUTED,
            );
        }
        self.hit(rect(r.x, r.y, r.w - 38., r.h), edit);
        let toggle = Action::ToggleOutput(i);
        let track = rect(r.r() - 116., y - 9., 32., 18.);
        let fg = if d.paused { DIM } else { ACCENT };
        self.c.right(
            track.x - 8.,
            y,
            if d.paused { "Off" } else { "On" },
            12.,
            true,
            fg,
        );
        let fill = if d.paused { 0x535863 } else { ACCENT };
        self.c.fill(rect(track.x + 9., track.y, 14., track.h), fill);
        for dx in [9., 23.] {
            self.c.dot(track.x + dx, y, 9., fill);
        }
        self.c.dot(
            track.x + if d.paused { 9. } else { 23. },
            y,
            6.,
            if d.paused { WHITE } else { RAIL },
        );
        self.hit(rect(track.x - 38., r.y, 78., r.h), toggle);
        // Keep one keyboard stop for the row and its settings glyph.
        self.c.icon(
            Icon::Settings,
            r.r() - 54.,
            y,
            18.,
            if self.over(edit) { WHITE } else { MUTED },
        );
        self.small(
            r.r() - 20.,
            y,
            Icon::Trash,
            Action::ConfirmRemoval(Some(i)),
            MUTED,
        );
    }

    pub(super) fn multistream(&mut self, ui: &Editor, doc: &Studio, r: Rect) {
        let out = &doc.outputs;
        let x = r.x;
        let right = r.r();
        let w = r.w;
        let vertical = ui.stream_vertical;
        for side in [false, true] {
            let tab = rect(
                x + if side { w / 2. + 4. } else { 0. },
                r.y,
                (w - 8.) / 2.,
                36.,
            );
            self.canvas_tab(tab, side, side == vertical, out.on_canvas(side).count());
        }
        let extra = (r.h - 394.).max(0.);
        let card = rect(x, r.y + 46., w, 94. + extra * 0.42);
        self.source_card(ui, card);
        let head = card.b() + 24.;
        self.c.text(x, head, "Outputs", 16., true, WHITE);
        let used = out.on_canvas(false).count() + out.on_canvas(true).count();
        let enabled = out.on_canvas(vertical).filter(|(_, d)| d.enabled()).count();
        let status = if used == SLOTS {
            format!("{enabled} enabled on this canvas")
        } else {
            format!("{used} of {SLOTS} slots used")
        };
        self.c.text(x + 78., head, &status, 12.5, false, MUTED);
        if out.free_slot().is_some() {
            self.button(
                rect(right - 145., head - 16., 145., 32.),
                Some(Icon::Plus),
                "Add output",
                Action::AddOutput,
                true,
            );
        } else {
            self.c.right(
                right,
                head,
                &format!("All {SLOTS} slots used"),
                12.5,
                false,
                MUTED,
            );
        }
        let list = rect(x, head + 23., w, r.b() - 80. - (head + 23.));
        let height = list.h / out.on_canvas(vertical).count().max(2) as f32;
        for (n, (i, d)) in out.on_canvas(vertical).enumerate() {
            let row = rect(x, list.y + height * n as f32, w, height - 4.);
            self.output_row(row, i, d, ui.removing_output == Some(i));
        }
        if out.on_canvas(vertical).next().is_none() {
            self.c.round(list, CARD, 8.);
            let msg = if vertical {
                "Send the same capture in portrait"
            } else if used == 0 {
                "Choose your first destination"
            } else {
                "Send the same capture in landscape"
            };
            self.c
                .centre(rect(x, list.cy() - 47., w, 25.), msg, 15., true, WHITE);
            if out.free_slot().is_some() {
                self.c.centre(
                    rect(x, list.cy() - 20., w, 22.),
                    "Add an output for Twitch, YouTube or a custom RTMP server.",
                    13.,
                    false,
                    MUTED,
                );
                if used == 0 {
                    self.button(
                        rect(list.cx() - 112., list.cy() + 15., 224., 32.),
                        None,
                        "Try three-output example",
                        Action::Example,
                        false,
                    );
                } else {
                    self.c.centre(
                        rect(x, list.cy() + 15., w, 24.),
                        "All outputs use the same screen or game and audio mix.",
                        13.,
                        false,
                        MUTED,
                    );
                }
            } else {
                self.c.centre(
                    rect(x, list.cy() - 16., w, 36.),
                    "Change an output’s canvas using its settings on the other tab.",
                    13.,
                    false,
                    MUTED,
                );
            }
        }
        let y = r.b() - 73.;
        self.c.text(x, y + 17., "Device tier", 13., true, WHITE);
        self.segments(
            rect(x + 86., y, w - 235., 34.),
            &TIERS,
            doc.tier,
            Action::Tier,
        );
        self.button(
            rect(right - 140., y, 140., 34.),
            Some(Icon::Chart),
            "Check my PC",
            if ui.checking {
                Action::Open(Page::Hardware)
            } else {
                Action::CheckPc
            },
            false,
        );
        let groups = doc.groups();
        let count = groups.len();
        let limited = doc.tier == 0 && count > 1;
        let info = if limited {
            "Potato supports one format. Try Normal.".into()
        } else {
            format!(
                "{count} {}  ·  {:.2} Mbps upload",
                if count == 1 { "encoder" } else { "encoders" },
                doc.upload_kbps() as f32 / 1000.
            )
        };
        self.c.text(
            x,
            y + 52.,
            &info,
            13.,
            false,
            if limited { RED } else { MUTED },
        );
        if groups.iter().enumerate().any(|(i, g)| {
            groups[..i].iter().any(|other| {
                (g.quality.width > g.quality.height) == (other.quality.width > other.quality.height)
            })
        }) {
            self.button(
                rect(right - 221., y + 38., 221., 28.),
                None,
                "Share encoders · match lowest",
                Action::MatchQuality,
                false,
            );
        }
    }
}
