use capture_studio::{
    draw::{rect, Canvas, Rect},
    editor::{Action, Editor, Effect, Page, Preview, SourceList},
    studio::{Crop, Scene, Source, Studio},
    transform::{Frame, Handle, SourceDrag, SourceId},
};

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.002, "{a} vs {b}");
}

fn same(a: Rect, b: Rect) {
    close(a.x, b.x);
    close(a.y, b.y);
    close(a.w, b.w);
    close(a.h, b.h);
}

fn select_row(ui: &mut Editor, id: SourceId) {
    let a = Action::Select(id);
    let row = ui.hits.iter().rev().find(|h| h.action == a).unwrap().area;
    assert_eq!(ui.hit(row.cx(), row.cy()), Some(a));
    if ui.press(a, row.cx(), row.cy()) {
        assert_eq!(ui.finish_source_drag(row.cx(), row.cy()), None);
    } else {
        assert_eq!(ui.action(a, ""), Effect::Redraw);
    }
    assert_eq!(ui.selected, Some(id));
    assert!(ui.drag.is_none());
}

fn drag(ui: &mut Editor, a: Action, at: (f32, f32), delta: (f32, f32), alt: bool) {
    let (x, y) = at;
    assert_eq!(ui.hit(x, y), Some(a));
    assert!(ui.press(a, x, y));
    ui.set_alt(alt);
    ui.motion(x + delta.0, y + delta.1);
    ui.drag = None;
}

#[test]
fn every_video_layer_can_be_selected_from_the_list_and_moved_on_either_canvas() {
    for kind in [
        SourceList::Displays,
        SourceList::Windows,
        SourceList::Devices,
        SourceList::Webcams,
        SourceList::Browser,
    ] {
        let mut ui = Editor::new(Studio::default());
        ui.action(Action::Layout(true), "");
        ui.doc.scene_mut().layers.clear();
        ui.select_target(capture_studio::studio::VideoSource {
            kind,
            device: String::new(),
            name: kind.label().into(),
            session: None,
        });
        ui.action(Action::CanvasSide(1), "");
        ui.action(Action::LinkHorizontal(0), "");
        ui.action(Action::CanvasSide(0), "");
        ui.video_status[0] = capture_studio::editor::VideoStatus::Ready(4. / 3.);
        ui.preview = Preview::Visible;
        let mut c = Canvas::new(1380, 900, 1.5);
        ui.render(&mut c);
        select_row(&mut ui, SourceId::Video(0));
        ui.render(&mut c);
        ui.open(Page::LayerOptions(0));
        ui.render(&mut c);
        let more = ui.area(Action::ChangeSource(0)).unwrap();
        assert_eq!(ui.hit(more.cx(), more.cy()), Some(Action::ChangeSource(0)));
        let effect = ui.action(Action::ChangeSource(0), "");
        if kind == SourceList::Browser {
            assert_eq!(ui.page, Page::Browser);
            ui.action(Action::Close, "");
            ui.render(&mut c);
        } else {
            assert_eq!(effect, Effect::Targets(kind));
            ui.open(Page::Studio);
            ui.render(&mut c);
        }
        assert!(ui.preview_overlays(&c)[0].is_some());
        let current = |ui: &Editor, side: usize| {
            ui.doc.scene().layers[0].positions[side].video_frame(ui.stages[side], 4. / 3.)
        };
        let r = current(&ui, 0).visible;
        for handle in Handle::ALL {
            let (x, y) = handle.point(r);
            assert_eq!(ui.hit(x, y), Some(Action::Resize(handle)));
        }
        let a = Action::Select(SourceId::Video(0));
        drag(&mut ui, a, (r.cx(), r.cy()), (0., 0.), false);
        assert_eq!(
            ui.doc.scene().layers[0].positions[0],
            capture_studio::studio::Placement::FIT
        );
        drag(
            &mut ui,
            Action::Resize(Handle::TopLeft),
            (r.x, r.y),
            (r.w / 4., r.h / 4.),
            false,
        );
        ui.render(&mut c);
        let scaled = current(&ui, 0).visible;
        same(
            scaled,
            rect(r.x + r.w / 4., r.y + r.h / 4., r.w * 0.75, r.h * 0.75),
        );
        ui.render(&mut c);
        drag(&mut ui, a, (scaled.cx(), scaled.cy()), (-15., -20.), false);
        close(current(&ui, 0).visible.x, scaled.x - 15.);
        close(current(&ui, 0).visible.y, scaled.y - 20.);
        let wide = ui.doc.scene().layers[0].positions[0];
        let tall = current(&ui, 1).visible;
        ui.selected = None;
        drag(&mut ui, a, (tall.cx(), tall.cy()), (5., 12.), false);
        assert_eq!(ui.side, 1);
        assert_eq!(ui.selected, Some(SourceId::Video(0)));
        let tall = current(&ui, 1).visible;
        ui.render(&mut c);
        drag(
            &mut ui,
            Action::Resize(Handle::Bottom),
            (tall.cx(), tall.b()),
            (30., -15.),
            true,
        );
        let trimmed = current(&ui, 1);
        same(trimmed.full, tall);
        close(trimmed.visible.b(), tall.b() - 15.);
        assert_eq!(ui.doc.scene().layers[0].positions[0], wide);
        let saved = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
        assert_eq!(
            saved.scene().layers[0].positions,
            ui.doc.scene().layers[0].positions
        );
        ui.doc.scenes.push(Scene::new("Other".into()));
        ui.action(Action::SelectScene(1), "");
        assert!(ui.doc.scene().layers.is_empty());
        ui.action(Action::SelectScene(0), "");
        same(current(&ui, 1).visible, trimmed.visible);
        ui.render(&mut c);
        select_row(&mut ui, SourceId::Video(0));
        ui.action(Action::ResetCapture, "");
        assert_eq!(
            ui.doc.scene().layers[0].positions,
            [wide, capture_studio::studio::Placement::FIT]
        );
    }
}

