//! Show every destination in one list. The canvas choice beside Add output
//! affects only the next destination, never an existing route or the editor.
use super::*;
use crate::outputs::{Destination, SLOTS};

// Show the named services first without changing existing saved site IDs.
pub(super) const SERVICES: [(usize, &str, &str); 4] = [
    (1, "Twitch", "Stream key from Creator Dashboard"),
    (
        2,
        "YouTube",
        "YouTube Studio stream key · H.264, HEVC or AV1",
    ),
    (
        TIKTOK,
        "TikTok LIVE",
        "Requires a server URL and stream key from LIVE Center",
    ),
    (3, "Custom RTMP", "Server URL and stream key"),
];

impl View<'_> {
    pub(super) fn service_icon(&mut self, x: f32, y: f32, site: usize, size: f32) {
        let half = size / 2.;
        let brand = match site {
            1 => 0x9146ff,
            2 => 0xff2439,
            TIKTOK => 0x08090c,
            _ => 0x344964,
        };
        self.c
            .round(rect(x - half, y - half, size, size), brand, 9.);
        let unit = size / 36.;
        let point = |dx: f32, dy: f32| (x + dx * unit, y + dy * unit);
        match site {
            1 => {
                self.c.line(
                    &[
                        point(-9., -10.),
                        point(10., -10.),
                        point(10., 3.),
                        point(5., 8.),
                        point(0., 8.),
                        point(-5., 12.),
                        point(-5., 8.),
                        point(-9., 8.),
                        point(-9., -10.),
                    ],
                    2.2 * unit,
                    WHITE,
                );
                for dx in [-2., 4.] {
                    self.c
                        .line(&[point(dx, -5.), point(dx, 2.)], 2.2 * unit, WHITE);
                }
            }
            2 => {
                self.c.round(
                    rect(x - 12. * unit, y - 8. * unit, 24. * unit, 16. * unit),
                    WHITE,
                    5.,
                );
                self.c
                    .line(&[point(-3., -4.), point(5., 0.), point(-3., 4.)], 0., brand);
            }
            TIKTOK => {
                for (dx, dy, ink) in [(-1., -1., 0x25f4ee), (1., 1., 0xfe2c55), (0., 0., WHITE)] {
                    self.c.line(
                        &[
                            point(2. + dx, 5. + dy),
                            point(2. + dx, -10. + dy),
                            point(5. + dx, -6. + dy),
                            point(10. + dx, -5. + dy),
                        ],
                        4. * unit,
                        ink,
                    );
                    let (x, y) = point(-3. + dx, 5. + dy);
                    self.c.dot(x, y, 6.5 * unit, ink);
                    self.c.dot(x, y, 2.5 * unit, brand);
                }
            }
            _ => self.c.icon(Icon::Stream, x, y, 24. * unit, WHITE),
        }
    }

    pub(super) fn choose_service(&mut self, r: Rect, vertical: bool) {
        let roomy = r.h >= 390.;
        let top = if roomy { 66. } else { 42. };
        let gap = if roomy { 14. } else { 9. };
        let y = r.y + top / 2. - 6.;
        self.c.text(
            r.x,
            y,
            "Choose a service",
            if roomy { 19. } else { 17. },
            true,
            WHITE,
        );
        self.c.right(
            r.r(),
            y,
            if vertical {
                "Vertical  9:16"
            } else {
                "Wide  16:9"
            },
            14.,
            true,
            MUTED,
        );
        let count = SERVICES.len() as f32;
        let h = (r.h - top - (count - 1.) * gap - if roomy { 56. } else { 38. }) / count;
        for (index, (site, name, hint)) in SERVICES.into_iter().enumerate() {
            let row = rect(r.x, r.y + top + index as f32 * (h + gap), r.w, h);
            let action = Action::Site(site);
            self.c
                .round(row, if self.over(action) { LIGHT } else { CARD }, 10.);
            let offset = if roomy { 44. } else { 34. };
            self.service_icon(
                row.x + offset,
                row.cy(),
                site,
                if roomy { 44. } else { 36. },
            );
            let left = row.x + 2. * offset;
            self.c.text(
                left,
                row.cy() - 12.,
                name,
                if roomy { 17. } else { 16. },
                true,
                WHITE,
            );
            self.c.fit_text(
                rect(left, row.cy() + 2., row.r() - left - 54., 22.),
                hint,
                13.5,
                false,
                MUTED,
            );
            let x = row.r() - 28.;
            let y = row.cy();
            self.c.line(
                &[(x - 3., y - 6.), (x + 3., y), (x - 3., y + 6.)],
                1.8,
                if self.over(action) { ACCENT } else { MUTED },
            );
            self.hit(row, action);
        }
        self.c.text(
            r.x,
            r.b() - 14.,
            "Use a different stream key for each destination.",
            13.,
            false,
            MUTED,
        );
    }

    fn output_toggle(&mut self, r: Rect, id: usize, enabled: bool) {
        let action = Action::ToggleOutput(id);
        if self.over(action) {
            self.c.round(r, LIGHT, 7.);
        }
        let y = r.cy();
        let left = r.r() - 44.;
        let ink = if enabled { ACCENT } else { MUTED };
        self.c.right(
            left - 9.,
            y,
            if enabled { "On" } else { "Off" },
            13.,
            true,
            ink,
        );
        let fill = if enabled { ACCENT } else { 0x535863 };
        self.c.fill(rect(left + 10., y - 10., 16., 20.), fill);
        for x in [10., 26.] {
            self.c.dot(left + x, y, 10., fill);
        }
        self.c.dot(
            left + if enabled { 26. } else { 10. },
            y,
            7.,
            if enabled { RAIL } else { WHITE },
        );
        self.hit(r, action);
    }

    fn output_row(&mut self, r: Rect, i: usize, d: &Destination, confirming: bool) {
        let roomy = r.w >= 690.;
        let edit = Action::Open(Page::Profile(i));
        self.c.round(
            r,
            if self.over(edit) {
                mix(CARD, LIGHT, 50)
            } else {
                CARD
            },
            10.,
        );
        let y = r.cy();
        let pad = if roomy { 20. } else { 14. };
        let size = if roomy { 40. } else { 34. };
        self.service_icon(r.x + pad + size / 2., y, d.site, size);
        let left = r.x + 2. * pad + size;
        let name = if d.site == 3 {
            "Custom RTMP"
        } else {
            SITES[d.site]
        };
        let font = if roomy { 17. } else { 15. };
        let title_y = y - if roomy || confirming { 12. } else { 21. };
        self.c.text(left, title_y, name, font, true, WHITE);
        let tag = left + self.c.measure(name, font, true) + 10.;
        self.c.text(
            tag,
            title_y,
            &format!("Output {}", i + 1),
            12.5,
            false,
            MUTED,
        );
        if confirming {
            self.c
                .text(left, y + 13., "Remove this destination?", 14., false, WHITE);
            self.button(
                rect(r.r() - pad - 184., y - 18., 82., 36.),
                None,
                "Keep",
                Action::ConfirmRemoval(None),
                false,
            );
            let remove = rect(r.r() - pad - 94., y - 17., 94., 34.);
            self.c.round(remove, RED, 8.);
            self.c.centre(remove, "Remove", 14., true, RAIL);
            self.hit(remove, Action::RemoveOutput(i));
            return;
        }
        let remove = Action::ConfirmRemoval(Some(i));
        let trash = rect(r.r() - pad - 32., y - 18., 36., 36.);
        let button = rect(trash.x - 64., y - 18., 56., 36.);
        let toggle = rect(button.x - if roomy { 104. } else { 90. }, y - 18., 80., 36.);
        let p = d.profile;
        let (icon, layout) = if p.vertical {
            (Icon::Mobile, "Vertical")
        } else {
            (Icon::Display, "Wide")
        };
        let audio = if let Some(vod) = d.vod_track() {
            format!("Track {} / VOD {}", d.track + 1, vod + 1)
        } else {
            format!("Track {}", d.track + 1)
        };
        // Keep the entire video profile readable at the smallest window size.
        // On narrow rows the canvas and audio mix share a third line.
        let (cx, cy, audio_x, audio_y) = if roomy {
            (toggle.x - 99., y + 13., tag + 68., title_y)
        } else {
            (left + 8., y + 21., left + 92., y + 21.)
        };
        self.c.icon(icon, cx, cy, 17., MUTED);
        self.c.text(cx + 13., cy, layout, 13., false, MUTED);
        self.c.text(audio_x, audio_y, &audio, 12.5, false, MUTED);
        let delay = if d.delay_seconds == 0 {
            "Delay off".to_owned()
        } else {
            format!("{} s delay", d.delay_seconds)
        };
        let delay_x = if roomy {
            cx - 7.
        } else {
            toggle.x - 5. - self.c.measure(&delay, 12.5, true)
        };
        self.c.text(
            delay_x,
            title_y,
            &delay,
            12.5,
            true,
            if d.delay_seconds == 0 { MUTED } else { ACCENT },
        );
        let invalid = d.needs_server() && !valid_server(d.address());
        let sep = if roomy { "  ·  " } else { " · " };
        let quality = if invalid {
            "Check the server URL".into()
        } else {
            format!(
                "{}p{sep}{} fps{sep}{}{sep}{} Mbps",
                p.lines,
                p.fps,
                d.video_codec().label(),
                p.kbps as f32 / 1000.,
            )
        };
        let end = if roomy { cx - 18. } else { toggle.x - 5. };
        let quality_y = if roomy { y + 13. } else { y };
        self.c.fit_text(
            rect(left, quality_y - 11., end - left, 22.),
            &quality,
            13.,
            false,
            if invalid { RED } else { MUTED },
        );
        // The text and Edit button lead to the same keyboard stop.
        self.hits.push(Hit {
            area: rect(r.x, r.y, toggle.x - r.x, r.h),
            action: edit,
        });
        self.output_toggle(toggle, i, d.enabled());
        self.button(button, None, "Edit", edit, false);
        if self.over(remove) {
            self.c.round(trash, LIGHT, 7.);
        }
        self.c.icon(
            Icon::Trash,
            trash.cx(),
            y,
            18.,
            if self.over(remove) { RED } else { MUTED },
        );
        self.hit(trash, remove);
    }

    fn add_output(&mut self, r: Rect, vertical: bool) {
        let roomy = r.w >= 650.;
        let width = if roomy { 162. } else { 142. };
        let label = if roomy {
            "Canvas for new output"
        } else {
            "Canvas"
        };
        self.c.text(r.x, r.cy(), label, 14., true, WHITE);
        let start = r.x + if roomy { 180. } else { 78. };
        let end = r.r() - width - 12.;
        self.segments(
            rect(start, r.y, end - start, r.h),
            &["Wide 16:9", "Vertical 9:16"],
            vertical as usize,
            |i| Action::StreamCanvas(i == 1),
        );
        self.button(
            rect(r.r() - width, r.y, width, r.h),
            Some(Icon::Plus),
            "Add output",
            Action::AddOutput,
            true,
        );
    }

    fn output_summary(&mut self, doc: &Studio, r: Rect) {
        if doc.outputs.active().next().is_none() {
            self.c.text(
                r.x,
                r.cy(),
                "Turn on a destination to stream.",
                14.,
                false,
                MUTED,
            );
            return;
        }
        // Exclude optional MP4 encoders from the cost of going live.
        let mut groups = doc.groups();
        groups.retain(|g| !g.slots.is_empty() || (doc.replay != 0 && g.recording == Some(0)));
        let count = groups.len();
        let limited = doc.tier == 0 && count > 1;
        let info = format!(
            "{:.2} Mbps upload   ·   {count} {}",
            doc.upload_kbps() as f32 / 1000.,
            if count == 1 { "encoder" } else { "encoders" }
        );
        let y = r.cy() - if limited { 10. } else { 0. };
        self.c.text(r.x, y, &info, 13.5, true, WHITE);
        if limited {
            self.c.text(
                r.x,
                y + 20.,
                "Potato mode allows one encoder.",
                12.5,
                false,
                RED,
            );
        }
        if groups.iter().enumerate().any(|(i, g)| {
            groups[..i].iter().any(|other| {
                g.codec == other.codec
                    && (g.quality.width > g.quality.height)
                        == (other.quality.width > other.quality.height)
            })
        }) {
            self.button(
                rect(r.r() - 226., r.cy() - 18., 226., 36.),
                None,
                "Share encoders · match lowest",
                Action::MatchQuality,
                false,
            );
        }
    }

    pub(super) fn multistream(&mut self, ui: &Editor, doc: &Studio, r: Rect) {
        let out = &doc.outputs;
        let roomy = r.h >= 466.;
        let used = out.streams.iter().filter(|d| d.site != 0).count();
        let enabled = out.active().count();
        let scene = doc.scene();
        let mut sides = [false; 2];
        for (_, destination) in out.active() {
            sides[usize::from(destination.profile.vertical)] = true;
        }
        let mut active = (0..2).filter(|&side| sides[side]);
        let warning = if scene.videos().any(|(i, v)| {
            matches!(v.kind, SourceList::Windows | SourceList::Browser)
                && v.session.is_none()
                && active.clone().any(|side| scene.layers[i].shown(side))
        }) {
            Some("Reconnect or hide missing layers in Sources before streaming.")
        } else if active.any(|side| !scene.layers.iter().any(|layer| layer.shown(side))) {
            Some("An enabled canvas is empty. Add or show a layer in Sources.")
        } else {
            None
        };
        let y = r.y + if roomy { 28. } else { 18. };
        let font = if roomy { 19. } else { 17. };
        self.c.text(r.x, y, "Destinations", font, true, WHITE);
        if used > 0 {
            self.c.text(
                r.x + self.c.measure("Destinations", font, true) + 14.,
                y,
                &format!("{enabled} enabled"),
                13.,
                false,
                MUTED,
            );
        }
        let scene_w = self.c.measure(&scene.name, 14., false).min(r.w - 278.);
        let scene_x = r.r() - scene_w;
        self.c.icon(Icon::Layers, scene_x - 17., y, 18., MUTED);
        self.c.fit_text(
            rect(scene_x, y - 12., scene_w, 24.),
            &scene.name,
            14.,
            false,
            MUTED,
        );
        if let Some(message) = warning {
            self.c
                .fit_text(rect(r.x, y + 14., r.w, 24.), message, 13., false, RED);
        }
        let top = y + if roomy { 38. } else { 29. } + if warning.is_some() { 26. } else { 0. };
        let summary = rect(r.x, r.b() - 64., r.w, 54.);
        let gap = if roomy { 14. } else { 9. };
        let available = summary.y - top - if roomy { 20. } else { 10. };
        if used == 0 {
            let mid = top + available / 2.;
            for (i, (site, _, _)) in SERVICES.into_iter().enumerate() {
                self.service_icon(r.cx() + (i as f32 - 1.5) * 54., mid - 42., site, 40.);
            }
            self.c.centre(
                rect(r.x, mid - 9., r.w, 32.),
                "Add up to three channels",
                18.,
                true,
                WHITE,
            );
            self.c.centre(
                rect(r.x, mid + 24., r.w, 26.),
                "Choose Twitch, YouTube, TikTok LIVE or Custom RTMP.",
                14.,
                false,
                MUTED,
            );
            self.add_output(rect(r.x, summary.y - 56., r.w, 40.), ui.stream_vertical);
            self.button(
                rect(r.cx() - 106., summary.cy() - 18., 212., 36.),
                None,
                "Try three-output example",
                Action::Example,
                false,
            );
            return;
        }
        let free = used < SLOTS;
        let list_h = available - if free { 40. + 2. * gap } else { 0. };
        let height = ((list_h + gap) / used as f32 - gap).min(if roomy { 120. } else { 96. });
        let mut row_y = top;
        for (i, d) in out.streams.iter().enumerate().filter(|(_, d)| d.site != 0) {
            self.output_row(
                rect(r.x, row_y, r.w, height),
                i,
                d,
                ui.removing_output == Some(i),
            );
            row_y += height + gap;
        }
        if free {
            self.add_output(rect(r.x, row_y + gap, r.w, 40.), ui.stream_vertical);
        }
        self.output_summary(doc, summary);
    }
}
