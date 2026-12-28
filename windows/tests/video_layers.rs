use capture_studio::{
    draw::Canvas,
    editor::{Action, Artwork, Editor, Effect, Page, Preview, SourceList, VideoStatus},
    live::{Live, Mode},
    studio::{Placement, Source, Studio, VideoSource, MAX_VIDEOS},
    transform::SourceId,
};

fn camera() -> VideoSource {
    VideoSource {
        kind: SourceList::Webcams,
        name: "Cam Link 4K".into(),
        device: "usb-card".into(),
        session: None,
    }
}

fn reload(doc: &Studio) -> Studio {
    Studio::read(&serde_json::to_string(doc).unwrap(), || panic!())
}

#[test]
fn cam_link_and_display_remain_independent_on_both_canvases_and_outputs() {
    let mut ui = Editor::new(Studio::default());
    let display = ui.doc.scene().layers[0].clone();
    ui.action(Action::Layout(true), "");
    ui.open(Page::AddSource);
    ui.action(Action::Browse(SourceList::Webcams), "");
    assert!(ui.select_target(camera()));
    assert_eq!(ui.doc.scene().layers[1], display);
    assert_eq!(ui.selected, Some(SourceId::Video(0)));
    ui.preview = Preview::Visible;
    ui.video_status[1] = VideoStatus::Ready(16. / 9.);
    ui.video_status[0] = VideoStatus::Failed(0x80070005u32 as i32);
    let mut canvas = Canvas::new(1266, 819, 1.);
    ui.render(&mut canvas);
    for stage in ui.stages {
        // The middle of the display still passes through to the GPU.
        assert_eq!(
            canvas
                .pixels
                .pixel(stage.cx() as u32, stage.cy() as u32)
                .unwrap()
                .alpha(),
            0
        );
    }
    ui.open(Page::LayerOptions(0));
    ui.render(&mut canvas);
    let retry = ui.area(Action::RetryPreview).unwrap();
    assert_eq!(ui.hit(retry.cx(), retry.cy()), Some(Action::RetryPreview));
    ui.action(Action::RetryPreview, "");
    ui.video_status[0] = VideoStatus::Ready(16. / 9.);
    ui.render(&mut canvas);
    for (side, (w, h)) in [(1280, 720), (720, 1280)].into_iter().enumerate() {
        let inset = ui.layer_frames[side][0].visible;
        let screen = ui.layer_frames[side][1].visible;
        assert!(inset.w < screen.w);
        assert_eq!(
            ui.hit(inset.cx(), inset.cy()),
            Some(Action::Select(SourceId::Video(0)))
        );
        for stream in [false, true] {
            let scene = ui.artwork(w, h, stream).unwrap();
            let [Artwork::Video(1, screen_pos), Artwork::Video(0, cam_pos)] = scene.as_slice()
            else {
                panic!("missing video layer")
            };
            assert_eq!(*screen_pos, Placement::FIT);
            assert_eq!(
                cam_pos.video_frame(ui.stages[side], 16. / 9.).visible,
                inset
            );
        }
    }
    ui.action(Action::Lock(0), "");
    assert!(!ui.press(
        Action::Select(SourceId::Video(0)),
        ui.stages[0].cx(),
        ui.stages[0].cy()
    ));
    ui.action(Action::Lock(0), "");
    ui.action(Action::Move(0, false), "");
    assert_eq!(ui.doc.scene().layers[0], display);
    assert_eq!(ui.selected, Some(SourceId::Video(1)));
    assert_eq!(reload(&ui.doc).scene().layers, ui.doc.scene().layers);
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    ui.render(&mut canvas);
    assert!(ui.area(Action::Visible(0)).is_some());
    assert_eq!(ui.action(Action::Visible(0), ""), Effect::Persist);
    assert!(ui.doc.preview);
    assert!(matches!(
        ui.artwork(1280, 720, false).unwrap().as_slice(),
        [Artwork::Video(1, _)]
    ));
    ui.live = None;
    ui.open(Page::RemoveLayer(0));
    ui.action(Action::Delete, "");
    assert_eq!(reload(&ui.doc).scene().layers[0].video(), Some(&camera()));
}

#[test]
fn old_display_transforms_migrate_once_and_empty_scenes_stay_empty() {
    let old =
        r#"{"scenes":[{"name":"old","layers":[],"capture":[{"x":0.2,"y":0.3,"width":0.6},null]}]}"#;
    let mut ui = Editor::new(Studio::read(old, || panic!()));
    assert_eq!(ui.doc.scene().layers[0].positions[0].width, 0.6);
    assert_eq!(ui.doc.scene().layers[0].positions[1], Placement::FIT);
    ui.action(Action::Duplicate, "");
    ui.open(Page::RemoveLayer(0));
    ui.action(Action::Delete, "");
    assert!(ui.doc.scene().layers.is_empty());
    assert!(ui.artwork(1280, 720, true).unwrap().is_empty());
    let saved = reload(&ui.doc);
    assert!(saved.scene().layers.is_empty());
    assert_eq!(saved.scenes[0].layers.len(), 1);
    ui.select_target(camera());
    assert_eq!(ui.doc.scene().layers[0].positions, [Placement::FIT; 2]);
    assert_eq!(ui.doc.scenes[0].layers[0].name(), "Primary display");
}

#[test]
fn video_interleaves_with_titles_and_session_data_stays_private() {
    let mut ui = Editor::new(Studio::default());
    ui.doc.add_layer(Source::Text("Behind".into()));
    ui.select_target(camera());
    ui.doc.add_layer(Source::Text("Above".into()));
    let layers = ui.artwork(1280, 720, true).unwrap();
    assert!(matches!(
        layers.as_slice(),
        [
            Artwork::Video(3, _),
            Artwork::Static(_),
            Artwork::Video(1, _),
            Artwork::Static(_)
        ]
    ));
    ui.select_target(VideoSource {
        kind: SourceList::Browser,
        name: String::new(),
        device: String::new(),
        session: Some((7, "private.example".into())),
    });
    assert!(!serde_json::to_string(&ui.doc)
        .unwrap()
        .contains("private.example"));
    assert!(reload(&ui.doc).scene().layers[0]
        .video()
        .unwrap()
        .session
        .is_none());
    while ui.doc.scene().videos().count() < MAX_VIDEOS {
        assert!(ui.select_target(camera()));
    }
    let before = ui.doc.scene().layers.clone();
    assert!(!ui.select_target(camera()));
    assert_eq!(reload(&ui.doc).scene().layers.len(), before.len());
    assert_eq!(ui.doc.scene().layers, before);
}
