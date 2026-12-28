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

fn resize(
    ui: &mut Editor,
    canvas: &mut Canvas,
    grip: capture_studio::panels::Divider,
    dx: f32,
    dy: f32,
) {
    let a = Action::Divider(grip);
    let r = ui.area(a).unwrap();
    let (x, y) = (r.cx(), r.cy());
    assert_eq!(ui.hit(x, y), Some(a));
    assert!(ui.press(a, x, y));
    ui.motion(x + dx / 2., y + dy / 2.);
    ui.render(canvas);
    ui.motion(x + dx, y + dy);
    assert!(ui.finish_drag());
    ui.render(canvas);
}

#[test]
fn stack_targets_share_width_and_keep_the_split_when_reopened() {
    use capture_studio::panels::{Divider, Panel::*};
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(1820, 980, 1.);
    for p in [Chat, Events] {
        ui.action(Action::PanelCommand(Command::Dock(p)), "");
    }
    ui.render(&mut c);
    let slot = |ui: &Editor, p: Panel| ui.panel_row.slots[p as usize].unwrap();
    let chat = slot(&ui, Chat);
    let (cmd, edge) = ui
        .panel_row
        .drop_at(Events, chat.cx(), chat.y + 8.)
        .unwrap();
    assert_eq!(
        cmd,
        Command::Stack {
            panel: Events,
            target: Chat,
            below: false
        }
    );
    let guide = ui.panel_row.guide(cmd, edge);
    assert_eq!(guide.w, chat.w);
    assert_eq!(guide.cy(), chat.y);
    ui.action(Action::PanelCommand(cmd), "");
    ui.render(&mut c);
    let upper = slot(&ui, Events);
    assert_eq!(upper.x, slot(&ui, Chat).x);
    assert!(upper.b() < slot(&ui, Chat).y);
    assert_eq!(ui.doc.panels.min_width(), 1142.);
    resize(&mut ui, &mut c, Divider::Column(Events), -164., 0.);
    assert_eq!(slot(&ui, Chat).w, chat.w + 164.);
    assert_eq!(slot(&ui, Events).w, slot(&ui, Chat).w);
    assert!(ui.preview_area.r() <= slot(&ui, Chat).x);
    resize(&mut ui, &mut c, Divider::Rows(Events, Chat), 0., -91.);
    let top = slot(&ui, Events);
    let bottom = slot(&ui, Chat);
    assert!((top.h - (upper.h - 91.)).abs() < 0.5);
    assert!(top.b() < bottom.y && bottom.h > top.h);
    let input = ui
        .area(Action::FeedControl(Chat, Control::Compose))
        .unwrap();
    assert!(bottom.contains(input.cx(), input.cy()));
    let saved = serde_json::to_string(&ui.doc).unwrap();
    let mut restored = Studio::read(&saved, || panic!());
    assert_eq!(restored.panels.row(c.bounds()).slots, ui.panel_row.slots);
    restored.panels.apply(Command::Toggle(Events));
    assert!(
        restored.panels.row(c.bounds()).slots[Chat as usize]
            .unwrap()
            .h
            > bottom.h
    );
    restored.panels.apply(Command::Dock(Events));
    assert_eq!(restored.panels.row(c.bounds()).slots, ui.panel_row.slots);

    let (reorder, _) = ui
        .panel_row
        .drop_at(Events, bottom.cx(), bottom.b() - 5.)
        .unwrap();
    ui.action(Action::PanelCommand(reorder), "");
    ui.render(&mut c);
    assert!(slot(&ui, Chat).b() < slot(&ui, Events).y);
    let (separate, _) = ui.panel_row.drop_at(Chat, top.x + 3., top.y + 3.).unwrap();
    ui.action(Action::PanelCommand(separate), "");
    ui.render(&mut c);
    assert!(slot(&ui, Chat).r() < slot(&ui, Events).x);
    assert_eq!(slot(&ui, Chat).h, slot(&ui, Events).h);
}

#[test]
fn resize_both_sides_and_trade_space_between_columns_during_capture() {
    use capture_studio::{
        live::{Live, Mode},
        panels::{Divider, Panel::*},
    };
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(2100, 840, 1.);
    for p in [Chat, Events, Twitch] {
        ui.doc.panels.apply(Command::Side {
            panel: p,
            left: p == Twitch,
            before: None,
        });
    }
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    ui.render(&mut c);
    let width = |ui: &Editor, p: Panel| ui.panel_row.slots[p as usize].unwrap().w;
    resize(&mut ui, &mut c, Divider::Column(Twitch), 60., 0.);
    assert_eq!(width(&ui, Twitch), 380.);
    resize(&mut ui, &mut c, Divider::Column(Chat), -72., 0.);
    assert_eq!(width(&ui, Chat), 392.);
    let area = ui.panel_row.area;
    resize(&mut ui, &mut c, Divider::Column(Events), 52., 0.);
    assert_eq!(width(&ui, Chat), 444.);
    assert_eq!(width(&ui, Events), 268.);
    assert_eq!(area, ui.panel_row.area);
    resize(&mut ui, &mut c, Divider::Column(Chat), -2000., 0.);
    assert!(ui.panel_row.area.w >= 850.);
    resize(&mut ui, &mut c, Divider::Column(Twitch), -2000., 0.);
    assert_eq!(width(&ui, Twitch), 218.);
    assert!(ui.live.is_some());
}

#[test]
fn old_columns_stay_independent_and_four_panels_can_share_one_side() {
    use capture_studio::panels::{Panel::*, FEEDS};
    let mut doc = Studio::default();
    for p in FEEDS {
        doc.panels.apply(Command::Dock(p));
    }
    let mut legacy = serde_json::to_value(&doc).unwrap();
    for field in ["column_ids", "height_weights"] {
        legacy["panels"].as_object_mut().unwrap().remove(field);
    }
    let mut restored = Studio::read(&legacy.to_string(), || panic!());
    assert_eq!(restored.panels, doc.panels);
    let layout = &mut restored.panels;
    layout.apply(Command::Side {
        panel: Chat,
        left: true,
        before: None,
    });
    for p in [Events, Twitch, YouTube] {
        layout.apply(Command::Stack {
            panel: p,
            target: Chat,
            below: true,
        });
    }
    let b = rect(0., 0., layout.min_width(), layout.min_height());
    let row = layout.row(b);
    let mut y = 0.;
    for p in [Chat, YouTube, Twitch, Events] {
        let r = row.slots[p as usize].unwrap();
        assert!(r.x < row.area.x && r.h >= 210. && r.y > y);
        y = r.b();
    }
    assert!(y <= row.area.b());
    layout.apply(Command::Float(Chat, Bounds::default()));
    layout.apply(Command::Side {
        panel: Twitch,
        left: false,
        before: None,
    });
    layout.apply(Command::Dock(Chat));
    let after = layout.row(b);
    assert!(after.slots[Twitch as usize].unwrap().x >= after.area.r());
    assert!(after.slots[Chat as usize].unwrap().b() < after.slots[YouTube as usize].unwrap().y);
}
