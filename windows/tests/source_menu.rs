use capture_studio::{
    cursor::Sprite,
    draw::{rect, Canvas, Rect},
    editor::{
        Action::{self, *},
        Editor, Effect, Field as EditField, Page, Preview,
        TransformCommand::*,
        VideoStatus,
    },
    keys::Binding,
    live::{Live, Mode},
    studio::{Crop, Feed, Placement, Source, Studio},
    transform::{Orientation, SourceId},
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
fn click(ui: &mut Editor, c: &mut Canvas, action: Action) {
    let area = ui
        .area(action)
        .unwrap_or_else(|| panic!("{action:?} missing"));
    assert_eq!(ui.hit(area.cx(), area.cy()), Some(action));
    assert!(!ui.press(action, area.cx(), area.cy()));
    assert_ne!(ui.action(action, ""), Effect::None);
    ui.render(c);
}
fn source_menu(ui: &mut Editor, c: &mut Canvas, x: f32, y: f32) {
    assert!(ui.preview_menu(x, y));
    ui.render(c);
    assert!(ui.area(Transform(Stretch)).is_none());
    click(ui, c, TransformMenu);
    assert_eq!(c.repaint_meter(0, 32000), None);
    assert_eq!(ui.hit(1., 1.), Some(Close));
}

#[test]
fn preview_and_row_menus_target_the_clicked_source_and_keep_both_panels_on_screen() {
    let mut doc = Studio::default();
    doc.vertical = true;
    doc.add_layer(Source::Text("Heading".into()));
    let mut ui = Editor::new(doc);
    ui.preview = Preview::Visible;
    ui.video_status[1] = VideoStatus::Ready(4. / 3.);
    let mut c = Canvas::new(1275, 780, 1.5);
    ui.render(&mut c);
    let r = ui.layer_frames[1][1].visible;
    source_menu(&mut ui, &mut c, r.cx(), r.cy());
    assert_eq!(ui.selected, Some(SourceId::Video(1)));
    assert_eq!(ui.side, 1);
    assert!(ui.area(TogglePreview).is_some());
    assert!(ui.area(Transform(Paste)).is_none());
    let panel = ui.area(TransformMenu).unwrap();
    let sub = ui.area(Transform(Edit)).unwrap();
    assert!(sub.r() < panel.x);
    for cmd in [
        Edit,
        Copy,
        Reset,
        Clockwise,
        Anticlockwise,
        HalfTurn,
        FlipHorizontal,
        FlipVertical,
        Fit,
        Stretch,
        Centre,
        CentreVertical,
        CentreHorizontal,
    ] {
        let a = Transform(cmd);
        let item = ui.area(a).unwrap();
        assert!(
            item.x >= 0.
                && item.r() <= c.bounds().r()
                && item.y >= 0.
                && item.b() <= c.bounds().b()
        );
        assert_eq!(ui.hit(item.cx(), item.cy()), Some(a));
    }
    assert!(ui
        .preview_overlays(&c)
        .into_iter()
        .flatten()
        .all(|o| o.popup.is_some()));
    click(&mut ui, &mut c, Transform(Stretch));
    assert_eq!(ui.page, Page::Studio);
    same(ui.layer_frames[1][1].visible, ui.stages[1]);
    assert_eq!(ui.doc.scene().layers[1].positions[0], Placement::FIT);
    ui.action(Transform(Copy), "");
    ui.render(&mut c);
    // The entire row works, including the lock button, without toggling it.
    let row = ui.area(Lock(0)).unwrap();
    source_menu(&mut ui, &mut c, row.cx(), row.cy());
    assert_eq!(ui.selected, Some(SourceId::Layer(0)));
    assert_eq!(ui.side, 1);
    assert!(ui.area(TogglePreview).is_none());
    assert!(!ui.doc.scene().layers[0].locked);
    click(&mut ui, &mut c, Transform(Paste));
    same(ui.layer_frames[1][0].visible, ui.stages[1]);
    let caption = ui.layer_frames[0][0].visible;
    source_menu(&mut ui, &mut c, caption.cx(), caption.cy());
    assert_eq!(ui.side, 0);
    assert!(ui.area(TransformMenu).unwrap().r() < ui.area(Transform(Edit)).unwrap().x);
    click(&mut ui, &mut c, TransformMenu);
    assert!(ui.area(Transform(Edit)).is_none());
    click(&mut ui, &mut c, Close);
    assert_eq!(ui.page, Page::Studio);
}

#[test]
fn empty_space_live_capture_locked_and_disabled_preview_respect_editor_guards() {
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(920, 560, 1.);
    ui.render(&mut c);
    let r = ui.preview_area;
    assert!(ui.preview_menu(r.x + 1., r.y + 1.));
    ui.render(&mut c);
    assert!(ui.area(TransformMenu).is_none());
    click(&mut ui, &mut c, TogglePreview);
    let row = ui.area(Lock(0)).unwrap();
    source_menu(&mut ui, &mut c, row.cx(), row.cy());
    click(&mut ui, &mut c, Transform(Stretch));
    assert!(!ui.doc.preview);
    assert_eq!(ui.doc.scene().layers[0].positions[0].height, 1.);
    ui.action(Lock(0), "");
    ui.render(&mut c);
    source_menu(&mut ui, &mut c, row.cx(), row.cy());
    assert!(ui.area(Transform(Reset)).is_none());
    click(&mut ui, &mut c, Close);
    assert_eq!(ui.action(Transform(Reset), ""), Effect::None);
    ui.action(TogglePreview, "");
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    ui.preview = Preview::Visible;
    ui.render(&mut c);
    assert!(!ui.preview_menu(row.cx(), row.cy()));
    let stage = ui.stages[0];
    assert!(ui.preview_menu(stage.cx(), stage.cy()));
    ui.render(&mut c);
    assert!(ui.area(TransformMenu).is_none());
    assert!(ui.area(TogglePreview).is_some());
    assert_eq!(ui.action(Transform(Reset), ""), Effect::None);
}

#[test]
fn edit_copy_fit_stretch_centre_and_reset_share_one_undo_history() {
    let mut ui = Editor::new(Studio::default());
    ui.video_status[0] = VideoStatus::Ready(4. / 3.);
    ui.select_source(SourceId::Video(0));
    let before = ui.doc.scene().layers[0].positions;
    assert_eq!(ui.action(Transform(Edit), ""), Effect::Redraw);
    let mut c = Canvas::new(920, 560, 1.);
    ui.render(&mut c);
    for f in EditField::TRANSFORM {
        let area = ui.area(Field(f)).unwrap();
        assert_eq!(ui.hit(area.cx(), area.cy()), Some(Field(f)));
    }
    for bad in [
        "12",
        "NaN\n0\n320\n100\n0\n0\n0\n0",
        "12\n8\n320\n240\n60\n0\n60\n0",
    ] {
        assert_eq!(ui.action(Apply, bad), Effect::Redraw);
        assert!(ui.error);
        assert_eq!(ui.page, Page::EditTransform);
        assert_eq!(ui.doc.scene().layers[0].positions, before);
    }
    let input = "12\n8\n320\n240\n25\n0\n0\n0";
    assert_eq!(ui.action(Apply, input), Effect::Persist);
    assert_eq!(ui.transform_values().join("\n"), input);
    let edited = ui.doc.scene().layers[0].positions;
    assert_eq!(ui.action(Transform(Copy), ""), Effect::Redraw);
    assert_eq!(ui.action(Undo, ""), Effect::Persist);
    assert_eq!(ui.doc.scene().layers[0].positions, before);
    assert_eq!(ui.action(Redo, ""), Effect::Persist);
    assert_eq!(ui.doc.scene().layers[0].positions, edited);
    let stage = rect(0., 0., 1280., 720.);
    let frame = |ui: &Editor| {
        ui.doc.scene().layers[0].positions[0]
            .video_frame(stage, 4. / 3.)
            .visible
    };
    let original = frame(&ui);
    ui.action(Transform(CentreVertical), "");
    close(frame(&ui).cy(), stage.cy());
    close(frame(&ui).x, original.x);
    ui.action(Transform(CentreHorizontal), "");
    close(frame(&ui).cx(), stage.cx());
    close(frame(&ui).cy(), stage.cy());
    ui.action(Transform(Stretch), "");
    same(frame(&ui), stage);
    ui.action(Transform(Fit), "");
    same(frame(&ui), stage.fit(1.));
    ui.action(Transform(Paste), "");
    same(frame(&ui), original);
    ui.action(Transform(Reset), "");
    assert_eq!(ui.doc.scene().layers[0].positions, before);
    ui.action(Undo, "");
    same(frame(&ui), original);
}

#[test]
fn selected_groups_transform_together_and_ignore_hidden_or_locked_members() {
    let mut doc = Studio::default();
    for x in [0.25, 0.5, 0.75] {
        doc.add_layer(Source::Text("Test".into()));
        let layer = &mut doc.scene_mut().layers[0];
        layer.positions[0] = Placement {
            x,
            y: 0.25,
            width: 0.125,
            height: 0.25,
            ..Placement::FIT
        };
        layer.group = Some(1);
    }
    doc.scene_mut().layers[2].locked = true;
    doc.scene_mut().layers[3].visible = false;
    let mut ui = Editor::new(doc);
    ui.select_source(SourceId::Layer(0));
    ui.shift_select(SourceId::Video(3), -5., -5.);
    let mut c = Canvas::new(920, 560, 1.);
    ui.render(&mut c);
    let r = ui.layer_frames[0][1].visible;
    source_menu(&mut ui, &mut c, r.cx(), r.cy());
    assert_eq!(ui.selection(), 15);
    assert!(ui.area(Transform(Edit)).is_none());
    let before = ui.doc.scene().layers.clone();
    click(&mut ui, &mut c, Transform(FlipHorizontal));
    close(ui.doc.scene().layers[0].positions[0].x, 0.5);
    close(ui.doc.scene().layers[1].positions[0].x, 0.75);
    assert_eq!(ui.doc.scene().layers[2..], before[2..]);
    ui.action(Transform(Stretch), "");
    ui.render(&mut c);
    same(
        ui.layer_frames[0][0]
            .visible
            .union(ui.layer_frames[0][1].visible),
        ui.stages[0],
    );
    ui.action(Undo, "");
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers, before);
    assert_eq!(ui.selection(), 15);
}

