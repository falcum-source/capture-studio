use capture_studio::{
    draw::Canvas,
    editor::{Action, Editor, Effect, Field, Page, Toggle},
    studio::Studio,
    transform::{Handle, SourceId},
};

#[test]
fn editor_resizes_clamps_and_exports_transparent_frames() {
    let mut ui = Editor::new(Studio::default());
    let mut canvas = Canvas::new(920, 580, 1.);
    ui.open(Page::AddText);
    assert_eq!(ui.action(Action::Apply, "Channel name"), Effect::Persist);
    ui.render(&mut canvas);
    let layer = ui.layer_frames[0][0].visible;
    assert!(ui.press(Action::Select(SourceId::Layer(0)), layer.cx(), layer.cy()));
    ui.motion(9999., 9999.);
    ui.drag = None;
    ui.render(&mut canvas);
    assert!((ui.layer_frames[0][0].visible.r() - ui.stages[0].r()).abs() < 0.1);
    assert!((ui.layer_frames[0][0].visible.b() - ui.stages[0].b()).abs() < 0.1);
    let overlay = ui.overlay(false).unwrap().unwrap();
    assert_eq!(overlay.pixel(0, 0).unwrap().alpha(), 0);
    assert_eq!(overlay.pixel(1279, 719).unwrap().alpha(), 255);
    ui.action(Action::Lock(0), "");
    assert!(!ui.press(
        Action::Resize(Handle::BottomRight),
        ui.stages[0].r(),
        ui.stages[0].b()
    ));
    ui.action(Action::Visible(0), "");
    assert!(ui.overlay(false).unwrap().is_none());
}
#[test]
fn video_pickers_keep_their_filter_and_separate_overlay_limit() {
    use capture_studio::{editor::SourceList, studio::MAX_OVERLAYS};
    for (width, height, scale) in [(920, 560, 1.), (1392, 840, 1.5)] {
        let mut ui = Editor::new(Studio::default());
        let mut canvas = Canvas::new(width, height, scale);
        assert_eq!(
            ui.action(Action::ChangeSource(0), ""),
            Effect::Targets(SourceList::Displays)
        );
        assert_eq!(
            ui.doc.scene().layers[0].video().unwrap().kind,
            SourceList::Displays
        );
        for i in 0..MAX_OVERLAYS {
            ui.open(Page::AddText);
            ui.action(Action::Apply, &format!("Caption {i}"));
        }
        for list in [
            SourceList::Displays,
            SourceList::Windows,
            SourceList::Devices,
            SourceList::Webcams,
        ] {
            ui.open(Page::AddSource);
            ui.render(&mut canvas);
            assert!(ui.area(Action::Picture).is_none());
            assert!(ui.area(Action::Open(Page::AddText)).is_none());
            let browse = Action::Browse(list);
            let row = ui.area(browse).unwrap();
            assert_eq!(ui.hit(row.cx(), row.cy()), Some(browse));
            assert_eq!(ui.action(browse, ""), Effect::Targets(list));
            assert_eq!(list.app_audio(), list == SourceList::Windows);
            ui.source_list = list;
            ui.targets.clear();
            ui.open(Page::Targets);
            ui.render(&mut canvas);
            let refresh = ui.area(browse).expect("refresh the same kind of source");
            assert_eq!(ui.hit(refresh.cx(), refresh.cy()), Some(browse));
            ui.targets.push("Test".to_owned());
            ui.render(&mut canvas);
            assert!(ui.area(Action::Target(0)).is_some());
            assert!(ui.area(Action::ToggleCursor).is_none());
            ui.action(Action::Close, "");
            assert_eq!(ui.doc.scene().layers.len(), MAX_OVERLAYS + 1);
        }
        ui.open(Page::AddSource);
        ui.render(&mut canvas);
        assert!(ui.area(Action::Browse(SourceList::Browser)).is_some());
    }
}

#[test]
fn all_nine_source_rows_fit_and_are_clickable() {
    use capture_studio::{editor::SourceList::*, studio::Feed};
    for (w, h, scale) in [(920, 560, 1.), (1380, 840, 1.5)] {
        let mut ui = Editor::new(Studio::default());
        let mut c = Canvas::new(w, h, scale);
        ui.open(Page::AddSource);
        ui.render(&mut c);
        let mut bottom = ui.area(Action::Close).unwrap().b();
        for action in [
            Action::Browse(Displays),
            Action::Browse(Windows),
            Action::Browse(Devices),
            Action::Browse(Webcams),
            Action::Browse(Browser),
            Action::Picture,
            Action::Open(Page::AddText),
            Action::AddFeed(Feed::Chat),
            Action::AddFeed(Feed::Alerts),
        ] {
            let row = ui.area(action).unwrap();
            assert!(row.y >= bottom && row.b() < h as f32 / scale);
            assert_eq!(ui.hit(row.cx(), row.cy()), Some(action));
            assert_eq!(ui.hit(row.r() - 13., row.cy()), Some(action));
            bottom = row.b();
        }
    }
}

fn input(kind: capture_studio::editor::SourceList) -> capture_studio::studio::VideoSource {
    capture_studio::studio::VideoSource {
        kind,
        device: "test".into(),
        name: kind.label().into(),
        session: None,
    }
}

#[test]
fn adding_each_kind_keeps_all_existing_sources_and_edits_only_one_row() {
    use capture_studio::editor::SourceList::*;
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(920, 560, 1.);
    for i in 0..capture_studio::studio::MAX_OVERLAYS {
        ui.open(Page::AddText);
        ui.action(Action::Apply, &format!("Caption {i}"));
    }
    for kind in [Devices, Webcams, Browser, Windows, Displays] {
        let before = ui.doc.scene().layers.clone();
        ui.open(Page::AddSource);
        ui.action(Action::Browse(kind), "");
        assert!(ui.select_target(input(kind)));
        ui.render(&mut c);
        assert_eq!(ui.page, Page::Studio);
        assert_eq!(ui.selected, Some(SourceId::Video(0)));
        assert_eq!(ui.doc.scene().layers[1..], before);
        assert_eq!(ui.doc.scene().layers[0].name(), kind.label());
        ui.open(Page::LayerOptions(0));
        ui.render(&mut c);
        let row = ui.area(Action::ChangeSource(0)).unwrap();
        assert_eq!(ui.hit(row.cx(), row.cy()), Some(Action::ChangeSource(0)));
        let result = ui.action(Action::ChangeSource(0), "");
        if kind == Browser {
            assert_eq!(ui.page, Page::Browser);
        } else {
            assert_eq!(result, Effect::Targets(kind));
            ui.open(Page::Targets);
            assert_eq!(ui.action(Action::Browse(kind), ""), Effect::Targets(kind));
        }
        let mut replacement = input(kind);
        replacement.name = "Replacement".into();
        assert!(ui.select_target(replacement));
        assert_eq!(ui.doc.scene().layers[1..], before);
        assert_eq!(ui.doc.scene().layers[0].name(), "Replacement");
    }
}

#[test]
fn browser_requires_a_web_address_and_cancel_keeps_the_current_source() {
    use capture_studio::editor::{browser_url, SourceList, URL_LIMIT};
    let mut ui = Editor::new(Studio::default());
    ui.open(Page::AddSource);
    ui.action(Action::Browse(SourceList::Browser), "");
    assert_eq!(ui.page, Page::Browser);
    for invalid in [
        "",
        "not a URL",
        "file:///C:/test",
        "javascript:alert(1)",
        "https://user:pass@example.org",
        "https://example.org/\nabc",
    ] {
        assert_eq!(ui.action(Action::Apply, invalid), Effect::Redraw);
        assert!(ui.error && !ui.finding_sources);
    }
    assert!(browser_url(&format!("https://example.org/{}", "a".repeat(URL_LIMIT))).is_none());
    let url = "https://example.org/overlay?id=123#track";
    assert_eq!(ui.action(Action::Apply, url), Effect::OpenBrowser);
    assert_eq!(ui.action(Action::Apply, url), Effect::None);
    ui.action(Action::Close, "");
    assert_eq!(
        ui.doc.scene().layers[0].video().unwrap().kind,
        SourceList::Displays
    );
    assert!(!ui.finding_sources);
    assert!(!serde_json::to_string(&ui.doc).unwrap().contains(url));
    ui.select_target(input(SourceList::Browser));
    ui.action(Action::ChangeSource(0), "");
    assert_eq!(ui.page, Page::Browser);
    assert_eq!(
        ui.action(Action::Apply, " http://localhost:8000/ "),
        Effect::OpenBrowser
    );
    assert!(ui.doc.app_audio().is_some());
}

#[test]
fn sheets_intercept_input_and_cancel_is_lossless() {
    let mut ui = Editor::new(Studio::default());
    let mut canvas = Canvas::new(1150, 720, 1.25);
    ui.open(Page::Output);
    ui.open(Page::Profile(0));
    ui.action(Action::Site(3), "");
    ui.render(&mut canvas);
    assert!(ui.area(Action::Field(Field::Key)).is_some());
    assert!(ui.area(Action::Open(Page::AddSource)).is_none());
    ui.open(Page::Hardware);
    ui.action(Action::Tier(2), "");
    ui.open(Page::Replay);
    ui.action(Action::Replay(7), "");
    ui.open(Page::Audio);
    ui.action(Action::Toggle(Toggle::Mic), "");
    ui.action(Action::Toggle(Toggle::Strong), "");
    ui.open(Page::Hardware);
    ui.action(Action::Tier(0), "");
    let draft = ui.draft.as_ref().unwrap();
    assert_eq!(draft.replay, 3);
    assert!(!draft.strong);
    ui.action(Action::Close, "");
    assert_eq!(ui.doc.replay, 0);
    assert!(!ui.doc.mic);
    assert_eq!(ui.doc.outputs.streams[0].site, 0);
}
#[test]
fn scenes_and_sources_survive_restart() {
    let mut ui = Editor::new(Studio::default());
    ui.open(Page::AddScene);
    ui.action(Action::Apply, "Gameplay");
    for name in ["Front", "Back"] {
        ui.open(Page::AddText);
        ui.action(Action::Apply, name);
    }
    ui.action(Action::Move(0, false), "");
    let saved = serde_json::to_string(&ui.doc).unwrap();
    let doc = Studio::read(&saved, || panic!());
    assert_eq!(doc.scenes.len(), 2);
    assert_eq!(doc.scene().name, "Gameplay");
    assert_eq!(doc.scene().layers[0].name(), "Front");
}

#[test]
fn horizontal_is_always_present_and_portrait_has_its_own_positions() {
    let mut ui = Editor::new(Studio::default());
    let mut canvas = Canvas::new(1180, 720, 1.);
    ui.open(Page::AddText);
    ui.action(Action::Apply, "Live from the studio");
    ui.action(Action::Layout(true), "");
    ui.action(Action::CanvasSide(1), "");
    ui.action(Action::LinkHorizontal(0), "");
    ui.render(&mut canvas);
    let [wide, tall] = ui.stages;
    assert!((wide.w / wide.h - 16. / 9.).abs() < 0.0001);
    assert!((tall.w / tall.h - 9. / 16.).abs() < 0.0001);
    assert_eq!(wide.h, tall.h);
    assert!(tall.x > wide.r());
    let bounds = ui.layer_frames[1][0].visible;
    let before = ui.doc.scene().layers[0].positions;
    ui.side = 1;
    assert!(ui.press(Action::Select(SourceId::Layer(0)), bounds.cx(), bounds.cy()));
    ui.motion(tall.cx(), tall.cy());
    ui.drag = None;
    let after = ui.doc.scene().layers[0].positions;
    assert_eq!(before[0], after[0]);
    assert_ne!(before[1], after[1]);
    ui.action(Action::Layout(false), "");
    ui.render(&mut canvas);
    assert_eq!(ui.stages[1].w, 0.);
    assert_eq!(ui.side, 0);
    assert_eq!(ui.doc.scene().layers[0].positions, after);
    let vertical = ui.overlay(true).unwrap().unwrap();
    assert_eq!((vertical.width(), vertical.height()), (720, 1280));
}
#[test]
fn formats_save_independently_and_follow_the_selected_recording() {
    let mut ui = Editor::new(Studio::default());
    ui.open(Page::Hardware);
    ui.action(Action::Tier(2), "");
    ui.open(Page::Output);
    ui.action(Action::Example, "");
    let draft = ui.draft.as_ref().unwrap();
    assert!(draft.vertical);
    let groups = draft.groups();
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].quality.width, 2560);
    assert_eq!(groups[0].recording, Some(0));
    assert_eq!(groups[2].quality.width, 1080);
    assert_eq!(groups[2].quality.height, 1920);
    ui.open(Page::Profile(0));
    ui.action(Action::Resolution(1080), "");
    ui.action(Action::Bitrate(-18_000), "");
    ui.open(Page::Profile(3));
    ui.action(Action::Follow(Some(2)), "");
    let draft = ui.draft.take().unwrap();
    assert_eq!(draft.groups().len(), 2);
    assert_eq!(draft.groups()[0].slots, vec![0, 1]);
    assert_eq!(draft.groups()[1].recording, Some(0));
    let doc = Studio::read(&serde_json::to_string(&draft).unwrap(), || panic!());
    assert_eq!(doc.outputs, draft.outputs);
    assert_ne!(
        doc.outputs.streams[0].credential(0),
        doc.outputs.streams[2].credential(2)
    );
    ui.doc = doc;
    ui.open(Page::Studio);
    ui.action(Action::Layout(false), "");
    assert!(!ui.doc.outputs.local().vertical);
    assert!(!ui.doc.vertical);
}

