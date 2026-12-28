use capture_studio::{
    draw::Canvas,
    editor::{Action::*, Editor, Effect, Page, Preview, SourceList},
    keys::Binding,
    live::{Live, Mode},
    studio::{Placement, Source, Studio, VideoSource},
    transform::{Handle, SourceId},
};

#[test]
fn canvas_keys_are_local_and_only_restore_completed_edits_in_the_studio() {
    let z = |mods| Binding { key: 0x5a, mods }.canvas_action();
    assert_eq!(z(2), Some(Undo));
    assert_eq!(z(4), Some(Redo));
    assert_eq!(z(6), Some(Redo));
    for mods in [0, 1, 3, 5, 7] {
        assert_eq!(z(mods), None);
    }
    let mut ui = Editor::new(Studio::default());
    assert!(ui
        .doc
        .bind(0, Some(Binding { key: 0x5a, mods: 2 }))
        .is_err());
    ui.action(Visible(0), "");
    ui.open(Page::AddText);
    assert_eq!(ui.action(Undo, ""), Effect::None);
    ui.open(Page::Studio);
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    assert_eq!(ui.action(Undo, ""), Effect::None);
    ui.live = None;
    ui.doc.gains = [44, 77];
    assert_eq!(ui.action(Undo, ""), Effect::Persist);
    assert!(ui.doc.scene().layers[0].visible);
    assert_eq!(ui.doc.gains, [44, 77]);
    ui.action(Select(SourceId::Video(0)), "");
    ui.action(ResetCapture, ""); // no change
    assert_eq!(ui.action(Redo, ""), Effect::Persist);
    ui.action(Undo, "");
    ui.action(Lock(0), "");
    assert_eq!(ui.action(Redo, ""), Effect::None);
}

#[test]
fn a_drag_is_one_edit_and_a_click_preserves_redo_and_auto_fit() {
    let mut ui = Editor::new(Studio::default());
    ui.action(Layout(true), "");
    ui.preview = Preview::Visible;
    let mut c = Canvas::new(1280, 860, 1.);
    let select = Select(SourceId::Video(0));
    ui.action(select, "");
    ui.side = 1;
    let preview = ui.preview_config().unwrap();
    for (action, crop) in [
        (select, false),
        (Resize(Handle::TopLeft), false),
        (Resize(Handle::TopLeft), true),
    ] {
        ui.render(&mut c);
        let r = ui.layer_frames[1][0].visible;
        let (x, y) = if action == select {
            (r.cx(), r.cy())
        } else {
            (r.x, r.y)
        };
        assert!(ui.press(action, x, y));
        ui.set_alt(crop);
        ui.motion(x + 4., y + 4.);
        ui.render(&mut c);
        assert_eq!(ui.preview_config(), Some(preview));
        assert!(ui.preview == Preview::Visible);
        assert!(ui.stages.iter().all(|stage| stage.w > 0.));
        assert_eq!(ui.action(Undo, ""), Effect::None);
        ui.motion(x + 16., y + 16.);
        assert!(ui.finish_drag());
        let positions = ui.doc.scene().layers[0].positions;
        assert_ne!(positions[1], Placement::FIT);
        assert_eq!(positions[0], Placement::FIT);
        assert_eq!(ui.action(Undo, ""), Effect::Persist);
        assert_eq!(ui.doc.scene().layers[0].positions, [Placement::FIT; 2]);
        assert_eq!(ui.action(Undo, ""), Effect::None);
        ui.render(&mut c);
        assert!(ui.press(select, r.cx(), r.cy()));
        ui.motion(r.cx(), r.cy());
        ui.finish_drag();
        assert_eq!(ui.action(Redo, ""), Effect::Persist);
        assert_eq!(ui.doc.scene().layers[0].positions, positions);
        ui.action(Undo, "");
    }
}