#[test]
fn rotations_preserve_cropped_input_pixels_and_survive_drag_and_reload() {
    let mut ui = Editor::new(Studio::default());
    ui.preview = Preview::Visible;
    ui.video_status[0] = VideoStatus::Ready(2.);
    ui.select_source(SourceId::Video(0));
    ui.doc.scene_mut().layers[0].positions[0] = Placement {
        x: 0.3,
        y: 0.3,
        width: 0.2,
        height: 0.2,
        crop: Crop {
            left: 0.25,
            bottom: 0.1,
            ..Default::default()
        },
        ..Placement::FIT
    };
    let mut c = Canvas::new(920, 560, 1.);
    let stage = rect(0., 0., 1280., 720.);
    for (command, expected) in [
        (Clockwise, Orientation::CLOCKWISE),
        (
            FlipHorizontal,
            Orientation::CLOCKWISE.then(Orientation::HORIZONTAL),
        ),
        (FlipHorizontal, Orientation::CLOCKWISE),
        (HalfTurn, Orientation::ANTICLOCKWISE),
        (Anticlockwise, Orientation::HALF),
        (FlipVertical, Orientation::HORIZONTAL),
    ] {
        ui.action(Transform(command), "");
        let p = ui.doc.scene().layers[0].positions[0];
        assert_eq!(p.orientation, expected);
        let frame = p.video_frame(stage, 2.);
        let (source, _) = frame.oriented_rects(stage, 800, 400, p.orientation);
        assert_eq!(source, [200, 0, 800, 360]);
        ui.render(&mut c);
        let r = ui.layer_frames[0][0].visible;
        assert!(ui.press(Select(SourceId::Video(0)), r.cx(), r.cy()));
        ui.motion(r.cx() + 1., r.cy() + 1.);
        ui.finish_drag();
        let saved = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
        let next = saved.scene().layers[0].positions[0];
        assert_eq!(next.orientation, expected);
        close(next.height, p.height);
        assert_eq!(next.crop, p.crop);
    }
}

