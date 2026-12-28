use capture_studio::{
    audience::{simulcast, Command, Tab},
    draw::Canvas,
    editor::{
        Action::*, Artwork, Editor, Effect, Page, Preview, SourceList, TransformCommand,
        VideoStatus,
    },
    live::{Live, Mode},
    studio::{Effects, Feed, Placement, Source, Studio, VideoSource},
    transform::{Handle, SourceId},
};

fn running(mode: Mode) -> Editor {
    let mut ui = Editor::new(Studio::default());
    ui.doc.vertical = true;
    ui.doc.outputs.streams[0].site = 2;
    ui.doc.replay = 1;
    let mut live = Live::new(mode, &mode.plan(&ui.doc).unwrap());
    live.started = true;
    ui.live = Some(live);
    ui.preview = Preview::Visible;
    ui.video_status.fill(VideoStatus::Ready(16. / 9.));
    ui
}

#[test]
fn live_drag_crop_nudge_and_transform_reach_only_the_edited_canvas() {
    for mode in [Mode::Stream, Mode::Record, Mode::Buffer] {
        let mut ui = running(mode);
        let mut canvas = Canvas::new(1280, 780, 1.);
        let original = ui.snapshot();
        ui.render(&mut canvas);
        let stage = ui.stages[1];
        let select = Select(SourceId::Video(0));
        assert_eq!(ui.hit(stage.cx(), stage.cy()), Some(select));
        assert!(ui.press(select, stage.cx(), stage.cy()));
        ui.motion(stage.cx(), stage.cy() + 16.);
        assert!(ui.finish_drag());
        assert_eq!(ui.side, 1);
        assert!(!original.matches(&ui));
        ui.render(&mut canvas);
        assert!(ui.preview_overlays(&canvas)[1].is_some());
        let resize = Resize(Handle::TopLeft);
        let h = ui.area(resize).unwrap();
        assert!(ui.press(resize, h.cx(), h.cy()));
        ui.set_alt(true);
        ui.motion(h.cx() + 8., h.cy() + 8.);
        ui.finish_drag();
        let cropped = ui.doc.scene().layers[0].positions[1];
        assert!(cropped.crop.left > 0.);
        ui.render(&mut canvas);
        assert!(ui.nudge((0, 1), false));
        assert_eq!(ui.action(Undo, ""), Effect::Persist);
        assert_eq!(ui.doc.scene().layers[0].positions[1], cropped);
        assert_eq!(ui.action(Redo, ""), Effect::Persist);
        ui.render(&mut canvas);
        let row = ui.area(Lock(0)).unwrap();
        assert!(ui.preview_menu(row.cx(), row.cy()));
        ui.render(&mut canvas);
        assert!(ui.area(TransformMenu).is_some());
        ui.action(TransformMenu, "");
        assert_eq!(
            ui.action(Transform(TransformCommand::FlipHorizontal), ""),
            Effect::Persist
        );
        let edited = ui.doc.scene().layers[0].positions[1];
        assert_ne!(edited.orientation, cropped.orientation);
        for (w, h, expected) in [(640, 360, Placement::FIT), (360, 640, edited)] {
            let layers = ui.artwork(w, h, mode == Mode::Stream).unwrap();
            assert!(matches!(layers.as_slice(), [Artwork::Video(0, pos, _)] if *pos == expected));
        }
        assert_eq!(ui.action(Lock(0), ""), Effect::Persist);
        assert_eq!(
            ui.action(Transform(TransformCommand::Reset), ""),
            Effect::None
        );
        assert_eq!(ui.live.as_ref().unwrap().mode, mode);
    }
}

