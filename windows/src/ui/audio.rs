use super::*;

// The mixer multiplies PCM amplitudes by the slider percentage.
pub(super) fn gain_label(percent: u8) -> String {
    match percent {
        0 => "−∞ dB".into(),
        100 => "0 dB".into(),
        _ => format!("−{:.1} dB", 20. * (100. / f32::from(percent)).log10()),
    }
}

#[test]
fn mixer_gain_uses_the_linear_amplitude_ratio() {
    assert_eq!(gain_label(100), "0 dB");
    assert_eq!(gain_label(99), "−0.1 dB");
    assert_eq!(gain_label(50), "−6.0 dB");
    assert_eq!(gain_label(25), "−12.0 dB");
    assert_eq!(gain_label(1), "−40.0 dB");
    assert_eq!(gain_label(0), "−∞ dB");
}

impl View<'_> {
    fn dropdown(&mut self, ui: &Editor, doc: &Studio, r: Rect, kind: AudioEndpoint) {
        let a = Action::AudioList(kind);
        if ui.live.is_none() {
            self.c.round(r, if self.over(a) { LIGHT } else { RAIL }, 8.);
            self.c.icon(Icon::Down, r.r() - 19., r.cy(), 17., MUTED);
            self.hit(r, a);
        }
        self.c.fit_text(
            rect(r.x + 12., r.y, r.w - 46., r.h),
            ui.endpoint_label(doc, kind),
            14.,
            true,
            WHITE,
        );
    }

    fn choices(&mut self, ui: &Editor, doc: &Studio, x: f32, y: f32, w: f32, kind: AudioEndpoint) {
        let items = ui.endpoints(kind);
        let label = match kind {
            AudioEndpoint::Microphone => "Microphone input",
            AudioEndpoint::Desktop => "Desktop capture device",
            AudioEndpoint::Listen => "Mic listening output",
        };
        self.c.text(x, y + 17., label, 15., true, WHITE);
        self.button(
            rect(x + w - 95., y, 95., 34.),
            Some(Icon::Back),
            "Back",
            Action::AudioBack,
            false,
        );
        let selected = Editor::endpoint_id(doc, kind);
        let mut item = |n: usize, index: usize, name: &str, id: Option<&str>| {
            let r = rect(x, y + 43. + n as f32 * 36., w, 33.);
            let a = Action::AudioPick(index);
            if selected == id {
                self.c.round(r, SELECTED, 7.);
                self.c.icon(Icon::Check, x + 17., r.cy(), 16., ACCENT);
            } else if self.over(a) {
                self.c.round(r, LIGHT, 7.);
            }
            self.c.fit_text(
                rect(x + 36., r.y, w - 44., r.h),
                name,
                14.,
                selected == id,
                if selected == id { ACCENT } else { WHITE },
            );
            self.hit(r, a);
        };
        item(0, 0, "Windows default", Some(""));
        let monitor = kind == AudioEndpoint::Listen;
        if monitor {
            item(1, 1, "Off", None);
        }
        for (n, (index, (id, name))) in items
            .iter()
            .enumerate()
            .skip(ui.audio_offset)
            .take(6)
            .enumerate()
        {
            item(n + 1 + monitor as usize, 2 + index, name, Some(id));
        }
        let count = items.len();
        if count == 0 {
            self.c.text(
                x + 12.,
                y + 158.,
                "No active devices found. Reopen this list to refresh.",
                13.,
                false,
                MUTED,
            );
        } else {
            self.c.centre(
                rect(x + 110., y + 338., w - 220., 34.),
                &format!(
                    "{}–{} of {} devices",
                    ui.audio_offset + 1,
                    (ui.audio_offset + 6).min(count),
                    count
                ),
                13.,
                false,
                MUTED,
            );
        }
        if ui.audio_offset > 0 {
            self.button(
                rect(x, y + 338., 100., 34.),
                None,
                "Previous",
                Action::AudioMore(false),
                false,
            );
        }
        if ui.audio_offset + 6 < count {
            self.button(
                rect(x + w - 100., y + 338., 100., 34.),
                None,
                "Next",
                Action::AudioMore(true),
                false,
            );
        }
    }

    pub(super) fn audio_properties(&mut self, ui: &Editor, doc: &Studio, x: f32, y: f32, w: f32) {
        if let Some(kind) = ui.audio_list {
            self.choices(ui, doc, x, y, w, kind);
            return;
        }
        let live = ui.live.is_some();
        let i = ui.audio_tab;
        let mic = i == 1;
        let on = if mic { doc.mic } else { doc.device };
        let row = |dy| rect(x, y + dy, w, 36.);
        let field = |dy| rect(x + 164., y + dy, w - 164., 36.);
        let window = doc.scene().app_audio().is_some();
        self.segments(
            row(0.),
            &["Desktop / app", "Microphone"],
            i,
            Action::AudioTab,
        );
        self.switch(
            row(44.),
            if mic {
                "Capture microphone"
            } else {
                "Capture sound"
            },
            on,
            Action::Toggle(if mic { Toggle::Mic } else { Toggle::Device }),
            true,
        );
        if mic {
            self.c
                .text(x + 8., y + 108., "Input device", 14., false, WHITE);
            self.dropdown(ui, doc, field(90.), AudioEndpoint::Microphone);
            self.c
                .text(x + 8., y + 153., "Listen through", 14., false, WHITE);
            self.dropdown(ui, doc, field(135.), AudioEndpoint::Listen);
            let conflict = doc.device
                && (!window || doc.desktop_for_window)
                && doc.listen_output.as_ref() == Some(&doc.desktop_output);
            self.c.fit_text(
                row(172.),
                if conflict {
                    "Monitoring blocked. Choose a different output from desktop capture."
                } else {
                    "Listen during capture only. Use headphones to avoid feedback."
                },
                13.,
                false,
                if conflict { RED } else { MUTED },
            );
            self.c
                .text(x + 8., y + 229., "Noise suppression", 14., false, WHITE);
            let options = &["Off", "Standard", "Strong"][..if doc.tier == 0 { 2 } else { 3 }];
            self.segments(
                field(211.),
                options,
                if doc.strong { 2 } else { doc.clean as usize },
                Action::Suppression,
            );
            self.c.fit_text(
                row(249.),
                if doc.tier == 0 {
                    "Standard runs locally. Strong needs Normal or Strong PC mode."
                } else {
                    "Standard is built in. Strong downloads a 30 MB model once."
                },
                13.,
                false,
                MUTED,
            );
        } else {
            let app = window && !doc.desktop_for_window;
            self.c
                .text(x + 8., y + 108., "Capture from", 14., false, WHITE);
            if window && !live {
                self.segments(
                    field(90.),
                    &["Selected app", "Desktop"],
                    doc.desktop_for_window as usize,
                    |v| Action::DesktopForWindow(v == 1),
                );
            } else {
                self.c.fit_text(
                    field(90.),
                    if app {
                        "Selected app only"
                    } else {
                        "Desktop audio"
                    },
                    14.,
                    true,
                    WHITE,
                );
            }
            self.c.text(
                x + 8.,
                y + 153.,
                if app {
                    "Application"
                } else {
                    "Playback device"
                },
                14.,
                false,
                WHITE,
            );
            if app {
                self.c.fit_text(
                    field(135.),
                    doc.scene().app_audio().map_or("", |v| v.label()),
                    14.,
                    true,
                    WHITE,
                );
            } else {
                self.dropdown(ui, doc, field(135.), AudioEndpoint::Desktop);
            }
            self.c.fit_text(
                row(172.),
                if app {
                    "Only this app and its child processes. Other apps stay private."
                } else if window {
                    "All audio on this output, including other apps and notifications."
                } else {
                    "Captures this output. Choose a window for app-only audio."
                },
                13.,
                false,
                MUTED,
            );
            self.switch(
                row(211.),
                "Device audio noise suppression",
                doc.game,
                Action::Toggle(Toggle::Game),
                true,
            );
            self.c.fit_text(
                row(249.),
                "Optional voice filter. Leave off to preserve game sounds and music.",
                13.,
                false,
                MUTED,
            );
        }
        self.c.meter(
            i,
            rect(x + 8., y + 296., w - 16., 6.),
            if on { ui.peaks[i] } else { 0 },
            on,
        );
        self.c.text(
            x + 8.,
            y + 321.,
            &format!("Gain  {}%", doc.gains[i]),
            14.,
            true,
            WHITE,
        );
        self.slider(
            rect(x + 128., y + 319., w - 144., 4.),
            doc.gains[i] as f32 / 100.,
            on,
            Action::Gain(i),
        );
        if live {
            self.c.fit_text(
                row(342.),
                "Changes apply live. Stop capture to change devices.",
                13.,
                false,
                MUTED,
            );
        } else {
            self.button(
                rect(x, y + 342., 148., 34.),
                None,
                if ui.testing_audio {
                    "Stop test"
                } else {
                    "Test levels"
                },
                Action::TestLevels,
                false,
            );
            self.c.fit_text(
                rect(x + 162., y + 342., w - 162., 34.),
                if ui.testing_audio {
                    "Testing this input for 10 seconds…"
                } else {
                    "10 seconds · No file or broadcast"
                },
                13.,
                false,
                MUTED,
            );
        }
    }
}