#[test]
fn checking_is_opt_in_and_review_is_cancellable() {
    use capture_studio::check::{check, Hardware};
    let mut ui = Editor::new(Studio::default());
    let mut canvas = Canvas::new(920, 560, 1.);
    ui.open(Page::Output);
    click_setting(&mut ui, &mut canvas, Action::Open(Page::Hardware));
    assert!(!ui.checking);
    assert_eq!(
        click_setting(&mut ui, &mut canvas, Action::CheckPc),
        Effect::CheckPc
    );
    assert_eq!(ui.page, Page::Hardware);
    assert!(ui.checking);
    let hw = Hardware {
        ram_mb: 16384,
        cores: 8,
        vram_mb: 8192,
        encoder: "Test".into(),
        gpu: "Test".into(),
    };
    ui.report = Some(check(hw, &ui.doc, |_| true));
    ui.checking = false;
    ui.render(&mut canvas);
    assert_eq!(ui.draft.as_ref().unwrap().tier, 0);
    assert!(ui.area(Action::Recommend).is_some());
    click_setting(&mut ui, &mut canvas, Action::Recommend);
    assert_eq!(ui.page, Page::Hardware);
    assert_eq!(ui.draft.as_ref().unwrap().tier, 2);
    assert_eq!(
        click_setting(&mut ui, &mut canvas, Action::Apply),
        Effect::ApplySettings
    );
    ui.action(Action::Close, "");
    assert_eq!(ui.doc.tier, 0);
}

#[test]
fn shortcuts_reject_duplicates_and_follow_the_scene() {
    use capture_studio::keys::*;
    let mut ui = Editor::new(Studio::default());
    ui.open(Page::AddScene);
    ui.action(Action::Apply, "Gameplay");
    ui.open(Page::SceneKeys(1));
    ui.action(Action::SceneIcon(1), "");
    ui.action(Action::Listen(SCENES + 1), "");
    ui.assign(Binding { mods: 0, key: 65 });
    assert!(ui.error);
    ui.assign(ui.doc.shortcuts.actions[REPLAY].unwrap());
    assert!(ui.error);
    ui.assign(Binding { mods: 2, key: 49 });
    assert!(!ui.error);
    ui.doc = ui.draft.take().unwrap();
    assert_eq!(ui.doc.target_scene(NEXT), Some(0));
    assert_eq!(ui.doc.target_scene(PREVIOUS), Some(0));
    assert_eq!(ui.doc.target_scene(SCENES + 1), Some(1));
    ui.open(Page::SceneOptions);
    ui.action(Action::Duplicate, "");
    assert_eq!(ui.doc.scene().icon, 1);
    assert_eq!(ui.doc.scene().shortcut, None);
    ui.doc.scenes.remove(0);
    ui.doc.normalise();
    let data = serde_json::to_string(&ui.doc).unwrap();
    let doc = Studio::read(&data, || panic!());
    assert_eq!(doc.scenes[0].shortcut.unwrap().label(), "Ctrl + 1");
    assert!(doc.scenes[1].shortcut.is_none());
}

#[test]
fn preview_context_menu_and_button_work_idle_and_through_each_capture_mode() {
    use capture_studio::{
        editor::{Preview, VideoStatus},
        live::{Live, Mode},
    };
    for mode in [
        None,
        Some(Mode::Record),
        Some(Mode::Stream),
        Some(Mode::Buffer),
    ] {
        let mut ui = Editor::new(Studio::default());
        ui.doc.vertical = true;
        ui.doc.replay = 2;
        ui.selected = Some(SourceId::Video(0));
        ui.live = mode.map(|m| Live::new(m, &ui.doc));
        let mut c = Canvas::new(1380, 840, 1.5);
        let original = serde_json::to_string(&ui.doc).unwrap();
        let toggle = Action::TogglePreview;
        for side in 0..2 {
            ui.preview = Preview::Visible;
            ui.video_status.fill(VideoStatus::Ready(16. / 9.));
            ui.render(&mut c);
            assert!(ui.area(toggle).is_none());
            let stage = ui.stages[side];
            let region = ui.preview_area;
            let controls = ui.area(Action::Gain(1)).unwrap();
            assert!(!ui.preview_menu(controls.cx(), controls.cy()));
            if mode.is_some() {
                assert!(ui.hit(stage.cx(), stage.cy()).is_none());
                assert!(ui.area(Action::Resize(Handle::TopRight)).is_none());
                assert!(ui.area(Action::Stop).is_some());
            }
            assert!(ui.preview_menu(stage.cx(), stage.cy()));
            ui.render(&mut c);
            assert!(ui.preview_overlays(&c)[side].unwrap().popup.is_some());
            assert_eq!(ui.hit(controls.cx(), controls.cy()), Some(Action::Close));
            assert_eq!(ui.action(Action::Close, ""), Effect::Redraw);
            assert!(ui.doc.preview);

            assert!(ui.preview_menu(region.r() - 1., region.b() - 1.));
            ui.render(&mut c);
            let item = ui.area(toggle).unwrap();
            assert!(item.r() <= region.r() && item.b() <= region.b());
            assert_eq!(ui.hit(item.cx(), item.cy()), Some(toggle));
            assert_eq!(ui.action(toggle, ""), Effect::Persist);
            assert_eq!(ui.page, Page::Studio);
            ui.render(&mut c);
            assert_eq!(ui.preview_overlays(&c), [None, None]);
            assert!(ui.preview_config().is_none());
            assert_eq!(ui.preview_area, region);
            assert_eq!(ui.area(Action::Gain(1)), Some(controls));
            assert_eq!(ui.live.as_ref().map(|l| l.mode), mode);
            assert!(!Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || 0).preview);

            let button = ui.area(toggle).unwrap();
            assert!(region.contains(button.cx(), button.cy()));
            if side == 1 {
                assert!(ui.preview_menu(region.x + 2., region.y + 2.));
                ui.render(&mut c);
                assert_ne!(ui.area(toggle), Some(button));
            }
            let enable = ui.area(toggle).unwrap();
            assert_eq!(ui.hit(enable.cx(), enable.cy()), Some(toggle));
            assert_eq!(ui.action(toggle, ""), Effect::Persist);
            assert_eq!(ui.page, Page::Studio);
            ui.render(&mut c);
            assert_eq!(ui.stages[side], stage);
            assert_eq!(ui.live.as_ref().map(|l| l.mode), mode);
            assert_eq!(serde_json::to_string(&ui.doc).unwrap(), original);
        }
    }
}

#[test]
fn capture_keeps_preview_mute_and_replay_available() {
    use capture_studio::{
        editor::Toggle,
        live::{Live, Mode},
    };
    let mut ui = Editor::new(Studio::default());
    ui.doc.replay = 1;
    let mut c = Canvas::new(850, 520, 1.);
    ui.render(&mut c);
    assert!(ui.area(Action::Open(Page::LayerOptions(0))).is_some());
    assert!(ui.area(Action::Start(Mode::Record)).is_some());
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    ui.live.as_mut().unwrap().buffered = 5;
    ui.render(&mut c);
    assert!(ui.area(Action::Stop).is_some() && ui.area(Action::SaveReplay).is_some());
    assert!(ui.area(Action::Start(Mode::Record)).is_none());
    assert!(ui.stages[0].w > 0.);
    assert!(ui.area(Action::Layout(true)).is_none());
    assert_eq!(ui.action(Action::Open(Page::Output), ""), Effect::None);
    assert_eq!(ui.action(Action::Toggle(Toggle::Mic), ""), Effect::Persist);
    assert!(ui.doc.mic);
    ui.action(Action::Open(Page::LiveAudio), "");
    assert!(ui.draft.is_none());
    ui.render(&mut c);
    ui.action(Action::AudioTab(1), "");
    ui.render(&mut c);
    assert!(ui.area(Action::Suppression(1)).is_some());
    assert!(ui.area(Action::Suppression(2)).is_none());
}

#[test]
fn manual_update_controls_follow_state_and_are_disabled_during_capture() {
    use capture_studio::{
        live::{Live, Mode},
        updates::{Command, Release, State},
    };
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(920, 560, 1.);
    ui.render(&mut c);
    assert!(ui.area(Action::Open(Page::Updates)).is_none());
    ui.open(Page::View);
    ui.render(&mut c);
    assert!(ui.area(Action::Open(Page::Updates)).is_some());
    ui.action(Action::Open(Page::Updates), "");
    let r = Release {
        size: 1000000,
        version: "2.0.0".into(),
        digest: String::new(),
        address: String::new(),
    };
    for (state, expected) in [
        (State::Idle, Some(Command::Check)),
        (State::Checking, None),
        (State::Available(r.clone()), Some(Command::Download)),
        (State::Downloading, None),
        (State::Ready(r), Some(Command::Install)),
        (State::Error("Network unavailable"), Some(Command::Check)),
    ] {
        ui.updates = state;
        ui.render(&mut c);
        for cmd in [Command::Check, Command::Download, Command::Install] {
            assert_eq!(
                ui.area(Action::Update(cmd)).is_some(),
                expected == Some(cmd)
            );
        }
    }
    ui.action(Action::Close, "");
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    ui.render(&mut c);
    assert!(ui.area(Action::Open(Page::Updates)).is_none());
    assert_eq!(ui.action(Action::Open(Page::Updates), ""), Effect::None);
    assert_eq!(
        ui.action(Action::Update(Command::Install), ""),
        Effect::None
    );
}

#[test]
fn gpu_editor_keeps_both_canvases_clear_for_video_and_the_source_control_accessible() {
    use capture_studio::editor::Preview;
    for (w, h, scale) in [(920, 560, 1.), (1392, 840, 1.5), (2552, 1415, 1.25)] {
        let mut ui = Editor::new(Studio::read(r#"{"vertical":true}"#, || 0));
        assert!(ui.doc.preview);
        ui.action(Action::Layout(true), "");
        let mut canvas = Canvas::new(w, h, scale);
        ui.preview = Preview::Visible;
        ui.video_status
            .fill(capture_studio::editor::VideoStatus::Ready(16. / 9.));
        ui.render(&mut canvas);
        for stage in ui.stages {
            let [x, y, right, bottom] = canvas.bounds_px(stage.fit(16. / 9.));
            assert!(right > x && bottom > y);
            for row in y..bottom {
                let start = (row * w + x) as usize;
                assert!(canvas.pixels.pixels()[start..start + (right - x) as usize]
                    .iter()
                    .all(|p| p.alpha() == 0));
            }
        }
        let settings = ui.area(Action::Open(Page::View)).unwrap();
        assert_eq!(
            ui.hit(settings.cx(), settings.cy()),
            Some(Action::Open(Page::View))
        );
        let base = ui.area(Action::Open(Page::LayerOptions(0))).unwrap();
        assert_eq!(
            ui.hit(base.cx(), base.cy()),
            Some(Action::Open(Page::LayerOptions(0)))
        );
        ui.open(Page::AddText);
        ui.action(Action::Apply, "Overlay");
        ui.action(Action::CanvasSide(1), "");
        ui.action(Action::LinkHorizontal(0), "");
        ui.render(&mut canvas);
        for side in 0..=1 {
            let r = ui.layer_frames[side][0].visible;
            assert_eq!(
                ui.hit(r.cx(), r.cy()),
                Some(Action::Select(SourceId::Layer(0)))
            );
            assert_ne!(
                canvas
                    .pixels
                    .pixel((r.cx() * scale) as u32, (r.cy() * scale) as u32)
                    .unwrap()
                    .alpha(),
                0
            );
        }
        assert_eq!(ui.action(Action::TogglePreview, ""), Effect::Persist);
        let doc = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || 0);
        assert!(!doc.preview);
        assert_eq!(doc.scene().layers.len(), 2);
    }
}

#[test]
fn live_preview_survives_menu_hover_settings_navigation_and_close() {
    use capture_studio::editor::Preview;
    for (w, h, scale) in [(1268, 787, 1.), (1902, 1181, 1.5)] {
        let mut ui = Editor::new(Studio::default());
        let mut c = Canvas::new(w, h, scale);
        ui.preview = Preview::Visible;
        ui.video_status
            .fill(capture_studio::editor::VideoStatus::Ready(16. / 9.));
        let config = ui.preview_config().unwrap();
        ui.render(&mut c);
        let stages = ui.stages;
        let [left, top, right, bottom] = c.bounds_px(stages[0]);
        let clear = |c: &Canvas| c.pixels.pixel(right - 10, bottom - 10).unwrap().alpha();
        for i in 0..5 {
            ui.action(Action::Open(Page::Menu(i)), "");
            ui.render(&mut c);
            assert_eq!(ui.preview_config(), Some(config));
            assert_eq!(ui.stages, stages);
            assert_eq!(clear(&c), 0);
            let [Some(menu), None] = ui.preview_overlays(&c) else {
                panic!("missing menu {i}")
            };
            let [x, y, r, b] = menu.bounds;
            assert_eq!(menu.popup, Some(menu.bounds));
            assert!(left <= x && top <= y && r < right && b < bottom);
            assert!(r - x <= (200. * scale) as u32);
            assert_eq!(
                c.pixels.pixel((x + r) / 2, (y + b) / 2).unwrap().alpha(),
                255
            );
        }
        let item = Action::Open(Page::Profile(capture_studio::outputs::RECORDING));
        let r = ui.area(item).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(item));
        let sample = |c: &Canvas| {
            c.pixels
                .pixel(((r.x + 6.) * scale) as u32, (r.cy() * scale) as u32)
                .unwrap()
        };
        let before = sample(&c);
        let menu = ui.preview_overlays(&c);
        ui.hover = Some(item);
        ui.render(&mut c);
        assert_eq!(ui.preview_overlays(&c), menu);
        assert_ne!(before, sample(&c));
        c.erase_px(menu[0].unwrap().bounds);
        assert_eq!(sample(&c).alpha(), 0);
        assert_eq!(c.pixels.pixel(10, 10).unwrap().alpha(), 255);
        for page in [
            Page::View,
            Page::Profile(capture_studio::outputs::RECORDING),
            Page::Output,
            Page::Audio,
            Page::Replay,
            Page::Keys,
            Page::Appearance,
            Page::Hardware,
            Page::Updates,
            Page::Performance,
        ] {
            ui.action(Action::Open(page), "");
            ui.render_workspace(&mut c);
            if ui.draft.is_some() {
                ui.render(&mut Canvas::new(756, 512, 1.));
                assert_eq!(ui.preview_overlays(&c), [None, None]);
                assert_eq!(clear(&c), 0);
            } else {
                assert!(ui.preview_overlays(&c)[0].unwrap().popup.is_some());
                assert_eq!(clear(&c), 165);
            }
            assert_eq!(ui.stages, stages);
            assert_eq!(ui.preview_config(), Some(config));
            assert!(ui.preview == Preview::Visible);
            assert!(ui.area(Action::Open(Page::LayerOptions(0))).is_none());
            let close = ui.area(Action::Close).unwrap();
            assert_eq!(ui.hit(close.cx(), close.cy()), Some(Action::Close));
        }
        ui.action(Action::Close, "");
        ui.render(&mut c);
        assert_eq!(ui.preview_overlays(&c), [None, None]);
        assert_eq!(ui.preview_config(), Some(config));
        assert!(ui.preview == Preview::Visible);
        assert_eq!(clear(&c), 0);
    }
}

