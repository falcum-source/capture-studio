use super::*;
use crate::editor::APP_MIXER;
use crate::sound::routing::{app_name, Input, MAX_APPS, TRACKS};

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
        if ui.page == Page::Audio {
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
            AudioEndpoint::Apps => return self.app_choices(ui, doc, x, y, w),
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

    fn app_choices(&mut self, ui: &Editor, doc: &Studio, x: f32, y: f32, w: f32) {
        let saved = &doc.routing.apps;
        self.c.text(
            x,
            y + 17.,
            &format!("Choose apps   ·   {} of {MAX_APPS}", saved.len()),
            16.,
            true,
            WHITE,
        );
        self.button(
            rect(x + w - 208., y, 106., 34.),
            None,
            "Refresh",
            Action::AudioList(AudioEndpoint::Apps),
            false,
        );
        self.button(
            rect(x + w - 94., y, 94., 34.),
            None,
            "Done",
            Action::AudioBack,
            true,
        );
        self.c.fit_text(
            rect(x, y + 38., w, 26.),
            "Includes child processes. Each app starts on track 1.",
            13.,
            false,
            MUTED,
        );
        for (row, (i, (path, label))) in ui
            .audio_apps
            .iter()
            .enumerate()
            .skip(ui.audio_offset)
            .take(6)
            .enumerate()
        {
            let on = saved.iter().any(|a| a.path == *path);
            let enabled = on || saved.len() < MAX_APPS;
            let action = Action::AudioPick(i);
            let r = rect(x, y + 68. + row as f32 * 44., w, 41.);
            if on || self.over(action) {
                self.c.round(r, if on { SELECTED } else { LIGHT }, 6.);
            }
            let check = rect(x + 10., r.cy() - 8., 16., 16.);
            self.c.fill(check, if on { ACCENT } else { DIM });
            if on {
                self.c.icon(Icon::Check, check.cx(), check.cy(), 15., RAIL);
            } else {
                self.c.fill(check.inset(1.), RAIL);
            }
            self.c.fit_text(
                rect(x + 36., r.y + 2., w - 44., 19.),
                label,
                14.,
                true,
                if on {
                    ACCENT
                } else if enabled {
                    WHITE
                } else {
                    DIM
                },
            );
            self.c.fit_text(
                rect(x + 36., r.y + 21., w - 44., 17.),
                path,
                12.,
                false,
                MUTED,
            );
            if enabled {
                self.hit(r, action);
            }
        }
        let count = ui.audio_apps.len();
        if count == 0 {
            self.c.centre(
                rect(x, y + 154., w, 36.),
                "Open an app or play sound, then click Refresh.",
                14.,
                false,
                MUTED,
            );
            return;
        }
        if ui.audio_offset > 0 {
            self.button(
                rect(x, y + 340., 100., 34.),
                None,
                "Previous",
                Action::AudioMore(false),
                false,
            );
        }
        if ui.audio_offset + 6 < count {
            self.button(
                rect(x + w - 100., y + 340., 100., 34.),
                None,
                "Next",
                Action::AudioMore(true),
                false,
            );
        }
        self.c.centre(
            rect(x + 110., y + 340., w - 220., 34.),
            &format!(
                "{}–{} of {} apps",
                ui.audio_offset + 1,
                (ui.audio_offset + 6).min(count),
                count
            ),
            13.,
            false,
            MUTED,
        );
    }

    fn track_grid(&mut self, doc: &Studio, r: Rect) {
        let routing = &doc.routing;
        self.c.fit_text(
            rect(r.x, r.y + 42., r.w, 27.),
            "Choose which tracks include each source. Assign tracks in Outputs.",
            13.5,
            false,
            MUTED,
        );
        let width = 48.;
        let left = r.r() - width * TRACKS as f32;
        self.c
            .text(r.x + 8., r.y + 87., "Audio source", 13., true, MUTED);
        for t in 0..TRACKS {
            self.c.centre(
                rect(left + t as f32 * width, r.y + 73., width, 28.),
                &(t + 1).to_string(),
                14.,
                true,
                WHITE,
            );
        }
        let mut y = r.y + 102.;
        let mut input = |source, name: &str, mask: u8, enabled| {
            self.c.fill(rect(r.x, y, r.w, 1.), BORDER);
            self.c.fit_text(
                rect(r.x + 8., y, left - r.x - 12., 31.),
                name,
                13.5,
                true,
                if enabled { WHITE } else { MUTED },
            );
            for t in 0..TRACKS {
                let area = rect(left + t as f32 * width, y + 1., width, 30.);
                let action = Action::InputTrack(source, t);
                let on = mask & (1 << t) != 0;
                let check = rect(area.cx() - 10., area.cy() - 10., 20., 20.);
                self.c.round(
                    check,
                    if on {
                        ACCENT
                    } else if self.over(action) {
                        WHITE
                    } else {
                        DIM
                    },
                    5.,
                );
                if on {
                    self.c.icon(Icon::Check, check.cx(), check.cy(), 17., RAIL);
                } else {
                    self.c.round(check.inset(1.5), RAIL, 4.);
                }
                self.hit(area, action);
            }
            y += 31.;
        };
        input(
            Input::Microphone,
            if doc.mic {
                "Microphone"
            } else {
                "Microphone  ·  Off"
            },
            routing.microphone,
            doc.mic,
        );
        if routing.apps_only {
            for (i, app) in routing.apps.iter().enumerate() {
                input(Input::App(i), app_name(&app.path), app.tracks, doc.device);
            }
        } else {
            let selected = !doc.desktop_for_window && doc.app_audio().is_some();
            input(
                Input::Device,
                if selected {
                    "Selected app"
                } else {
                    "Desktop audio"
                },
                routing.device,
                doc.device,
            );
        }
        input(Input::Alerts, "Alert sounds", routing.alerts, true);
        let hint = if !doc.device {
            "Sound is off. Enable capture in Sound to include apps or desktop audio."
        } else if !routing.apps_only {
            "To separate music from game audio, choose Apps under Sound."
        } else if routing.apps.is_empty() {
            "No apps selected. Choose apps under Sound to add them here."
        } else {
            "For Twitch, put music on track 1 and game + mic on both 1 and 2."
        };
        self.c
            .fit_text(rect(r.x, r.y + 354., r.w, 29.), hint, 13., false, ACCENT);
    }

    fn track_outputs(&mut self, doc: &Studio, r: Rect) {
        self.c.fit_text(
            rect(r.x, r.y + 42., r.w, 28.),
            "Pick one track per output. With VOD off, Twitch saves the live mix.",
            13.5,
            false,
            MUTED,
        );
        let mut y = r.y + 78.;
        let mut empty = None;
        let mut row = |slot, label: &str, selected: Option<usize>, live: Option<usize>| {
            let vod = live.is_some();
            self.c.fill(rect(r.x, y, r.w, 1.), BORDER);
            self.c.fit_text(
                rect(r.x + if vod { 24. } else { 6. }, y, 190., 39.),
                label,
                13.5,
                !vod,
                if vod { MUTED } else { WHITE },
            );
            for i in usize::from(!vod)..=TRACKS {
                let t = i.checked_sub(1);
                let action = if vod {
                    Action::VodTrack(slot, t)
                } else {
                    Action::OutputTrack(slot, i - 1)
                };
                let area = rect(r.r() - (TRACKS + 1 - i) as f32 * 41., y + 5., 37., 29.);
                let on = t == selected;
                let disabled = if vod {
                    t == live
                } else {
                    doc.outputs
                        .streams
                        .get(slot)
                        .is_some_and(|d| d.vod_track() == t)
                };
                let label = if i == 0 {
                    "Off".to_owned()
                } else {
                    i.to_string()
                };
                self.c.round(
                    area,
                    if on {
                        ACCENT
                    } else if self.over(action) {
                        LIGHT
                    } else {
                        RAIL
                    },
                    6.,
                );
                self.c.centre(
                    area,
                    &label,
                    13.,
                    on,
                    if on {
                        RAIL
                    } else if disabled {
                        DIM
                    } else {
                        WHITE
                    },
                );
                if !disabled {
                    self.hit(area, action);
                }
            }
            if let Some(t) = selected.filter(|&t| doc.routing.assigned() & (1 << t) == 0) {
                empty = Some(t + 1);
            }
            y += 39.;
        };
        for (i, d) in doc
            .outputs
            .streams
            .iter()
            .enumerate()
            .filter(|(_, d)| d.site != 0)
        {
            let state = if d.paused { "Paused" } else { "Live" };
            row(
                i,
                &format!("{}  ·  {}  ·  {state}", i + 1, SITES[d.site]),
                Some(d.track),
                None,
            );
            if d.site == 1 {
                row(i, "Twitch VOD", d.vod_track(), Some(d.track));
            }
        }
        row(
            crate::outputs::RECORDING,
            "Recording & replay",
            Some(doc.outputs.record_track),
            None,
        );
        if doc.outputs.streams.iter().all(|d| d.site == 0) {
            self.c.fit_text(
                rect(r.x, y + 10., r.w, 30.),
                "Add a destination in Multistream to choose its live track here.",
                14.,
                false,
                WHITE,
            );
        }
        if let Some(track) = empty {
            self.c.fit_text(
                rect(r.x, r.y + 354., r.w, 29.),
                &format!("Track {track} has no sources. Add some in Tracks or it will be silent."),
                13.,
                true,
                RED,
            );
        } else if doc.outputs.streams.iter().any(|d| d.site == 1) {
            self.c.fit_text(
                rect(r.x, r.y + 354., r.w, 29.),
                "For live-only music, choose live 1 and VOD 2. Keep music off track 2.",
                13.,
                false,
                ACCENT,
            );
        }
    }

    fn app_mixer(&mut self, ui: &Editor, doc: &Studio, r: Rect) {
        let live = ui.page == Page::LiveAudio;
        let apps = &doc.routing.apps;
        if !doc.routing.apps_only || apps.is_empty() {
            let cx = r.cx();
            self.c.icon(Icon::Sliders, cx, r.y + 127., 32., ACCENT);
            self.c.centre(
                rect(r.x, r.y + 153., r.w, 31.),
                "Mix individual apps",
                18.,
                true,
                WHITE,
            );
            self.c.centre(
                rect(r.x, r.y + 187., r.w, 26.),
                "Adjust stream and recording levels without changing what you hear.",
                13.,
                false,
                MUTED,
            );
            if live {
                self.button(
                    rect(cx - 85., r.y + 230., 170., 36.),
                    Some(Icon::Sliders),
                    "Audio settings",
                    Action::Open(Page::Audio),
                    true,
                );
            } else {
                self.button(
                    rect(cx - 85., r.y + 230., 170., 36.),
                    Some(Icon::Plus),
                    "Choose apps",
                    Action::AudioList(AudioEndpoint::Apps),
                    true,
                );
                self.c.centre(
                    rect(r.x, r.y + 278., r.w, 25.),
                    "Selected apps replace desktop sound. Your mic stays separate.",
                    13.,
                    false,
                    MUTED,
                );
            }
            return;
        }
        let on = doc.device;
        self.c.fit_text(
            rect(r.x + 5., r.y + 42., r.w - 148., 32.),
            if !on {
                "App audio is off. Unmute All apps below."
            } else if live {
                "Live changes affect capture only."
            } else {
                "Stream & recording only  ·  Playback unchanged"
            },
            13.,
            false,
            if on { MUTED } else { RED },
        );
        if live {
            self.button(
                rect(r.r() - 136., r.y + 42., 136., 32.),
                None,
                "Audio settings",
                Action::Open(Page::Audio),
                false,
            );
        } else {
            self.button(
                rect(r.r() - 136., r.y + 42., 136., 32.),
                Some(Icon::Plus),
                "Choose apps",
                Action::AudioList(AudioEndpoint::Apps),
                false,
            );
        }
        let step = (249. / apps.len() as f32).min(60.);
        let track_x = r.x + (r.w * 0.39).min(227.);
        let track_width = r.r() - 83. - track_x;
        for (i, app) in apps.iter().enumerate() {
            let area = rect(r.x, r.y + 80. + step * i as f32, r.w, step - 3.);
            let cy = area.cy();
            let active = on && !app.muted;
            let name = app_name(&app.path);
            let tracks = (0..TRACKS)
                .filter(|t| app.tracks & (1 << t) != 0)
                .map(|t| (t + 1).to_string())
                .collect::<Vec<_>>()
                .join(" ");
            let subtitle = if app.muted {
                "Muted".to_owned()
            } else if tracks.is_empty() {
                "No tracks".to_owned()
            } else {
                let label = if app.tracks.count_ones() == 1 {
                    "Track"
                } else {
                    "Tracks"
                };
                format!("{label}  {tracks}")
            };
            self.c.round(area, RAIL, 7.);
            self.small(
                r.x + 19.,
                cy,
                if app.muted {
                    Icon::Silent
                } else {
                    Icon::Speaker
                },
                Action::AppMute(i),
                if app.muted {
                    RED
                } else if on {
                    ACCENT
                } else {
                    DIM
                },
            );
            self.c.fit_text(
                rect(r.x + 40., cy - 18., track_x - r.x - 53., 20.),
                name,
                13.5,
                true,
                if active { WHITE } else { MUTED },
            );
            self.c.fit_text(
                rect(r.x + 40., cy, track_x - r.x - 53., 17.),
                &subtitle,
                11.,
                false,
                if app.muted || tracks.is_empty() {
                    RED
                } else {
                    MUTED
                },
            );
            self.slider(
                rect(track_x, cy - 7., track_width, 4.),
                f32::from(app.gain) / 100.,
                active,
                Action::AppGain(i),
            );
            self.c.meter(
                i + 2,
                rect(track_x, cy + 8., track_width, 5.),
                if active { ui.app_peaks[i] } else { 0 },
                active,
            );
            self.c.right(
                r.r() - 10.,
                cy - 7.,
                &format!("{}%", app.gain),
                13.,
                true,
                if active { WHITE } else { MUTED },
            );
            self.c.right(
                r.r() - 10.,
                cy + 9.,
                &gain_label(app.gain),
                11.,
                false,
                MUTED,
            );
        }
        if apps.len() <= 3 {
            self.c.fit_text(
                rect(r.x + 6., r.y + 275., r.w - 12., 25.),
                if live {
                    "Use the speaker icons to mute apps without losing their levels."
                } else {
                    "Use Tracks and Outputs to send different apps to your stream and recording."
                },
                12.5,
                false,
                MUTED,
            );
        }
        self.c.fill(rect(r.x, r.y + 333., r.w, 1.), BORDER);
        let cy = r.y + 357.;
        self.small(
            r.x + 19.,
            cy,
            if on { Icon::Speaker } else { Icon::Silent },
            Action::Toggle(Toggle::Device),
            if on { ACCENT } else { RED },
        );
        self.c.text(r.x + 40., cy, "All apps", 14., true, WHITE);
        self.slider(
            rect(track_x, cy - 7., track_width, 4.),
            f32::from(doc.gains[0]) / 100.,
            on,
            Action::Gain(0),
        );
        self.c.meter(
            0,
            rect(track_x, cy + 8., track_width, 5.),
            if on { ui.peaks[0] } else { 0 },
            on,
        );
        self.c.right(
            r.r() - 10.,
            cy,
            &format!("{}%", doc.gains[0]),
            14.,
            true,
            if on { ACCENT } else { MUTED },
        );
    }

    pub(super) fn audio_properties(&mut self, ui: &Editor, doc: &Studio, x: f32, y: f32, w: f32) {
        if let Some(kind) = ui.audio_list {
            self.choices(ui, doc, x, y, w, kind);
            return;
        }
        let live = ui.page == Page::LiveAudio;
        let i = ui.audio_tab;
        let mic = i == 1;
        let on = if mic { doc.mic } else { doc.device };
        let row = |dy| rect(x, y + dy, w, 36.);
        let field = |dy| rect(x + 164., y + dy, w - 164., 36.);
        let window = doc.app_audio().is_some();
        let tabs = [0, APP_MIXER, 1, 2, 3];
        self.segments(
            row(0.),
            &["Sound", "App mixer", "Microphone", "Tracks", "Outputs"][..if live { 3 } else { 5 }],
            tabs.iter().position(|&n| n == i).unwrap_or(0),
            |index| Action::AudioTab(tabs[index]),
        );
        match i {
            APP_MIXER => return self.app_mixer(ui, doc, row(0.)),
            2 => return self.track_grid(doc, row(0.)),
            3 => return self.track_outputs(doc, row(0.)),
            _ => {}
        }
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
                && !doc.routing.apps_only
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
            let apps = doc.routing.apps_only;
            let app = !apps && window && !doc.desktop_for_window;
            let labels = ["Selected app", "Desktop", "Apps"];
            let mode = if apps {
                2
            } else if app {
                0
            } else {
                1
            };
            self.c
                .text(x + 8., y + 108., "Capture from", 14., false, WHITE);
            if !live {
                let start = usize::from(!window);
                self.segments(field(90.), &labels[start..], mode - start, |v| {
                    match v + start {
                        2 => Action::AudioList(AudioEndpoint::Apps),
                        n => Action::DesktopForWindow(n == 1),
                    }
                });
            } else {
                self.c.fit_text(field(90.), labels[mode], 14., true, WHITE);
            }
            if apps {
                let count = doc.routing.apps.len();
                self.c.text(
                    x + 8.,
                    y + 153.,
                    &format!(
                        "{count} {} selected",
                        if count == 1 { "app" } else { "apps" }
                    ),
                    14.,
                    false,
                    WHITE,
                );
                let names = doc
                    .routing
                    .apps
                    .iter()
                    .map(|a| app_name(&a.path))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.c.fit_text(
                    rect(x + 8., y + 172., w - 16., 36.),
                    if names.is_empty() {
                        "No apps selected. Desktop audio stays off."
                    } else {
                        &names
                    },
                    13.,
                    false,
                    if count == 0 { RED } else { MUTED },
                );
                if !live {
                    self.button(
                        field(135.),
                        Some(Icon::Plus),
                        "Choose apps",
                        Action::AudioList(AudioEndpoint::Apps),
                        false,
                    );
                }
            } else {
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
                        doc.app_audio().map_or("", |v| v.label()),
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
                        "Follows the first visible window. Use Apps to capture more than one."
                    } else {
                        "Includes notifications and music. Use Apps to separate sources."
                    },
                    13.,
                    false,
                    MUTED,
                );
            }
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
            self.button(
                row(342.),
                Some(Icon::Sliders),
                "Devices and tracks",
                Action::Open(Page::Audio),
                false,
            );
        } else if ui.live.is_some() {
            self.c.fit_text(
                row(342.),
                "Save settings to apply input changes to this capture.",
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
