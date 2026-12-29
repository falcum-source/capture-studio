use capture_studio::{
    audience::{controls::Control, twitch, youtube, Board, Channel, Event},
    draw::Canvas,
    editor::{Action, Editor, Effect, Page},
    live::{Live, Mode},
    panels::{Bounds, Command, Panel, Position, WINDOWS_MENU},
    studio::{Feed, Studio},
};
use serde_json::json;
use std::time::{Duration, Instant};

fn read(board: &mut Board, at: Instant, counts: [Option<u64>; 3]) {
    board.channels[..3].copy_from_slice(&counts.map(|count| Channel {
        count,
        status: "Live",
    }));
    board.sample_viewers(at);
}

#[test]
fn simultaneous_measurements_keep_zero_and_ignore_unknowns() {
    let mut b = Board::default();
    let t = Instant::now();
    read(&mut b, t, [None; 3]);
    assert!(b.stats(0).points.is_empty());
    read(&mut b, t, [Some(19), None, None]);
    read(&mut b, t, [Some(19), Some(2), Some(8)]);
    read(
        &mut b,
        t + Duration::from_secs(30),
        [Some(0), Some(22), None],
    );
    assert_eq!(b.stats(0).current, Some(22));
    assert_eq!(b.stats(0).average(), Some(25.5));
    assert_eq!(b.stats(0).peak(), Some(29));
    assert_eq!(b.stats(1).average(), Some(9.5));
    assert_eq!(b.stats(2).average(), Some(16.));
    read(&mut b, t + Duration::from_secs(60), [None, Some(22), None]);
    assert_eq!(b.stats(1).current, None);
    assert_eq!(b.stats(1).points.len(), 2);
    assert_eq!(b.stats(0).points.len(), 3);
    b.offline();
    assert_eq!(b.stats(0).current, None);
    assert_eq!(b.stats(0).peak(), Some(29));
    assert!(Board::default().stats(0).average().is_none());
}

#[test]
fn long_stream_keeps_summary_after_chart_rolls_over() {
    let mut b = Board::default();
    let start = Instant::now();
    read(&mut b, start, [Some(3000), None, None]);
    for n in 1..3000 {
        read(
            &mut b,
            start + Duration::from_secs(n * 30),
            [Some(0), None, None],
        );
    }
    let stats = b.stats(1);
    assert_eq!(stats.average(), Some(1.));
    assert_eq!(stats.peak(), Some(3000));
    assert_eq!(stats.points.len(), 2880);
}

#[test]
fn net_income_excludes_history_and_duplicates_and_keeps_currencies_separate() {
    let mut b = Board::default();
    let events = json!({"items":[
        {"id":"chat","snippet":{"type":"superChatEvent","superChatDetails":{"amountMicros":"5000000","currency":"EUR"}}},
        {"id":"sticker","snippet":{"type":"superStickerEvent","superStickerDetails":{"amountMicros":"20000000","currency":"RON"}}}
    ]});
    for event in youtube(&events, 1, true).messages {
        b.apply(event);
    }
    assert!(b.stats(0).revenue.is_empty());
    let mut b = Board::default();
    for _ in 0..2 {
        for event in youtube(&events, 2, false).messages {
            b.apply(event);
        }
        for (tag, payload) in [
            ("channel.cheer", json!({"bits":100})),
            (
                "channel.subscription.gift",
                json!({"tier":"1000","total":2}),
            ),
            ("channel.subscribe", json!({"is_gift":true})),
            (
                "channel.subscription.message",
                json!({"tier":"2000","cumulative_months":12}),
            ),
        ] {
            let msg = json!({"metadata":{"message_type":"notification","message_id":tag,"subscription_type":tag},"payload":{"event":payload}});
            if let Some(event) = twitch(&msg) {
                b.apply(event);
            }
        }
    }
    b.apply(Event::Clear(2));
    assert_eq!(b.stats(2).revenue, ["€3.50", "RON 14.00"]);
    assert_eq!(b.stats(1).revenue, ["$10.99"]);
    assert_eq!(b.stats(0).revenue, ["€3.50", "RON 14.00", "$10.99"]);
}