#[test]
fn preview_overlays_restore_both_canvases_after_popup_changes() {
    use capture_studio::editor::Preview;
    let mut ui = Editor::new(Studio::default());
    ui.action(Action::Layout(true), "");
    ui.open(Page::AddText);
    ui.action(Action::Apply, "Live layer");
    ui.preview = Preview::Visible;
    ui.video_status
        .fill(capture_studio::editor::VideoStatus::Ready(16. / 9.));
    let mut c = Canvas::new(1520, 964, 1.25);
    ui.render(&mut c);
    let original = c.pixels.data().to_vec();
    let studio = ui.preview_overlays(&c);
    for page in [
        Page::Menu(4),
        Page::Updates,
        Page::Audience(capture_studio::audience::Tab::Overlay),
        Page::View,
        Page::Audio,
        Page::Appearance,
        Page::Studio,
    ] {
        ui.open(page);
        ui.render_workspace(&mut c);
        let overlays = ui.preview_overlays(&c);
        for (stage, overlay) in ui.stages.iter().zip(overlays) {
            let overlay = overlay.unwrap();
            let [left, top, right, bottom] = c.bounds_px(*stage);
            assert_eq!(overlay.bounds, [left, top, right, bottom]);
            if let Some([l, t, r, b]) = overlay.popup {
                assert!(left <= l && l < r && r <= right && top <= t && t < b && b <= bottom);
            }
            if page == Page::Studio {
                for row in top..bottom {
                    let range =
                        ((row * 1520 + left) * 4) as usize..((row * 1520 + right) * 4) as usize;
                    assert_eq!(c.pixels.data()[range.clone()], original[range]);
                }
            }
        }
        match page {
            Page::Studio | Page::View | Page::Audio | Page::Appearance => {
                assert_eq!(overlays, studio)
            }
            Page::Menu(4) | Page::Updates => assert!(
                overlays[0].unwrap().popup.is_some() && overlays[1].unwrap().popup.is_none()
            ),
            _ => assert!(overlays.iter().all(|area| area.unwrap().popup.is_some())),
        }
    }
}

#[test]
fn preview_uses_saved_options_through_capture() {
    use capture_studio::{
        editor::Preview,
        live::{Live, Mode},
    };
    let mut ui = Editor::new(Studio::default());
    let initial = ui.preview_config().unwrap();
    ui.preview = Preview::Visible;
    ui.video_status
        .fill(capture_studio::editor::VideoStatus::Ready(16. / 9.));
    ui.open(Page::View);
    for action in [Action::PreviewSize(720), Action::ToggleCursor] {
        ui.action(action, "");
        assert!(ui.preview == Preview::Visible);
        assert_eq!(ui.preview_config(), Some(initial));
    }
    ui.action(Action::Close, "");
    assert!(ui.preview == Preview::Visible);
    assert_eq!(ui.preview_config(), Some(initial));
    let save = |ui: &mut Editor, action| {
        ui.open(Page::View);
        ui.action(action, "");
        assert_eq!(ui.action(Action::Apply, ""), Effect::ApplySettings);
        ui.doc = ui.draft.take().unwrap();
        ui.open(Page::Studio);
    };
    save(&mut ui, Action::Layout(true));
    assert_eq!(ui.preview_config(), Some(initial));
    assert_eq!(ui.preview_config().unwrap().fps, 60);
    save(&mut ui, Action::PreviewSize(720));
    assert_eq!(ui.preview_config().unwrap().lines, 720);
    save(&mut ui, Action::ToggleCursor);
    assert_ne!(ui.preview_config().unwrap().cursor, initial.cursor);
    assert_eq!(ui.action(Action::TogglePreview, ""), Effect::Persist);
    assert!(ui.preview_config().is_none());
    ui.open(Page::Menu(4));
    assert!(ui.preview_config().is_none());
    ui.open(Page::Studio);
    ui.action(Action::TogglePreview, "");
    let saved = ui.preview_config().unwrap();
    for mode in [Mode::Record, Mode::Stream, Mode::Buffer] {
        ui.live = Some(Live::new(mode, &ui.doc));
        ui.open(Page::Performance);
        assert_eq!(ui.preview_config(), Some(saved));
    }
}