#[test]
fn histories_follow_their_scenes_and_restore_sources_in_order() {
    let mut ui = Editor::new(Studio::default());
    ui.action(Visible(0), "");
    ui.open(Page::AddScene);
    ui.action(Apply, "Second");
    ui.open(Page::AddText);
    ui.action(Apply, "one");
    ui.open(Page::EditText(0));
    ui.action(Apply, "two");
    let window = VideoSource {
        kind: SourceList::Windows,
        name: String::new(),
        device: String::new(),
        session: Some((7, "Window".into())),
    };
    assert!(ui.select_target(window.clone()));
    ui.action(Move(0, false), "");
    ui.open(Page::RemoveLayer(1));
    ui.action(Delete, "");
    assert!(ui.history_uses_session(7));
    ui.action(SelectScene(0), "");
    ui.action(Undo, "");
    assert!(ui.doc.scene().layers[0].visible);
    ui.open(Page::RemoveScene);
    ui.action(Delete, "");
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[1].video(), Some(&window));
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[0].video(), Some(&window));
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[0].source, Source::Text("two".into()));
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[0].name(), "one");
    ui.action(Undo, "");
    assert!(ui.doc.scene().layers.is_empty());
    assert_eq!(ui.action(Undo, ""), Effect::None);
    ui.action(Redo, "");
    ui.action(Lock(0), "");
    assert!(!ui.history_uses_session(7));
}

fn with_titles() -> Editor {
    let mut doc = Studio::default();
    doc.vertical = true;
    doc.add_layer(Source::Text("One".into()));
    doc.add_layer(Source::Text("Two".into()));
    for side in 0..2 {
        let first = &mut doc.scene_mut().layers[0].positions[side];
        first.x = 0.1;
        first.y = 0.15;
        first.width = 0.22;
        first.crop.left = 0.1;
        let second = &mut doc.scene_mut().layers[1].positions[side];
        second.x = 0.5;
        second.y = 0.5;
        second.width = 0.25;
    }
    let mut ui = Editor::new(doc);
    ui.preview = Preview::Visible;
    ui
}

#[test]
fn shift_click_toggles_rows_and_canvas_sources_and_groups_survive_reload() {
    let mut ui = with_titles();
    let mut c = Canvas::new(850, 520, 1.);
    let first = SourceId::Layer(0);
    let second = SourceId::Layer(1);
    ui.action(Select(first), "");
    ui.render(&mut c);
    let row = ui
        .hits
        .iter()
        .rev()
        .find(|h| h.action == Select(second))
        .unwrap()
        .area;
    assert_eq!(ui.hit(row.cx(), row.cy()), Some(Select(second)));
    ui.shift_select(second, row.cx(), row.cy());
    assert_eq!(ui.selection(), 3);
    ui.shift_select(second, row.cx(), row.cy());
    assert_eq!(ui.selection(), 1);
    let r = ui.layer_frames[1][1].visible;
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(Select(second)));
    ui.shift_select(second, r.cx(), r.cy());
    assert_eq!(ui.side, 1);
    assert_eq!(ui.selection(), 3);
    assert_eq!(ui.action(Undo, ""), Effect::None);
    ui.render(&mut c);
    let button = ui.area(Group).unwrap();
    assert_eq!(ui.hit(button.cx(), button.cy()), Some(Group));
    assert_eq!(Binding { key: 0x47, mods: 2 }.canvas_action(), Some(Group));
    assert_eq!(
        Binding { key: 0x47, mods: 6 }.canvas_action(),
        Some(Ungroup)
    );
    assert_eq!(ui.action(Group, ""), Effect::Persist);
    ui.render(&mut c);
    assert!(ui.area(Ungroup).is_some());
    ui.action(Undo, "");
    assert!(ui.can_group());
    assert!(!ui.can_ungroup());
    ui.action(Redo, "");
    ui.action(Move(1, false), "");
    let saved = serde_json::to_string(&ui.doc).unwrap();
    let mut ui = Editor::new(Studio::read(&saved, || panic!()));
    assert_eq!(ui.selection(), 0);
    ui.action(Select(first), "");
    assert_eq!(ui.selection(), 1);
    ui.action(CanvasSide(1), "");
    assert_eq!(ui.doc.scene().order(1).collect::<Vec<_>>(), [0, 2, 1]);
    ui.action(Select(first), "");
    assert_eq!(ui.selection(), 3);
    ui.shift_select(SourceId::Video(2), row.cx(), row.cy());
    assert_eq!(ui.selection(), 7);
    ui.shift_select(first, row.cx(), row.cy());
    assert_eq!(ui.selection(), 4);
    ui.action(Select(first), "");
    ui.open(Page::RemoveLayer(0));
    ui.action(Delete, "");
    assert!(ui
        .doc
        .scene()
        .layers
        .iter()
        .all(|l| l.row(1).group.is_none()));
    ui.action(Undo, "");
    assert_eq!(ui.selection(), 3);
    assert!(ui.can_ungroup());
    ui.action(Ungroup, "");
    ui.action(Select(first), "");
    assert_eq!(ui.selection(), 1);
    ui.action(Undo, "");
    assert_eq!(ui.selection(), 3);
}

