use capture_studio::{
    draw::Canvas,
    editor::{Action::*, Artwork, Editor, Effect, Page, Preview, SourceList, VideoStatus},
    live::{Live, Mode},
    studio::{
        Effects, Feed, Placement, Scope, Source, Studio, VideoSource, MAX_OVERLAYS, MAX_VIDEOS,
    },
    transform::SourceId,
    transition::Snapshot,
};

fn editor() -> Editor {
    let mut doc = Studio::default();
    doc.vertical = true;
    doc.scene_mut().layers.clear();
    let mut ui = Editor::new(doc);
    ui.preview = Preview::Visible;
    ui
}

fn reload(ui: &Editor) -> Editor {
    let saved = serde_json::to_string(&ui.doc).unwrap();
    Editor::new(Studio::read(&saved, || panic!("invalid settings")))
}

fn add_text(ui: &mut Editor, value: &str) {
    ui.open(Page::AddText);
    assert_eq!(ui.action(Apply, value), Effect::Persist);
}

fn effects(ui: &mut Editor, i: usize, opacity: u8, saturation: u8) {
    ui.open(Page::SourceEffects(i));
    assert_eq!(
        ui.action(
            SetEffects(
                i,
                Effects {
                    opacity,
                    saturation
                }
            ),
            ""
        ),
        Effect::Persist
    );
    ui.action(Close, "");
}

fn camera() -> VideoSource {
    VideoSource {
        kind: SourceList::Webcams,
        name: "USB camera".into(),
        device: "camera-1".into(),
        session: None,
    }
}

fn names(ui: &Editor, side: usize) -> Vec<&str> {
    let scene = ui.doc.scene();
    scene.order(side).map(|i| scene.layers[i].name()).collect()
}

#[test]
fn vertical_add_menu_links_and_detaches_without_changing_the_other_canvas() {
    let mut ui = editor();
    add_text(&mut ui, "Camera title");
    assert!(ui.overlay(false).unwrap().is_some());
    assert!(ui.overlay(true).unwrap().is_none());
    let mut canvas = Canvas::new(920, 560, 1.);
    let mut click = |ui: &mut Editor, a| {
        ui.render(&mut canvas);
        let hit = ui
            .hits
            .iter()
            .rev()
            .find(|h| h.action == a)
            .unwrap_or_else(|| panic!("missing {a:?}"))
            .area;
        assert_eq!(ui.hit(hit.cx(), hit.cy()), Some(a));
        assert_ne!(ui.action(a, ""), Effect::None);
    };
    click(&mut ui, CanvasSide(1));
    click(&mut ui, Open(Page::AddSource));
    click(&mut ui, Open(Page::HorizontalSources(0)));
    click(&mut ui, LinkHorizontal(0));
    assert_eq!(ui.selected, Some(SourceId::Layer(0)));
    assert_eq!(ui.action(LinkHorizontal(0), ""), Effect::None);
    click(&mut ui, Open(Page::LayerOptions(0)));
    click(&mut ui, Open(Page::SourceEffects(0)));
    let fx = Effects {
        opacity: 50,
        saturation: 100,
    };
    click(&mut ui, SetEffects(0, fx));
    click(&mut ui, Close);
    for side in [false, true] {
        let art = ui.overlay(side).unwrap().unwrap();
        assert_eq!(art.pixels().iter().map(|p| p.alpha()).max(), Some(128));
    }
    ui.open(Page::EditText(0));
    ui.action(Apply, "Updated");
    assert_eq!(names(&ui, 0), ["Updated"]);
    let mut ui = reload(&ui);
    click(&mut ui, CanvasSide(1));
    click(&mut ui, Open(Page::LayerOptions(0)));
    click(&mut ui, MakeIndependent(0));
    assert_eq!(ui.doc.scene().layers.len(), 2);
    assert_eq!(ui.doc.scene().layers[0].effects, fx);
    ui.action(Undo, "");
    assert!(ui.doc.scene().layers[0].linked());
    ui.action(Redo, "");
    effects(&mut ui, 0, 25, 0);
    ui.open(Page::EditText(0));
    ui.action(Apply, "Vertical");
    let ui = reload(&ui);
    assert_eq!(names(&ui, 0), ["Updated"]);
    assert_eq!(names(&ui, 1), ["Vertical"]);
    assert_eq!(ui.doc.scene().layers[1].effects, fx);
    assert_eq!(ui.doc.scene().layers[0].effects.opacity, 25);
}