#[test]
fn live_sources_and_history_keep_capture_settings_and_samples_out() {
    let mut ui = running(Mode::Stream);
    let mut canvas = Canvas::new(920, 560, 1.);
    ui.render(&mut canvas);
    for a in [Open(Page::AddSource), Open(Page::LayerOptions(0)), Chat] {
        let r = ui.area(a).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
    }
    for a in [
        Open(Page::Updates),
        Open(Page::Audience(Tab::Accounts)),
        Simulate,
    ] {
        assert_eq!(ui.action(a, ""), Effect::None);
    }
    for page in [Page::View, Page::Output] {
        assert_eq!(ui.action(Open(page), ""), Effect::Redraw);
        assert!(ui.draft.is_some());
        assert_eq!(ui.action(Close, ""), Effect::Redraw);
    }
    ui.action(Open(Page::AddSource), "");
    ui.render(&mut canvas);
    for kind in [
        SourceList::Displays,
        SourceList::Windows,
        SourceList::Devices,
        SourceList::Webcams,
        SourceList::Browser,
    ] {
        assert!(ui.area(Browse(kind)).is_some());
    }
    for action in [
        Picture,
        Open(Page::AddText),
        AddFeed(Feed::Chat),
        AddFeed(Feed::Alerts),
    ] {
        assert!(ui.area(action).is_some());
    }
    assert_eq!(ui.action(AddFeed(Feed::Chat), ""), Effect::Persist);
    ui.action(Open(Page::LayerOptions(0)), "");
    ui.render(&mut canvas);
    assert!(ui.area(Simulate).is_none());
    assert!(ui.area(Open(Page::Audience(Tab::ChatDesign))).is_some());
    let fx = Effects {
        blur: 4,
        ..Default::default()
    };
    ui.action(Open(Page::SourceEffects(0)), "");
    assert_eq!(ui.action(SetEffects(0, fx), ""), Effect::Persist);
    ui.action(Close, "");
    assert!(matches!(ui.artwork(640,360,true).unwrap().as_slice(),
        [Artwork::Video(1,..), Artwork::Live(Feed::Chat, _, e)] if *e == fx));
    assert!(matches!(
        ui.artwork(640, 360, false).unwrap().as_slice(),
        [Artwork::Video(1, ..)]
    ));
    assert_eq!(ui.action(Reorder(0, 1), ""), Effect::Persist);
    assert!(matches!(
        ui.artwork(640, 360, true).unwrap().as_slice(),
        [Artwork::Live(..), Artwork::Video(0, ..)]
    ));
    ui.action(Open(Page::AddText), "");
    assert_eq!(ui.action(Apply, "First"), Effect::Persist);
    ui.action(Open(Page::EditText(0)), "");
    assert_eq!(ui.action(Apply, "Second"), Effect::Persist);
    ui.select_source(SourceId::Layer(0));
    ui.shift_select(SourceId::Layer(2), -1., -1.);
    assert_eq!(ui.action(Group, ""), Effect::Persist);
    assert_eq!(ui.action(Ungroup, ""), Effect::Persist);
    ui.action(Open(Page::RemoveLayer(0)), "");
    assert_eq!(ui.action(Delete, ""), Effect::Persist);
    assert_eq!(ui.action(Undo, ""), Effect::Persist);
    assert!(matches!(&ui.doc.scene().layers[0].source,Source::Text(t) if t=="Second"));
    let accepted = ui.snapshot();
    assert_eq!(
        ui.action(Browse(SourceList::Webcams), ""),
        Effect::Targets(SourceList::Webcams)
    );
    assert!(ui.select_target(VideoSource {
        kind: SourceList::Webcams,
        device: "camera-1".into(),
        name: "Camera".into(),
        session: None,
    }));
    assert!(!accepted.matches(&ui));
    accepted.restore(&mut ui);
    assert!(accepted.matches(&ui));
    assert_eq!(ui.page, Page::Studio);
    assert!(ui.live.as_ref().unwrap().active(Mode::Stream));
    ui.live.as_mut().unwrap().changing = true;
    assert!(!ui.can_edit_sources());
    assert_eq!(ui.action(Undo, ""), Effect::None);
    assert_eq!(ui.action(Open(Page::AddSource), ""), Effect::None);
    ui.live.as_mut().unwrap().changing = false;
    ui.live.as_mut().unwrap().stopping = true;
    assert!(!ui.can_edit_sources());
    assert_eq!(ui.action(Visible(0), ""), Effect::None);
}

#[test]
fn twitch_protection_follows_active_outputs_and_is_reachable_while_live() {
    let mut ui = running(Mode::Stream);
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.doc.audience.streamerbot = Some(Default::default());
    ui.doc.outputs.streams[1].site = 2;
    assert!(!simulcast(&ui.doc));
    ui.doc.audience.twitch = true;
    assert!(!simulcast(&ui.doc));
    ui.doc.outputs.streams[1].site = 3;
    ui.doc.outputs.streams[1].server = "rtmps://not-twitch.tv/app".into();
    assert!(!simulcast(&ui.doc));
    ui.doc.outputs.streams[1].server = "rtmps://ingest.global-contribute.live-video.net/app".into();
    assert!(simulcast(&ui.doc));
    ui.doc.outputs.streams[1].site = 1;
    ui.doc.outputs.streams[1].paused = true;
    assert!(!simulcast(&ui.doc));
    ui.doc.outputs.streams[1].paused = false;
    assert!(simulcast(&ui.doc));
    ui.live
        .as_mut()
        .unwrap()
        .reconfigure(&Mode::Stream.plan(&ui.doc).unwrap());
    // Changing the next stream's destinations must not hide current protection.
    ui.doc.outputs.streams[1].paused = true;
    assert!(!simulcast(&ui.doc));
    assert!(ui.simulcast());
    let mut canvas = Canvas::new(850, 520, 1.);
    ui.render(&mut canvas);
    let action = Audience(Command::ChatFilters);
    let button = ui.area(action).unwrap();
    assert_eq!(ui.hit(button.cx(), button.cy()), Some(action));
    assert_eq!(ui.action(action, ""), Effect::Redraw);
    assert_eq!(ui.page, Page::Audience(Tab::ChatDesign));
    assert_eq!(ui.audience.chat_section, 6);
    ui.render(&mut canvas);
    assert!(ui.area(Audience(Command::Simulcast)).is_some());
    assert!(!ui.doc.audience_options().permitted(true));
    assert_eq!(ui.action(Audience(Command::Simulcast), ""), Effect::Persist);
    assert!(ui.doc.audience_options().permitted(true));
}