#[test]
fn alt_drag_changes_only_the_grabbed_edges_and_can_restore_them() {
    let stage = rect(0., 0., 1280., 720.);
    for handle in Handle::ALL {
        let (x, y) = handle.point(stage);
        let (dx, dy) = ((stage.cx() - x) / 2., (stage.cy() - y) / 2.);
        let drag = SourceDrag {
            stage,
            id: SourceId::Video(0),
            side: 0,
            handle: Some(handle),
            crop: Crop::default(),
            frame: Frame::capture(stage, 16. / 9., None),
        };
        let pos = drag.placement(dx, dy, true);
        let cropped = Frame::capture(stage, 16. / 9., Some(pos));
        same(cropped.full, stage);
        same(
            cropped.visible,
            rect(dx.max(0.), dy.max(0.), 1280. - dx.abs(), 720. - dy.abs()),
        );
        let restore = SourceDrag {
            frame: cropped,
            crop: pos.crop,
            ..drag
        };
        assert_eq!(
            restore.placement(-2. * dx, -2. * dy, true).crop,
            Crop::default()
        );
        let tiny = drag.placement(dx * 100., dy * 100., true);
        let remaining = tiny.frame(stage, 16. / 9., true).visible;
        assert!(remaining.w >= 10. && remaining.h >= 10.);
        let resized = restore.placement(dx * 0.2, dy * 0.2, false);
        assert_eq!(resized.crop, pos.crop);
        let after = resized.frame(stage, 16. / 9., true).visible;
        assert!(after.w < cropped.visible.w && after.h < cropped.visible.h);
        close(after.w / after.h, cropped.visible.w / cropped.visible.h);
        // The opposite corner or edge midpoint stays fixed.
        let (ax, ay) = handle.point(after);
        let (bx, by) = handle.point(cropped.visible);
        close(2. * after.cx() - ax, 2. * cropped.visible.cx() - bx);
        close(2. * after.cy() - ay, 2. * cropped.visible.cy() - by);
    }
}

#[test]
fn video_processor_crops_input_and_clips_sources_moved_outside_the_canvas() {
    let stage = rect(0., 0., 1280., 720.);
    let start = Frame::capture(stage, 16. / 9., None);
    let drag = SourceDrag {
        stage,
        id: SourceId::Video(0),
        side: 0,
        handle: Some(Handle::TopLeft),
        crop: Crop::default(),
        frame: start,
    };
    let p = drag.placement(320., 180., true);
    let frame = p.frame(stage, 16. / 9., true);
    assert_eq!(
        frame.video_rects(stage, 1920, 1080),
        ([480, 270, 1920, 1080], [320, 180, 1280, 720])
    );
    let moved = SourceDrag {
        frame,
        crop: p.crop,
        handle: None,
        ..drag
    }
    .placement(160., -240., false);
    let f = moved.frame(stage, 16. / 9., true);
    assert_eq!(
        f.video_rects(stage, 1920, 1080),
        ([480, 360, 1680, 1080], [480, 0, 1280, 480])
    );
    let full = SourceDrag {
        handle: None,
        ..drag
    }
    .placement(-128., 72., false);
    assert_eq!(
        full.frame(stage, 16. / 9., true)
            .video_rects(stage, 1280, 720),
        ([128, 0, 1280, 648], [0, 72, 1152, 720])
    );
}