#[test]
fn one_drag_moves_or_resizes_multiple_sources_without_distorting_their_spacing() {
    for side in [0, 1] {
        let mut ui = with_titles();
        let mut c = Canvas::new(1400, 900, 1.);
        ui.side = side;
        let a = SourceId::Layer(0);
        ui.select_source(a);
        ui.shift_select(SourceId::Layer(1), -1., -1.);
        ui.render(&mut c);
        let before = ui.doc.scene().layers.clone();
        let r = ui.layer_frames[side][0].visible;
        assert!(ui.press(Select(a), r.cx(), r.cy()));
        ui.motion(r.cx() + 10., r.cy() + 20.);
        ui.render(&mut c);
        ui.motion(r.cx() + 2000., r.cy() + 15.);
        ui.finish_drag();
        let moved = ui.doc.scene().layers.clone();
        for i in 0..2 {
            let pos = moved[i].positions[side];
            let old = before[i].positions[side];
            assert!((pos.x - old.x - 0.25).abs() < 0.0001);
            assert!((pos.y - old.y - 15. / ui.stages[side].h).abs() < 0.0001);
            assert_eq!(pos.crop, old.crop);
            assert_eq!(moved[i].positions[1 - side], before[i].positions[1 - side]);
        }
        assert_eq!(ui.action(Undo, ""), Effect::Persist);
        assert_eq!(ui.doc.scene().layers, before);
        assert_eq!(ui.selection(), 3);
        ui.action(Redo, "");
        assert_eq!(ui.doc.scene().layers, moved);
        ui.action(Undo, "");
        ui.action(Group, "");
        ui.clear_selection();
        ui.render(&mut c);
        assert!(ui.press(Select(a), r.cx(), r.cy()));
        ui.finish_drag();
        assert_eq!(ui.selection(), 3);
        ui.render(&mut c);
        let action = Resize(Handle::BottomRight);
        let handle = ui.area(action).unwrap();
        let (x, y) = (handle.cx(), handle.cy());
        assert_eq!(ui.hit(x, y), Some(action));
        assert!(ui.press(action, x, y));
        ui.motion(x + (x - r.x) * 0.2, y + (y - r.y) * 0.2);
        ui.finish_drag();
        ui.render(&mut c);
        let scaled = ui.layer_frames[side][0].visible;
        assert!((r.x - scaled.x).abs() < 0.001 && (r.y - scaled.y).abs() < 0.001);
        for (i, old) in before.iter().take(2).enumerate() {
            let pos = ui.doc.scene().layers[i].positions[side];
            assert!((pos.width - old.positions[side].width * 1.2).abs() < 0.001);
            assert_eq!(pos.crop, old.positions[side].crop);
        }
        ui.action(Undo, "");
        for (i, old) in before.iter().take(2).enumerate() {
            assert_eq!(ui.doc.scene().layers[i].positions, old.positions);
        }
    }
}

