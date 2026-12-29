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
fn paid_events_keep_the_amount_and_wrap_the_viewer_message_below_it() {
    for panel in [Panel::Events, Panel::Chat] {
        let render = |text: &str| {
            let mut ui = Editor::new(Studio::default());
            ui.feed_control(panel, Control::Filter(3));
            let mut line = Line::example();
            line.text = text.into();
            ui.audience
                .board
                .lock()
                .unwrap()
                .apply(Event::Message(line));
            let mut c = Canvas::new(240, 340, 1.);
            ui.render_panel(panel, &mut c);
            c.pixels
        };
        let empty = render("");
        let note = render("Good luck!");
        let long = render("Good luck! That was an incredible save. One more round?");
        // The gold amount stays in place. Compare only the text column below it,
        // excluding the icon, which moves to the centre of the taller row.
        let gold = |p: &tiny_skia::Pixmap| {
            (0..p.height()).rev().find(|&y| {
                (50..p.width()).any(|x| {
                    let pixel = p.pixel(x, y).unwrap();
                    pixel.red() == 0xff && pixel.green() == 0xd4 && pixel.blue() == 0x77
                })
            })
        };
        let bottom = gold(&empty).unwrap();
        assert_eq!(gold(&note), Some(bottom));
        assert_eq!(gold(&long), Some(bottom));
        let last_text = |p: &tiny_skia::Pixmap| {
            (bottom + 1..p.height())
                .rev()
                .find(|&y| (50..p.width()).any(|x| p.pixel(x, y).unwrap().green() > 150))
        };
        assert_eq!(last_text(&empty), None);
        assert!(last_text(&long).unwrap() > last_text(&note).unwrap());
    }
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
fn bottom_grip_resizes_the_whole_dock_without_moving_chat() {
    use capture_studio::panels::{Divider, Panel::*};
    let mut ui = Editor::new(Studio::default());
    ui.doc.vertical = true;
    ui.doc.panels.apply(Command::Dock(Chat));
    let mut c = Canvas::new(1800, 1170, 1.25);
    ui.render(&mut c);
    let initial = ui.panel_row;
    let rows = ui.rows;
    let chat = initial.slots[Chat as usize].unwrap();
    let action = Action::Divider(Divider::Bottom);
    let grip = ui.area(action).unwrap();
    assert_eq!(grip.y, ui.preview_area.b());
    assert_eq!(grip.b(), initial.area.y);
    assert!(grip.r() <= chat.x);
    for p in Panel::ALL {
        let r = initial.slots[p as usize].unwrap();
        assert_eq!(ui.hit(r.cx(), grip.cy()), Some(action));
    }

    resize(&mut ui, &mut c, Divider::Bottom, 55., -112.);
    let taller = ui.panel_row;
    assert!(ui.rows > rows);
    assert_eq!(taller.slots[Chat as usize], Some(chat));
    for p in Panel::ALL {
        let r = taller.slots[p as usize].unwrap();
        assert_eq!(r.h, initial.area.h + 112.);
        assert_eq!(r.b(), initial.area.b());
    }
    let saved = serde_json::to_string(&ui.doc).unwrap();
    let restored = Studio::read(&saved, || panic!());
    let small = restored.panels.row(rect(0., 0., 1200., 520.));
    assert!(small.area.h < taller.area.h);
    assert!(small.top() >= 220.);
    assert_eq!(restored.panels.row(c.bounds()).slots, taller.slots);

    resize(&mut ui, &mut c, Divider::Bottom, 0., 5000.);
    assert!(ui.panel_row.area.h < initial.area.h);
    assert!(ui.panel_row.area.h >= 156.);
    ui.doc.panels.apply(Command::Reset);
    ui.render(&mut c);
    assert_eq!(ui.panel_row.area.h, initial.area.h);
    for p in Panel::ALL {
        ui.doc.panels.apply(Command::Toggle(p));
    }
    ui.render(&mut c);
    assert!(ui.area(action).is_none());
    assert_eq!(ui.preview_area.b(), ui.panel_row.area.b());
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

#[test]
fn continuous_chat_uses_overlay_colours_and_the_panels_actual_backdrop() {
    use capture_studio::studio::Backdrop;
    let panel = Panel::Chat;
    let mut ui = Editor::new(Studio::default());
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.doc.audience.chat_style.uniform = true;
    ui.doc.audience.chat_style.effect = 0;
    ui.doc.audience.chat_style.colours[0] = 0xffcb78;
    ui.doc.audience.chat_style.colours[1] = 0x42c7f5;
    ui.action(Action::Simulate, "");
    let keys = ui
        .with_feed(|b| b.chat.iter().map(|l| l.key()).collect::<Vec<_>>())
        .unwrap();
    assert_eq!(keys.len(), 3);
    for (floating, backdrop, transparency, alpha) in [
        (true, Backdrop::Opaque, 100, 255),
        (true, Backdrop::Clear, 100, 0),
        (true, Backdrop::Acrylic, 60, 102),
        (false, Backdrop::Clear, 100, 0),
        (false, Backdrop::Acrylic, 60, 102),
    ] {
        ui.doc.appearance.transparency = transparency;
        let mut c = Canvas::new(if floating { 900 } else { 1420 }, 620, 1.);
        c.backdrop = backdrop;
        if floating {
            ui.render_panel(panel, &mut c);
        } else {
            ui.doc.panels.apply(Command::Dock(panel));
            ui.render_workspace(&mut c);
        }
        let area = |ctrl| {
            ui.area_in(floating.then_some(panel), Action::FeedControl(panel, ctrl))
                .unwrap()
        };
        let rows = keys
            .iter()
            .map(|k| area(Control::Select(*k)))
            .collect::<Vec<_>>();
        let input = area(Control::Compose);
        assert!(rows.last().unwrap().b() <= input.y);
        assert_eq!(
            c.pixels
                .pixel(input.x as u32 + 3, input.cy() as u32)
                .unwrap()
                .alpha(),
            255
        );
        for r in &rows {
            // Check the whole height beside the content, including moderator and
            // subscriber messages, not just the gap between two lines.
            for y in r.y as u32..r.b() as u32 {
                assert_eq!(c.pixels.pixel(r.x as u32 + 3, y).unwrap().alpha(), alpha);
            }
        }
        let r = rows[0];
        let colours = (r.y as u32..r.b() as u32)
            .flat_map(|y| (r.x as u32..r.r() as u32).map(move |x| (x, y)))
            .map(|(x, y)| c.pixels.pixel(x, y).unwrap())
            .collect::<Vec<_>>();
        assert!(colours
            .iter()
            .any(|p| [p.red(), p.green(), p.blue(), p.alpha()] == [0x42, 0xc7, 0xf5, 255]));
        assert!(colours
            .iter()
            .any(|p| [p.red(), p.green(), p.blue(), p.alpha()] == [0xff, 0xcb, 0x78, 255]));
        if floating {
            // All three messages fit inline and meet without card margins.
            assert!(rows.iter().all(|r| r.h == rows[0].h));
            assert!(rows.windows(2).all(|pair| pair[0].b() == pair[1].y));
        }
    }
}

#[test]
fn wrapped_chat_keeps_one_moderation_target_and_a_separate_destination() {
    let mut ui = Editor::new(Studio::default());
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.action(Action::Simulate, "");
    let panel = Panel::Chat;
    let action = |ctrl| Action::FeedControl(panel, ctrl);
    let key = ui.with_feed(|b| b.chat.back().unwrap().key()).unwrap();
    let row = action(Control::Select(key));
    let mut narrow = Canvas::new(327, 540, 1.5);
    ui.render_panel(panel, &mut narrow);
    let area = ui.area_in(Some(panel), row).unwrap();
    assert!(area.h >= 45.);
    for y in [area.y + 2., area.b() - 2.] {
        assert_eq!(ui.hit_in(Some(panel), area.cx(), y), Some(row));
    }
    let input = ui.area_in(Some(panel), action(Control::Compose)).unwrap();
    let target = ui
        .area_in(Some(panel), action(Control::Destination))
        .unwrap();
    assert!(area.b() < input.y && input.r() <= target.x);
    ui.action(action(Control::Filter(1)), "");
    ui.render_panel(panel, &mut narrow);
    assert!(ui
        .area_in(Some(panel), action(Control::Destination))
        .is_none());
    ui.action(action(Control::Filter(3)), "");
    ui.render_panel(panel, &mut narrow);
    assert!(ui.area_in(Some(panel), row).is_none());
    assert!(ui.area_in(Some(panel), action(Control::Compose)).is_none());
}