#[test]
fn edit_settings_and_manage_scenes_during_every_output_combination() {
    use capture_studio::editor::{AudioEndpoint, Toggle};
    use capture_studio::outputs::RECORDING;
    for (mode, both) in [
        (Mode::Buffer, false),
        (Mode::Record, false),
        (Mode::Stream, false),
        (Mode::Stream, true),
    ] {
        let mut ui = running(mode);
        if both {
            let live = ui.live.as_mut().unwrap();
            live.reconfigure(&live.change(&ui.doc, Mode::Record, true).unwrap());
        }
        let mut canvas = Canvas::new(850, 520, 1.);
        ui.render(&mut canvas);
        for action in [
            Open(Page::Menu(4)),
            Open(Page::AddScene),
            Open(Page::SceneOptions),
        ] {
            let hit = ui.area(action).unwrap();
            assert_eq!(ui.hit(hit.cx(), hit.cy()), Some(action));
        }
        assert_eq!(ui.action(Open(Page::Menu(4)), ""), Effect::Redraw);
        ui.render(&mut canvas);
        for page in [
            Page::View,
            Page::Profile(RECORDING),
            Page::Output,
            Page::Audio,
            Page::Replay,
            Page::Keys,
            Page::Hardware,
            Page::Appearance,
        ] {
            let a = Open(page);
            let area = ui.area(a).unwrap();
            assert_eq!(ui.hit(area.cx(), area.cy()), Some(a));
            assert_eq!(ui.action(a, ""), Effect::Redraw);
            assert!(ui.draft.is_some());
            ui.render(&mut canvas);
            assert!(ui.area(CheckPc).is_none());
            assert_eq!(ui.action(CheckPc, ""), Effect::None);
            assert_eq!(ui.action(Repair, ""), Effect::None);
        }
        assert_eq!(ui.action(Open(Page::Audio), ""), Effect::Redraw);
        ui.action(AudioTab(1), "");
        ui.render(&mut canvas);
        assert!(ui.area(AudioList(AudioEndpoint::Microphone)).is_some());
        assert!(ui.area(TestLevels).is_none());
        assert!(ui.area(AudioTab(2)).is_some() && ui.area(AudioTab(3)).is_some());
        ui.action(Toggle(Toggle::Mic), "");
        ui.action(Open(Page::Replay), "");
        ui.action(Replay(2), "");
        assert_eq!(ui.action(Apply, ""), Effect::ApplySettings);
        assert_eq!(ui.doc.replay, 1);
        assert!(ui.draft.as_ref().unwrap().mic);
        ui.action(Close, "");
        assert!(!ui.doc.mic);
        ui.action(Open(Page::AddScene), "");
        assert_eq!(ui.action(Apply, "Intermission"), Effect::Persist);
        assert_eq!(ui.doc.scene().name, "Intermission");
        assert_eq!(ui.action(Duplicate, ""), Effect::Persist);
        ui.action(Open(Page::Rename), "");
        assert_eq!(ui.action(Apply, "Ending"), Effect::Persist);
        ui.action(Open(Page::RemoveScene), "");
        assert_eq!(ui.action(Delete, ""), Effect::Persist);
        assert_eq!(ui.doc.scene().name, "Intermission");
        let live = ui.live.as_ref().unwrap();
        assert_eq!(live.mode, mode);
        assert_eq!(live.full, both || mode == Mode::Record);
        assert_eq!(live.replay, 1);
    }
}

