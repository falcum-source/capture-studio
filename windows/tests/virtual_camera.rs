use capture_studio::{
    draw::Canvas,
    editor::{Action, Artwork, Editor, Effect, Page},
    live::{CameraLayout, Live, Mode},
    panels::CAMERA_MENU,
    studio::{Feed, Source, Studio},
};

fn click(ui: &mut Editor, canvas: &mut Canvas, action: Action) -> Effect {
    ui.render(canvas);
    let r = ui.area(action).unwrap();
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(action));
    ui.action(action, "")
}

#[test]
fn camera_menu_routes_the_selected_canvas_without_starting_saved_outputs() {
    for (layout, size) in [
        (CameraLayout::Horizontal, (1280, 720)),
        (CameraLayout::Vertical, (720, 1280)),
    ] {
        let mut doc = Studio::read("", || 2);
        doc.vertical = true;
        doc.outputs.example();
        doc.replay = 1;
        doc.full = true;
        let mut ui = Editor::new(doc);
        let mut canvas = Canvas::new(850, 520, 1.);
        let menu = Action::Open(Page::Menu(CAMERA_MENU));
        let mode = Mode::Camera(layout);
        assert_eq!(click(&mut ui, &mut canvas, menu), Effect::Redraw);
        assert_eq!(
            click(&mut ui, &mut canvas, Action::Start(mode)),
            Effect::Start(mode)
        );
        let q = layout.quality();
        assert_eq!((q.width, q.height), size);
        assert_eq!(q.fps, 30);
        let plan = mode.plan(&ui.doc).unwrap();
        assert!(!plan.full);
        assert_eq!(plan.replay, 0);
        assert_eq!(plan.outputs.active().count(), 0);
        let mut live = Live::new(mode, &plan);
        live.started = true;
        assert!(live.groups.is_empty());
        assert_eq!(live.settings(&ui.doc).unwrap().replay, 0);
        ui.live = Some(live);
        ui.open(Page::Studio);
        assert_eq!(ui.output_action(mode), Action::Stop);
        assert_eq!(click(&mut ui, &mut canvas, menu), Effect::Redraw);
        assert_eq!(click(&mut ui, &mut canvas, Action::Stop), Effect::Stop);
        assert!(ui.doc.full);
        assert_eq!(ui.doc.outputs.active().count(), 3);
    }
}

#[test]
fn vertical_requires_an_enabled_layout_and_retains_its_sources_when_hidden() {
    let mut ui = Editor::new(Studio::default());
    let mode = Mode::Camera(CameraLayout::Vertical);
    ui.doc.vertical = false;
    assert!(mode.plan(&ui.doc).is_err());
    ui.doc.vertical = true;
    let mut live = Live::new(mode, &mode.plan(&ui.doc).unwrap());
    live.started = true;
    ui.live = Some(live);
    ui.doc.vertical = false;
    assert!(ui.capture_vertical());
    assert_eq!(
        ui.action(Action::Start(Mode::Camera(CameraLayout::Horizontal)), ""),
        Effect::None
    );
    ui.live = None;
    assert!(!ui.capture_vertical());
}

#[test]
fn camera_and_encoded_outputs_stop_independently() {
    let mut doc = Studio::read("", || 2);
    doc.outputs.example();
    doc.replay = 1;
    doc.vertical = true;
    let mut ui = Editor::new(doc);
    let camera = Mode::Camera(CameraLayout::Horizontal);
    for mode in [Mode::Record, Mode::Stream] {
        let mut live = Live::new(camera, &camera.plan(&ui.doc).unwrap());
        live.started = true;
        let plan = live.change(&ui.doc, mode, true).unwrap();
        live.reconfigure(&plan);
        assert!(live.active(mode) && live.active(camera));
        assert_eq!(live.replay, 1);
        ui.live = Some(live);
        assert_eq!(ui.output_action(mode), Action::StopOutput(mode));
        assert_eq!(ui.output_action(camera), Action::StopOutput(camera));
        let mut live = ui.live.take().unwrap();
        let camera_off = live.change(&ui.doc, camera, false).unwrap();
        assert_eq!(camera_off.groups(), live.groups);
        let media_off = live.change(&ui.doc, mode, false).unwrap();
        live.reconfigure(&media_off);
        assert_eq!(live.mode, camera);
        assert_eq!(live.replay, 0);
        assert!(live.groups.is_empty());
    }
}

#[test]
fn camera_layout_uses_local_artwork_and_excludes_private_feeds() {
    let mut ui = Editor::new(Studio::default());
    ui.doc.vertical = true;
    ui.doc.scene_mut().layers[0].positions[1].crop.left = 0.1;
    ui.doc.add_layer(Source::Audience(Feed::Chat));
    for layout in [CameraLayout::Horizontal, CameraLayout::Vertical] {
        let q = layout.quality();
        let layers = ui.artwork(q.width, q.height, false).unwrap();
        let [Artwork::Video(_, position, _)] = layers.as_slice() else {
            panic!("expected just the display");
        };
        let cropped = layout == CameraLayout::Vertical;
        assert_eq!(position.crop.left > 0., cropped);
    }
}
