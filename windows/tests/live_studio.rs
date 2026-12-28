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
        Open(Page::Output),
        Open(Page::View),
        Open(Page::Audience(Tab::Accounts)),
        Simulate,
    ] {
        assert_eq!(ui.action(a, ""), Effect::None);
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