#[test]
fn cropping_text_and_png_preserves_pixels_and_removes_cropped_hit_areas() {
    let mut image = tiny_skia::Pixmap::new(120, 60).unwrap();
    for (i, pixel) in image.pixels_mut().iter_mut().enumerate() {
        *pixel =
            tiny_skia::PremultipliedColorU8::from_rgba((i % 120) as u8, (i / 120) as u8, 80, 255)
                .unwrap();
    }
    let path = std::env::temp_dir().join(format!("cs-crop-{}.png", std::process::id()));
    image.save_png(&path).unwrap();
    for source in [Source::Text("Studio".into()), Source::Picture(path.clone())] {
        let mut doc = Studio::default();
        doc.add_layer(source);
        let mut ui = Editor::new(doc);
        ui.preview = Preview::Visible;
        let mut c = Canvas::new(1150, 720, 1.25);
        ui.render(&mut c);
        select_row(&mut ui, SourceId::Layer(0));
        ui.render(&mut c);
        let r = ui.layer_frames[0][0].visible;
        let before = ui.overlay_at(1280, 720).unwrap().unwrap();
        drag(
            &mut ui,
            Action::Resize(Handle::Left),
            (r.x, r.cy()),
            (r.w * 0.5, 50.),
            true,
        );
        ui.render(&mut c);
        let trimmed = ui.layer_frames[0][0];
        same(trimmed.full, r);
        close(trimmed.visible.x, r.cx());
        close(trimmed.visible.r(), r.r());
        assert_eq!(
            ui.hit(r.x + 12., r.cy()),
            Some(Action::Select(SourceId::Video(1)))
        );
        let after = ui.overlay_at(1280, 720).unwrap().unwrap();
        assert!(before.pixel(100, 65).unwrap().alpha() > 0);
        assert_eq!(after.pixel(100, 65).unwrap().alpha(), 0);
        for y in 52..100 {
            for x in 275..470 {
                assert_eq!(before.pixel(x, y), after.pixel(x, y));
            }
        }
        let saved = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
        assert_eq!(saved.scene().layers, ui.doc.scene().layers);
        ui.action(Action::Lock(0), "");
        ui.render(&mut c);
        assert!(ui.area(Action::Resize(Handle::Left)).is_none());
        assert!(!ui.press(
            Action::Select(SourceId::Layer(0)),
            trimmed.visible.cx(),
            r.cy()
        ));
        ui.action(Action::Visible(0), "");
        ui.render(&mut c);
        assert_eq!(
            ui.hit(trimmed.visible.cx(), r.cy()),
            Some(Action::Select(SourceId::Video(1)))
        );
        ui.open(Page::View);
        ui.render(&mut c);
        assert!(ui.area(Action::Select(SourceId::Video(1))).is_none());
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn pre_crop_scene_files_still_fit_the_screen_and_keep_layer_positions() {
    let doc = Studio::read(
        r#"{"scenes":[{"name":"old","layers":[{"source":{"Text":"Title"},"visible":true,"locked":false,
        "positions":[{"x":0.1,"y":0.2,"width":0.5},{"x":0.2,"y":0.3,"width":0.6}]}]}]}"#,
        || panic!(),
    );
    assert_eq!(
        doc.scene().layers[1].positions,
        [capture_studio::studio::Placement::FIT; 2]
    );
    let wide = doc.scene().layers[0].positions[0];
    assert_eq!(
        (wide.x, wide.y, wide.width, wide.crop),
        (0.1, 0.2, 0.5, Crop::default())
    );
}