#[test]
fn previous_stacks_widths_and_offscreen_coordinates_survive_new_dock() {
    let mut doc = Studio::default();
    doc.panels.apply(Command::Dock(Panel::Events));
    doc.panels.apply(Command::Stack {
        panel: Panel::Chat,
        target: Panel::Events,
        below: true,
    });
    doc.panels.apply(Command::Width(Panel::Events, 80));
    let bounds = Bounds {
        x: -790,
        y: 17,
        w: 360,
        h: 300,
    };
    doc.panels.apply(Command::Float(Panel::YouTube, bounds));
    let mut old = serde_json::to_value(&doc).unwrap();
    for key in [
        "feeds",
        "columns",
        "widths",
        "column_ids",
        "left",
        "height_weights",
    ] {
        old["panels"][key].as_array_mut().unwrap().pop();
    }
    let mut restored = Studio::read(&old.to_string(), || panic!());
    assert_eq!(doc.panels, restored.panels);
    assert_eq!(restored.panels.position(Panel::Stats), Position::Hidden);
    restored.panels.apply(Command::Stack {
        panel: Panel::Stats,
        target: Panel::Chat,
        below: false,
    });
    let row = restored
        .panels
        .row(capture_studio::draw::rect(0., 0., 1480., 900.));
    let slot = |p: Panel| row.slots[p as usize].unwrap();
    assert!(slot(Panel::Stats).b() < slot(Panel::Chat).y);
    restored.panels.apply(Command::Float(Panel::Stats, bounds));
    let saved = serde_json::to_string(&restored).unwrap();
    assert_eq!(
        Studio::read(&saved, || panic!())
            .panels
            .position(Panel::Stats),
        Position::Floating(bounds)
    );
}

#[test]
fn live_menu_dock_filters_and_floating_hover_share_one_board() {
    let mut ui = Editor::new(Studio::default());
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    let panel = Panel::Stats;
    let mut main = Canvas::new(1400, 800, 1.);
    ui.action(Action::Open(Page::Menu(WINDOWS_MENU)), "");
    ui.render(&mut main);
    let toggle = Action::PanelCommand(Command::Toggle(panel));
    let menu = ui.area(toggle).unwrap();
    assert_eq!(ui.hit(menu.cx(), menu.cy()), Some(toggle));
    assert_eq!(ui.action(toggle, ""), Effect::Persist);
    let now = Instant::now();
    {
        let mut b = ui.audience.board.lock().unwrap();
        for m in [2, 1, 0] {
            read(
                &mut b,
                now - Duration::from_secs(m * 30),
                [Some(m + 4), Some(23 - m), Some(m * 3)],
            );
        }
    }
    ui.render(&mut main);
    let a = |c| Action::FeedControl(panel, c);
    let plot = a(Control::Inspect(0));
    let area = ui.area(plot).unwrap();
    assert_eq!(ui.hit(area.x, area.cy()), Some(plot));
    assert!(ui
        .area(Action::PanelCommand(Command::Drag(panel)))
        .is_some());
    ui.action(
        Action::PanelCommand(Command::Float(panel, Bounds::default())),
        "",
    );
    for (width, height) in [(218, 210), (370, 290), (720, 430)] {
        let mut c = Canvas::new(width, height, 1.);
        for i in [2, 1, 0] {
            ui.render_panel(panel, &mut c);
            let filter = a(Control::Filter(i));
            let tab = ui.area_in(Some(panel), filter).unwrap();
            assert_eq!(ui.hit_in(Some(panel), tab.cx(), tab.cy()), Some(filter));
            ui.action(filter, "");
            assert_eq!(ui.audience.feeds[panel.feed().unwrap()].filter, i);
            ui.render_panel(panel, &mut c);
            let r = ui.area_in(Some(panel), plot).unwrap();
            assert!(r.b() < height as f32 && r.h > 15.);
            let before = c.pixels.data().to_vec();
            ui.hover = ui.hit_in(Some(panel), r.cx(), r.cy());
            assert!(matches!(
                ui.hover,
                Some(Action::FeedControl(
                    Panel::Stats,
                    Control::Inspect(32766..=32769)
                ))
            ));
            ui.render_panel(panel, &mut c);
            assert!(before.as_slice() != c.pixels.data());
            ui.hover = None;
        }
    }
    assert!(ui.live.is_some());
    assert_eq!(ui.audience.board.lock().unwrap().stats(0).points.len(), 3);
}

#[test]
fn simulation_stats_remain_private() {
    let mut ui = Editor::new(Studio::default());
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.audience.kind = 9;
    ui.action(Action::Simulate, "");
    let stats = ui.with_feed(|b| b.stats(0)).unwrap();
    assert!(stats.points.len() > 1);
    assert_eq!(stats.revenue, ["$3.50"]);
    let real = ui.audience.board.lock().unwrap();
    assert!(real.stats(0).points.is_empty());
    assert!(real.stats(0).revenue.is_empty());
}