#[test]
fn oriented_images_live_tiles_and_cursor_use_the_same_geometry_as_video() {
    use capture_studio::audience::Tile;
    let mut tile = tiny_skia::Pixmap::new(20, 10).unwrap();
    for (i, p) in tile.pixels_mut().iter_mut().enumerate() {
        let red = if i % 20 < 10 { 255 } else { 0 };
        *p = tiny_skia::PremultipliedColorU8::from_rgba(red, 0, 255 - red, 255).unwrap();
    }
    let mut c = Canvas::new(40, 80, 1.);
    c.oriented_image(&tile, c.bounds(), c.bounds(), Orientation::CLOCKWISE);
    assert_eq!(c.pixels.pixel(20, 10).unwrap().red(), 255);
    assert_eq!(c.pixels.pixel(20, 70).unwrap().blue(), 255);
    let cursor = Sprite {
        width: 4,
        height: 2,
        ..Sprite::default()
    };
    assert_eq!(
        cursor.map_oriented(2, 3, [0, 0, 20, 10], [0, 0, 40, 80], Orientation::CLOCKWISE),
        Some(([0, 0, 4, 2], [20, 8, 28, 24]))
    );
    let tile = Tile {
        anchor: 0,
        bitmap: tile,
    };
    let position = Placement {
        width: 1.,
        height: 1.,
        orientation: Orientation::CLOCKWISE,
        ..Placement::FIT
    };
    let (src, dst) = tile.regions(Feed::Chat, position, 1280, 720).unwrap();
    assert_eq!(src, [0, 0, 20, 10]);
    assert_eq!(dst[0], 0);
    assert_eq!(dst[3], 720);
    assert!(dst[2] < 1280);
}

