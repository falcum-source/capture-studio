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
                    saturation,
                    blur: 0,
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
        blur: 0,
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
        blur: 0,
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
                    saturation: 25,
                    blur: 0,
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
fn live_feed_updates_reuse_clipped_tiles_without_obscuring_foreground_or_leaving_trails() {
    use capture_studio::audience::{Tile, Tiles};
    use std::sync::Arc;

    let mut ui = editor();
    ui.doc.add_layer(Source::Text("Background".into()));
    ui.doc
        .insert_layer(Source::Audience(Feed::Chat), Scope::Horizontal);
    ui.doc.add_layer(Source::Text("Title".into()));
    ui.doc.scene_mut().layers[1].effects.opacity = 65;
    assert_eq!(ui.preview_underlays(0), 0);
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    assert_eq!(ui.preview_underlays(0), 0b110);
    assert_eq!(ui.preview_underlays(1), 0);

    let mut bitmap = tiny_skia::Pixmap::new(240, 160).unwrap();
    bitmap.fill(tiny_skia::Color::from_rgba8(180, 90, 50, 255));
    ui.live_tiles = Some(Arc::new(Tiles {
        chat: Some(Arc::new(Tile { bitmap, anchor: 6 })),
        alerts: None,
    }));
    let mut c = Canvas::new(840, 480, 1.25);
    let stage = c.bounds();
    let frame = ui.draw_layer(&mut c, stage, 1, 0);
    let (x, y, tile) = ui.art_tile(&c, stage, 1, 0, frame).unwrap();
    assert!(tile.pixels().iter().any(|p| p.alpha() > 0));
    let mut scratch = Canvas::new(tile.width(), tile.height(), c.scale);
    ui.paint_art_tile(&mut scratch, stage, 1, 0, [x, y]);
    assert_eq!(scratch.pixels.data(), tile.data());
    ui.live_tiles = None;
    ui.paint_art_tile(&mut scratch, stage, 1, 0, [x, y]);
    assert!(scratch.pixels.data().iter().all(|&b| b == 0));
    ui.doc.scene_mut().layers[1].visible = false;
    assert_eq!(ui.preview_underlays(0), 0);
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
        blur: 0,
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

#[test]
fn blur_controls_share_settings_on_links_and_leave_a_duplicate_independent() {
    let mut ui = editor();
    assert!(ui.select_target(camera()));
    ui.action(CanvasSide(1), "");
    ui.action(LinkHorizontal(0), "");
    effects(&mut ui, 0, 75, 50);
    let sharp = ui.doc.scene().layers[0].effects;
    ui.open(Page::SourceEffects(0));
    let mut canvas = Canvas::new(920, 560, 1.);
    ui.render(&mut canvas);
    let r = ui.area(Blur(0)).expect("blur slider");
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(Blur(0)));
    let x = |amount: f32| r.x + r.w * amount / 100.;
    assert!(ui.press(Blur(0), x(1.), r.cy()));
    assert_eq!(ui.doc.scene().layers[0].effects.blur, 1);
    for amount in [3, 5, 11, 24, 25, 50, 75, 100, 0, 7] {
        ui.motion(x(f32::from(amount)), r.cy());
        assert_eq!(
            ui.doc.scene().layers[0].effects,
            Effects {
                blur: amount,
                ..sharp
            }
        );
    }
    ui.render(&mut canvas);
    assert_eq!(ui.area(Blur(0)), Some(r));
    assert!(ui.area(Close).is_none());
    assert!(ui.finish_drag());
    ui.render(&mut canvas);
    assert!(ui.area(Close).is_some());
    ui.action(Close, "");
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[0].effects, sharp);
    ui.action(Redo, "");
    let linked = Effects { blur: 7, ..sharp };
    assert_eq!(reload(&ui).doc.scene().layers[0].effects, linked);
    for (w, h) in [(640, 360), (360, 640)] {
        assert!(matches!(ui.artwork(w,h,true).unwrap().as_slice(),
            [Artwork::Video(0, _, fx)] if *fx == linked));
    }
    assert_eq!(ui.action(DuplicateSource(0), ""), Effect::Persist);
    assert_eq!(ui.doc.scene().layers[0].effects, linked);
    ui.open(Page::SourceEffects(0));
    ui.render(&mut canvas);
    let reset = SetEffects(0, Effects::default());
    let button = ui.area(reset).unwrap();
    assert_eq!(ui.hit(button.cx(), button.cy()), Some(reset));
    ui.action(reset, "");
    ui.action(Close, "");
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[0].effects, linked);
    ui.action(Redo, "");
    let ui = reload(&ui);
    assert_eq!(ui.doc.scene().layers[0].effects, Effects::default());
    assert_eq!(ui.doc.scene().layers[1].effects, linked);
    assert_eq!(Snapshot::new(&ui).planes[1].effects, linked);
    assert!(matches!(ui.artwork(360,640,false).unwrap().as_slice(),
        [Artwork::Video(1,_,a),Artwork::Video(0,_,b)] if *a == linked && b.blur == 0));
}

