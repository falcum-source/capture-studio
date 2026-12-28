//! Destinations use the active scene. Tabs only filter outputs and set the
//! default canvas for a new destination.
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

    fn scene_summary(&mut self, scene: &Scene, side: usize, r: Rect) {
        self.c.icon(Icon::Layers, r.x + 10., r.y + 13., 19., ACCENT);
        self.c.fit_text(
            rect(r.x + 28., r.y, r.w - 28., 26.),
            &format!("Current scene  ·  {}", scene.name),
            14.,
            true,
            WHITE,
        );
        let (hint, ink) = if scene.videos().any(|(i, v)| {
            scene.layers[i].shown(side)
                && matches!(v.kind, SourceList::Windows | SourceList::Browser)
                && v.session.is_none()
        }) {
            (
                "Reconnect or hide missing layers in Sources before streaming.",
                RED,
            )
        } else if !scene.layers.iter().any(|layer| layer.shown(side)) {
            (
                "This canvas is empty. Add or show a layer in Sources.",
                MUTED,
            )
        } else {
            (
                "All visible layers are included. Choose each mix in Audio → Outputs.",
                MUTED,
            )
        };
        self.c
            .fit_text(rect(r.x, r.y + 26., r.w, 22.), hint, 13., false, ink);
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
            "Use a different stream key for each broadcast.",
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
        let audio = if let Some(vod) = d.vod_track() {
            format!("Track {} / VOD {}", d.track + 1, vod + 1)
        } else {
            format!("Track {}", d.track + 1)
        };
        let quality = format!(
            "{}p{}  ·  {} Mbps  ·  {audio}",
            p.lines,
            p.fps,
            p.kbps as f32 / 1000.
        );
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
        self.scene_summary(doc.scene(), vertical as usize, rect(x, r.y + 48., w, 48.));
        let head = r.y + 126.;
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
        let list = rect(x, head + 24., w, r.b() - 50. - (head + 24.));
        let height = (list.h / out.on_canvas(vertical).count().max(1) as f32).min(76.);
        for (n, (i, d)) in out.on_canvas(vertical).enumerate() {
            let row = rect(x, list.y + height * n as f32, w, height - 4.);
            self.output_row(row, i, d, ui.removing_output == Some(i));
        }
        if out.on_canvas(vertical).next().is_none() {
            self.c.round(list, CARD, 8.);
            let msg = if used == 0 {
                "Choose your first destination"
            } else {
                "No outputs on this canvas"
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
        let y = r.b() - 28.;
        if out.active().next().is_none() {
            if used > 0 {
                self.c.text(x, y, "All outputs are off", 13., false, MUTED);
            }
            return;
        }
        let groups = doc.groups();
        let count = groups.len();
        let limited = doc.tier == 0 && count > 1;
        let info = if limited {
            "Potato allows one format. See PC check.".into()
        } else {
            format!(
                "{count} {}  ·  {:.2} Mbps upload",
                if count == 1 { "encoder" } else { "encoders" },
                doc.upload_kbps() as f32 / 1000.
            )
        };
        self.c.fit_text(
            rect(x, y - 14., w - 230., 28.),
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
                rect(right - 221., y - 15., 221., 30.),
                None,
                "Share encoders · match lowest",
                Action::MatchQuality,
                false,
            );
        }
    }
}
