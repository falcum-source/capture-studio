use capture_studio::{
    audience::{
        controls::{Control, Moderation},
        Event, Line,
    },
    draw::{rect, Canvas},
    editor::{Action, Editor},
    panels::{Bounds, Command, Layout, Panel, Position},
    studio::{Feed, Studio},
};

#[test]
fn left_right_pair_and_floating_layout_round_trip() {
    let mut doc = Studio::default();
    let b = rect(0., 0., 1920., 940.);
    let layout = &mut doc.panels;
    for panel in [Panel::Chat, Panel::Events, Panel::Twitch] {
        let row = layout.row(b);
        let (command, _) = row
            .drop_at(panel, if panel == Panel::Twitch { 5. } else { 1919. }, 310.)
            .unwrap();
        layout.apply(command);
    }
    let row = layout.row(b);
    let slot = |p: Panel| row.slots[p as usize].unwrap();
    assert!(slot(Panel::Twitch).r() <= row.area.x);
    assert!(slot(Panel::Chat).x >= row.area.r());
    assert!(slot(Panel::Events).x > slot(Panel::Chat).r());
    assert!(slot(Panel::Chat).h > 800.);
    for p in Panel::ALL {
        assert!(slot(p).x >= row.area.x && slot(p).r() <= row.area.r());
    }
    let (move_left, _) = row
        .drop_at(Panel::Events, slot(Panel::Chat).x + 3., 400.)
        .unwrap();
    layout.apply(move_left);
    layout.apply(Command::Width(Panel::Events, 40));
    let after = layout.row(b);
    assert!(
        after.slots[Panel::Events as usize].unwrap().x
            < after.slots[Panel::Chat as usize].unwrap().x
    );
    layout.apply(Command::Float(
        Panel::Twitch,
        Bounds {
            x: -650,
            y: 40,
            w: 450,
            h: 650,
        },
    ));
    assert!(layout.row(b).slots[Panel::Twitch as usize].is_none());
    let saved = serde_json::to_string(&doc).unwrap();
    let mut restored = Studio::read(&saved, || panic!());
    assert_eq!(doc.panels, restored.panels);
    restored.panels.apply(Command::Dock(Panel::Twitch));
    assert!(
        restored.panels.row(b).slots[Panel::Twitch as usize]
            .unwrap()
            .x
            < row.area.x
    );
    restored.panels.apply(Command::Reset);
    assert_eq!(restored.panels, Layout::default());
    assert_eq!(restored.panels.position(Panel::Chat), Position::Hidden);
}

#[test]
fn new_feeds_share_the_simulation_and_never_target_a_live_message() {
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(1630, 850, 1.);
    for p in [Panel::Chat, Panel::Events] {
        ui.action(Action::PanelCommand(Command::Dock(p)), "");
    }
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.audience
        .board
        .lock()
        .unwrap()
        .apply(Event::Message(Line::example()));
    ui.action(Action::Simulate, "");
    ui.render(&mut c);
    assert!(ui.preview_area.r() <= ui.panel_row.area.r());
    let line = ui
        .with_feed(|b| {
            assert_eq!(b.alerts.len(), 1);
            b.chat[0].clone()
        })
        .unwrap();
    let select = Action::FeedControl(Panel::Chat, Control::Select(line.key()));
    let row = ui.area(select).unwrap();
    assert_eq!(ui.hit(row.cx(), row.cy()), Some(select));
    ui.action(select, "");
    ui.render(&mut c);
    let mute = Action::FeedControl(Panel::Chat, Control::Choose(Moderation::Timeout(60)));
    assert!(ui.area(mute).is_some());
    ui.action(mute, "");
    ui.action(Action::Sample(Feed::Chat), "");
    ui.render(&mut c);
    assert!(ui
        .area(Action::FeedControl(Panel::Chat, Control::Confirm))
        .is_some());
    assert!(ui.prepare_chat(Panel::Chat, None).unwrap().is_none());
    ui.action(Action::Sample(Feed::Alerts), "");
    assert!(ui
        .prepare_chat(Panel::Chat, Some("test!".into()))
        .unwrap()
        .is_none());
    ui.with_feed(|b| {
        assert_eq!(b.alerts.len(), 2);
        assert!(b.chat.iter().all(|l| l.key() != line.key()));
        assert_eq!(b.chat.back().unwrap().text, "test!");
    });
    let other = ui.with_feed(|b| b.chat[0].key()).unwrap();
    ui.feed_control(Panel::Chat, Control::Select(other));
    ui.feed_control(Panel::Chat, Control::Choose(Moderation::Ban));
    ui.action(Action::StopSimulation, "");
    assert!(ui.prepare_chat(Panel::Chat, None).is_err());
    ui.with_feed(|b| {
        assert_eq!(b.chat.len(), 1);
        assert_eq!(b.chat[0].name, "Nova");
    });
}

#[test]
fn detached_chat_has_its_own_hit_map_and_tabs() {
    let mut ui = Editor::new(Studio::default());
    let panel = Panel::Chat;
    ui.doc
        .panels
        .apply(Command::Float(panel, Bounds::default()));
    let mut c = Canvas::new(218, 275, 1.);
    ui.render_panel(panel, &mut c);
    let tab = Action::FeedControl(panel, Control::Filter(2));
    let r = ui.area_in(Some(panel), tab).unwrap();
    assert_eq!(ui.hit_in(Some(panel), r.cx(), r.cy()), Some(tab));
    assert!(ui.area(tab).is_none());
    ui.action(tab, "");
    ui.render_panel(panel, &mut c);
    assert_eq!(ui.audience.feeds[0].destination, 1);
    let field = Action::FeedControl(panel, Control::Compose);
    assert!(ui.area_in(Some(panel), field).is_some());
    assert!(ui.prepare_chat(panel, Some("do not send".into())).is_err());
}