#[test]
fn hidden_and_locked_members_stay_put_and_live_capture_blocks_grouping() {
    let mut ui = with_titles();
    let mut c = Canvas::new(1280, 800, 1.);
    let id = SourceId::Layer(0);
    ui.select_source(id);
    ui.shift_select(SourceId::Layer(1), -1., -1.);
    ui.shift_select(SourceId::Video(2), -1., -1.);
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    assert_eq!(ui.action(Group, ""), Effect::None);
    ui.live = None;
    ui.action(Group, "");
    ui.action(Lock(1), "");
    ui.action(Visible(2), "");
    ui.render(&mut c);
    let before = ui.doc.scene().layers.clone();
    let r = ui.layer_frames[0][0].visible;
    assert!(ui.press(Select(id), r.cx(), r.cy()));
    ui.motion(r.cx() + 20., r.cy() + 10.);
    ui.finish_drag();
    assert_ne!(before[0], ui.doc.scene().layers[0]);
    assert_eq!(before[1..], ui.doc.scene().layers[1..]);
    ui.action(Undo, "");
    assert_eq!(before, ui.doc.scene().layers);
}

#[test]
fn dropping_a_row_is_one_edit_and_shift_select_does_not_reorder() {
    use capture_studio::editor::VideoStatus;
    let mut ui = with_titles();
    ui.video_status[2] = VideoStatus::Ready(1.5);
    let mut c = Canvas::new(1080, 700, 1.);
    ui.render(&mut c);
    let row = |a| ui.hits.iter().rev().find(|h| h.action == a).unwrap().area;
    let id = SourceId::Video(2);
    let top = row(Select(SourceId::Layer(0)));
    let bottom = row(Select(id));
    ui.select_source(SourceId::Layer(0));
    ui.shift_select(id, bottom.cx(), bottom.cy());
    assert!(ui.drag.is_none());
    ui.action(Group, "");
    let before = ui.doc.scene().layers.clone();
    assert!(ui.press(Select(id), bottom.cx(), bottom.cy()));
    ui.motion(top.cx(), top.cy());
    assert_eq!(ui.action(Undo, ""), Effect::None);
    let drop = ui.finish_source_drag(top.cx(), top.cy()).unwrap();
    assert_eq!(drop, Reorder(2, 0));
    assert_eq!(ui.action(drop, ""), Effect::Persist);
    assert_eq!(ui.selection(), 3);
    assert_eq!(ui.video_status[0], VideoStatus::Ready(1.5));
    ui.action(Undo, "");
    assert_eq!(ui.selection(), 5);
    assert_eq!(ui.doc.scene().layers, before);
    assert_eq!(ui.video_status[2], VideoStatus::Ready(1.5));
    ui.action(Redo, "");
    assert_eq!(ui.doc.scene().layers[0].source, before[2].source);
    assert_eq!(ui.doc.scene().order(1).collect::<Vec<_>>(), [1, 2, 0]);
    assert_eq!(ui.selection(), 3);
}

#[test]
fn arrow_steps_are_output_pixels_on_the_active_canvas() {
    for (key, dx, dy) in [(0x25, -1, 0), (0x26, 0, -1), (0x27, 1, 0), (0x28, 0, 1)] {
        assert_eq!(Binding { key, mods: 0 }.arrow_step(), Some((dx, dy)));
        assert_eq!(
            Binding { key, mods: 4 }.arrow_step(),
            Some((10 * dx, 10 * dy))
        );
        for mods in [1, 2, 3, 5, 6, 7] {
            assert_eq!(Binding { key, mods }.arrow_step(), None);
        }
    }
    let mut ui = with_titles();
    ui.doc.outputs.streams[0].site = 1;
    let vertical = &mut ui.doc.outputs.streams[1];
    vertical.site = 2;
    vertical.profile.vertical = true;
    vertical.profile.lines = 1080;
    ui.select_source(SourceId::Layer(0));
    for (side, w, h, dpi) in [(0, 1280., 720., 1.), (1, 1080., 1920., 1.5)] {
        let mut c = Canvas::new(1560, 930, dpi);
        ui.side = side;
        ui.render(&mut c);
        let before = ui.doc.scene().layers[0].positions;
        let r = ui.layer_frames[side][0].visible;
        // Repeated key-down messages can precede the next repaint.
        assert!(ui.nudge((1, 0), false));
        assert!(ui.nudge((1, 0), true));
        assert!(ui.nudge((1, 0), true));
        ui.render(&mut c);
        assert!(ui.nudge((0, -10), false));
        ui.render(&mut c);
        let moved = ui.layer_frames[side][0].visible;
        assert!(((moved.x - r.x) * w / ui.stages[side].w - 3.).abs() < 0.002);
        assert!(((moved.y - r.y) * h / ui.stages[side].h + 10.).abs() < 0.002);
        let after = ui.doc.scene().layers[0].positions;
        assert_eq!(after[1 - side], before[1 - side]);
        assert_eq!(after[side].crop, before[side].crop);
        assert_eq!(after[side].width, before[side].width);
        let saved = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
        assert_eq!(saved.scene().layers[0].positions, after);
        ui.action(Undo, "");
        assert_eq!(ui.doc.scene().layers[0].positions[side].x, after[side].x);
        ui.action(Undo, "");
        assert_eq!(ui.doc.scene().layers[0].positions, before);
        ui.action(Redo, "");
        ui.action(Redo, "");
        assert_eq!(ui.doc.scene().layers[0].positions, after);
    }
}

