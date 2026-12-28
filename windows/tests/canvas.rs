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