#[test]
fn duplicated_camera_keeps_geometry_and_has_its_own_effects_and_history() {
    let mut ui = editor();
    assert!(ui.select_target(camera()));
    ui.doc.scene_mut().layers[0].positions[0].crop.left = 0.125;
    effects(&mut ui, 0, 75, 50);
    let original = ui.doc.scene().layers[0].clone();
    assert_eq!(ui.action(DuplicateSource(0), ""), Effect::Persist);
    assert_eq!(ui.selected, Some(SourceId::Video(0)));
    let copy = &ui.doc.scene().layers[0];
    assert_eq!(copy.video(), original.video());
    assert_eq!(copy.positions, original.positions);
    assert_eq!(copy.effects, original.effects);
    assert_ne!(copy.label(), original.label());
    effects(&mut ui, 0, 50, 0);
    assert_eq!(ui.doc.scene().layers[1], original);
    assert!(ui.artwork(720, 1280, true).unwrap().is_empty());
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[0].effects, original.effects);
    ui.action(Undo, "");
    assert_eq!(
        ui.doc.scene().layers.as_slice(),
        std::slice::from_ref(&original)
    );
    ui.action(Redo, "");
    ui.action(Redo, "");
    ui.action(CanvasSide(1), "");
    ui.action(LinkHorizontal(0), "");
    effects(&mut ui, 0, 25, 50);
    let ui = reload(&ui);
    let fx = Effects {
        opacity: 25,
        saturation: 50,
    };
    for streaming in [false, true] {
        assert!(matches!(ui.artwork(1280,720,streaming).unwrap().as_slice(),
            [Artwork::Video(1, _, a), Artwork::Video(0, p, b)] if *a == original.effects && *b == fx && p.crop.left == 0.125));
        assert!(matches!(ui.artwork(720,1280,streaming).unwrap().as_slice(),
            [Artwork::Video(0, p, b)] if *p == Placement::FIT && *b == fx));
    }
    let snapshot = Snapshot::new(&ui);
    assert_eq!(snapshot.order, [vec![0, 1], vec![0]]);
    assert_eq!(snapshot.planes[0].effects, fx);
}

#[test]
fn interleaved_rows_keep_their_own_stack_visibility_lock_and_membership() {
    let mut ui = editor();
    add_text(&mut ui, "A");
    add_text(&mut ui, "B");
    ui.action(CanvasSide(1), "");
    ui.action(LinkHorizontal(1), "");
    add_text(&mut ui, "V");
    ui.action(LinkHorizontal(1), "");
    assert_eq!(names(&ui, 1), ["B", "V", "A"]);
    assert_eq!(names(&ui, 0), ["B", "A"]);
    ui.action(CanvasSide(0), "");
    add_text(&mut ui, "H");
    ui.action(Move(2, false), "");
    assert_eq!(names(&ui, 0), ["H", "A", "B"]);
    assert_eq!(names(&ui, 1), ["B", "V", "A"]);
    ui.action(CanvasSide(1), "");
    ui.action(Lock(3), "");
    ui.action(Visible(3), "");
    assert!(ui.doc.scene().layers[3].shown(0));
    assert!(!ui.doc.scene().layers[3].row(0).locked);
    assert_eq!(ui.action(DuplicateSource(3), ""), Effect::None);
    ui.action(CanvasSide(0), "");
    ui.open(Page::RemoveLayer(3));
    ui.action(Delete, "");
    assert_eq!(names(&ui, 0), ["H", "A"]);
    let ui = reload(&ui);
    assert_eq!(names(&ui, 1), ["B", "V", "A"]);
    assert!(!ui.doc.scene().layers[3].shown(1));
    assert!(ui.doc.scene().layers[3].row(1).locked);
    assert_eq!(Snapshot::new(&ui).order, [vec![0, 2], vec![1, 2]]);
}

#[test]
fn capacity_and_live_guards_allow_linking_without_opening_another_input() {
    let mut ui = editor();
    for _ in 0..MAX_VIDEOS {
        assert!(ui.select_target(camera()));
    }
    for _ in 0..MAX_OVERLAYS {
        add_text(&mut ui, "title");
    }
    for i in [0, MAX_OVERLAYS] {
        assert_eq!(ui.action(DuplicateSource(i), ""), Effect::None);
    }
    ui.action(CanvasSide(1), "");
    assert_eq!(ui.action(LinkHorizontal(MAX_OVERLAYS), ""), Effect::Persist);
    assert_eq!(ui.action(MakeIndependent(MAX_OVERLAYS), ""), Effect::None);
    assert_eq!(ui.doc.visible_videos().count(), MAX_VIDEOS);
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    assert_eq!(ui.action(LinkHorizontal(0), ""), Effect::None);
    assert_eq!(ui.action(Visible(MAX_OVERLAYS), ""), Effect::Persist);
    assert_eq!(ui.action(CanvasSide(0), ""), Effect::Redraw);
    assert!(ui.doc.scene().layers[MAX_OVERLAYS].shown(0));
    ui.reject_visibility();
    assert!(ui.doc.scene().layers[MAX_OVERLAYS].shown(1));
}