#[test]
fn menu_shortcuts_match_their_actions() {
    for (key, mods, cmd) in [
        (b'E', 2, Edit),
        (b'C', 6, Copy),
        (b'V', 6, Paste),
        (b'R', 2, Reset),
        (b'F', 2, Fit),
        (b'S', 2, Stretch),
        (b'D', 2, Centre),
    ] {
        let binding = Binding {
            key: key as u16,
            mods,
        };
        assert_eq!(binding.canvas_action(), Some(Transform(cmd)));
        assert!(Studio::default().bind(0, Some(binding)).is_err());
    }
}

#[test]
fn detached_source_rows_have_their_own_coordinates_and_share_the_transform_actions() {
    use capture_studio::panels::{Bounds, Command, Panel};
    let mut ui = Editor::new(Studio::default());
    ui.doc.add_layer(Source::Text("Caption".into()));
    ui.action(
        PanelCommand(Command::Float(Panel::Sources, Bounds::default())),
        "",
    );
    ui.preview = Preview::Visible;
    ui.render(&mut Canvas::new(920, 560, 1.));
    ui.render_panel(Panel::Sources, &mut Canvas::new(398, 318, 1.5));
    let row = ui.area_in(Some(Panel::Sources), Lock(0)).unwrap();
    assert!(ui
        .source_context(Some(Panel::Mixer), row.cx(), row.cy())
        .is_none());
    let context = ui
        .source_context(Some(Panel::Sources), row.cx(), row.cy())
        .unwrap();
    assert!(!context.preview);
    assert_eq!(context.source, Some(0));
    assert_eq!(ui.selected, Some(SourceId::Layer(0)));
    assert_eq!(context.rows(&ui)[0].1, TransformMenu);
    assert!(ui.can_transform(Stretch));
    assert_eq!(ui.action(Transform(Stretch), ""), Effect::Persist);
    assert_eq!(ui.doc.scene().layers[0].positions[0].height, 1.);
    assert_eq!(ui.doc.scene().layers[1].positions[0], Placement::FIT);
    ui.action(Undo, "");
    ui.render(&mut Canvas::new(920, 560, 1.));
    // Floating row geometry must never steal a right-click on the main window.
    let menu = ui.source_context(None, row.cx(), row.cy()).unwrap();
    assert!(menu.preview);
    assert_ne!(menu.source, Some(0));
}
