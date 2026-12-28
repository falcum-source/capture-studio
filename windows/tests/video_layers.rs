use capture_studio::{
    draw::{Canvas, Rect, ACCENT},
    editor::{Action, Artwork, Editor, Effect, Page, Preview, SourceList, VideoStatus},
    live::{Live, Mode},
    studio::{Feed, Placement, Source, Studio, VideoSource, MAX_VIDEOS},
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

// Canvas and row share a Select action. The list is painted last.
fn row(ui: &Editor, index: usize) -> Rect {
    let action = Action::Select(ui.doc.scene().layers[index].id(index));
    ui.hits
        .iter()
        .rev()
        .find(|h| h.action == action)
        .unwrap()
        .area
}

fn press_row(ui: &mut Editor, index: usize) {
    let r = row(ui, index);
    let a = ui.hit(r.cx(), r.cy()).unwrap();
    assert!(ui.press(a, r.cx(), r.cy()));
}

#[test]
fn dragging_chat_below_cam_link_changes_only_the_active_canvas() {
    let mut ui = Editor::new(Studio::default());
    ui.action(Action::Layout(true), "");
    ui.select_target(camera());
    ui.action(Action::CanvasSide(1), "");
    ui.action(Action::LinkHorizontal(0), "");
    ui.doc.scene_mut().layers[0].positions = [Placement::FIT; 2];
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.doc.scene_mut().layers[0].positions[1].y = 0.36;
    ui.doc.scene_mut().layers[0].positions[0].crop.right = 0.1;
    ui.side = 1;
    ui.preview = Preview::Visible;
    ui.video_status[1] = VideoStatus::Ready(16. / 9.);
    ui.video_status[2] = VideoStatus::Ready(16. / 9.);
    ui.action(Action::Simulate, "");
    let before = ui.doc.scene().layers.clone();
    let mut canvas = Canvas::new(1280, 800, 1.);
    ui.render(&mut canvas);
    let chat = ui
        .layer_frames
        .each_ref()
        .map(|frames| frames[0].visible.inset(9.));
    let has_chat_pixels = |c: &Canvas, area: Rect| {
        let [l, t, r, b] = c.bounds_px(area);
        (t..b).any(|y| (l..r).any(|x| c.pixels.pixel(x, y).unwrap().alpha() != 0))
    };
    for r in chat {
        assert!(has_chat_pixels(&canvas, r));
        assert_eq!(
            ui.hit(r.cx(), r.cy()),
            Some(Action::Select(SourceId::Layer(0)))
        );
    }

    press_row(&mut ui, 0);
    let cam = row(&ui, 1);
    ui.motion(cam.cx(), cam.b() - 3.);
    ui.render(&mut canvas);
    assert_eq!(ui.doc.scene().layers, before);
    let marker = canvas
        .pixels
        .pixel(cam.cx() as u32, cam.b() as u32)
        .unwrap();
    assert_eq!(
        [marker.red(), marker.green(), marker.blue()],
        canvas.ink(ACCENT).to_be_bytes()[1..]
    );
    let action = ui.finish_source_drag(cam.cx(), cam.b()).unwrap();
    assert_eq!(ui.action(action, ""), Effect::Persist);
    assert_eq!(ui.selected, Some(SourceId::Layer(1)));
    assert_eq!(ui.side, 1);
    assert!(ui.simulation.is_some());
    assert_eq!(ui.doc.scene().layers[0], before[1]);
    assert_eq!(ui.doc.scene().layers[1], before[0]);
    assert_eq!(ui.doc.scene().layers[2], before[2]);
    assert_eq!(reload(&ui.doc).scene().layers, ui.doc.scene().layers);
    ui.render(&mut canvas);
    for (side, (w, h)) in [(1280, 720), (720, 1280)].into_iter().enumerate() {
        let r = chat[side];
        assert_eq!(has_chat_pixels(&canvas, r), side == 0);
        let hit = if side == 0 {
            SourceId::Layer(0)
        } else {
            SourceId::Video(1)
        };
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(Action::Select(hit)));
        let artwork = ui.artwork(w, h, true).unwrap();
        if side == 0 {
            assert!(matches!(artwork.as_slice(),
                [Artwork::Video(2, ..), Artwork::Video(1, ..), Artwork::Live(Feed::Chat, p, _)]
                if *p == before[0].positions[side]));
        } else {
            assert!(matches!(artwork.as_slice(),
                [Artwork::Video(2, ..), Artwork::Live(Feed::Chat, p, _), Artwork::Video(1, ..)]
                if *p == before[0].positions[side]));
        }
    }

    press_row(&mut ui, 0);
    let action = ui.finish_source_drag(cam.cx(), row(&ui, 1).y + 3.).unwrap();
    ui.action(action, "");
    assert_eq!(ui.doc.scene().order(1).collect::<Vec<_>>(), [0, 1, 2]);
    ui.render(&mut canvas);
    assert!(chat.iter().all(|r| has_chat_pixels(&canvas, *r)));
}