#[test]
fn selecting_a_covered_layer_makes_its_outline_draggable() {
    let mut doc = Studio::default();
    for _ in 0..2 {
        doc.add_layer(Source::Text("Same".into()));
    }
    doc.scene_mut().layers[0].positions = doc.scene().layers[1].positions;
    let mut ui = Editor::new(doc);
    let mut c = Canvas::new(1024, 640, 1.);
    ui.render(&mut c);
    select_row(&mut ui, SourceId::Layer(1));
    ui.render(&mut c);
    let r = ui.layer_frames[0][1].visible;
    assert_eq!(
        ui.hit(r.cx(), r.cy()),
        Some(Action::Select(SourceId::Layer(0)))
    );
    drag(
        &mut ui,
        Action::Select(SourceId::Layer(1)),
        (r.x + r.w / 4., r.y + 1.),
        (26., 5.),
        false,
    );
    ui.render(&mut c);
    close(ui.layer_frames[0][1].visible.x, r.x + 26.);
    same(ui.layer_frames[0][0].visible, r);
    // Repeated canvas hits must not trap keyboard focus.
    for _ in 0..ui.hits.len() {
        ui.next_focus(false);
        if ui.focus == Some(Action::Open(Page::AddSource)) {
            return;
        }
    }
    panic!("Could not tab to Add source");
}

#[test]
fn live_layers_use_the_same_crop_in_the_editor_and_video() {
    use capture_studio::{audience::Tile, editor::Artwork, studio::Feed};
    for (feed, height) in [(Feed::Chat, 360), (Feed::Alerts, 80)] {
        let mut ui = Editor::new(Studio::default());
        ui.open(Page::AddSource);
        ui.action(Action::AddFeed(feed), "");
        let mut c = Canvas::new(1280, 800, 1.);
        ui.render(&mut c);
        select_row(&mut ui, SourceId::Layer(0));
        ui.render(&mut c);
        let full = ui.layer_frames[0][0].full;
        drag(
            &mut ui,
            Action::Resize(Handle::BottomRight),
            (full.r(), full.b()),
            (-full.w / 4., -full.h / 4.),
            true,
        );
        ui.render(&mut c);
        let after = ui.layer_frames[0][0];
        same(full, after.full);
        close(after.visible.w, full.w * 0.75);
        close(after.visible.h, full.h * 0.75);
        ui.action(Action::Simulate, "");
        if feed == Feed::Alerts {
            // The first frame is fully transparent. Check the crop once the card has settled.
            ui.simulation_tick(std::time::Instant::now() + std::time::Duration::from_millis(500));
        }
        let mut sample = Canvas::new(1280, 800, 1.);
        let simulated = ui.draw_layer(&mut sample, ui.stages[0], 0, 0);
        same(simulated.full, after.full);
        same(simulated.visible, after.visible);
        // Transparent chat occupies just the lower rows. Add enough messages
        // to reach the cropped region, then look for glyphs rather than a panel.
        if feed == Feed::Chat {
            for _ in 0..5 {
                ui.action(Action::Sample(Feed::Chat), "");
            }
            ui.draw_layer(&mut sample, ui.stages[0], 0, 0);
        }
        assert!(sample
            .pixels
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0));
        let alpha = |x: f32, y: f32| sample.pixels.pixel(x as u32, y as u32).unwrap().alpha();
        assert_eq!(alpha(after.visible.r() + 2., after.visible.cy()), 0);
        assert_eq!(alpha(after.visible.cx(), after.visible.b() + 2.), 0);
        let layers = ui.artwork(1280, 720, true).unwrap();
        let [Artwork::Video(1, _, _), Artwork::Live(_, pos, _)] = layers.as_slice() else {
            panic!("missing feed")
        };
        let tile = Tile {
            bitmap: tiny_skia::Pixmap::new(600, height).unwrap(),
            anchor: 0,
        };
        let (crop, _) = tile.regions(feed, *pos, 1280, 720).unwrap();
        assert_eq!(crop, [0, 0, 450, height as i32 * 3 / 4]);
        if feed == Feed::Alerts {
            let glass = capture_studio::audience::paint(&ui.doc.audience.preview(2));
            let (crop, dst) = glass.regions(feed, *pos, 1280, 720).unwrap();
            assert_eq!(crop, [0, 0, 900, 120]);
            assert_eq!(dst, tile.regions(feed, *pos, 1280, 720).unwrap().1);
        }
        if feed == Feed::Chat {
            let short = Tile {
                bitmap: tiny_skia::Pixmap::new(600, 144).unwrap(),
                anchor: 0,
            };
            // A short conversation is bottom-aligned inside the chat box.
            assert_eq!(
                short.regions(feed, *pos, 1280, 720).unwrap().0,
                [0, 0, 450, 54]
            );
            let mut hidden = *pos;
            hidden.crop.bottom = 0.5;
            assert!(short.regions(feed, hidden, 1280, 720).is_none());
        }
    }
}