#[test]
fn arrow_keys_move_a_selection_together_and_stop_at_the_first_edge() {
    let mut ui = with_titles();
    ui.doc.scene_mut().layers[0].positions[0].x = 0.002;
    ui.select_source(SourceId::Layer(0));
    ui.shift_select(SourceId::Layer(1), -1., -1.);
    let mut c = Canvas::new(1280, 800, 1.);
    ui.render(&mut c);
    assert!(ui.nudge((-10, 0), false));
    assert_eq!(ui.doc.scene().layers[0].positions[0].x, 0.);
    assert!((ui.doc.scene().layers[1].positions[0].x - 0.498).abs() < 0.00001);
    assert!(!ui.nudge((-1, 0), false));
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[0].positions[0].x, 0.002);
    assert_eq!(ui.selection(), 3);
    ui.action(Group, "");
    ui.shift_select(SourceId::Video(2), -1., -1.);
    ui.action(Group, "");
    ui.action(Lock(1), "");
    ui.action(Visible(2), "");
    ui.render(&mut c);
    let before = ui.doc.scene().layers.clone();
    assert!(ui.nudge((0, 1), false));
    assert_ne!(before[0], ui.doc.scene().layers[0]);
    assert_eq!(before[1..], ui.doc.scene().layers[1..]);
    ui.action(Undo, "");
    assert_eq!(before, ui.doc.scene().layers);
}

#[test]
fn nudging_auto_fit_is_undoable_and_other_controls_keep_their_arrows() {
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(1280, 800, 1.);
    ui.preview = Preview::Visible;
    ui.render(&mut c);
    assert!(!ui.nudge((1, 0), false));
    let id = SourceId::Video(0);
    ui.action(Select(id), "");
    ui.focus = Some(Gain(0));
    assert!(!ui.nudge((1, 0), false));
    ui.focus = None;
    ui.open(Page::AddText);
    assert!(!ui.nudge((1, 0), false));
    ui.open(Page::Studio);
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    assert!(!ui.nudge((1, 0), false));
    ui.live = None;
    ui.doc.preview = false;
    assert!(!ui.nudge((1, 0), false));
    ui.doc.preview = true;
    let r = ui.stages[0];
    assert!(ui.press(Select(id), r.cx(), r.cy()));
    assert!(!ui.nudge((1, 0), false));
    ui.finish_drag();
    assert_eq!(ui.action(Undo, ""), Effect::None);
    assert!(ui.nudge((-1, 0), false));
    let pos = ui.doc.scene().layers[0].positions[0];
    assert!((pos.x * 1280. + 1.).abs() < 0.001);
    assert!((pos.width - 1.).abs() < 0.00001);
    ui.action(Undo, "");
    assert_eq!(ui.doc.scene().layers[0].positions[0], Placement::FIT);
}
