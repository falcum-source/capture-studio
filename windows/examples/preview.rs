//! Render real studio controls headlessly. No media capture or network access.
use capture_studio::{
    draw::Canvas,
    editor::{Action, Editor, Page},
    studio::Studio,
};
fn main() {
    let dir = std::env::args().nth(1).expect("output directory");
    let mut ui = Editor::new(Studio::read("", || 1));
    for (name, w, h, page) in [
        ("studio", 1280, 800, Page::Studio),
        ("compact", 920, 580, Page::Studio),
        (
            "windows-menu",
            1280,
            800,
            Page::Menu(capture_studio::panels::WINDOWS_MENU),
        ),
        ("appearance", 1080, 660, Page::Appearance),
        ("preview", 980, 600, Page::View),
        (
            "recording",
            980,
            600,
            Page::Profile(capture_studio::outputs::RECORDING),
        ),
        ("audio", 980, 600, Page::Audio),
        ("audio-apps", 756, 512, Page::Audio),
        ("audio-mixer", 756, 512, Page::Audio),
        ("audio-tracks", 756, 512, Page::Audio),
        ("audio-outputs", 756, 512, Page::Audio),
        ("mic", 980, 600, Page::Audio),
        ("devices", 980, 600, Page::Audio),
        ("menu", 1024, 640, Page::Menu(4)),
        ("settings", 1130, 715, Page::Output),
        ("choose-service", 756, 512, Page::Output),
        ("tiktok-profile", 756, 512, Page::Profile(0)),
        ("tiktok-help", 756, 512, Page::Profile(0)),
        ("multi", 1150, 720, Page::Output),
        ("multi-vertical", 1150, 720, Page::Output),
        ("profile", 1150, 720, Page::Profile(2)),
        ("twitch-motion", 756, 512, Page::Profile(1)),
        ("tier", 756, 512, Page::Hardware),
        ("check", 756, 512, Page::Hardware),
        ("replay", 756, 512, Page::Replay),
        ("keys", 1150, 720, Page::Keys),
        ("scene-icon", 1150, 720, Page::SceneKeys(0)),
        ("sources", 1280, 800, Page::AddSource),
        ("sources-compact", 920, 560, Page::AddSource),
        ("webcam", 920, 560, Page::Targets),
        ("browser", 920, 560, Page::Browser),
        ("vertical", 1180, 720, Page::Studio),
        ("vertical-add", 920, 560, Page::AddSource),
        ("link-source", 920, 560, Page::HorizontalSources(0)),
        ("linked", 920, 560, Page::LayerOptions(0)),
        ("effects", 920, 560, Page::SourceEffects(0)),
        ("duplicate", 1180, 720, Page::Studio),
        ("overlays", 1180, 720, Page::Studio),
        ("simulation", 1440, 900, Page::Studio),
        (
            "chat-designer",
            920,
            560,
            Page::Audience(capture_studio::audience::Tab::ChatDesign),
        ),
        (
            "chat-motion",
            920,
            560,
            Page::Audience(capture_studio::audience::Tab::ChatDesign),
        ),
        (
            "chat",
            1180,
            720,
            Page::Audience(capture_studio::audience::Tab::Chat),
        ),
        (
            "tikfinity",
            980,
            600,
            Page::Audience(capture_studio::audience::Tab::TikFinity),
        ),
        (
            "accounts",
            920,
            560,
            Page::Audience(capture_studio::audience::Tab::Accounts),
        ),
        (
            "direct",
            920,
            560,
            Page::Audience(capture_studio::audience::Tab::Direct),
        ),
        (
            "on-stream",
            1180,
            720,
            Page::Audience(capture_studio::audience::Tab::Overlay),
        ),
        (
            "alerts",
            1280,
            800,
            Page::Audience(capture_studio::audience::Tab::Alerts),
        ),
        (
            "subscribers",
            980,
            600,
            Page::Audience(capture_studio::audience::Tab::Subscribers),
        ),
        (
            "media",
            1000,
            610,
            Page::Audience(capture_studio::audience::Tab::Overlay),
        ),
        ("updates", 1000, 610, Page::Updates),
        ("picker", 1000, 610, Page::Targets),
        ("windows", 1000, 610, Page::Targets),
        ("obs", 1000, 610, Page::Obs(capture_studio::obs::Tab::Home)),
        ("live", 1180, 715, Page::Studio),
        ("tiny-live", 850, 520, Page::Studio),
        ("live-menu", 1180, 715, Page::Studio),
        ("live-disabled", 1180, 715, Page::Studio),
        ("performance", 900, 560, Page::Performance),
        ("live-audio", 1000, 665, Page::LiveAudio),
    ] {
        let mut c = Canvas::new(w, h, 1.);
        if name == "alerts" {
            use capture_studio::audience::*;
            let data: serde_json::Value =
                serde_json::from_str(include_str!("../../fixtures/audience.json")).unwrap();
            let mut board = ui.audience.board.lock().unwrap();
            for msg in data["twitch"].as_array().unwrap().iter().filter_map(twitch) {
                board.apply(msg);
            }
            for event in youtube(&data["youtube"], 1, false)
                .messages
                .into_iter()
                .take(4)
            {
                board.apply(event);
            }
            board.channels = [
                Channel {
                    count: Some(26),
                    status: "Connected",
                },
                Channel {
                    count: Some(35),
                    status: "Connected",
                },
                Channel {
                    count: Some(900),
                    status: "Connected",
                },
                Channel::default(),
            ];
        }
        if name == "sources" {
            ui.open(Page::AddScene);
            ui.action(Action::Apply, "Gameplay");
            ui.open(Page::AddText);
            ui.action(Action::Apply, "Live from the studio");
        }
        if name == "vertical" {
            ui.action(Action::Layout(true), "");
        }
        if name == "vertical-add" {
            ui.action(Action::CanvasSide(1), "");
        }
        if name == "linked" {
            ui.action(Action::LinkHorizontal(0), "");
        }
        if name == "duplicate" {
            ui.open(Page::Studio);
            ui.action(Action::DuplicateSource(0), "");
            ui.open(Page::SourceEffects(0));
            ui.action(
                Action::SetEffects(
                    0,
                    capture_studio::studio::Effects {
                        opacity: 50,
                        saturation: 0,
                        blur: 50,
                    },
                ),
                "",
            );
            ui.doc.scene_mut().layers[0].positions[1].y = 0.6;
        }
        if name == "overlays" {
            ui.action(Action::CanvasSide(0), "");
            use capture_studio::studio::Feed;
            for position in &mut ui.doc.scene_mut().layers[0].positions {
                position.y = 0.24;
            }
            for feed in [Feed::Chat, Feed::Alerts] {
                ui.open(Page::AddSource);
                ui.action(Action::AddFeed(feed), "");
            }
        }
        if name == "windows-menu" || name == "compact" {
            ui.action(
                Action::SetTransition(capture_studio::transition::Transition::Move),
                "",
            );
        }
        ui.open(page);
        if name == "twitch-motion" {
            ui.action(Action::TwitchMotion, "");
        }
        if name == "chat-motion" {
            ui.audience.chat_section = 5;
            ui.doc.audience.chat_style.glass = true;
        }
        if name == "webcam" {
            ui.source_list = capture_studio::editor::SourceList::Webcams;
            ui.targets = vec!["Integrated camera".into(), "USB camera".into()];
        }
        if name == "simulation" {
            ui.action(Action::Simulate, "");
            ui.simulation_tick(std::time::Instant::now() + std::time::Duration::from_millis(500));
            ui.preview = capture_studio::editor::Preview::Visible;
        }
        if name.starts_with("audio-") {
            use capture_studio::{editor::AudioEndpoint, sound::routing::Input};
            ui.doc.outputs.example();
            ui.doc.mic = true;
            ui.draft = None;
            ui.open(Page::Audio);
            ui.set_audio_apps(
                [
                    "Game",
                    "Voice chat",
                    "Music",
                    "Browser",
                    "Media player",
                    "Video editor",
                ]
                .map(|name| format!(r"C:\Programs\{name}.exe"))
                .to_vec(),
            );
            ui.action(Action::AudioList(AudioEndpoint::Apps), "");
            for i in 0..if name == "audio-mixer" { 6 } else { 3 } {
                ui.action(Action::AudioPick(i), "");
            }
            if name != "audio-apps" {
                ui.action(Action::AudioBack, "");
                ui.action(Action::AudioTab(2), "");
                for source in [
                    Input::Microphone,
                    Input::App(0),
                    Input::App(1),
                    Input::Alerts,
                ] {
                    ui.action(Action::InputTrack(source, 1), "");
                }
                if name == "audio-outputs" {
                    ui.action(Action::AudioTab(3), "");
                    ui.action(Action::VodTrack(1, Some(1)), "");
                    ui.action(Action::OutputTrack(0, 1), "");
                }
                if name == "audio-mixer" {
                    ui.action(Action::AudioTab(capture_studio::editor::APP_MIXER), "");
                    let doc = ui.draft.as_mut().unwrap();
                    doc.device = true;
                    for (app, gain) in doc.routing.apps.iter_mut().zip([84, 72, 28, 60, 45, 92]) {
                        app.gain = gain;
                    }
                    doc.routing.apps[3].muted = true;
                    ui.app_peaks = [10758, 4381, 2011, 0, 842, 11953];
                    ui.peaks[0] = 14678;
                }
            }
            ui.doc = Studio::read("", || 1);
        }
        if matches!(name, "mic" | "devices") {
            ui.draft = None;
            ui.open(Page::Audio);
            ui.audio_tab = 1;
            ui.microphones = vec![
                (
                    "a".into(),
                    "Wave Link MicrophoneFX (Elgato Wave Link)".into(),
                ),
                ("b".into(), "USB Headset".into()),
            ];
            if name == "devices" {
                ui.action(
                    Action::AudioList(capture_studio::editor::AudioEndpoint::Microphone),
                    "",
                );
            }
        }
        ui.audience.advanced = name == "media";
        ui.audience.kind = if name == "media" { 1 } else { 0 };
        if name == "choose-service" {
            ui.action(Action::AddOutput, "");
        }
        if name == "tiktok-help" {
            ui.action(Action::TikTokHelp, "");
        }
        if name == "tiktok-profile" {
            ui.action(Action::Site(capture_studio::studio::TIKTOK), "");
            ui.action(Action::Orientation(true), "");
        }
        if name.starts_with("multi") {
            ui.open(Page::Hardware);
            ui.action(Action::Tier(2), "");
            ui.open(Page::Output);
            ui.action(Action::Example, "");
            ui.action(Action::StreamCanvas(name == "multi-vertical"), "");
        }
        if name == "check" {
            use capture_studio::check::{check, Hardware};
            let hw = Hardware {
                ram_mb: 16384,
                cores: 8,
                vram_mb: 8192,
                gpu: "Sample graphics card".into(),
                encoder: "Test H.264 hardware encoder".into(),
            };
            ui.report = Some(check(hw, ui.draft.as_ref().unwrap(), |g| g.len() < 3));
        }
        if name == "picker" {
            ui.current_target = Some(0);
            ui.targets = vec![
                "Primary display".into(),
                "Display at 2560, 0 · 1920 × 1080".into(),
            ];
        }
        if name == "windows" {
            ui.source_list = capture_studio::editor::SourceList::Windows;
            ui.targets = (1..=15).map(|i| format!("Example window {i}")).collect();
            ui.current_target = None;
            ui.target_offset = 6;
        }
        if name.contains("live") {
            use capture_studio::live::{Live, Mode};
            ui.doc.replay = 3;
            ui.doc.mic = true;
            let mut live = Live::new(Mode::Record, &ui.doc);
            live.started = true;
            live.seconds = 182;
            live.kbps = 7600;
            live.buffered = 60;
            ui.live = Some(live);
            ui.preview = capture_studio::editor::Preview::Visible;
            ui.video_status
                .fill(capture_studio::editor::VideoStatus::Ready(16. / 9.));
            if name == "live-menu" {
                ui.render(&mut c);
                ui.preview_menu(440., 180.);
            } else if name == "live-disabled" {
                ui.action(Action::TogglePreview, "");
            }
        }
        if name == "performance" {
            let p = &mut ui.performance;
            p.cpu = Some(4.3);
            p.memory_mb = Some(81);
            p.encoder = "Example hardware encoder".into();
            p.formats = 2;
            p.heat = Some(72);
            p.seconds = 180;
            p.rate = 10500;
            p.average = 9900;
            for (i, t) in p.targets.iter_mut().enumerate() {
                t.active = true;
                t.connected = i != 2;
                t.kbps = if t.connected { 5500 } else { 0 };
            }
        }
        if ui.draft.is_some() {
            c = Canvas::new(756, 512, 1.);
        }
        ui.render(&mut c);
        if name == "effects" {
            let r = ui.area(Action::Blur(0)).unwrap();
            ui.press(Action::Blur(0), r.x + 0.05 * r.w, r.cy());
            ui.render(&mut c);
            c.pixels.save_png(format!("{dir}/blur-drag.png")).unwrap();
            ui.finish_drag();
            ui.render(&mut c);
        }
        if name == "chat-motion" {
            ui.audience.chat_section = 0;
            ui.doc.audience.chat_style.glass = false;
        }
        if name == "simulation" {
            use capture_studio::panels::{Command, Panel};
            for p in [Panel::Chat, Panel::Events] {
                ui.doc.panels.apply(Command::Dock(p));
            }
            let mut docks = Canvas::new(1760, 900, 1.);
            ui.render(&mut docks);
            docks
                .pixels
                .save_png(format!("{dir}/audience-docks.png"))
                .unwrap();
            let chat = ui.panel_row.slots[Panel::Chat as usize].unwrap();
            let (stack, _) = ui
                .panel_row
                .drop_at(Panel::Events, chat.cx(), chat.y + 6.)
                .unwrap();
            ui.action(Action::PanelCommand(stack), "");
            ui.render(&mut docks);
            for (divider, dx, dy) in [
                (
                    capture_studio::panels::Divider::Column(Panel::Events),
                    -80.,
                    0.,
                ),
                (
                    capture_studio::panels::Divider::Rows(Panel::Events, Panel::Chat),
                    0.,
                    -110.,
                ),
            ] {
                let action = Action::Divider(divider);
                let grip = ui.area(action).unwrap();
                assert!(ui.press(action, grip.cx(), grip.cy()));
                ui.motion(grip.cx() + dx, grip.cy() + dy);
                ui.finish_drag();
                ui.render(&mut docks);
            }
            docks
                .pixels
                .save_png(format!("{dir}/audience-stacked.png"))
                .unwrap();
            ui.doc.panels.apply(Command::Reset);
            ui.preview = capture_studio::editor::Preview::Paused;
        }
        c.pixels.save_png(format!("{dir}/{name}.png")).unwrap();
        if name == "tiktok-help" {
            ui.open(Page::Studio);
        }
        if name == "live-disabled" {
            ui.action(Action::TogglePreview, "");
        }
    }
}