#[test]
fn legacy_scenes_remain_linked_and_vertical_only_inputs_sleep_when_disabled() {
    let mut ui = editor();
    ui.doc.add_layer(Source::Video(camera()));
    let mut json = serde_json::to_value(&ui.doc).unwrap();
    let layer = json["scenes"][0]["layers"][0].as_object_mut().unwrap();
    layer.remove("layout");
    layer.remove("effects");
    let mut ui = Editor::new(Studio::read(&json.to_string(), || panic!()));
    assert_eq!(ui.doc.scene().layers[0].layout.scope, Scope::Linked);
    assert_eq!(ui.doc.scene().layers[0].effects, Effects::default());
    ui.action(Visible(0), "");
    assert_eq!(ui.doc.visible_videos().count(), 1);
    ui.action(CanvasSide(1), "");
    ui.open(Page::AddSource);
    ui.action(AddFeed(Feed::Chat), "");
    effects(&mut ui, 0, 50, 25);
    assert!(matches!(
        ui.artwork(720, 1280, true).unwrap().as_slice(),
        [
            Artwork::Video(..),
            Artwork::Live(
                Feed::Chat,
                _,
                Effects {
                    opacity: 50,
                    saturation: 25
                }
            )
        ]
    ));
    assert!(ui.artwork(1280, 720, true).unwrap().is_empty());
    ui.action(Layout(false), "");
    assert_eq!(ui.doc.visible_videos().count(), 0);
    assert!(!ui.doc.audience_options().chat);
    ui.action(Layout(true), "");
    assert!(ui.doc.audience_options().chat);
    assert_eq!(ui.doc.visible_videos().count(), 1);
}

#[test]
fn a_translucent_camera_preserves_artwork_below_and_zero_opacity_keeps_it_editable() {
    let mut ui = editor();
    add_text(&mut ui, "Backdrop");
    ui.select_target(camera());
    ui.video_status[0] = VideoStatus::Ready(16. / 9.);
    effects(&mut ui, 0, 50, 0);
    assert_eq!(ui.preview_underlays(0), 2);
    assert_eq!(ui.preview_underlays(1), 0);
    effects(&mut ui, 0, 0, 0);
    let mut c = Canvas::new(1024, 640, 1.);
    ui.render(&mut c);
    assert!(ui.editable(SourceId::Video(0), 0).is_some());
    assert_eq!(ui.preview_underlays(0), 0);
    assert!(matches!(
        ui.artwork(640, 360, true).unwrap().as_slice(),
        [Artwork::Static(_)]
    ));
    let mut px = tiny_skia::Pixmap::new(1, 1).unwrap();
    px.data_mut().copy_from_slice(&[200, 0, 0, 200]);
    Effects {
        opacity: 50,
        saturation: 0,
    }
    .apply(&mut px);
    assert_eq!(px.data(), [21, 21, 21, 100]);
}

#[test]
fn selected_app_follows_the_horizontal_stack_then_the_vertical_stack() {
    let mut ui = editor();
    let window = |name: &str| VideoSource {
        kind: SourceList::Windows,
        name: name.into(),
        device: String::new(),
        session: None,
    };
    assert!(ui.select_target(window("Game")));
    ui.action(CanvasSide(1), "");
    ui.action(LinkHorizontal(0), "");
    assert!(ui.select_target(window("Chat")));
    assert!(ui.select_target(window("Stats")));
    assert_eq!(ui.doc.visible_videos().count(), 3);
    assert_eq!(ui.doc.app_audio().unwrap().name, "Game");
    ui.action(CanvasSide(0), "");
    ui.action(Visible(2), "");
    assert_eq!(ui.doc.app_audio().unwrap().name, "Stats");
    ui.action(CanvasSide(1), "");
    ui.action(Move(1, true), "");
    assert_eq!(ui.doc.app_audio().unwrap().name, "Chat");
    ui.action(Layout(false), "");
    assert!(ui.doc.app_audio().is_none());
}

#[test]
fn a_missing_vertical_picture_does_not_block_horizontal_images_or_output() {
    let mut ui = editor();
    let path = std::env::temp_dir().join(format!("cs-layout-{}.png", std::process::id()));
    ui.doc.insert_layer(
        Source::Picture(path.with_extension("missing")),
        Scope::Vertical,
    );
    ui.load_images();
    let mut image = tiny_skia::Pixmap::new(32, 24).unwrap();
    image.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
    image.save_png(&path).unwrap();
    let added = ui.add_picture(path.clone());
    std::fs::remove_file(path).unwrap();
    assert_eq!(added, Effect::Persist);
    assert!(ui.artwork(360, 640, true).is_err());
    effects(&mut ui, 0, 100, 0);
    let output = ui.overlay_at(640, 360).unwrap().unwrap();
    let px = output.pixels().iter().find(|p| p.alpha() == 255).unwrap();
    assert_eq!([px.red(), px.green(), px.blue()], [54; 3]);
}