#[test]
fn cursor_setting_belongs_to_preview_and_applies_to_capture_after_save() {
    let mut ui = Editor::new(Studio::read(r#"{"preview":false}"#, || 0));
    assert!(ui.doc.cursor);
    let mut c = Canvas::new(756, 512, 1.);
    ui.open(Page::View);
    click_setting(&mut ui, &mut c, Action::ToggleCursor);
    assert!(ui.doc.cursor);
    assert_eq!(
        click_setting(&mut ui, &mut c, Action::Apply),
        Effect::ApplySettings
    );
    let doc = Studio::read(&serde_json::to_string(ui.preview_doc()).unwrap(), || 0);
    assert!(!doc.cursor && !doc.preview);
}

#[test]
fn disabling_preview_keeps_its_space_scene_contents_and_controls() {
    use capture_studio::live::Mode;
    for (w, h, scale) in [(920, 560, 1.), (1200, 736, 1.), (2560, 1440, 1.25)] {
        let mut ui = Editor::new(Studio::default());
        let mut c = Canvas::new(w, h, scale);
        ui.open(Page::AddText);
        ui.action(Action::Apply, "On screen");
        ui.render(&mut c);
        let old_rows = ui.rows;
        let area = ui.preview_area;
        let controls = ui.area(Action::Start(Mode::Record));
        let old_overlay = ui.overlay(false).unwrap().unwrap();
        assert_eq!(ui.action(Action::TogglePreview, ""), Effect::Persist);
        ui.render(&mut c);
        assert!(ui.stages.iter().all(|r| r.w == 0.));
        assert_eq!(ui.rows, old_rows);
        assert_eq!(ui.preview_area, area);
        assert_eq!(ui.area(Action::Start(Mode::Record)), controls);
        assert!(ui.layer_frames.iter().all(Vec::is_empty));
        let button = ui.area(Action::TogglePreview).unwrap();
        assert_eq!(button.cx(), area.cx());
        assert_eq!(
            ui.hit(button.cx(), button.cy()),
            Some(Action::TogglePreview)
        );
        assert_eq!(
            ui.overlay(false).unwrap().unwrap().data(),
            old_overlay.data()
        );
        for a in [
            Action::Open(Page::View),
            Action::Start(Mode::Record),
            Action::Open(Page::AddSource),
            Action::Open(Page::LayerOptions(0)),
            Action::Gain(1),
            Action::Open(Page::LayerOptions(1)),
            Action::Select(SourceId::Layer(0)),
        ] {
            let r = ui.area(a).unwrap();
            assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
            if a == Action::Select(SourceId::Layer(0)) {
                assert!(ui.press(a, r.cx(), r.cy()));
                assert_eq!(ui.finish_source_drag(r.cx(), r.cy() + 2.), None);
                assert_eq!(ui.selected, Some(SourceId::Layer(0)));
            }
        }
        ui.action(Action::TogglePreview, "");
        ui.render(&mut c);
        assert!(ui.stages[0].w > 0.);
        assert_eq!(ui.rows, old_rows);
    }
}

#[test]
fn failed_display_exclusion_and_restore_are_both_retried() {
    use capture_studio::editor::WindowVisibility;
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut state = WindowVisibility::default();
    state.sync(false, false, start, |_| panic!());
    state.sync(true, false, start, |_| false);
    assert!(state.warning().is_some() && state != WindowVisibility::Hidden);
    state.sync(true, false, start, |_| panic!());
    state.sync(true, false, start + Duration::from_secs(1), |hide| hide);
    assert!(state.warning().is_none() && state == WindowVisibility::Hidden);
    state.sync(true, false, start, |_| panic!());
    state.sync(false, false, start, |_| false);
    assert!(state.warning().is_some() && state != WindowVisibility::Hidden);
    state.sync(false, true, start, |hide| !hide);
    assert!(state == WindowVisibility::Visible && state.warning().is_none());
    state.sync(true, false, start, |_| false);
    state.sync(false, false, start, |hide| !hide);
    assert!(state == WindowVisibility::Visible);
}

#[test]
fn studio_is_visible_by_default_and_view_preferences_are_independent() {
    use capture_studio::editor::Preview;
    let mut ui = Editor::new(Studio::read(r#"{"cursor":false}"#, || 0));
    let mut c = Canvas::new(920, 560, 1.);
    assert!(ui.doc.preview && !ui.doc.hide_on_primary);
    ui.preview = Preview::Failed;
    ui.render(&mut c);
    let r = ui.area(Action::RetryPreview).unwrap();
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(Action::RetryPreview));
    assert_eq!(ui.action(Action::RetryPreview, ""), Effect::Redraw);
    assert!(ui.preview == Preview::Paused);
    ui.open(Page::Output);
    ui.render(&mut c);
    let r = ui.area(Action::Open(Page::View)).unwrap();
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(Action::Open(Page::View)));
    ui.open(Page::View);
    ui.render(&mut c);
    assert!(ui.area(Action::TogglePreview).is_none());
    let a = Action::HideOnPrimary;
    let r = ui.area(a).unwrap();
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
    assert_eq!(ui.action(a, ""), Effect::Redraw);
    let doc = Studio::read(
        &serde_json::to_string(ui.draft.as_ref().unwrap()).unwrap(),
        || 0,
    );
    assert!(doc.hide_on_primary && doc.preview && !doc.cursor);
    ui.action(Action::Close, "");
    assert!(ui.doc.preview && !ui.doc.hide_on_primary);
}

#[test]
fn preview_settings_and_microphone_are_separate_from_output_profiles() {
    let mut ui = Editor::new(Studio::read(r#"{"tier":2}"#, || 0));
    let before = ui.doc.outputs.local();
    ui.microphones = vec![
        ("mic-1".into(), "Studio USB".into()),
        ("mic-2".into(), "Headset".into()),
    ];
    let mut c = Canvas::new(920, 560, 1.);
    ui.render(&mut c);
    let settings = Action::Open(Page::View);
    let r = ui.area(settings).unwrap();
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(settings));
    assert_eq!(
        r.w,
        ui.area(Action::Start(capture_studio::live::Mode::Record))
            .unwrap()
            .w
    );
    assert!(ui.area(Action::Chat).is_none());
    assert!(ui.area(Action::Events).is_none());
    ui.open(Page::View);
    ui.render(&mut c);
    for a in [Action::PreviewSize(720), Action::Open(Page::Audio)] {
        let r = ui.area(a).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
        ui.action(a, "");
    }
    ui.action(
        Action::AudioList(capture_studio::editor::AudioEndpoint::Microphone),
        "",
    );
    ui.action(Action::AudioPick(2), "");
    let draft = ui.draft.as_ref().unwrap();
    assert_eq!(ui.preview_config().unwrap().fps, 60);
    assert_eq!(ui.microphone_label(draft), "Studio USB");
    let saved = Studio::read(&serde_json::to_string(draft).unwrap(), || 0);
    assert_eq!(saved.microphone, "mic-1");
    assert_eq!(saved.preview_lines, 720);
    assert_eq!(saved.outputs.local(), before);
    ui.action(Action::Close, "");
    assert_eq!(ui.preview_config().unwrap().fps, 60);
    assert!(ui.doc.microphone.is_empty());
}

#[test]
fn target_pages_only_accept_visible_rows_and_cancel_keeps_the_active_kind() {
    use capture_studio::editor::SourceList::{Devices, Displays, Webcams, Windows};
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(920, 560, 1.);
    for (active, list) in [
        (Displays, Windows),
        (Windows, Displays),
        (Devices, Webcams),
        (Webcams, Devices),
    ] {
        ui.open(Page::AddSource);
        ui.select_target(input(active));
        assert_eq!(
            ui.action(Action::ChangeSource(0), ""),
            Effect::Targets(active)
        );
        ui.source_list = list;
        ui.open(Page::Targets);
        ui.finding_sources = true;
        ui.render(&mut c);
        assert!(ui.area(Action::Browse(list)).is_none());
        ui.action(Action::Close, "");
        assert!(!ui.finding_sources && ui.targets.is_empty());
        ui.targets = (0..14).map(|id| format!("Source {id}")).collect();
        ui.open(Page::Targets);
        for (start, forward) in [
            (0, true),
            (6, true),
            (12, true),
            (12, false),
            (6, false),
            (0, false),
        ] {
            ui.render(&mut c);
            assert_eq!(ui.target_offset, start);
            assert!(ui.area(Action::ToggleCursor).is_none());
            assert!(ui.area(Action::Browse(list)).is_some());
            assert_eq!(ui.area(Action::MoreTargets(false)).is_some(), start > 0);
            assert_eq!(ui.area(Action::MoreTargets(true)).is_some(), start < 12);
            for id in 0..14 {
                let shown = (start..start + 6).contains(&id);
                let action = Action::Target(id);
                assert_eq!(ui.area(action).is_some(), shown);
                if let Some(row) = ui.area(action) {
                    assert_eq!(ui.hit(row.cx(), row.cy()), Some(action));
                }
                assert_eq!(
                    ui.action(action, ""),
                    if shown {
                        Effect::Target(id)
                    } else {
                        Effect::None
                    }
                );
            }
            ui.action(Action::MoreTargets(forward), "");
        }
        ui.action(Action::Close, "");
        assert_eq!(ui.action(Action::Target(0), ""), Effect::None);
        assert_eq!(
            ui.action(Action::ChangeSource(0), ""),
            Effect::Targets(active)
        );
    }
}

#[test]
fn appearance_is_a_reversible_draft_and_never_changes_exported_artwork() {
    use capture_studio::editor::StyleSlider::{Darkness, Text, Transparency};
    let mut ui = Editor::new(Studio::read(r#"{"tier":1,"preview":true}"#, || 0));
    ui.open(Page::AddText);
    ui.action(Action::Apply, "Live title");
    let original = ui.overlay_at(640, 360).unwrap().unwrap();
    let default = ui.appearance();
    for (width, height, scale) in [(920, 560, 1.), (1288, 784, 1.4), (850, 520, 0.9)] {
        let mut c = Canvas::new(width, height, scale);
        ui.open(Page::View);
        ui.render(&mut c);
        let open = Action::Open(Page::Appearance);
        let area = ui.area(open).unwrap();
        assert_eq!(ui.hit(area.cx(), area.cy()), Some(open));
        ui.action(open, "");
        ui.render(&mut c);
        for action in [
            Action::Accent(3),
            Action::Typeface(1),
            Action::Rounded,
            Action::Frosted(true),
        ] {
            let r = ui.area(action).unwrap();
            assert_eq!(ui.hit(r.cx(), r.cy()), Some(action));
            ui.action(action, "");
        }
        for kind in [Transparency, Darkness, Text] {
            let a = Action::Style(kind);
            let r = ui.area(a).unwrap();
            assert!(ui.press(a, r.cx(), r.cy()));
            if kind == Text {
                ui.motion(r.x - 5., r.cy());
                assert_eq!(ui.appearance().scale, 80);
                ui.motion(r.r() + 5., r.cy());
            }
            ui.drag = None;
        }
        ui.render(&mut c);
        let style = ui.appearance();
        assert_eq!(
            (style.transparency, style.darkness, style.scale),
            (50, 50, 140)
        );
        assert_eq!(
            (style.font, style.accent, style.rounded_controls),
            (1, 3, true)
        );
        let saved = Studio::read(
            &serde_json::to_string(ui.draft.as_ref().unwrap()).unwrap(),
            || 0,
        );
        assert!(style.frosted);
        assert_eq!(saved.appearance, style);
        let loaded = Editor::new(saved);
        assert_eq!(
            loaded.overlay_at(640, 360).unwrap().unwrap().data(),
            original.data()
        );
        let mut styled = Canvas::new(640, 360, 1.);
        styled.style = style;
        let bounds = styled.bounds();
        loaded.draw_layer(&mut styled, bounds, 0, 0);
        assert_eq!(styled.pixels.data(), original.data());
        assert_eq!(styled.style, style);
        ui.action(Action::ResetAppearance, "");
        assert_eq!(ui.appearance(), default);
        ui.action(Action::Rounded, "");
        ui.action(Action::Close, "");
        assert_eq!(ui.appearance(), default);
    }
}

#[test]
fn opening_and_closing_settings_preserves_the_editor_backdrop() {
    use capture_studio::draw::{BASE, CARD, RAIL, WHITE};
    use capture_studio::studio::Backdrop::{Acrylic, Clear, Opaque};

    let mut canvas = Canvas::new(4, 4, 1.);
    for (transparency, frosted, expected, alpha) in [
        (0, true, Opaque, 255),
        (50, false, Clear, 128),
        (50, true, Acrylic, 128),
        (100, true, Acrylic, 0),
    ] {
        let mut ui = Editor::new(Studio::read("{}", || 0));
        ui.doc.appearance.transparency = transparency;
        ui.doc.appearance.frosted = frosted;
        for action in [
            None,
            Some(Action::Open(Page::Appearance)),
            Some(Action::Close),
        ] {
            if let Some(action) = action {
                ui.action(action, "");
            }
            assert_eq!(ui.draft.is_some(), matches!(action, Some(Action::Open(_))));
            canvas.style = ui.appearance();
            canvas.backdrop = canvas.style.backdrop();
            assert_eq!(canvas.backdrop, expected);
            for bg in [BASE, CARD, RAIL] {
                canvas.clear(bg);
                assert_eq!(canvas.pixels.pixel(0, 0).unwrap().alpha(), alpha);
            }
            assert_eq!(canvas.opacity(WHITE), 255);
        }
    }
}

#[test]
fn glass_uses_premultiplied_surfaces_with_an_opaque_fallback() {
    use capture_studio::draw::{rect, BASE, BORDER, CARD, DIALOG, RAIL};
    let mut c = Canvas::new(100, 100, 1.);
    // If Windows rejects Acrylic, even the most transparent setting must
    // leave a solid workspace behind the controls.
    c.style.frosted = true;
    c.style.transparency = 100;
    for bg in [BASE, CARD, RAIL] {
        c.clear(bg);
        assert_eq!(c.pixels.pixel(0, 0).unwrap().alpha(), 255);
    }
    c.style.frosted = false;
    c.style.transparency = 50;
    c.backdrop = capture_studio::studio::Backdrop::Clear;
    c.clear(BASE);
    c.border(rect(5., 5., 90., 90.), CARD, BORDER);
    assert_eq!(c.pixels.pixel(0, 0).unwrap().alpha(), 128);
    assert_eq!(c.pixels.pixel(50, 50).unwrap().alpha(), 128);
    assert_eq!((c.opacity(RAIL), c.opacity(DIALOG)), (128, 255));
    c.style.transparency = 0;
    c.clear(BASE);
    assert_eq!(c.pixels.pixel(0, 0).unwrap().alpha(), 255);
    let doc = Studio::read(
        r#"{"appearance":{"accent":99,"scale":250,"glass":234,"font":88,"darkness":171}}"#,
        || 0,
    );
    let s = doc.appearance;
    assert_eq!(
        (s.accent, s.scale, s.transparency, s.font, s.darkness),
        (5, 140, 100, 2, 100)
    );
}

#[test]
fn mixer_routes_page_by_flow_and_survive_restart() {
    use capture_studio::editor::{AudioEndpoint::*, SourceList};
    let mut ui = Editor::new(Studio::default());
    ui.doc.tier = 1;
    ui.select_target(input(SourceList::Windows));
    ui.microphones = (0..8)
        .map(|i| (format!("in{i}"), format!("Wave Link input {i}")))
        .collect();
    ui.outputs = (0..8)
        .map(|i| (format!("out{i}"), format!("Wave Link playback {i}")))
        .collect();
    let mut c = Canvas::new(850, 520, 1.);
    for a in [
        Action::Open(Page::Menu(4)),
        Action::Open(Page::Audio),
        Action::DesktopForWindow(true),
        Action::AudioList(Desktop),
        Action::AudioMore(true),
        Action::AudioPick(8),
        Action::AudioTab(1),
        Action::Toggle(Toggle::Mic),
        Action::AudioList(Microphone),
        Action::AudioMore(true),
        Action::AudioPick(9),
        Action::AudioList(Listen),
        Action::AudioPick(2),
        Action::Suppression(0),
        Action::Suppression(1),
        Action::Suppression(2),
        Action::TestLevels,
    ] {
        ui.render(&mut c);
        let r = ui.area(a).unwrap_or_else(|| panic!("missing {a:?}"));
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
        assert!(r.y >= 0. && r.b() <= 520.);
        if a == Action::AudioMore(true) {
            assert_eq!(ui.action(Action::AudioPick(8), ""), Effect::None);
        }
        let result = ui.action(a, "");
        if a == Action::TestLevels {
            assert_eq!(result, Effect::TestLevels);
        }
    }
    let draft = ui.draft.as_ref().unwrap();
    assert_eq!(ui.endpoint_label(draft, Desktop), "Wave Link playback 6");
    assert_eq!(ui.endpoint_label(draft, Microphone), "Wave Link input 7");
    assert!(draft.clean && draft.strong && draft.mic && draft.desktop_for_window);
    let saved = Studio::read(&serde_json::to_string(draft).unwrap(), || panic!());
    assert_eq!(saved.desktop_output, "out6");
    assert_eq!(saved.microphone, "in7");
    assert_eq!(saved.listen_output.as_deref(), Some("out0"));
    assert!(saved.desktop_for_window);
    ui.outputs.clear();
    assert_eq!(ui.endpoint_label(&saved, Desktop), "Device unavailable");
    ui.action(Action::AudioList(Listen), "");
    ui.action(Action::AudioPick(0), "");
    assert_eq!(
        ui.draft.as_ref().unwrap().listen_output.as_deref(),
        Some("")
    );
    ui.action(Action::AudioList(Listen), "");
    ui.action(Action::AudioPick(1), "");
    assert_eq!(ui.draft.as_ref().unwrap().listen_output, None);
    ui.action(Action::Close, "");
    assert!(!ui.doc.desktop_for_window && ui.doc.microphone.is_empty());
}

#[test]
fn studio_meters_follow_enabled_inputs_without_video_or_recording() {
    use capture_studio::sound::{Mixer, Peaks, SAMPLES};
    let mut ui = Editor::new(Studio::default());
    ui.doc.preview = false;
    ui.doc.mic = true;
    ui.doc.gains = [100, 50];
    let mut mixer = Mixer::default();
    let levels = Peaks::default();
    let mut canvas = Canvas::new(1280, 800, 1.);
    let mut desktop = [0; SAMPLES];
    let mut mic = [0; SAMPLES];
    desktop[123] = 16384;
    mic[400] = -8192;
    mixer.mix(desktop, mic, ui.meter_settings().unwrap());
    levels.add(mixer.peaks);
    ui.peaks = levels.read();
    assert_eq!(ui.peaks, [16384, 4096]);
    ui.render(&mut canvas);
    let active = canvas.pixels.clone();

    ui.peaks = levels.read();
    assert_eq!(ui.peaks, [0, 0]);
    ui.render(&mut canvas);
    for i in 0..2 {
        // Only the bar follows the input. The dB label follows the fader.
        let slider = ui.area(Action::Gain(i)).unwrap();
        let y = (slider.cy() - 17.) as u32;
        let x = slider.cx() as u32;
        assert_ne!(active.pixel(x, y), canvas.pixels.pixel(x, y));
        let right = slider.r() as u32;
        for row in y - 6..=y + 6 {
            for col in right - 50..right + 5 {
                assert_eq!(active.pixel(col, row), canvas.pixels.pixel(col, row));
            }
        }
    }

    let slider = ui.area(Action::Gain(0)).unwrap();
    assert!(ui.press(Action::Gain(0), slider.cx(), slider.cy()));
    ui.drag = None;
    ui.render(&mut canvas);
    let y = (slider.cy() - 17.) as u32;
    let right = slider.r() as u32;
    assert!((right - 50..right).any(|x| active.pixel(x, y) != canvas.pixels.pixel(x, y)));

    ui.action(Action::Toggle(Toggle::Device), "");
    mixer.mix(desktop, mic, ui.meter_settings().unwrap());
    assert_eq!(mixer.peaks, [0, 4096]);
    ui.action(Action::Toggle(Toggle::Mic), "");
    assert!(ui.meter_settings().is_none());
}

#[test]
fn meter_bars_respond_immediately_and_skip_stale_frames() {
    let mut ui = Editor::new(Studio::default());
    assert!(!ui.update_meters([1, 2], 0));
    assert!(ui.update_meters([32768, 128], 0));
    assert_eq!(ui.peaks, [32768, 128]);
    assert!(ui.update_meters([100, 16384], 0));
    assert_eq!(ui.peaks, [16384, 16384]);
    assert!(ui.update_meters([100, 16384], 2));
    assert_eq!(ui.peaks, [2048, 16384]);
    assert!(ui.update_meters([100, 33], u64::MAX));
    assert_eq!(ui.peaks, [100, 33]);
    assert!(ui.update_meters([0, 32], 0));
    assert_eq!(ui.peaks, [0; 2]);
}

#[test]
fn meter_strip_updates_match_full_paints() {
    use capture_studio::{editor::Preview, studio::Backdrop};
    for (w, h, scale, preview, backdrop) in [
        (1268, 787, 1., true, Backdrop::Acrylic),
        (920, 560, 1., false, Backdrop::Opaque),
        (1520, 964, 1.25, true, Backdrop::Clear),
        (1392, 840, 1.5, true, Backdrop::Opaque),
    ] {
        let mut ui = Editor::new(Studio::default());
        ui.doc.mic = true;
        ui.doc.preview = preview;
        ui.doc.gains = [1, 0];
        ui.preview = Preview::Visible;
        ui.doc.appearance.transparency = 38;
        ui.doc.appearance.rounded_controls = scale > 1.;
        let mut partial = Canvas::new(w, h, scale);
        let mut full = Canvas::new(w, h, scale);
        partial.backdrop = backdrop;
        full.backdrop = backdrop;
        ui.render_workspace(&mut partial);
        for peaks in [[32767, 16384], [1, 127], [0, 0]] {
            ui.peaks = peaks;
            for (i, peak) in peaks.into_iter().enumerate() {
                let [l, t, r, b] = partial.repaint_meter(i, peak).unwrap();
                let slider = ui.area(Action::Gain(i)).unwrap();
                assert!(r as f32 <= (slider.r() - 50.) * scale);
                assert!((b - t) as f32 <= (9. * scale).ceil());
                assert!((r - l) * (b - t) < w * h / 20);
                assert_eq!(partial.repaint_meter(i, peak), None);
            }
            ui.render_workspace(&mut full);
            if let Some(pos) = partial
                .pixels
                .data()
                .iter()
                .zip(full.pixels.data())
                .position(|(a, b)| a != b)
            {
                let p = pos as u32 / 4;
                panic!("{w} × {h}, {peaks:?} mismatch at {}, {}", p % w, p / w);
            }
        }
        ui.open(Page::Menu(4));
        ui.render_workspace(&mut partial);
        assert_eq!(partial.repaint_meter(0, 100), None);
    }
}

#[test]
fn meter_updates_follow_the_visible_audio_tab_and_leave_other_controls_alone() {
    use capture_studio::live::{Live, Mode};
    for live in [false, true] {
        let mut ui = Editor::new(Studio::default());
        ui.doc.mic = true;
        if live {
            ui.live = Some(Live::new(Mode::Record, &ui.doc));
            ui.open(Page::LiveAudio);
        } else {
            ui.open(Page::Audio);
            ui.testing_audio = true;
        }
        let (w, h) = if live { (1200, 720) } else { (756, 512) };
        let mut partial = Canvas::new(w, h, 1.);
        let mut full = Canvas::new(w, h, 1.);
        for i in [1, 0] {
            ui.audio_tab = i;
            ui.peaks = [0; 2];
            ui.render(&mut partial);
            assert_eq!(partial.repaint_meter(1 - i, 4567), None);
            ui.peaks[i] = 12345;
            let [l, t, r, b] = partial.repaint_meter(i, ui.peaks[i]).unwrap();
            ui.render(&mut full);
            for y in t..b {
                for x in l..r {
                    assert_eq!(partial.pixels.pixel(x, y), full.pixels.pixel(x, y));
                }
            }
            if !live {
                assert!(partial.pixels.data() == full.pixels.data());
            }
        }
    }
}

#[test]
fn idle_meters_yield_to_settings_tests_and_capture() {
    use capture_studio::live::{Live, Mode};
    let mut ui = Editor::new(Studio::default());
    assert!(ui.meter_settings().unwrap().device);
    ui.action(Action::Mixer(1), "");
    assert!(ui.meter_settings().is_none());
    ui.testing_audio = true;
    assert!(ui.meter_settings().is_none());
    ui.action(Action::Toggle(Toggle::Mic), "");
    let test = ui.meter_settings().unwrap();
    assert!(test.mic && !test.device);
    ui.testing_audio = false;
    ui.action(Action::Close, "");
    assert!(!ui.meter_settings().unwrap().mic);
    for mode in [Mode::Record, Mode::Stream, Mode::Buffer] {
        ui.live = Some(Live::new(mode, &ui.doc));
        assert!(ui.meter_settings().is_none());
    }
    ui.live = None;
    assert!(ui.meter_settings().unwrap().device);
}

#[test]
fn mixer_gears_open_correct_track_cancel_gain_and_lock_live_devices() {
    use capture_studio::{
        editor::AudioEndpoint,
        live::{Live, Mode},
    };
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(850, 520, 1.);
    for i in [0, 1] {
        ui.render(&mut c);
        let gear = ui.area(Action::Mixer(i)).unwrap();
        assert_eq!(ui.hit(gear.cx(), gear.cy()), Some(Action::Mixer(i)));
        ui.action(Action::Mixer(i), "");
        assert_eq!(ui.audio_tab, i);
        if i == 1 {
            ui.action(Action::Toggle(Toggle::Mic), "");
        }
        ui.render(&mut c);
        let r = ui.area(Action::Gain(i)).unwrap();
        assert!(ui.press(Action::Gain(i), r.cx(), r.cy()));
        ui.motion(r.cx(), r.cy());
        ui.drag = None;
        assert_eq!(ui.draft.as_ref().unwrap().gains[i], 50);
        ui.action(Action::Close, "");
        assert_eq!(ui.doc.gains[i], 100);
    }
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    ui.action(Action::Mixer(1), "");
    ui.render(&mut c);
    assert_eq!(ui.page, Page::LiveAudio);
    for a in [
        Action::AudioList(AudioEndpoint::Microphone),
        Action::AudioList(AudioEndpoint::Listen),
        Action::DesktopForWindow(true),
        Action::TestLevels,
    ] {
        assert!(ui.area(a).is_none());
        assert_eq!(ui.action(a, ""), Effect::None);
    }
}

#[test]
fn existing_profiles_upgrade_square_and_frost_is_independent() {
    use capture_studio::studio::{Appearance, Backdrop};
    let mut style = Appearance::default();
    assert_eq!(style.backdrop(), Backdrop::Opaque);
    assert!(!style.frosted && !style.rounded_controls);
    style = Studio::read(
        r#"{"appearance":{"rounded":true,"glass":42,"darkness":65,"font":1}}"#,
        || 0,
    )
    .appearance;
    assert!(!style.rounded_controls);
    assert_eq!(
        (style.transparency, style.darkness, style.font),
        (42, 65, 1)
    );
    assert_eq!(style.backdrop(), Backdrop::Clear);
    style.frosted = true;
    assert_eq!(style.backdrop(), Backdrop::Acrylic);
    style.transparency = 0;
    assert_eq!(style.backdrop(), Backdrop::Opaque);
    assert!(style.frosted);
    style.transparency = 100;
    style.frosted = false;
    assert_eq!(style.backdrop(), Backdrop::Clear);
    let mut canvas = Canvas::new(4, 4, 1.);
    canvas.style = style;
    use capture_studio::draw::{BASE, CARD, DIALOG, RAIL, WHITE};
    for mode in [Backdrop::Clear, Backdrop::Acrylic] {
        canvas.backdrop = mode;
        for (amount, alpha) in [(0, 255), (25, 191), (50, 128), (75, 64), (100, 0)] {
            canvas.style.transparency = amount;
            for tint in [0, 50, 100] {
                canvas.style.darkness = tint;
                for bg in [BASE, CARD, RAIL] {
                    canvas.clear(bg);
                    let pixel = canvas.pixels.pixel(0, 0).unwrap();
                    assert_eq!(pixel.alpha(), alpha);
                    assert!(
                        pixel.red() <= alpha && pixel.blue() <= alpha && pixel.green() <= alpha
                    );
                    if tint == 100 {
                        assert_eq!(canvas.ink(bg), 0);
                    }
                }
                assert_eq!((canvas.opacity(WHITE), canvas.opacity(DIALOG)), (255, 255));
            }
        }
    }
}

#[test]
fn compact_docks_and_menus_fit_at_minimum_size_and_scaled_dpi() {
    use capture_studio::{
        draw::{rect, BORDER, CARD},
        live::Mode,
        studio::Backdrop,
    };
    let mut ui = Editor::new(Studio::default());
    for (width, height, scale) in [(850, 520, 1.), (1380, 840, 1.5), (1920, 1080, 1.25)] {
        let mut c = Canvas::new(width, height, scale);
        for preview in [true, false] {
            ui.doc.preview = preview;
            ui.open(Page::Studio);
            ui.render(&mut c);
            assert!(ui.rows >= 5);
            for a in [
                Action::Open(Page::Menu(0)),
                Action::Open(Page::Menu(4)),
                Action::Gain(0),
                Action::Gain(1),
                Action::Mixer(0),
                Action::Mixer(1),
                Action::Open(Page::View),
                Action::Start(Mode::Record),
                Action::Open(Page::Menu(capture_studio::panels::WINDOWS_MENU)),
            ] {
                let r = ui.area(a).unwrap_or_else(|| panic!("missing {a:?}"));
                assert!(r.x >= 0. && r.r() <= c.bounds().w && r.y >= 0. && r.b() <= c.bounds().h);
                assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
            }
            ui.open(Page::Menu(4));
            ui.render(&mut c);
            let r = ui.area(Action::Open(Page::Updates)).unwrap();
            assert_eq!(ui.hit(r.cx(), r.cy()), Some(Action::Open(Page::Updates)));
        }
    }
    let mut c = Canvas::new(120, 120, 1.);
    c.backdrop = Backdrop::Clear;
    for rounded in [false, true] {
        c.style.rounded_controls = rounded;
        c.pixels.data_mut().fill(0);
        c.border(rect(5., 5., 100., 100.), CARD, BORDER);
        assert_eq!(c.pixels.pixel(6, 6).unwrap().alpha(), 255);
    }
}

#[test]
fn wave_link_routes_survive_reordering_missing_endpoints_and_default_changes() {
    use capture_studio::{
        editor::{AudioEndpoint::*, SourceList},
        sound::{Routes, Settings},
    };
    let mut ui = Editor::new(Studio::default());
    ui.select_target(input(SourceList::Windows));
    ui.microphones = vec![
        ("stream-mix".into(), "Wave Link Stream".into()),
        ("mic-fx".into(), "Wave Link MicrophoneFX".into()),
    ];
    ui.outputs = vec![
        ("game".into(), "Wave Link Game".into()),
        ("phones".into(), "Headphones (Wave:3)".into()),
    ];
    ui.action(Action::Mixer(0), "");
    for a in [
        Action::DesktopForWindow(true),
        Action::AudioList(Desktop),
        Action::AudioPick(2),
        Action::AudioTab(1),
        Action::Toggle(Toggle::Mic),
        Action::AudioList(Microphone),
        Action::AudioPick(3),
        Action::AudioList(Listen),
        Action::AudioPick(3),
        Action::Suppression(1),
    ] {
        ui.action(a, "");
    }
    let mut canvas = Canvas::new(920, 560, 1.);
    ui.render(&mut canvas);
    let r = ui.area(Action::Gain(1)).unwrap();
    assert!(ui.press(Action::Gain(1), r.cx(), r.cy()));
    ui.drag = None;
    assert_eq!(ui.action(Action::Apply, ""), Effect::ApplySettings);
    let encoded = serde_json::to_string(ui.draft.as_ref().unwrap()).unwrap();
    let mut restored = Editor::new(Studio::read(&encoded, || panic!()));
    restored.microphones = ui.microphones.into_iter().rev().collect();
    restored.outputs = ui.outputs.into_iter().rev().collect();
    let doc = &restored.doc;
    let capture = Routes::from_studio(doc, 4321);
    assert_eq!(capture.pid, 0);
    assert_eq!(capture.microphone, "mic-fx");
    assert_eq!(capture.desktop, "game");
    assert_eq!(capture.listen.as_deref(), Some("phones"));
    assert_eq!(
        restored.endpoint_label(doc, Microphone),
        "Wave Link MicrophoneFX"
    );
    assert_eq!(restored.endpoint_label(doc, Desktop), "Wave Link Game");
    assert_eq!(restored.endpoint_label(doc, Listen), "Headphones (Wave:3)");
    let settings = Settings::from_studio(doc);
    assert!(settings.device && settings.mic && settings.clean);
    assert_eq!(settings.gains, [100, 50]);

    // Same friendly names after a driver reinstall must never silently rebind.
    restored.microphones[0].0 = "new-fx".into();
    restored.outputs[1].0 = "new-game".into();
    for kind in [Microphone, Desktop] {
        assert_eq!(
            restored.endpoint_label(&restored.doc, kind),
            "Device unavailable"
        );
    }
    assert_eq!(Routes::from_studio(&restored.doc, 4321), capture);

    restored.select_target(input(SourceList::Windows));
    restored.action(Action::Mixer(0), "");
    for kind in [Desktop, Microphone, Listen] {
        restored.action(Action::AudioList(kind), "");
        restored.action(Action::AudioPick(0), "");
    }
    let default_doc = Studio::read(
        &serde_json::to_string(restored.draft.as_ref().unwrap()).unwrap(),
        || panic!(),
    );
    let defaults = Routes::from_studio(&default_doc, 4321);
    assert!(defaults.desktop.is_empty() && defaults.microphone.is_empty());
    assert_eq!(defaults.listen.as_deref(), Some(""));
    // Compare resolved IDs, including a Windows default alias of a pinned device.
    assert!(!defaults.monitor_safe(Some("phones"), "phones"));
    assert!(!capture.monitor_safe(Some("phones"), "phones"));
    assert!(defaults.monitor_safe(Some("game"), "phones"));
    restored.action(Action::DesktopForWindow(false), "");
    let app = Routes::from_studio(restored.draft.as_ref().unwrap(), 4321);
    assert_eq!(app.pid, 4321);
    assert!(app.monitor_safe(None, "phones"));
    assert_eq!(
        Routes::from_studio(restored.draft.as_ref().unwrap(), 0).pid,
        0
    );
    restored.action(Action::AudioList(Listen), "");
    restored.action(Action::AudioPick(1), "");
    let muted = Routes::from_studio(restored.draft.as_ref().unwrap(), 4321);
    assert_eq!(muted.listen, None);
    assert!(!muted.monitor_safe(None, "phones"));
    restored.action(Action::Close, "");
    assert_eq!(Routes::from_studio(&restored.doc, 4321), capture);
}

#[test]
fn every_tier_uses_sixty_for_preview_regardless_of_legacy_settings() {
    for tier in 0..=2 {
        let doc = Studio::read("{}", || tier);
        let mut data = serde_json::to_value(&doc).unwrap();
        data["tier"] = tier.into();
        let recording = Studio::read(&data.to_string(), || tier).quality();
        for fps in [0, 15, 30, 60] {
            for lines in [0, 540, 720, 1080] {
                data["preview_fps"] = fps.into();
                data["preview_lines"] = lines.into();
                let mut ui = Editor::new(Studio::read(&data.to_string(), || tier));
                assert_eq!(ui.doc.tier, tier);
                assert_eq!(ui.preview_config().unwrap().fps, 60);
                assert_eq!(ui.doc.preview_lines, lines);
                assert_eq!(ui.doc.quality(), recording);
                ui.open(Page::View);
                ui.action(Action::PreviewSize(720), "");
                let saved = serde_json::to_string(ui.draft.as_ref().unwrap()).unwrap();
                assert!(!saved.contains("preview_fps"));
                let restored = Editor::new(Studio::read(&saved, || tier));
                assert_eq!(restored.preview_config().unwrap().fps, 60);
                assert_eq!(restored.doc.preview_lines, 720);
                assert_eq!(restored.doc.quality(), recording);
            }
        }
    }
}

#[test]
fn recording_sets_are_opt_in_and_deduplicate_formats_without_going_live() {
    use capture_studio::{
        live::{Live, Mode},
        outputs::{RecordingSet::*, MAX_FILES, RECORDING},
    };
    let mut doc = Studio::default();
    doc.tier = 2;
    doc.outputs.example();
    doc.replay = 1;
    doc.normalise();
    let mut old = serde_json::to_value(&doc).unwrap();
    old["outputs"].as_object_mut().unwrap().remove("files");
    let mut ui = Editor::new(Studio::read(&old.to_string(), || panic!()));
    assert_eq!(ui.doc.outputs.files, Single);
    ui.open(Page::Profile(RECORDING));
    let mut canvas = Canvas::new(920, 560, 1.);
    ui.render(&mut canvas);
    for a in [
        Action::RecordingSet(Single),
        Action::RecordingSet(BothCanvases),
        Action::RecordingSet(EachFormat),
        Action::Follow(None),
        Action::Apply,
        Action::Close,
    ] {
        let r = ui.area(a).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
    }
    ui.action(Action::Follow(Some(2)), "");
    ui.action(Action::RecordingSet(BothCanvases), "");
    let draft = ui.draft.as_ref().unwrap();
    let both = draft.groups();
    assert_eq!(both.len(), 3);
    assert_eq!(both[2].recording, Some(0));
    assert_eq!(both[0].recording, Some(1));
    assert!(both[1].recording.is_none());
    ui.action(Action::RecordingSet(EachFormat), "");
    ui.action(Action::Follow(None), "");
    let draft = ui.draft.as_ref().unwrap();
    let mut saved = Studio::read(&serde_json::to_string(draft).unwrap(), || panic!());
    assert_eq!(saved.outputs.files, EachFormat);
    // Custom recording has more bitrate than the 1440p YouTube stream.
    assert_eq!(saved.outputs.recordings().len(), MAX_FILES);
    assert_eq!(saved.outputs.record.kbps, 32_000);
    saved.outputs.record.automatic = false;
    saved.outputs.record.kbps = 18_000;
    saved.normalise();
    let stream = Mode::Stream.plan(&saved).unwrap();
    let local = Mode::Record.plan(&saved).unwrap();
    assert_eq!(stream.groups().len(), MAX_FILES);
    assert_eq!(Live::new(Mode::Stream, &stream).file_count(), 0);
    assert_eq!(
        stream
            .groups()
            .iter()
            .filter_map(|g| g.recording)
            .collect::<Vec<_>>(),
        [0]
    );
    assert_eq!(stream.outputs.active().count(), 3);
    assert_eq!(local.outputs.active().count(), 0);
    assert!(local.groups().iter().all(|g| g.slots.is_empty()));
    assert_eq!(local.outputs.recordings(), stream.outputs.recordings());
    assert_eq!(Live::new(Mode::Record, &local).file_count(), MAX_FILES);
    assert_eq!(local.outputs.recording_mb_per_minute(local.tier), 433);
    let buffer = Mode::Buffer.plan(&saved).unwrap();
    assert_eq!(buffer.groups().len(), 1);
    assert_eq!(buffer.outputs.active().count(), 0);
    assert_eq!(Live::new(Mode::Buffer, &buffer).file_count(), 0);
    saved.full = false;
    assert_eq!(
        saved
            .groups()
            .iter()
            .filter(|g| g.recording.is_some())
            .count(),
        1
    );
    saved.replay = 0;
    assert!(saved.groups().iter().all(|g| g.recording.is_none()));
    assert_eq!(Mode::Record.plan(&saved).unwrap().groups().len(), MAX_FILES);
    ui.action(Action::Close, "");
    assert_eq!(ui.doc.outputs.files, Single);
}

#[test]
fn dual_local_recording_respects_tier_and_removing_the_portrait_canvas() {
    use capture_studio::{
        live::{Live, Mode},
        outputs::{RecordingSet::*, RECORDING},
    };
    let mut ui = Editor::new(Studio::default());
    ui.open(Page::Profile(RECORDING));
    ui.action(Action::RecordingSet(BothCanvases), "");
    let draft = ui.draft.as_ref().unwrap();
    assert!(draft.vertical);
    assert!(Mode::Record.plan(draft).is_err());
    ui.open(Page::Hardware);
    ui.action(Action::Tier(1), "");
    let plan = Mode::Record.plan(ui.draft.as_ref().unwrap()).unwrap();
    let groups = plan.groups();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].quality.width, groups[1].quality.height);
    assert_eq!(groups[0].quality.height, groups[1].quality.width);
    assert_eq!(groups[0].quality.bitrate, groups[1].quality.bitrate);
    let mut live = Live::new(Mode::Record, &plan);
    live.other_disk_failures = 1;
    assert!(live.warning().is_some());
    let (message, error) = live.completion(Some("wide.mp4"), None);
    assert!(error && message.contains("wide.mp4"));
    ui.action(Action::Layout(false), "");
    let draft = ui.draft.as_ref().unwrap();
    assert_eq!(draft.outputs.files, Single);
    assert!(!draft.vertical);
    assert_eq!(draft.groups().len(), 1);
}

#[test]
fn matching_quality_saves_encoders_per_canvas_and_preserves_destinations() {
    use capture_studio::outputs::RecordingSet;
    let mut doc = Studio::default();
    doc.tier = 2;
    doc.outputs.example();
    doc.outputs.streams[0].site = 3;
    doc.outputs.streams[0].server = "rtmps://example.test/live".into();
    doc.outputs.files = RecordingSet::EachFormat;
    doc.outputs.record.fps = 30;
    doc.outputs.record.lines = 720;
    doc.outputs.record.kbps = 8000;
    doc.outputs.record.automatic = false;
    doc.outputs.follow = None;
    doc.normalise();
    let before = doc.outputs.clone();
    assert_eq!(doc.groups().len(), 4);
    let mut ui = Editor::new(doc);
    ui.open(Page::Output);
    let mut canvas = Canvas::new(920, 560, 1.);
    ui.render(&mut canvas);
    let button = ui.area(Action::MatchQuality).unwrap();
    assert_eq!(ui.hit(button.cx(), button.cy()), Some(Action::MatchQuality));
    ui.action(Action::MatchQuality, "");
    ui.render(&mut canvas);
    assert!(ui.area(Action::MatchQuality).is_none());
    let saved = ui.draft.as_ref().unwrap();
    assert_eq!(saved.groups().len(), 2);
    assert_eq!(saved.outputs.recordings().len(), 2);
    assert_eq!(saved.groups()[0].slots, [0, 1]);
    let p = saved.outputs.local();
    assert_eq!((p.lines, p.fps, p.kbps), (720, 30, 6000));
    assert_eq!(saved.outputs.streams[2], before.streams[2]);
    for (i, d) in saved.outputs.active() {
        assert_eq!(d.address(), before.streams[i].address());
        assert_eq!(d.credential(i), before.streams[i].credential(i));
    }
    assert!(saved.upload_kbps() < ui.doc.upload_kbps());
    ui.action(Action::Close, "");
    assert_eq!(ui.doc.outputs, before);
}

#[test]
fn settings_and_editor_render_independently_and_cancel_restores_the_preview() {
    use capture_studio::{draw::DIALOG, editor::Preview};
    let mut ui = Editor::new(Studio::default());
    ui.doc.appearance.darkness = 100;
    ui.preview = Preview::Visible;
    ui.video_status
        .fill(capture_studio::editor::VideoStatus::Ready(16. / 9.));
    let original = ui.preview_config();
    let mut main = Canvas::new(1200, 720, 1.);
    let mut settings = Canvas::new(756, 512, 1.);
    ui.open(Page::View);
    assert_eq!(ui.preview_config(), original);
    ui.render(&mut settings);
    let bg = settings.pixels.pixel(700, 40).unwrap();
    assert_eq!(
        (bg.red(), bg.green(), bg.blue(), bg.alpha()),
        (30, 32, 38, 255)
    );
    assert_eq!(settings.ink(DIALOG), DIALOG);
    let apply = ui.area(Action::Apply).unwrap();
    ui.action(Action::Layout(true), "");
    ui.action(Action::PreviewSize(540), "");
    ui.action(Action::ToggleCursor, "");
    assert_eq!(ui.preview_config(), original);
    ui.render_workspace(&mut main);
    assert_eq!(ui.hit(apply.cx(), apply.cy()), Some(Action::Apply));
    for r in ui.stages {
        assert!(r.w > 0. && r.h > 0.);
        assert_eq!(
            main.pixels
                .pixel(r.cx() as u32, r.cy() as u32)
                .unwrap()
                .alpha(),
            0
        );
    }
    let stages = ui.stages;
    ui.open(Page::Audio);
    ui.render(&mut settings);
    assert_eq!(ui.stages, stages);
    ui.open(Page::View);
    assert!(!ui.preview_menu(stages[0].cx(), stages[0].cy()));
    assert_eq!(ui.preview_config(), original);
    ui.action(Action::Close, "");
    assert_eq!(ui.preview_config(), original);
    ui.render_workspace(&mut main);
    assert_eq!(ui.stages[1].w, 0.);
    assert!(ui.area(Action::Apply).is_none());
}

#[test]
fn audience_sources_are_independent_editable_scene_layers() {
    use capture_studio::{
        editor::Artwork,
        studio::{Feed, Source},
    };
    let mut ui = Editor::new(Studio::default());
    ui.doc.vertical = true;
    let mut c = Canvas::new(920, 560, 1.);
    for feed in [Feed::Chat, Feed::Alerts] {
        ui.open(Page::AddSource);
        ui.render(&mut c);
        let add = Action::AddFeed(feed);
        let row = ui.area(add).unwrap();
        assert_eq!(ui.hit(row.cx(), row.cy()), Some(add));
        assert_eq!(ui.action(add, ""), Effect::Persist);
        assert_eq!(ui.page, Page::Studio);
        assert_eq!(ui.selected, Some(SourceId::Layer(0)));
        ui.render(&mut c);
        let r = ui.layer_frames[0][0].visible;
        let portrait = ui.doc.scene().layers[0].positions[1];
        assert!(ui.press(Action::Select(SourceId::Layer(0)), r.cx(), r.cy()));
        ui.motion(r.cx() + 30., r.cy() + 10.);
        ui.drag = None;
        ui.render(&mut c);
        let moved = ui.layer_frames[0][0].visible;
        assert_ne!(r, moved);
        assert!(ui.press(Action::Resize(Handle::BottomRight), moved.r(), moved.b()));
        ui.motion(moved.r() - 45., moved.b());
        ui.drag = None;
        ui.render(&mut c);
        assert!(ui.layer_frames[0][0].visible.w < moved.w);
        assert_eq!(ui.doc.scene().layers[0].positions[1], portrait);
        ui.action(Action::Lock(0), "");
        assert!(!ui.press(Action::Resize(Handle::BottomRight), moved.r(), moved.b()));
        ui.action(Action::Lock(0), "");
        ui.open(Page::AddSource);
        ui.render(&mut c);
        assert!(ui.area(add).is_none());
        assert_eq!(ui.action(add, ""), Effect::None);
    }
    assert!(ui.overlay(false).unwrap().is_none());
    assert!(matches!(
        ui.artwork(720, 1280, false).unwrap().as_slice(),
        [Artwork::Video(2, _, _)]
    ));
    assert!(ui.doc.audience_options().chat && ui.doc.audience_options().alerts);
    ui.doc.add_layer(Source::Text("Logo".into()));
    ui.action(Action::Move(0, false), "");
    let restored = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
    assert_eq!(ui.doc.scene().layers, restored.scene().layers);
    for (w, h) in [(720, 1280), (1280, 720)] {
        let artwork = ui.artwork(w, h, true).unwrap();
        if w < h {
            assert!(matches!(
                artwork.as_slice(),
                [Artwork::Video(3, _, _), Artwork::Static(_)]
            ));
            continue;
        }
        assert!(matches!(
            artwork.as_slice(),
            [
                Artwork::Video(3, _, _),
                Artwork::Live(Feed::Chat, _, _),
                Artwork::Static(_),
                Artwork::Live(Feed::Alerts, _, _)
            ]
        ));
    }
    ui.action(Action::Visible(0), "");
    assert!(!ui.doc.audience_options().alerts && ui.doc.audience_options().chat);
    ui.open(Page::RemoveLayer(2));
    ui.action(Action::Delete, "");
    assert!(!ui.doc.audience_options().chat);
    ui.open(Page::AddScene);
    ui.action(Action::Apply, "Private");
    assert!(!ui.doc.audience_options().permitted(false));
    assert!(ui.artwork(1280, 720, true).unwrap().is_empty());
}

#[test]
fn legacy_audience_preferences_migrate_once_without_replacing_layers() {
    use capture_studio::studio::{Feed, Source, MAX_OVERLAYS};
    let mut doc = Studio::default();
    doc.audience.overlay.chat = true;
    doc.audience.overlay.alerts = true;
    doc.scenes.push(doc.scene().clone());
    for i in 0..MAX_OVERLAYS {
        doc.add_layer(Source::Text(i.to_string()));
    }
    let reload = |doc: &Studio| Studio::read(&serde_json::to_string(doc).unwrap(), || panic!());
    let mut migrated = reload(&doc);
    assert_eq!(migrated.scene().layers, doc.scene().layers);
    assert!(!migrated.audience_options().permitted(false));
    migrated.active = 1;
    assert!(migrated.scene().has_feed(Feed::Chat));
    assert!(migrated.scene().has_feed(Feed::Alerts));
    migrated.scene_mut().layers.clear();
    assert!(reload(&migrated).scene().layers.is_empty());
}

fn click_setting(ui: &mut Editor, canvas: &mut Canvas, a: Action) -> Effect {
    ui.render(canvas);
    let r = ui
        .area(a)
        .unwrap_or_else(|| panic!("Missing control {a:?}"));
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
    ui.action(a, "")
}

#[test]
fn recording_controls_and_shortcut_only_toggle_the_selected_output() {
    use capture_studio::live::{Live, Mode, Mode::*};
    let mut doc = Studio::read("", || 2);
    doc.outputs.example();
    doc.replay = 1;
    doc.normalise();
    let mut ui = Editor::new(doc);
    let mut canvas = Canvas::new(850, 520, 1.);
    for (first, second) in [
        (Stream, Record),
        (Record, Stream),
        (Buffer, Record),
        (Buffer, Stream),
    ] {
        let plan = first.plan(&ui.doc).unwrap();
        let mut live = Live::new(first, &plan);
        live.started = true;
        live.buffered = 5;
        ui.live = Some(live);
        assert_eq!(ui.output_action(first), Action::Stop);
        assert_eq!(
            click_setting(&mut ui, &mut canvas, Action::Start(second)),
            Effect::Start(second)
        );
        assert_eq!(ui.action(Action::Start(first), ""), Effect::None);
        let live = ui.live.as_mut().unwrap();
        let next = live.change(&ui.doc, second, true).unwrap();
        live.changing = true;
        assert_eq!(ui.action(Action::Start(second), ""), Effect::None);
        assert_eq!(ui.action(Action::Visible(0), ""), Effect::None);
        assert_eq!(ui.action(Action::SelectScene(0), ""), Effect::None);
        ui.live.as_mut().unwrap().reconfigure(&next);
        // A failed full-file writer is independent of the replay buffer.
        ui.live.as_mut().unwrap().disk_failed = true;
        assert_eq!(
            click_setting(&mut ui, &mut canvas, Action::SaveReplay),
            Effect::SaveReplay
        );
        ui.live.as_mut().unwrap().disk_failed = false;
        assert_eq!(
            click_setting(&mut ui, &mut canvas, Action::Stop),
            Effect::Stop
        );
        for mode in [Record, Stream] {
            if mode == first || mode == second {
                let action = ui.output_action(mode);
                assert_eq!(action, Action::StopOutput(mode));
                assert_eq!(
                    click_setting(&mut ui, &mut canvas, action),
                    Effect::StopOutput(mode)
                );
            }
        }
        let live = ui.live.as_mut().unwrap();
        let end = live.change(&ui.doc, second, false).unwrap();
        live.reconfigure(&end);
        assert_eq!(live.mode, first);
        assert_eq!(live.active(Mode::Record), first == Record);
        assert_eq!(ui.output_action(first), Action::Stop);
        assert_eq!(ui.output_action(second), Action::Start(second));
    }
}

#[test]
fn matching_stream_quality_requires_a_shared_canvas_and_codec() {
    use capture_studio::codec::Codec;
    let mut doc = Studio::read("", || 2);
    doc.outputs.example();
    doc.outputs.streams[0].codec = Codec::Av1;
    doc.replay = 1;
    doc.normalise();
    let mut ui = Editor::new(doc);
    let mut canvas = Canvas::new(756, 512, 1.);
    ui.open(Page::Output);
    ui.render(&mut canvas);
    assert!(ui.area(Action::MatchQuality).is_none());
    click_setting(&mut ui, &mut canvas, Action::Open(Page::Profile(0)));
    click_setting(&mut ui, &mut canvas, Action::Codec(Codec::H264));
    click_setting(&mut ui, &mut canvas, Action::Open(Page::Output));
    click_setting(&mut ui, &mut canvas, Action::MatchQuality);
    assert_eq!(ui.preview_doc().outputs.streams[0].profile.kbps, 6000);
}

#[test]
fn tiktok_live_setup_keeps_keys_separate_and_opens_live_center_only_when_idle() {
    use capture_studio::{
        live::{Live, Mode},
        rtmp::routes,
        studio::TIKTOK,
    };
    let mut ui = Editor::new(Studio::read("", || 2));
    let mut c = Canvas::new(756, 512, 1.);
    ui.open(Page::Output);
    click_setting(&mut ui, &mut c, Action::StreamCanvas(true));
    click_setting(&mut ui, &mut c, Action::AddOutput);
    ui.render(&mut c);
    for site in 1..=4 {
        let action = Action::Site(site);
        let row = ui.area(action).unwrap();
        assert_eq!(ui.hit(row.cx(), row.cy()), Some(action));
        assert!(row.b() < c.bounds().b());
    }
    click_setting(&mut ui, &mut c, Action::Site(TIKTOK));
    assert_eq!(
        click_setting(&mut ui, &mut c, Action::OpenTikTokLiveCenter),
        Effect::OpenTikTokLiveCenter
    );
    click_setting(&mut ui, &mut c, Action::TikTokHelp);
    assert_eq!(
        click_setting(&mut ui, &mut c, Action::OpenTikTokLiveCenter),
        Effect::OpenTikTokLiveCenter
    );
    assert!(ui.area(Action::Field(Field::Key)).is_none());
    click_setting(&mut ui, &mut c, Action::TikTokHelp);
    assert!(ui.set_stream_bitrate("6001").is_err());
    ui.set_stream_bitrate("3500").unwrap();
    ui.draft.as_mut().unwrap().outputs.streams[0].server = "rtmp://example.test/game/".into();
    let saved = Studio::read(
        &serde_json::to_string(ui.preview_doc()).unwrap(),
        || panic!(),
    );
    let d = &saved.outputs.streams[0];
    assert_eq!(d.address(), "rtmp://example.test/game/");
    assert!(d.profile.vertical && d.profile.kbps == 3500);
    let blob = d.credential_blob("test-key");
    let resolved = routes(&saved, |_| Some(blob.clone())).unwrap();
    assert!(!resolved[0].as_ref().unwrap().tls);
    let local = Mode::Record.plan(&saved).unwrap();
    routes(&local, |_| panic!("recording requested a key")).unwrap();
    click_setting(&mut ui, &mut c, Action::Automatic);
    click_setting(&mut ui, &mut c, Action::TikTokHelp);
    click_setting(&mut ui, &mut c, Action::Site(3));
    let relay = &ui.preview_doc().outputs.streams[0];
    assert_eq!(relay.site, 3);
    assert!(relay.profile.vertical && relay.profile.kbps == 3000);
    assert_eq!(ui.edit_value(Field::Server), "");
    assert_ne!(
        ui.preview_doc().outputs.streams[0].credential(0),
        d.credential(0)
    );
    assert_eq!(ui.action(Action::OpenTikTokLiveCenter, ""), Effect::None);
    let mut ui = Editor::new(saved);
    ui.live = Some(Live::new(Mode::Record, &local));
    ui.open(Page::Profile(0));
    ui.render(&mut c);
    assert!(ui.area(Action::OpenTikTokLiveCenter).is_none());
    assert_eq!(ui.action(Action::OpenTikTokLiveCenter, ""), Effect::None);
}

#[test]
fn youtube_hardware_codecs_and_1440p_rates_are_explicit_and_saved_per_output() {
    use capture_studio::{codec::Codec::*, outputs::RECORDING};
    let mut ui = Editor::new(Studio::read("", || 2));
    let mut c = Canvas::new(756, 512, 1.);
    ui.open(Page::Output);
    click_setting(&mut ui, &mut c, Action::AddOutput);
    click_setting(&mut ui, &mut c, Action::Site(2));
    let credential = ui.preview_doc().outputs.streams[0].credential(0);
    for (codec, rate) in [(H264, 24_000), (Hevc, 18_000), (Av1, 18_000)] {
        click_setting(&mut ui, &mut c, Action::Automatic);
        click_setting(&mut ui, &mut c, Action::Codec(codec));
        click_setting(&mut ui, &mut c, Action::Resolution(1440));
        let d = &ui.preview_doc().outputs.streams[0];
        assert_eq!(d.profile.kbps, rate);
        assert_eq!(d.credential(0), credential);
        let restored = Studio::read(
            &serde_json::to_string(ui.preview_doc()).unwrap(),
            || panic!(),
        );
        assert_eq!(restored.outputs.streams[0].video_codec(), codec);
        assert_eq!(restored.outputs.streams[1].video_codec(), H264);
        assert_eq!(restored.outputs.streams[0].profile.kbps, rate);
        assert!(ui.area(Action::Field(Field::Key)).is_some());
        click_setting(&mut ui, &mut c, Action::Bitrate(-1000));
        click_setting(&mut ui, &mut c, Action::Resolution(1440));
        assert_eq!(
            ui.preview_doc().outputs.streams[0].profile.kbps,
            rate - 1000
        );
        click_setting(&mut ui, &mut c, Action::SuggestedBitrate);
        assert_eq!(ui.preview_doc().outputs.streams[0].profile.kbps, rate);
    }
    for site in [1, 3] {
        click_setting(&mut ui, &mut c, Action::Site(site));
        ui.render(&mut c);
        assert!(ui.area(Action::Codec(Av1)).is_none());
        assert_eq!(ui.action(Action::Codec(Av1), ""), Effect::None);
        assert_eq!(ui.preview_doc().outputs.streams[0].codec, H264);
        assert_eq!(ui.area(Action::Field(Field::Server)).is_some(), site == 3);
    }
    ui.open(Page::Profile(RECORDING));
    click_setting(&mut ui, &mut c, Action::Follow(None));
    click_setting(&mut ui, &mut c, Action::Resolution(1440));
    assert_eq!(ui.preview_doc().outputs.record.kbps, 32_000);
    click_setting(&mut ui, &mut c, Action::Codec(Av1));
    assert_eq!(ui.preview_doc().outputs.local_codec(), Av1);
    assert_eq!(ui.preview_doc().outputs.streams[0].video_codec(), H264);
}

#[test]
fn recording_and_replay_follow_the_stream_codec_without_losing_the_custom_choice() {
    use capture_studio::{codec::Codec::*, live::Mode, outputs::RECORDING};
    let mut doc = Studio::read("", || 2);
    doc.replay = 1;
    let mut ui = Editor::new(doc);
    let recording = Page::Profile(RECORDING);
    let mut c = Canvas::new(1134, 768, 1.5);
    ui.open(recording);
    for codec in [Av1, H264, Hevc] {
        click_setting(&mut ui, &mut c, Action::Codec(codec));
        let out = &ui.preview_doc().outputs;
        assert_eq!(out.follow, None);
        assert_eq!(out.local_codec(), codec);
        assert_eq!(out.recording_formats(), [(out.record, codec)]);
    }
    let custom = ui.preview_doc().outputs.record;
    click_setting(&mut ui, &mut c, Action::Open(Page::Output));
    click_setting(&mut ui, &mut c, Action::AddOutput);
    click_setting(&mut ui, &mut c, Action::Site(2));
    click_setting(&mut ui, &mut c, Action::Codec(Av1));
    click_setting(&mut ui, &mut c, Action::Open(recording));
    assert_eq!(ui.preview_doc().outputs.local_codec(), Hevc);
    assert_eq!(ui.preview_doc().groups().len(), 2);
    click_setting(&mut ui, &mut c, Action::Follow(Some(0)));
    ui.render(&mut c);
    assert!(ui.area(Action::Codec(H264)).is_none());
    assert_eq!(ui.action(Action::Codec(H264), ""), Effect::None);
    let saved = Studio::read(
        &serde_json::to_string(ui.preview_doc()).unwrap(),
        || panic!(),
    );
    assert_eq!(saved.outputs.local(), saved.outputs.streams[0].profile);
    assert_eq!(saved.outputs.local_codec(), Av1);
    assert_eq!(saved.outputs.record_codec, Hevc);
    for mode in [Mode::Record, Mode::Buffer, Mode::Stream] {
        let groups = mode.plan(&saved).unwrap().groups();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].codec, Av1);
        assert_eq!(groups[0].recording, Some(0));
    }
    click_setting(&mut ui, &mut c, Action::Follow(None));
    assert_eq!(ui.preview_doc().outputs.local(), custom);
    assert_eq!(ui.preview_doc().outputs.local_codec(), Hevc);
    assert_eq!(ui.preview_doc().outputs.streams[0].video_codec(), Av1);
    click_setting(&mut ui, &mut c, Action::Close);
    assert_eq!(ui.doc.outputs.local_codec(), H264);
}

#[test]
fn multistream_starts_on_the_current_canvas_and_preserves_the_composed_scene() {
    use capture_studio::{
        editor::{Artwork, SourceList::*},
        live::Mode,
        studio::Source,
    };
    let mut doc = Studio::read("", || 1);
    doc.vertical = true;
    doc.add_layer(Source::Video(input(Webcams)));
    doc.add_layer(Source::Text("Score".into()));
    doc.add_layer(Source::Video(input(Windows)));
    doc.scene_mut().layers[0].visible = false;
    doc.scene_mut().layers[3].locked = true;
    doc.scene_mut().layers[2].positions[1].crop.left = 0.2;
    doc.normalise();
    let original = doc.scene().layers.clone();
    let mut ui = Editor::new(doc);
    ui.side = 1;
    let mut c = Canvas::new(756, 512, 1.);
    ui.open(Page::View);
    click_setting(&mut ui, &mut c, Action::Open(Page::Output));
    for (slot, vertical) in [(0, true), (1, false)] {
        assert_eq!(ui.stream_vertical, vertical);
        ui.render(&mut c);
        for source in [Displays, Windows, Devices, Webcams, Browser] {
            assert!(ui.area(Action::Browse(source)).is_none());
            assert_eq!(ui.action(Action::Browse(source), ""), Effect::None);
        }
        assert_eq!(ui.action(Action::ChangeSource(2), ""), Effect::None);
        assert!(!ui.select_target(input(Windows)));
        click_setting(&mut ui, &mut c, Action::AddOutput);
        assert_eq!(ui.page, Page::Profile(slot));
        click_setting(&mut ui, &mut c, Action::Site(2));
        click_setting(&mut ui, &mut c, Action::Open(Page::Output));
        assert_eq!(
            ui.preview_doc().outputs.streams[slot].profile.vertical,
            vertical
        );
        assert_eq!(ui.preview_doc().scene().layers, original);
        assert_eq!(ui.side, 1);
        click_setting(&mut ui, &mut c, Action::StreamCanvas(false));
    }
    assert_eq!(
        click_setting(&mut ui, &mut c, Action::Apply),
        Effect::ApplySettings
    );
    ui.doc = ui.draft.take().unwrap();
    ui.open(Page::Studio);
    let plan = Mode::Stream.plan(&ui.doc).unwrap();
    assert_eq!(plan.scene().layers, original);
    assert_eq!(plan.groups().len(), 2);
    for group in plan.groups() {
        let q = group.quality;
        let side = usize::from(q.width < q.height);
        assert_eq!(group.slots, [1 - side]);
        let layers = ui.artwork(q.width, q.height, true).unwrap();
        let [Artwork::Video(3, display, _), Artwork::Video(2, camera, _), Artwork::Static(_)] =
            layers.as_slice()
        else {
            panic!("expected display, camera and overlay in canvas order")
        };
        assert_eq!(*display, original[3].positions[side]);
        assert_eq!(*camera, original[2].positions[side]);
    }
    ui.open(Page::Output);
    assert!(ui.stream_vertical);
}

#[test]
fn multistream_switches_control_routes_and_reused_slots_get_new_keys() {
    use capture_studio::{live::Mode, rtmp::routes};
    let mut ui = Editor::new(Studio::read("2 1 0 2", || 1));
    let mut c = Canvas::new(1134, 768, 1.5);
    ui.open(Page::Output);
    let first = ui.doc.outputs.streams[0].credential(0);
    assert_eq!(first, "app.capturestudio/stream/2");
    click_setting(&mut ui, &mut c, Action::ToggleOutput(0));
    let draft = ui.draft.as_ref().unwrap();
    assert_eq!(draft.upload_kbps(), 0);
    assert!(Mode::Stream.plan(draft).is_err());
    assert!(Mode::Record.plan(draft).is_ok());
    assert!(routes(draft, |_| panic!("Paused key requested"))
        .unwrap()
        .iter()
        .all(Option::is_none));
    let restored = Studio::read(&serde_json::to_string(draft).unwrap(), || panic!());
    assert!(restored.outputs.streams[0].paused);
    assert_eq!(restored.outputs.streams[0].credential(0), first);
    assert!(serde_json::to_value(&restored)
        .unwrap()
        .get("full")
        .is_none());
    click_setting(&mut ui, &mut c, Action::ToggleOutput(0));
    assert!(!Mode::Stream.plan(ui.preview_doc()).unwrap().full);
    for (i, site) in [(1, 1), (2, 2)] {
        click_setting(&mut ui, &mut c, Action::AddOutput);
        assert_eq!(ui.page, Page::Profile(i));
        click_setting(&mut ui, &mut c, Action::Site(site));
        if i == 2 {
            click_setting(&mut ui, &mut c, Action::Orientation(true));
        }
        click_setting(&mut ui, &mut c, Action::Open(Page::Output));
    }
    // Editing a channel's canvas leaves the new-output default unchanged.
    assert!(!ui.stream_vertical);
    ui.render(&mut c);
    assert!(ui.area(Action::AddOutput).is_none());
    assert!(ui.area(Action::StreamCanvas(false)).is_none());
    assert_eq!(ui.action(Action::AddOutput, ""), Effect::None);
    let draft = ui.draft.as_ref().unwrap();
    assert_eq!(draft.groups()[0].slots, vec![0, 1]);
    let upload = draft.upload_kbps();
    let portrait = draft.outputs.streams[2].clone();
    click_setting(&mut ui, &mut c, Action::ToggleOutput(2));
    let draft = ui.draft.as_ref().unwrap();
    assert!(draft.upload_kbps() < upload);
    assert_eq!(draft.groups().len(), 1);
    let planned = routes(draft, |name| {
        assert_ne!(name, portrait.credential(2));
        Some(b"test-key".to_vec())
    })
    .unwrap();
    assert!(planned[0].is_some() && planned[1].is_some() && planned[2].is_none());
    assert_eq!(ui.action(Action::RemoveOutput(0), ""), Effect::None);
    click_setting(&mut ui, &mut c, Action::ConfirmRemoval(Some(0)));
    click_setting(&mut ui, &mut c, Action::ConfirmRemoval(None));
    assert_eq!(
        ui.draft.as_ref().unwrap().outputs.streams[0].credential(0),
        first
    );
    click_setting(&mut ui, &mut c, Action::ConfirmRemoval(Some(0)));
    click_setting(&mut ui, &mut c, Action::RemoveOutput(0));
    click_setting(&mut ui, &mut c, Action::AddOutput);
    click_setting(&mut ui, &mut c, Action::Site(2));
    let out = &ui.draft.as_ref().unwrap().outputs;
    assert_ne!(out.streams[0].credential(0), first);
    assert_eq!(out.streams[2].credential(2), portrait.credential(2));
    assert!(out.streams[2].paused);
}

#[test]
fn multistream_shows_both_canvases_and_uses_the_selector_only_when_adding() {
    let mut doc = Studio::read("", || 2);
    doc.outputs.example();
    doc.outputs.streams[1] = Default::default();
    doc.normalise();
    let mut ui = Editor::new(doc);
    ui.open(Page::Output);
    for (width, height, scale) in [(756, 512, 1.), (960, 648, 1.), (1134, 768, 1.5)] {
        let mut canvas = Canvas::new(width, height, scale);
        for vertical in [true, false] {
            click_setting(&mut ui, &mut canvas, Action::StreamCanvas(vertical));
            ui.render(&mut canvas);
            assert!(ui.area(Action::Open(Page::Profile(1))).is_none());
            let add = ui.area(Action::AddOutput).unwrap();
            for i in [0, 2] {
                assert_eq!(ui.preview_doc().outputs.streams[i].profile.vertical, i == 2);
                for action in [
                    Action::Open(Page::Profile(i)),
                    Action::ToggleOutput(i),
                    Action::ConfirmRemoval(Some(i)),
                ] {
                    let r = ui.area(action).unwrap();
                    assert_eq!(ui.hit(r.cx(), r.cy()), Some(action));
                    assert!(r.b() <= add.y);
                }
            }
        }
    }
    let mut canvas = Canvas::new(756, 512, 1.);
    click_setting(&mut ui, &mut canvas, Action::Open(Page::Profile(2)));
    click_setting(&mut ui, &mut canvas, Action::Open(Page::Output));
    assert!(!ui.stream_vertical);
    click_setting(&mut ui, &mut canvas, Action::ConfirmRemoval(Some(2)));
    click_setting(&mut ui, &mut canvas, Action::RemoveOutput(2));
    assert_eq!(ui.preview_doc().outputs.streams[2].site, 0);
    click_setting(&mut ui, &mut canvas, Action::StreamCanvas(true));
    click_setting(&mut ui, &mut canvas, Action::AddOutput);
    assert_eq!(ui.page, Page::Profile(1));
    click_setting(&mut ui, &mut canvas, Action::Site(2));
    assert!(ui.preview_doc().outputs.streams[1].profile.vertical);
    assert!(!ui.preview_doc().outputs.streams[0].profile.vertical);
}

#[test]
fn three_outputs_fit_one_canvas_without_overlapping_controls() {
    let mut ui = Editor::new(Studio::read("", || 2));
    ui.doc.outputs.example();
    ui.doc.outputs.wide_only();
    ui.open(Page::Output);
    let mut canvas = Canvas::new(756, 512, 1.);
    ui.render(&mut canvas);
    assert!(ui.area(Action::AddOutput).is_none());
    for i in 0..3 {
        for a in [
            Action::Open(Page::Profile(i)),
            Action::ToggleOutput(i),
            Action::ConfirmRemoval(Some(i)),
        ] {
            let r = ui.area(a).unwrap();
            assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
            assert!(r.b() <= ui.area(Action::MatchQuality).unwrap().y);
        }
    }
    click_setting(&mut ui, &mut canvas, Action::ConfirmRemoval(Some(2)));
    click_setting(&mut ui, &mut canvas, Action::RemoveOutput(2));
    click_setting(&mut ui, &mut canvas, Action::AddOutput);
    assert_eq!(ui.page, Page::Profile(2));
}

#[test]
fn settings_have_one_control_for_each_shared_preference() {
    use capture_studio::outputs::RECORDING;
    let mut ui = Editor::new(Studio::read("", || 1));
    let mut c = Canvas::new(756, 512, 1.);
    ui.open(Page::Output);
    click_setting(&mut ui, &mut c, Action::Example);
    let recording = Page::Profile(RECORDING);
    for page in [
        Page::View,
        recording,
        Page::Output,
        Page::Profile(0),
        Page::Audio,
        Page::Replay,
        Page::Keys,
        Page::Appearance,
        Page::Hardware,
    ] {
        ui.open(page);
        ui.render(&mut c);
        for (action, owner) in [
            (Action::Tier(0), Page::Hardware),
            (Action::Tier(1), Page::Hardware),
            (Action::Tier(2), Page::Hardware),
            (Action::CheckPc, Page::Hardware),
            (Action::ToggleCursor, Page::View),
            (Action::Follow(None), recording),
        ] {
            assert_eq!(
                ui.area(action).is_some(),
                page == owner,
                "{action:?} on {page:?}"
            );
        }
    }
    click_setting(&mut ui, &mut c, Action::Tier(2));
    click_setting(&mut ui, &mut c, Action::Open(recording));
    click_setting(&mut ui, &mut c, Action::Follow(None));
    click_setting(&mut ui, &mut c, Action::Open(Page::Output));
    assert_eq!(ui.preview_doc().tier, 2);
    assert_eq!(ui.preview_doc().outputs.followed(), None);
    click_setting(&mut ui, &mut c, Action::Close);
    assert_eq!(ui.doc.tier, 1);
    assert!(ui.doc.outputs.active().next().is_none());
}

#[test]
fn pc_check_saves_the_studio_tier_without_running_a_probe_or_resetting_custom_outputs() {
    use capture_studio::outputs::Profile;
    let mut doc = Studio::read("", || 1);
    doc.outputs.example();
    doc.outputs.streams[0].profile.automatic = true;
    doc.normalise();
    let custom = doc.outputs.streams[2].clone();
    let mut ui = Editor::new(doc);
    let mut c = Canvas::new(920, 560, 1.);
    ui.open(Page::Menu(4));
    click_setting(&mut ui, &mut c, Action::Open(Page::Hardware));
    click_setting(&mut ui, &mut c, Action::Tier(2));
    assert!(!ui.checking);
    assert_eq!(
        click_setting(&mut ui, &mut c, Action::Apply),
        Effect::ApplySettings
    );
    let saved = Studio::read(
        &serde_json::to_string(ui.preview_doc()).unwrap(),
        || panic!(),
    );
    assert_eq!(saved.tier, 2);
    assert_eq!(saved.outputs.streams[0].profile, Profile::suggest(2, 2));
    assert_eq!(saved.outputs.streams[2], custom);
    assert_eq!(saved.outputs.record, Profile::suggest(0, 2));
}

#[test]
fn setting_up_vertical_stream_on_an_empty_canvas_never_adds_a_display() {
    let mut ui = Editor::new(Studio::read("", || 1));
    ui.doc.scene_mut().layers.clear();
    let mut c = Canvas::new(756, 512, 1.);
    ui.open(Page::Output);
    click_setting(&mut ui, &mut c, Action::StreamCanvas(true));
    click_setting(&mut ui, &mut c, Action::AddOutput);
    click_setting(&mut ui, &mut c, Action::Site(1));
    let doc = Studio::read(
        &serde_json::to_string(ui.preview_doc()).unwrap(),
        || panic!(),
    );
    assert!(doc.scene().layers.is_empty());
    assert!(doc.vertical && doc.outputs.streams[0].profile.vertical);
    click_setting(&mut ui, &mut c, Action::Close);
    assert!(ui.doc.scene().layers.is_empty());
    assert!(!ui.doc.vertical);
    assert_eq!(ui.doc.outputs.active().count(), 0);
}