#[test]
fn blur_is_opt_in_bounded_and_preserves_premultiplied_colour() {
    let legacy: Effects = serde_json::from_str(r#"{"opacity":60,"saturation":40}"#).unwrap();
    assert_eq!(
        legacy,
        Effects {
            opacity: 60,
            saturation: 40,
            blur: 0
        }
    );
    let maximum = Effects {
        blur: 255,
        ..Effects::default()
    }
    .bounded();
    assert_eq!(maximum.blur, 100);
    assert_eq!(maximum.blur_sigma(1920., 1080.), 24.);
    let mut edge = tiny_skia::Pixmap::new(641, 17).unwrap();
    for row in edge.data_mut().as_chunks_mut::<{ 641 * 4 }>().0 {
        for p in row[..320 * 4].as_chunks_mut::<4>().0 {
            p.copy_from_slice(&[200, 0, 0, 200]);
        }
    }
    let mut unmodified = edge.clone();
    Effects::default().apply(&mut unmodified);
    assert_eq!(unmodified, edge);
    let mut last_width = 0;
    for blur in [25, 50, 75, 100] {
        let mut tile = edge.clone();
        Effects {
            blur,
            ..Effects::default()
        }
        .apply(&mut tile);
        let row = &tile.pixels()[8 * 641..9 * 641];
        assert_eq!(row[0].alpha(), 200);
        assert_eq!(row[640].alpha(), 0);
        assert!(row
            .iter()
            .all(|p| p.red() == p.alpha() && p.blue() == 0 && p.green() == 0));
        let width = row.iter().filter(|p| (1..200).contains(&p.alpha())).count();
        assert!(
            width > last_width,
            "blur {blur} spread over {width} pixels after {last_width}"
        );
        last_width = width;
    }
    for (w, h) in [(1, 1), (3, 1), (1, 721), (481, 7)] {
        let mut flat = tiny_skia::Pixmap::new(w, h).unwrap();
        flat.fill(tiny_skia::Color::from_rgba8(0, 255, 0, 128));
        let before = flat.clone();
        maximum.apply(&mut flat);
        assert_eq!(flat, before);
    }
}

#[test]
fn static_blur_is_baked_into_output_and_transition_without_modifying_other_layers() {
    let mut ui = editor();
    add_text(&mut ui, "Sharp title");
    let original = ui.overlay_at(960, 540).unwrap().unwrap();
    ui.action(CanvasSide(1), "");
    ui.action(LinkHorizontal(0), "");
    ui.action(MakeIndependent(0), "");
    let before = ui.overlay_at(540, 960).unwrap().unwrap();
    ui.open(Page::SourceEffects(0));
    ui.action(
        SetEffects(
            0,
            Effects {
                blur: 100,
                ..Effects::default()
            },
        ),
        "",
    );
    ui.action(Close, "");
    let after = ui.overlay_at(540, 960).unwrap().unwrap();
    assert_ne!(before, after);
    assert_eq!(ui.overlay_at(960, 540).unwrap().unwrap(), original);
    let transition = Snapshot::new(&ui);
    assert_ne!(transition.planes[0].art, transition.planes[1].art);
}

#[test]
fn blur_slider_clamps_and_supports_single_step_keyboard_edits() {
    let mut ui = editor();
    add_text(&mut ui, "Title");
    ui.open(Page::SourceEffects(0));
    let mut canvas = Canvas::new(1150, 700, 1.25);
    ui.render(&mut canvas);
    let r = ui.area(Blur(0)).unwrap();
    assert!(ui.press(Blur(0), r.cx(), r.cy()));
    ui.motion(r.r() + 200., r.cy());
    assert_eq!(ui.doc.scene().layers[0].effects.blur, 100);
    assert!(ui.blur_step(false).is_none());
    ui.finish_drag();
    assert!(ui.blur_step(true).is_none());
    let action = ui.blur_step(false).unwrap();
    assert_eq!(ui.action(action, ""), Effect::Persist);
    assert_eq!(ui.doc.scene().layers[0].effects.blur, 99);
    assert!(ui.press(Blur(0), r.cx(), r.cy()));
    ui.motion(r.x - 100., 0.);
    ui.finish_drag();
    assert_eq!(ui.doc.scene().layers[0].effects.blur, 0);
    assert!(ui.blur_step(false).is_none());
    for strength in 1..=5 {
        let action = ui.blur_step(true).unwrap();
        assert_eq!(ui.action(action, ""), Effect::Persist);
        assert_eq!(ui.doc.scene().layers[0].effects.blur, strength);
    }
    ui.doc.scene_mut().layers[0].locked = true;
    assert!(!ui.press(Blur(0), r.cx(), r.cy()));
    assert!(ui.blur_step(false).is_none());
    ui.doc.scene_mut().layers[0].locked = false;
    ui.action(Close, "");
    assert!(!ui.press(Blur(0), r.cx(), r.cy()));
    assert!(ui.blur_step(false).is_none());
}

#[test]
fn low_blur_preserves_detail_and_changes_gradually_below_the_old_light_preset() {
    let mut image = tiny_skia::Pixmap::new(1920, 5).unwrap();
    for row in image.data_mut().as_chunks_mut::<{ 1920 * 4 }>().0 {
        row[..960 * 4].fill(255);
    }
    let fx = |blur| Effects {
        blur,
        ..Effects::default()
    };
    assert_eq!(fx(1).blur_dimensions(1920, 1080), (1920, 1080));
    assert_eq!(fx(10).blur_dimensions(1920, 1080), (960, 540));
    assert_eq!(fx(25).blur_dimensions(1920, 1080), (480, 270));
    assert_eq!(fx(25).blur_sigma(1920., 1080.), 6.);
    assert_eq!(fx(2).blur_dimensions(425, 201), (425, 201));
    let mut previous = 0;
    for amount in [1, 2, 3, 5, 7, 10, 15, 20, 25] {
        let mut tile = image.clone();
        fx(amount).apply(&mut tile);
        let edge = &tile.pixels()[1920 * 2 + 960..1920 * 3];
        let spread = edge
            .iter()
            .map(|pixel| u32::from(pixel.alpha()))
            .sum::<u32>();
        assert!(
            spread > previous,
            "{amount}% spread {spread} after {previous}"
        );
        if amount == 1 {
            assert!(edge[0].alpha() < 15);
        }
        previous = spread;
    }
}