#[test]
fn rejecting_a_scene_removal_restores_the_live_scene_without_replacing_its_neighbor() {
    let mut ui = running(Mode::Record);
    ui.action(Open(Page::AddScene), "");
    ui.action(Apply, "Other");
    for index in [1, 0] {
        ui.action(SelectScene(index), "");
        let accepted = ui.snapshot();
        let name = ui.doc.scene().name.clone();
        let other = ui.doc.scenes[1 - index].clone();
        ui.action(Open(Page::RemoveScene), "");
        assert_eq!(ui.action(Delete, ""), Effect::Persist);
        assert!(!accepted.matches(&ui));
        accepted.restore(&mut ui);
        assert_eq!(ui.doc.scenes.len(), 2);
        assert_eq!(ui.doc.scene().name, name);
        assert_eq!(ui.doc.scenes[0].name, other.name);
        assert_eq!(ui.doc.scenes[0].layers, other.layers);
    }
}

#[test]
fn a_running_portrait_output_keeps_its_sources_when_saved_layout_changes() {
    let mut ui = running(Mode::Stream);
    ui.doc.outputs.streams[0].profile.vertical = true;
    ui.live
        .as_mut()
        .unwrap()
        .reconfigure(&Mode::Stream.plan(&ui.doc).unwrap());
    ui.doc.scene_mut().layers[0].keep_side(1);
    ui.doc.outputs.wide_only();
    ui.doc.vertical = false;
    assert_eq!(ui.doc.visible_videos().count(), 0);
    assert_eq!(ui.doc.videos_for_layout(ui.capture_vertical()).count(), 1);
    ui.live = None;
    assert!(!ui.capture_vertical());
}

#[test]
fn shared_twitch_video_stays_private_and_only_independent_youtube_gets_chat() {
    use capture_studio::audience::{Board, Event, Line, Tiles};
    use std::{sync::Arc, time::Instant};

    let mut ui = running(Mode::Stream);
    ui.doc.tier = 2;
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.doc.scene_mut().add_feed(Feed::Alerts, 2);
    ui.doc.audience.chat_style.animate = false;
    ui.doc.outputs.streams[1].site = 3;
    ui.doc.outputs.streams[1].server = "rtmps://live.twitch.tv/app".into();
    ui.doc.outputs.streams[2].site = 2;
    ui.doc.outputs.streams[2].profile.kbps += 1000;
    ui.doc.outputs.follow = None;
    ui.doc.outputs.record.kbps += 2000;
    let plan = Mode::outputs(&ui.doc, true, true).unwrap();
    ui.live.as_mut().unwrap().reconfigure(&plan);
    // Saving a different next-start setup must not change who gets these frames.
    ui.doc.outputs.streams[1].paused = true;
    assert!(ui.youtube_chat());
    let live = ui.live.as_ref().unwrap();
    let routes = live.overlays;
    let [shared, youtube, local] = live.groups.as_slice() else {
        panic!()
    };
    assert_eq!(shared.slots, [0, 1]);
    assert_eq!(youtube.slots, [2]);
    assert!(local.slots.is_empty());
    let mut board = Board::default();
    board.apply(Event::Message(Line::example()));
    let mut settings = ui.doc.audience_settings();
    for consent in [false, true, false] {
        settings.overlay.simulcast = consent;
        let display = routes
            .display(&mut board, &settings, false, Instant::now())
            .unwrap();
        assert!(display.alert.is_none());
        let next = routes
            .publish(Arc::new(Tiles::new(&display, None)), settings.overlay)
            .unwrap();
        assert_eq!(next.for_group(shared).is_some(), consent);
        assert!(next.for_group(local).is_none());
        let tile = next.for_group(youtube).unwrap();
        assert!(tile.chat.is_some() && tile.alerts.is_none());
    }
    board.apply(Event::Clear(1));
    assert!(routes
        .display(&mut board, &settings, true, Instant::now())
        .is_none());

    ui.doc.outputs.streams[1].paused = false;
    ui.doc.outputs.streams[2].paused = true;
    ui.live
        .as_mut()
        .unwrap()
        .reconfigure(&Mode::Stream.plan(&ui.doc).unwrap());
    assert!(!ui.youtube_chat());
    let routes = ui.live.as_ref().unwrap().overlays;
    let mut twitch_message = Line::example();
    twitch_message.source = 0;
    board.apply(Event::Message(twitch_message));
    assert!(routes
        .display(&mut board, &settings, false, Instant::now())
        .is_none());
    let preview = routes
        .display(&mut board, &settings, true, Instant::now())
        .unwrap();
    assert!(routes
        .publish(Arc::new(Tiles::new(&preview, None)), settings.overlay)
        .is_none());
}