#[test]
fn source_drag_scrolls_and_inserts_without_swapping_or_changing_visibility() {
    let mut ui = Editor::new(Studio::default());
    for i in 0..7 {
        ui.open(Page::AddText);
        ui.action(Action::Apply, &format!("Layer {i}"));
    }
    ui.action(Action::Visible(0), "");
    let before = ui.doc.scene().layers.clone();
    let mut c = Canvas::new(1380, 840, 1.5);
    ui.render(&mut c);
    let bottom = row(&ui, ui.rows - 1);
    let top = row(&ui, 0);
    press_row(&mut ui, 0);
    ui.motion(bottom.cx(), bottom.b() - 2.);
    for _ in 0..before.len() - ui.rows {
        assert!(ui.scroll_source_drag());
        ui.render(&mut c);
    }
    assert!(!ui.scroll_source_drag());
    let action = ui.finish_source_drag(bottom.cx(), bottom.b()).unwrap();
    assert_eq!(ui.action(action, ""), Effect::Persist);
    let last = before.len() - 1;
    assert_eq!(ui.doc.scene().layers[..last], before[1..]);
    assert_eq!(ui.doc.scene().layers[last], before[0]);
    assert_eq!(ui.selected, Some(SourceId::Layer(last)));
    ui.render(&mut c);
    press_row(&mut ui, last);
    ui.motion(top.cx(), top.y + 2.);
    while ui.scroll_source_drag() {
        ui.render(&mut c);
    }
    let action = ui.finish_source_drag(top.cx(), top.y).unwrap();
    ui.action(action, "");
    assert_eq!(ui.source_offset, 0);
    assert_eq!(ui.doc.scene().layers, before);
}

#[test]
fn source_clicks_outside_drops_locks_and_live_controls_preserve_order() {
    let mut ui = Editor::new(Studio::default());
    ui.select_target(camera());
    ui.action(Action::TogglePreview, "");
    let mut c = Canvas::new(920, 560, 1.);
    ui.render(&mut c);
    let before = ui.doc.scene().layers.clone();
    let cam = row(&ui, 0);
    let display = row(&ui, 1);
    for a in [
        Action::Visible(0),
        Action::Lock(0),
        Action::Open(Page::LayerOptions(0)),
    ] {
        let r = ui.area(a).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
        assert!(!ui.press(a, r.cx(), r.cy()));
    }
    press_row(&mut ui, 0);
    assert_eq!(ui.finish_source_drag(cam.cx(), cam.cy() + 2.), None);
    press_row(&mut ui, 0);
    ui.motion(display.cx(), display.b());
    assert_eq!(ui.finish_source_drag(cam.x - 20., display.b()), None);
    assert_eq!(ui.doc.scene().layers, before);
    ui.action(Action::Lock(0), "");
    let select = Action::Select(SourceId::Video(0));
    assert!(!ui.press(select, cam.cx(), cam.cy()));
    assert_eq!(ui.action(Action::Reorder(0, 1), ""), Effect::None);
    ui.action(Action::Lock(0), "");
    press_row(&mut ui, 0);
    let action = ui.finish_source_drag(display.cx(), display.cy()).unwrap();
    assert_eq!(ui.action(action, ""), Effect::Persist);
    assert_eq!(ui.selected, Some(SourceId::Video(1)));
    assert_eq!(ui.doc.scene().layers[1], before[0]);
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    ui.render(&mut c);
    assert!(!ui.press(select, cam.cx(), cam.cy()));
    assert_eq!(ui.action(Action::Reorder(1, 0), ""), Effect::None);
    assert_eq!(ui.doc.scene().layers[1], before[0]);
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
    ui.action(Action::CanvasSide(1), "");
    ui.action(Action::LinkHorizontal(0), "");
    ui.action(Action::CanvasSide(0), "");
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
            let [Artwork::Video(1, screen_pos, _), Artwork::Video(0, cam_pos, _)] =
                scene.as_slice()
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
    assert_eq!(ui.doc.scene().layers[0].source, display.source);
    assert_eq!(ui.selected, Some(SourceId::Video(1)));
    assert_eq!(reload(&ui.doc).scene().layers, ui.doc.scene().layers);
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    ui.render(&mut canvas);
    assert!(ui.area(Action::Visible(0)).is_some());
    assert_eq!(ui.action(Action::Visible(0), ""), Effect::Persist);
    assert!(ui.doc.preview);
    assert!(matches!(
        ui.artwork(1280, 720, false).unwrap().as_slice(),
        [Artwork::Video(1, _, _)]
    ));
    ui.live = None;
    ui.open(Page::RemoveLayer(0));
    ui.action(Action::Delete, "");
    let saved = reload(&ui.doc);
    assert_eq!(saved.scene().order(0).collect::<Vec<_>>(), [1]);
    assert_eq!(saved.scene().layers[1].video(), Some(&camera()));
    assert!(saved.scene().layers[0].shown(1));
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
    assert_eq!(ui.doc.scene().order(0).len(), 0);
    assert_eq!(ui.doc.scene().order(1).len(), 1);
    ui.action(Action::Layout(true), "");
    ui.action(Action::CanvasSide(1), "");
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
            Artwork::Video(3, _, _),
            Artwork::Static(_),
            Artwork::Video(1, _, _),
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
