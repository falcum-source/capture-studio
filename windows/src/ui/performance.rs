use super::*;

impl View<'_> {
    pub(super) fn performance(&mut self, ui: &Editor, b: Rect) {
        let box_ = rect(b.cx() - 309., b.cy() - 242., 618., 484.);
        self.popup(box_);
        let x = box_.x + 24.;
        let y = box_.y;
        let right = box_.r() - 24.;
        let w = right - x;
        let p = &ui.performance;
        let title = if let Some(live) = &ui.live {
            if live.active(Mode::Record) {
                "Current capture · Recording on"
            } else {
                "Current capture · Recording off"
            }
        } else if p.encoder.is_empty() {
            "Capture Studio"
        } else {
            "Capture off · Last capture below"
        };
        self.c.text(x, y + 33., "Performance", 19., true, WHITE);
        self.c.right(right - 42., y + 33., title, 13., false, MUTED);
        self.small(right - 8., y + 33., Icon::Close, Action::Close, MUTED);
        self.c.fill(rect(x, y + 62., w, 1.), BORDER);
        let cell = (w - 16.) / 3.;
        for (i, (label, value, ink)) in [
            ("CPU · app", p.cpu_label(), WHITE),
            ("Memory", p.memory_label(), WHITE),
            (
                "Thermal zone",
                p.heat_label(),
                if p.hot { RED } else { WHITE },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let at = x + (cell + 8.) * i as f32;
            self.c.fill(rect(at, y + 77., cell, 73.), CARD);
            self.c.text(at + 14., y + 97., label, 13., false, MUTED);
            self.c.text(at + 14., y + 127., &value, 19., true, ink);
        }
        let mut encoder = p.encoder_label();
        if self.c.measure(&encoder, 14., true) > w - 131. {
            encoder = format!("{} · {}", p.codecs, p.encoder);
        }
        let rows = [
            ("Encoder", encoder),
            (
                "Video bitrate",
                format!("{} kbps  ·  {} kbps average", p.rate, p.average),
            ),
            (
                "Dropped frames",
                format!("{} at encoder  ·  {} to disk", p.dropped, p.disk_drops),
            ),
        ];
        // Keep all stream and disk statistics visible at minimum window
        // height. Larger sets use the encoder numbers from the text report.
        let detailed = p.encoders.len() <= 4;
        let columns = if detailed { 2 } else { 4 };
        let line_height = 102. / (rows.len() + p.encoders.len().div_ceil(columns)) as f32;
        let line = |i: usize| y + 154. + (i as f32 + 0.5) * line_height;
        let first_fps = rows.len();
        for (i, (label, value)) in rows.into_iter().enumerate() {
            let at = line(i);
            self.c.text(x, at, label, 13., false, MUTED);
            self.c.fit_text(
                rect(x + 131., at - 13., w - 131., 26.),
                &value,
                14.,
                true,
                WHITE,
            );
        }
        if !p.encoders.is_empty() {
            self.c
                .text(x, line(first_fps), "FPS avg / target", 13., false, MUTED);
            let width = (w - 131.) / columns as f32;
            for (index, encoder) in p.encoders.iter().enumerate() {
                let id = if detailed {
                    format!(
                        "#{}  {}  {}p",
                        index + 1,
                        encoder.codec,
                        encoder.width.min(encoder.height)
                    )
                } else {
                    format!("#{}", index + 1)
                };
                let rate = format!("{id}  {:.1} / {}", encoder.fps, encoder.target);
                let left = x + 131. + (index % columns) as f32 * width;
                let at = line(first_fps + index / columns);
                self.c.fit_text(
                    rect(left, at - 10., width - 4., 20.),
                    &rate,
                    13.,
                    true,
                    WHITE,
                );
            }
        }
        self.c.fill(rect(x, y + 260., w, 1.), BORDER);
        let preview = ui.live.is_none()
            && ui.preview_stats.target != 0
            && !p.targets.iter().any(|d| d.failure.is_some());
        if !preview && p.targets.iter().any(|d| d.active) {
            for (row, (index, d)) in p
                .targets
                .iter()
                .enumerate()
                .filter(|(_, d)| d.active)
                .enumerate()
            {
                let at = y + 285. + row as f32 * 30.;
                self.c.fit_text(
                    rect(x, at - 13., 115., 26.),
                    &format!("{} · {}", index + 1, d.service),
                    14.,
                    true,
                    WHITE,
                );
                let label = if d.delay_left > 0 && d.failure.is_none() {
                    format!("Buffering delay · {} s", d.delay_left)
                } else {
                    d.label().to_owned()
                };
                self.c.fit_text(
                    rect(x + 119., at - 13., 195., 26.),
                    &label,
                    13.,
                    false,
                    if d.failure.is_some() {
                        RED
                    } else if d.connected {
                        MINT
                    } else {
                        MUTED
                    },
                );
                self.c.right(
                    right - 115.,
                    at,
                    &format!("{} kbps sent", d.kbps),
                    13.,
                    true,
                    WHITE,
                );
                self.c.right(
                    right,
                    at,
                    &format!("{} dropped", d.dropped),
                    13.,
                    false,
                    MUTED,
                );
            }
        } else if preview {
            let stats = &ui.preview_stats;
            self.c.text(
                x,
                y + 280.,
                &format!(
                    "{} preview · {} · {}p · {} fps target",
                    if ui.preview == Preview::Visible && !stats.shared {
                        "Current"
                    } else {
                        "Last"
                    },
                    stats.source,
                    stats.lines,
                    stats.target
                ),
                14.,
                true,
                WHITE,
            );
            for (i, row) in stats.rows().iter().enumerate() {
                let at = y + 308. + 25. * i as f32;
                self.c
                    .text(x, at, ["Focused", "Background"][i], 13., false, MUTED);
                self.c.fit_text(
                    rect(x + 100., at - 12., w - 100., 24.),
                    row,
                    13.,
                    true,
                    WHITE,
                );
            }
        } else {
            let note = if p.encoder.is_empty() {
                "Start a capture to measure video, frame drops and heat."
            } else {
                "Local capture · no network outputs"
            };
            self.c.text(x, y + 291., note, 14., false, MUTED);
            if p.heat.is_none() {
                self.c.text(
                    x,
                    y + 320.,
                    "Windows may not report a thermal zone on this PC.",
                    13.,
                    false,
                    MUTED,
                );
            }
        }
        self.c.fit_text(
            rect(x, y + 364., w, 25.),
            if preview {
                "Poll rate · new frames · missed ticks · longest gap · cursor work"
            } else if p.hot {
                "Heat protection · 30 fps cap, lower bitrate and filters paused"
            } else {
                "Video rates count each encode once. Upload rates include audio."
            },
            13.,
            false,
            if p.hot { RED } else { MUTED },
        );
        self.button(
            rect(x, y + 398., 158., 40.),
            Some(Icon::Folder),
            "Open folder",
            Action::Recordings,
            false,
        );
        self.button(
            rect(right - 172., y + 398., 172., 40.),
            Some(Icon::Save),
            "Save text report",
            Action::SaveReport,
            true,
        );
        self.c.fit_text(
            rect(x, y + 447., w, 23.),
            &ui.message,
            13.,
            false,
            if ui.error { RED } else { MINT },
        );
    }
}
