use capture_studio::audience::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
fn sample() -> Value {
    serde_json::from_str(include_str!("../../fixtures/audience.json")).unwrap()
}

#[test]
fn public_video_links_are_normalised_without_fetching_pasted_urls() {
    let ids=video_ids("https://www.youtube.com/watch?v=abcdefghijk&t=3, https://youtu.be/zzzzzzzzzzz?si=XYZ abcdefghijk").unwrap();
    assert_eq!(ids, ["abcdefghijk", "zzzzzzzzzzz"]);
    for u in [
        "https://youtube.com/live/abcdefghijk",
        "https://m.youtube.com/shorts/abcdefghijk",
        "abcdefghijk",
    ] {
        assert_eq!(video_ids(u).unwrap(), ["abcdefghijk"])
    }
    for u in [
        "abcdefghijk zzzzzzzzzzz FFFFFF-_-12",
        "https://example.com/watch?v=abcdefghijk",
        "https://youtube.com@evil.site/live/abcdefghijk",
        "rtmp://key",
        "https://youtu.be/short",
        "<script>",
    ] {
        assert!(video_ids(u).is_err());
    }
    let mut body = sample()["videos"].clone();
    let first = youtube_streams(&body, &ids);
    assert_eq!(first[0].chat, "first");
    let mut b = Board::default();
    b.channels = [
        Channel {
            count: Some(26),
            status: "Live",
        },
        first[0].channel,
        first[1].channel,
        Channel::default(),
    ];
    assert_eq!(b.page(false, 0).viewers(), Some(961));
    body["items"][0]["liveStreamingDetails"]["activeLiveChatId"] = json!("first");
    assert_eq!(youtube_streams(&body, &ids)[1].chat, "");
    b.offline();
    assert_eq!(b.page(false, 0).viewers(), None);
}

#[test]
fn twitch_alerts_use_the_login_when_the_display_name_is_missing() {
    let packets = sample();
    for mut packet in [packets["twitch"][1].clone(), packets["twitch"][2].clone()] {
        let event = &mut packet["payload"]["event"];
        event["user_name"] = json!("  ");
        event["user_login"] = json!("river");
        let Some(Event::Message(line)) = twitch(&packet) else {
            panic!("expected a follow or subscription");
        };
        assert_eq!(line.name, "river");
    }
}

#[test]
fn combined_alerts_and_chat_process_duplicates_and_moderation() {
    let mut b = Board::default();
    let sample = sample();
    for _ in 0..2 {
        let yt = youtube(&sample["youtube"], 1, false);
        assert_eq!(yt.interval_ms, 6890);
        assert_eq!(yt.token, "continue-x");
        for msg in yt.messages {
            b.apply(msg)
        }
        for e in sample["twitch"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(twitch)
        {
            b.apply(e)
        }
    }
    assert_eq!(b.alerts.len(), 13);
    assert_eq!(b.chat.len(), 8);
    assert_eq!(b.chat[0].text, "hello world");
    assert_eq!(b.alerts[0].alert, "sent a $5.00 Super Chat");
    assert_eq!(b.alerts[11].name, "Anonymous");
    assert_eq!(b.page(true, 0).lines[0].name, "Moon");
    assert_eq!(b.page(true, 10).lines.len(), 3);
    b.apply(twitch(&sample["twClear"]).unwrap());
    for e in youtube(&sample["remove"], 1, false).messages {
        b.apply(e);
    }
    assert_eq!(b.chat.len(), 4);
    assert_eq!(b.alerts.len(), 11);
    assert!(b.alerts.iter().all(|l| l.name != "Nova"));
    b.apply(Event::Clear(0));
    assert_eq!(b.chat.len(), 2);
    assert_eq!(b.alerts.len(), 5);
}

#[test]
fn private_default_simulcast_override_and_alert_expiry() {
    let now = Instant::now();
    let mut b = Board::default();
    for e in youtube(&sample()["youtube"], 1, true).messages {
        b.apply(e)
    }
    let mut opts = Options {
        alerts: true,
        chat: true,
        ..Default::default()
    };
    assert!(b.display(opts, false, now).is_none());
    let events = sample();
    let chat = twitch(&events["twitch"][0]).unwrap();
    b.apply(chat);
    assert!(b.display(Options::default(), false, now).is_none());
    assert!(b.display(opts, true, now).is_none());
    opts.simulcast = true;
    b.apply(twitch(&events["twitch"][1]).unwrap());
    for style in 0..4 {
        opts.style = style;
        let display = b.display(opts, true, now).unwrap();
        assert_eq!(display.alert.as_ref().unwrap().name, "Terry");
        assert_eq!(display.messages[0].name, "Jordan");
        let tile = paint(&display);
        assert!(tile.bitmap.data().len() < 500_000);
        for (w, h) in [(720, 1280), (1280, 720), (2560, 1440)] {
            let [l, t, r, bot] = tile.rect(w, h);
            assert!(0 < l && 0 < t && l < r && t < bot && r < w as i32 && bot < h as i32);
        }
    }
    assert!(b
        .display(opts, true, now + Duration::from_secs(6))
        .unwrap()
        .alert
        .is_none());
    b.apply(Event::Remove(0, "chat1".into()));
    assert!(b.display(opts, true, now).is_none());
}

#[test]
fn bounded_backlog_and_scope_filtered_subscriptions() {
    let mut b = Board::default();
    let mut msg = sample()["twitch"][5].clone();
    for n in 0..2048 {
        msg["metadata"]["message_id"] = json!(n.to_string());
        b.apply(twitch(&msg).unwrap());
    }
    assert_eq!(b.alerts.len(), 200);
    assert_eq!(b.chat.len(), 200);
    let list = subscriptions(
        "20",
        "session",
        &["user:read:chat".into(), "moderator:read:followers".into()],
    );
    assert_eq!(list.len(), 6);
    assert!(list
        .iter()
        .all(|v| v["transport"]["session_id"] == "session"));
    assert_eq!(list[5]["version"], "2");
    assert_eq!(list[5]["condition"]["moderator_user_id"], "20");
}

#[test]
fn audience_controls_stay_available_during_capture_but_accounts_do_not() {
    use capture_studio::{
        draw::Canvas,
        editor::{Action, Editor, Effect, Page as Screen},
        live::{Live, Mode},
        studio::Studio,
    };
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(920, 560, 1.);
    let open = |t| Action::Open(Screen::Audience(t));
    ui.render(&mut c);
    assert!(ui.area(Action::Chat).is_none() && ui.area(Action::Events).is_none());
    assert_eq!(ui.action(Action::Chat, ""), Effect::Chat);
    assert_eq!(ui.page, Screen::Studio);
    assert!(ui.area(Action::Open(Screen::View)).is_some());
    ui.open(Screen::View);
    ui.action(Action::PreviewSize(720), "");
    assert_eq!(ui.action(Action::Chat, ""), Effect::Chat);
    assert_eq!(ui.page, Screen::View);
    assert_eq!(ui.draft.as_ref().unwrap().preview_lines, 720);
    ui.render(&mut c);
    assert!(ui.area(open(Tab::Chat)).is_none());
    assert!(ui.area(open(Tab::Overlay)).is_none());
    ui.action(Action::Close, "");
    ui.open(Screen::AddSource);
    ui.action(Action::AddFeed(capture_studio::studio::Feed::Chat), "");
    ui.action(open(Tab::Chat), "");
    ui.render(&mut c);
    assert!(ui.area(open(Tab::Accounts)).is_some());
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    ui.open(Screen::Studio);
    ui.render(&mut c);
    assert_eq!(ui.action(Action::Chat, ""), Effect::Chat);
    assert_eq!(ui.page, Screen::Studio);
    assert!(ui.area(Action::Visible(0)).is_some());
    assert_eq!(ui.action(Action::Visible(0), ""), Effect::Persist);
    assert!(!ui.doc.audience_options().chat);
    assert_eq!(ui.action(Action::Visible(0), ""), Effect::Persist);
    assert!(ui.doc.audience_options().chat);
    ui.action(open(Tab::Alerts), "");
    ui.render(&mut c);
    assert!(ui.area(open(Tab::Accounts)).is_none());
    assert_eq!(ui.action(open(Tab::Accounts), ""), Effect::None);
    assert_eq!(ui.action(Action::Audience(Command::Pair), ""), Effect::None);
    ui.action(open(Tab::Overlay), "");
    ui.render(&mut c);
    for cmd in [Command::Simulcast, Command::Colour(1), Command::Style(2)] {
        assert!(ui.area(Action::Audience(cmd)).is_some());
        assert_eq!(ui.action(Action::Audience(cmd), ""), Effect::Persist);
    }
    let data = serde_json::to_string(&ui.doc).unwrap();
    let restored = Studio::read(&data, || panic!());
    assert!(restored.audience_options().permitted(true));
    assert_eq!(restored.audience.overlay.style, 2);
    assert!(
        !data.contains("access_token")
            && !data.contains("refresh_token")
            && !data.contains("test-access")
    );
}

#[test]
fn shared_design_and_event_overrides_reach_the_tile_and_leave_history_intact() {
    let mut settings = Settings::default();
    settings.overlay.alerts = true;
    settings.rules[0].colours[0] = Some(0x2288bb);
    settings.rules[0].sound = Some(Sound::Chime);
    settings.rules[1].style = Some(2);
    settings.rules[1].anchor = Some(8);
    settings.rules[1].volume = Some(30);
    settings.rules[1].seconds = Some(4);
    settings.rules[1].title = "Welcome {name}!".into();
    let mut b = Board::default();
    let now = Instant::now();
    let follow = twitch(&sample()["twitch"][1]).unwrap();
    b.apply(follow.clone());
    let display = b.configured_display(&settings, false, now).unwrap();
    let line = display.alert.as_ref().unwrap();
    assert_eq!(line.kind, 1);
    assert_eq!(line.title(&display.design), "Welcome Terry!");
    assert_eq!(display.options.style, 2);
    assert_eq!(display.design.colours[1], 0x2288bb);
    assert_eq!(display.design.volume, 30);
    assert_eq!(display.design.samples().unwrap().len(), 24000);
    let r = paint(&display).rect(1280, 720);
    assert!(r[0] > 640 && r[1] > 360);
    assert!(b
        .configured_display(&settings, false, now + Duration::from_secs(4))
        .is_none());
    settings.rules[1].disabled = true;
    settings.rules[1].restore();
    assert!(settings.rules[1].disabled);
    assert_eq!(settings.resolve(1).anchor, 1);
    assert_eq!(settings.rules[1].title, "Welcome {name}!");
    let mut b = Board::default();
    b.apply(follow);
    assert!(b.configured_display(&settings, false, now).is_none());
    assert_eq!(b.page(true, 0).total, 1);
    let saved = serde_json::to_string(&settings).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&saved).unwrap(), settings);
}

#[test]
fn all_anchors_visible_in_wide_and_portrait_and_all_controls_reachable() {
    use capture_studio::{
        draw::Canvas,
        editor::{Action, Editor, Page as Screen},
        studio::Studio,
    };
    let mut ui = Editor::new(Studio::default());
    ui.open(Screen::Audience(Tab::Overlay));
    let mut c = Canvas::new(920, 560, 1.);
    ui.render(&mut c);
    for i in 0..9 {
        use capture_studio::studio::Feed;
        let layer = Feed::Alerts.layer(i);
        for (w, h) in [(720, 1280), (1280, 720)] {
            let position = layer.positions[(w < h) as usize];
            let [l, t, r, b] = paint(&ui.doc.audience.preview(0))
                .regions(Feed::Alerts, position, w, h)
                .unwrap()
                .1;
            assert!(l >= 0 && t >= 0 && r <= w as i32 && b <= h as i32);
        }
    }
    ui.action(Action::Audience(Command::Advanced(true)), "");
    ui.render(&mut c);
    for cmd in [
        Command::Image,
        Command::Wave,
        Command::SaveTitle,
        Command::PickColour(2),
        Command::Play,
    ] {
        let a = Action::Audience(cmd);
        let r = ui.area(a).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
    }
}

#[test]
fn live_chat_and_alerts_use_different_textures_and_canvas_positions() {
    use capture_studio::studio::Feed;
    let mut b = Board::default();
    let events = sample();
    for index in [0, 1] {
        b.apply(twitch(&events["twitch"][index]).unwrap());
    }
    let options = Options {
        chat: true,
        alerts: true,
        ..Default::default()
    };
    let display = b.display(options, false, Instant::now()).unwrap();
    let tiles = Tiles::new(&display, None);
    assert_eq!(tiles.chat.as_ref().unwrap().bitmap.height(), 78);
    let alert = &tiles.alerts.as_ref().unwrap().bitmap;
    assert_eq!((alert.width(), alert.height()), (1200, 160));
    assert_eq!(
        alert.width() as f32 / alert.height() as f32,
        Feed::Alerts.aspect()
    );
    for (w, h) in [(720, 1280), (1280, 720)] {
        let side = (w < h) as usize;
        let bounds = |feed: Feed, anchor| {
            tiles
                .get(feed)
                .unwrap()
                .regions(feed, feed.layer(anchor).positions[side], w, h)
                .unwrap()
                .1
        };
        let chat = bounds(Feed::Chat, 6);
        let alert = bounds(Feed::Alerts, 1);
        assert!(alert[3] < chat[1]);
        assert!(chat[3] < h as i32 && alert[0] > 0);
        assert!(chat.iter().chain(&alert).all(|n| n % 2 == 0));
    }
    let mut private = options;
    private.alerts = false;
    let display = b.display(private, false, Instant::now()).unwrap();
    assert!(Tiles::new(&display, None).alerts.is_none());
}

#[test]
fn simulation_controls_change_both_canvases_without_publishing_samples() {
    use capture_studio::{
        draw::{rect, Canvas},
        editor::{Action, Artwork, Editor, Effect, Page as Screen},
        live::{Live, Mode},
        studio::{Feed, Studio},
    };
    let mut ui = Editor::new(Studio::default());
    ui.doc.vertical = true;
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.doc.scene_mut().add_feed(Feed::Alerts, 1);
    let doc = serde_json::to_string(&ui.doc).unwrap();
    let mut c = Canvas::new(920, 560, 1.);
    let reachable = |ui: &Editor, a: Action| {
        let r = ui.area(a).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
        assert!(r.x >= 0. && r.r() <= 920.);
    };
    let draw = |ui: &Editor, side| {
        let mut c = Canvas::new(520, 360, 1.);
        for i in 0..2 {
            ui.draw_layer(&mut c, rect(0., 0., 520., 360.), i, side);
        }
        c.pixels
    };
    let original = [draw(&ui, 0), draw(&ui, 1)];
    ui.render(&mut c);
    reachable(&ui, Action::Simulate);
    ui.open(Screen::LayerOptions(0));
    ui.render(&mut c);
    reachable(&ui, Action::Simulate);
    assert_eq!(ui.action(Action::Simulate, ""), Effect::Redraw);
    assert_eq!(ui.page, Screen::Studio);
    ui.render(&mut c);
    reachable(&ui, Action::StopSimulation);
    // Keep backup/version information visible even at minimum window width.
    ui.auto_updates = false;
    ui.render(&mut c);
    assert!(ui.area(Action::StopSimulation).unwrap().r() < 790.);
    assert!(ui.area(Action::Sample(Feed::Chat)).unwrap().x > 310.);
    for feed in [Feed::Chat, Feed::Alerts] {
        let a = Action::Sample(feed);
        reachable(&ui, a);
        let frame = ui.simulation_frame();
        let before = [draw(&ui, 0), draw(&ui, 1)];
        assert_eq!(ui.action(a, ""), Effect::Redraw);
        assert_ne!(frame, ui.simulation_frame());
        for side in 0..2 {
            assert_ne!(original[side].data(), before[side].data());
            assert_ne!(before[side].data(), draw(&ui, side).data());
        }
    }
    for (w, h) in [(640, 360), (360, 640)] {
        assert!(ui.overlay_at(w, h).unwrap().is_none());
        let streaming = ui.artwork(w, h, true).unwrap();
        assert!(matches!(
            streaming.as_slice(),
            [
                Artwork::Video(2, _, _),
                Artwork::Live(..),
                Artwork::Live(..)
            ]
        ));
    }
    assert_eq!(ui.audience.board.lock().unwrap().chat.len(), 0);
    assert_eq!(ui.audience.board.lock().unwrap().alerts.len(), 0);
    assert_eq!(serde_json::to_string(&ui.doc).unwrap(), doc);
    ui.action(Action::StopSimulation, "");
    assert_eq!(ui.simulation_frame(), 0);
    assert_eq!(draw(&ui, 0).data(), original[0].data());
    for mode in [Mode::Record, Mode::Buffer, Mode::Stream] {
        ui.action(Action::Simulate, "");
        assert!(ui.simulation.is_some());
        assert_eq!(ui.action(Action::Start(mode), ""), Effect::Start(mode));
        assert!(ui.simulation.is_none());
        ui.live = Some(Live::new(mode, &ui.doc));
        assert_eq!(ui.action(Action::Simulate, ""), Effect::None);
        ui.live = None;
    }
}

#[test]
fn simulation_respects_hidden_layers_preview_and_disabled_rules() {
    use capture_studio::{
        editor::{Action, Editor, Page as Screen},
        studio::{Feed, Studio},
    };
    let mut ui = Editor::new(Studio::default());
    ui.action(Action::Simulate, "");
    assert!(ui.simulation.is_none());
    ui.doc.scene_mut().add_feed(Feed::Alerts, 1);
    for rule in &mut ui.doc.audience.rules[1..] {
        rule.disabled = true;
    }
    ui.action(Action::Simulate, "");
    assert!(ui.simulation.is_none());
    ui.doc.audience.rules[5].disabled = false;
    ui.doc.preview = false;
    ui.action(Action::Simulate, "");
    assert!(ui.simulation.is_none());
    ui.doc.preview = true;
    ui.action(Action::Simulate, "");
    assert!(ui.simulation.is_some());
    ui.action(Action::Visible(0), "");
    assert!(ui.simulation.is_none());
    ui.action(Action::Simulate, "");
    assert!(ui.simulation.is_none());
    ui.action(Action::Visible(0), "");
    ui.action(Action::Simulate, "");
    ui.open(Screen::View);
    assert!(ui.simulation.is_none());
}

#[test]
fn v2_link_is_the_default_and_never_changes_accounts() {
    use chat::ChatStyle;
    let input="https://chat.johnnycyan.com/v2/?channel=sample&size=3&emoteScale=1&font=0&height=0&voice=Brian&weight=5&shadow=1&animate=true&readable=true&yt=other";
    let style = ChatStyle::from_cyan(input).unwrap();
    assert_eq!(style, ChatStyle::default());
    assert_eq!(chat::SIZES[style.size], 48);
    assert_eq!((style.stroke, style.indicator, style.opacity), (0, 0, 0));
    let saved = serde_json::to_string(&style).unwrap();
    assert!(!saved.contains("Brian") && !saved.contains("sample") && !saved.contains("other"));
    assert!(
        ChatStyle::from_cyan("https://chat.johnnycyan.com@example.org/v2/?channel=abc").is_err()
    );
    assert!(ChatStyle::from_cyan("https://chat.johnnycyan.com/v2/?scale=NaN").is_err());
    let adjusted=ChatStyle::from_cyan("https://chat.johnnycyan.com/v2/?font=1&size=2&height=3&emoteScale=2&stroke=1&scale=0.8&hide_badges=true").unwrap();
    assert_eq!(
        (
            adjusted.font,
            adjusted.size,
            adjusted.spacing,
            adjusted.scale,
            adjusted.emote_scale
        ),
        (1, 1, 3, 80, 200)
    );
    assert!(!adjusted.badges);
}

fn viewer(badge: &str, text: &str) -> Event {
    twitch(&json!({"metadata":{"message_type":"notification","subscription_type":"channel.chat.message"},
    "payload":{"event":{"chatter_user_name":"Nova","chatter_user_id":"123","message_id":badge,
    "message":{"text":text,"fragments":[{"type":"emote","text":"Kappa","emote":{"id":"25"}},
    {"type":"emote","text":"discard","emote":{"id":"../path"}}]},
    "badges":[{"set_id":badge}],"color":"#55C8FF"}}})).unwrap()
}

#[test]
fn overlay_moderators_have_a_twitch_sword_or_a_youtube_wrench() {
    let style = chat::ChatStyle {
        animate: false,
        shadow: 0,
        ..Default::default()
    };
    let render = |event: Event| {
        let Event::Message(line) = event else {
            panic!()
        };
        let lines = [std::sync::Arc::new(line)];
        let motion = chat::Motion::at(&style, &lines, Duration::ZERO, Duration::from_secs(1));
        chat::ChatRenderer::default().paint(&style, &lines, motion)
    };
    let rgba = |frame: &tiny_skia::Pixmap, x, y| {
        let p = frame.pixel(x, y).unwrap();
        [p.red(), p.green(), p.blue(), p.alpha()]
    };

    // Sample the blade and grip on the rising diagonal of the green square.
    let sword = render(viewer("moderator", "Hello"));
    assert_eq!(rgba(&sword, 12, 21), [0, 173, 95, 255]);
    assert_eq!(rgba(&sword, 42, 26), [255; 4]);
    assert_eq!(rgba(&sword, 18, 50), [255; 4]);

    // Both YouTube connections get an open jaw and a blue handle on transparent video.
    let mut yt = sample()["youtube"].clone();
    yt["items"][0]["authorDetails"]["isChatModerator"] = json!(true);
    for source in [1, 2] {
        let wrench = render(youtube(&yt, source, false).messages.remove(0));
        assert_eq!(rgba(&wrench, 18, 27), [0; 4]);
        assert_eq!(rgba(&wrench, 24, 26), [94, 132, 241, 255]);
        assert_eq!(rgba(&wrench, 42, 51), [94, 132, 241, 255]);
    }
}

#[test]
fn chat_role_data_drives_shine_without_colour_changes_to_the_message() {
    let style = chat::ChatStyle::default();
    let mut renderer = chat::ChatRenderer::default();
    for badge in [
        "subscriber",
        "founder",
        "moderator",
        "premium",
        "sub-gifter",
    ] {
        let Event::Message(l) = viewer(badge, "Hello chat!") else {
            panic!()
        };
        assert_eq!(style.name_colour(&l), 0x55c8ff);
        assert_eq!(l.emotes, vec![("Kappa".into(), "25".into())]);
        let eligible = matches!(badge, "subscriber" | "founder");
        assert_eq!(style.animated_name(&l), eligible);
        let lines = [std::sync::Arc::new(l)];
        let mut frame = |phase: u64| {
            renderer.paint(
                &style,
                &lines,
                chat::Motion::at(
                    &style,
                    &lines,
                    Duration::from_millis(phase * 25),
                    Duration::from_secs(1),
                ),
            )
        };
        let first = frame(0);
        let later = frame(40);
        assert_eq!(first.data() != later.data(), eligible);
        assert_eq!(first.pixel(0, 0).unwrap().alpha(), 0);
        assert_eq!(first.pixel(1199, 50).unwrap().alpha(), 0);
        let mut white = false;
        for (a, b) in first
            .data()
            .as_chunks::<4800>()
            .0
            .iter()
            .zip(later.data().as_chunks::<4800>().0.iter())
        {
            assert_eq!(a[800..], b[800..]);
            white |= a[800..].as_chunks::<4>().0.contains(&[255; 4]);
        }
        assert!(white);
    }
    let mut yt = sample()["youtube"].clone();
    yt["items"][0]["authorDetails"]["isChatSponsor"] = json!(true);
    let page = youtube(&yt, 1, false);
    let Event::Message(l) = &page.messages[0] else {
        panic!()
    };
    assert!(style.animated_name(l));
    let Event::Message(superchat) = &page.messages[1] else {
        panic!()
    };
    assert!(!style.animated_name(superchat));
}

#[test]
fn wrapping_is_bounded_and_filtering_never_deletes_the_private_feed() {
    let mut board = Board::default();
    let mut s = Settings::default();
    s.overlay.chat = true;
    s.chat_style.shadow = 0;
    s.chat_style.animate = false;
    board.apply(viewer("subscriber", &"W".repeat(300)));
    board.apply(viewer("vip", "!points"));
    s.chat_style.commands = false;
    let now = Instant::now();
    let display = board.configured_display(&s, false, now).unwrap();
    assert_eq!(display.messages.len(), 1);
    let chat = &Tiles::new(&display, None).chat.unwrap().bitmap;
    assert!((200..=chat::HEIGHT).contains(&chat.height()));
    assert!(chat
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[3] == 0 || p[..3] != [0; 3]));
    s.chat_style.blocked = "@nova, Someone".into();
    assert!(board.configured_display(&s, false, now).is_none());
    s.chat_style.blocked.clear();
    s.chat_style.lifetime = 1;
    assert!(board
        .configured_display(&s, false, now + Duration::from_secs(6))
        .is_none());
    assert_eq!(board.chat.len(), 2);
}

#[test]
fn chat_designer_controls_fit_the_small_window_and_save_independently_of_alerts() {
    use capture_studio::{
        draw::Canvas,
        editor::{Action, Dropdown, Editor, Effect, Page as Screen},
        studio::{Feed, Studio},
    };
    let mut ui = Editor::new(Studio::default());
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    let mut c = Canvas::new(920, 560, 1.);
    ui.open(Screen::LayerOptions(0));
    ui.render(&mut c);
    let open = Action::Open(Screen::Audience(Tab::ChatDesign));
    let check = |ui: &Editor, a| {
        let r = ui.area(a).unwrap_or_else(|| panic!("{a:?} not available"));
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
        assert!(r.x >= 0. && r.r() <= 920. && r.y >= 0. && r.b() <= 560.);
    };
    check(&ui, open);
    ui.action(open, "");
    let alert = ui.doc.audience.design(0);
    use Action::{Audience, Choose, ShowChoices};
    for (i, action) in [
        Audience(Command::ChatFont),
        ShowChoices(Dropdown::Scale),
        Audience(Command::ChatColour(3)),
        Audience(Command::ChatPaint(0)),
        Audience(Command::ChatAdjust(chat::Control::Animate)),
        Audience(Command::ChatAdjust(chat::Control::Glass)),
        Audience(Command::SaveFilters),
        Audience(Command::ChatImport),
    ]
    .into_iter()
    .enumerate()
    {
        ui.render(&mut c);
        let section = Action::Audience(Command::ChatSection(i));
        check(&ui, section);
        ui.action(section, "");
        ui.render(&mut c);
        check(&ui, action);
        if i == 1 || i == 2 {
            let (field, value) = if i == 1 {
                (Dropdown::Scale, 90)
            } else {
                (Dropdown::Glow, 2)
            };
            check(&ui, ShowChoices(field));
            assert_eq!(ui.action(ShowChoices(field), ""), Effect::Redraw);
            ui.render(&mut c);
            check(&ui, Choose(field, value));
            assert_eq!(ui.action(Choose(field, value), ""), Effect::Persist);
            ui.render(&mut c);
        }
        if i != 3 {
            check(&ui, Action::Simulate);
        } else {
            for j in 0..chat::PAINTS.len() {
                check(&ui, Action::Audience(Command::ChatPaint(j)));
            }
            check(&ui, Action::Audience(Command::ChatAllPaints(false)));
            check(&ui, Action::Audience(Command::ChatShuffle));
            assert_eq!(
                ui.action(Action::Audience(Command::ChatShuffle), ""),
                Effect::Persist
            );
        }
        if matches!(
            action,
            Audience(Command::ChatAdjust(_) | Command::ChatPaint(_))
        ) {
            assert_eq!(ui.action(action, ""), Effect::Persist);
        }
    }
    let restored = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
    assert_eq!(restored.audience.chat_style.scale, 90);
    assert_eq!(restored.audience.chat_style.paints, chat::ALL_PAINTS ^ 1);
    assert_eq!(restored.audience.chat_style.shuffle, 1);
    assert_eq!(restored.audience.chat_style.glow, 2);
    assert!(!restored.audience.chat_style.animate);
    assert_eq!(restored.audience.design(0), alert);
    assert_eq!(
        restored.scene().layers[0].positions,
        ui.doc.scene().layers[0].positions
    );
}

#[test]
fn name_dropdowns_pick_every_option_directly_and_save_during_capture() {
    use capture_studio::{
        draw::Canvas,
        editor::{
            Action::{Audience, Choose, ShowChoices},
            Dropdown::{Glow, NameEffect, Speed},
            Editor, Effect, Page as Screen,
        },
        live::{Live, Mode},
        studio::Studio,
    };
    use Command::ChatSection;

    let mut ui = Editor::new(Studio::default());
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    ui.open(Screen::Audience(Tab::ChatDesign));
    ui.action(Audience(ChatSection(2)), "");
    let mut c = Canvas::new(920, 560, 1.);
    for (field, count) in [(NameEffect, 5), (Speed, 4), (Glow, 5)] {
        let open = ShowChoices(field);
        for i in (0..count).rev() {
            ui.render(&mut c);
            let area = ui.area(open).unwrap();
            for x in [area.x + 5., area.cx(), area.r() - 5.] {
                assert_eq!(ui.hit(x, area.cy()), Some(open));
            }
            let mut expected = ui.doc.audience.chat_style.clone();
            assert_eq!(ui.action(open, ""), Effect::Redraw);
            ui.render(&mut c);
            assert_eq!(ui.doc.audience.chat_style, expected);
            assert_eq!(ui.focus, Some(Choose(field, field.selected(&ui))));
            let pick = Choose(field, i);
            let option = ui.area(pick).unwrap();
            assert!(option.y > area.b() && option.b() < 560.);
            assert_eq!(ui.hit(option.cx(), option.cy()), Some(pick));
            assert_eq!(ui.action(pick, ""), Effect::Persist);
            assert!(ui.dropdown.is_none());
            assert_eq!(ui.focus, Some(open));
            match field {
                NameEffect => expected.effect = i,
                Speed => expected.speed = i as u8 + 1,
                Glow => expected.glow = i,
                _ => unreachable!(),
            }
            assert_eq!(ui.doc.audience.chat_style, expected);
            let saved = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
            assert_eq!(saved.audience.chat_style, expected);
        }
    }
}

#[test]
fn name_dropdowns_support_keyboard_and_cancel_without_changing_the_style() {
    use capture_studio::editor::Action::DismissChoices;
    use capture_studio::{
        draw::Canvas,
        editor::{
            Action::{Audience, Choose, ShowChoices},
            Dropdown::{Glow, NameEffect, Speed},
            Editor, Effect, Page as Screen,
        },
        studio::Studio,
    };
    use Command::{ChatColour, ChatReset, ChatSection};

    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(1380, 840, 1.5);
    ui.open(Screen::Audience(Tab::ChatDesign));
    ui.action(Audience(ChatSection(2)), "");
    let original = ui.doc.audience.chat_style.clone();
    ui.render(&mut c);
    ui.focus = Some(ShowChoices(NameEffect));
    assert!(ui.dropdown_key(true, false));
    ui.render(&mut c);
    assert!(ui.dropdown_key(false, false));
    assert_eq!(ui.focus, Some(Choose(NameEffect, 0)));
    ui.dismiss_dropdown();
    assert_eq!(ui.focus, Some(ShowChoices(NameEffect)));
    ui.next_focus(false);
    assert_eq!(ui.focus, Some(ShowChoices(Speed)));
    ui.action(ui.focus.unwrap(), "");
    ui.render(&mut c);
    ui.next_focus(false);
    assert!(ui.dropdown.is_none());
    assert_eq!(ui.focus, Some(ShowChoices(Glow)));
    ui.action(ui.focus.unwrap(), "");
    ui.render(&mut c);
    let reset = ui.area(Audience(ChatReset)).unwrap();
    assert_eq!(ui.hit(reset.cx(), reset.cy()), Some(DismissChoices));
    ui.action(DismissChoices, "");
    assert!(ui.dropdown.is_none());
    ui.next_focus(false);
    assert_eq!(ui.focus, Some(Audience(ChatColour(2))));
    ui.action(ShowChoices(Glow), "");
    assert_eq!(ui.action(Choose(Glow, usize::MAX), ""), Effect::Redraw);
    assert_eq!(ui.doc.audience.chat_style, original);
    ui.action(ShowChoices(Speed), "");
    ui.render(&mut c);
    assert!(ui.dropdown_key(true, false));
    assert_eq!(ui.action(ui.focus.unwrap(), ""), Effect::Persist);
    assert_eq!(ui.doc.audience.chat_style.speed, 3);
    ui.action(ShowChoices(Glow), "");
    ui.open(Screen::Studio);
    assert!(ui.dropdown.is_none());
}

#[test]
fn message_entry_ends_and_only_selected_names_keep_moving() {
    let mut board = Board::default();
    let mut settings = Settings::default();
    settings.overlay.chat = true;
    let now = Instant::now();
    board.apply(viewer("moderator", "First"));
    let frame = |board: &mut Board, settings: &Settings, ms| {
        board
            .configured_display(settings, false, now + Duration::from_millis(ms))
            .unwrap()
    };
    let first = frame(&mut board, &settings, 0);
    let settled = frame(&mut board, &settings, 334);
    assert_ne!(first.motion, settled.motion);
    assert_eq!(settled, frame(&mut board, &settings, 1000));
    board.apply(viewer("subscriber", "Next"));
    let active = frame(&mut board, &settings, 1500);
    assert_ne!(
        active.motion.phase,
        frame(&mut board, &settings, 1700).motion.phase
    );
    settings.chat_style.effect = 0;
    assert_eq!(
        frame(&mut board, &settings, 1900),
        frame(&mut board, &settings, 2100)
    );
    board.apply(Event::Remove(0, "subscriber".into()));
    assert_eq!(frame(&mut board, &settings, 2300).messages.len(), 1);
}

#[test]
fn older_chat_scenes_keep_their_bottom_margin_on_both_canvases() {
    use capture_studio::studio::{Feed, Studio};
    let mut doc = Studio::default();
    doc.scene_mut().add_feed(Feed::Chat, 6);
    let expected = doc.scene().layers[0].positions;
    for (p, ratio) in doc.scene_mut().layers[0]
        .positions
        .iter_mut()
        .zip([16. / 9., 9. / 16.])
    {
        p.y = 0.96 - p.width * ratio * 0.2;
    }
    let mut legacy = serde_json::to_value(doc).unwrap();
    legacy.as_object_mut().unwrap().remove("wrapped_chat");
    legacy["audience"]
        .as_object_mut()
        .unwrap()
        .remove("chat_style");
    let restored = Studio::read(&legacy.to_string(), || panic!());
    assert_eq!(restored.audience.chat_style, chat::ChatStyle::default());
    for (before, after) in expected.iter().zip(restored.scene().layers[0].positions) {
        assert!((before.y - after.y).abs() < 0.0001);
        assert_eq!(before.width, after.width);
    }
}

#[test]
fn assignments_follow_viewer_ids_across_messages_saves_and_both_youtube_inputs() {
    use chat::{ChatStyle, Paint, PAINTS};
    let style = ChatStyle::default();
    let mut shuffled = style.clone();
    shuffled.shuffle = 1;
    let mut fewer = style.clone();
    fewer.paints &= !1;
    let saved: ChatStyle = serde_json::from_slice(&serde_json::to_vec(&style).unwrap()).unwrap();
    let mut seen = [false; PAINTS.len()];
    let mut changed = 0;
    for id in 0..512 {
        let data = json!({"items":[{"id":"first", "authorDetails":{"displayName":"Guest", "channelId":format!("UC{id}"), "isChatSponsor":true}, "snippet":{"type":"textMessageEvent","displayMessage":"First post"}}]});
        let Event::Message(mut l) = youtube(&data, 1, false).messages.remove(0) else {
            panic!()
        };
        let paint = style.name_paint(&l).unwrap();
        seen[PAINTS.iter().position(|&(p, _)| p == paint).unwrap()] = true;
        l.source = 2;
        l.name = "Renamed".into();
        l.text = "Second post".into();
        assert_eq!(saved.name_paint(&l), Some(paint));
        if paint == Paint::Wave {
            assert_ne!(fewer.name_paint(&l), Some(paint));
        } else {
            assert_eq!(fewer.name_paint(&l), Some(paint));
        }
        changed += usize::from(shuffled.name_paint(&l) != Some(paint));
    }
    assert!(seen.into_iter().all(|v| v));
    assert!(changed > 400);

    let Event::Message(original) = viewer("subscriber", "Hi") else {
        panic!()
    };
    let mut renamed = original.clone();
    renamed.name = "DifferentName".into();
    renamed.text = "Hi again".into();
    assert_eq!(style.name_paint(&original), saved.name_paint(&renamed));
    renamed.author.supporter = false;
    assert!(style.name_paint(&renamed).is_none());
    shuffled.effect = 4;
    assert!(shuffled.name_paint(&renamed).is_some());
    shuffled.paints = 0;
    assert!(shuffled.name_paint(&renamed).is_none());
    assert!(!shuffled.animated_name(&renamed));
}

#[test]
fn every_effect_animates_without_an_outline_or_changes_to_badge_and_message_pixels() {
    use chat::{ChatRenderer, ChatStyle, Motion, PAINTS};
    let Event::Message(line) = viewer("subscriber", "Hello world!") else {
        panic!()
    };
    let lines = [std::sync::Arc::new(line)];
    let mut renderer = ChatRenderer::default();
    let mut samples = Vec::new();
    for (i, &(paint, label)) in PAINTS.iter().enumerate() {
        let style = ChatStyle {
            paints: 1 << i,
            shadow: 0,
            ..Default::default()
        };
        assert_eq!(style.name_paint(&lines[0]), Some(paint));
        let mut frame = |phase: u64| {
            renderer.paint(
                &style,
                &lines,
                Motion::at(
                    &style,
                    &lines,
                    Duration::from_millis(phase * 25),
                    Duration::from_secs(1),
                ),
            )
        };
        let first = frame(0);
        let second = frame(37);
        assert_ne!(first.data(), second.data(), "{label}");
        let mut sample = Vec::new();
        let mut moving_accents = false;
        for (index, (a, b)) in first
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(second.data().as_chunks::<4>().0)
            .enumerate()
        {
            moving_accents |= a[3] != b[3];
            if !(50..200).contains(&(index % chat::WIDTH as usize)) {
                assert_eq!(a, b, "{label}");
            }
            for px in [a, b] {
                assert!(px[..3].iter().all(|&c| c <= px[3]), "{label}");
                assert!(px[3] < 5 || px[..3] != [0; 3], "{label}");
            }
            if a != b && a[3] == 255 {
                sample.push(*a);
            }
        }
        // The original 24 are fixed letter masks. The new eight also
        // move small accents outside the letters inside the same name area.
        assert_eq!(moving_accents, i >= 24, "{label}");
        assert!(!sample.is_empty());
        assert!(!samples.contains(&sample), "duplicate effect {label}");
        samples.push(sample);
    }
}

#[test]
fn glow_modes_add_soft_colour_behind_names_without_affecting_layout_or_regular_viewers() {
    use chat::{ChatRenderer, ChatStyle, Motion};
    let mut renderer = ChatRenderer::default();
    let Event::Message(l) = viewer("subscriber", "Hello world!") else {
        panic!()
    };
    let lines = [std::sync::Arc::new(l)];
    let base = ChatStyle {
        glow: 0,
        paints: 1,
        shadow: 0,
        ..Default::default()
    };
    let mut frame = |glow, phase: u64, lines: &[std::sync::Arc<Line>]| {
        let style = ChatStyle {
            glow,
            ..base.clone()
        };
        renderer.paint(
            &style,
            lines,
            Motion::at(
                &style,
                lines,
                Duration::from_millis(phase * 25),
                Duration::from_secs(1),
            ),
        )
    };
    let off = frame(0, 0, &lines);
    let alpha = |im: &tiny_skia::Pixmap| {
        im.data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u64::from(p[3]))
            .sum::<u64>()
    };
    let soft = frame(1, 0, &lines);
    let bright = frame(2, 0, &lines);
    assert!(alpha(&off) < alpha(&soft) && alpha(&soft) < alpha(&bright));
    assert!(alpha(&frame(3, 25, &lines)) > alpha(&frame(3, 75, &lines)));
    let sweep = frame(4, 0, &lines);
    let later = frame(4, 50, &lines);
    assert!(sweep
        .data()
        .iter()
        .skip(3)
        .step_by(4)
        .ne(later.data().iter().skip(3).step_by(4)));
    for im in [soft, bright, sweep] {
        assert_eq!(off.height(), im.height());
        for (index, (a, b)) in off
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(im.data().as_chunks::<4>().0)
            .enumerate()
        {
            if a[3] == 255 || !(50..200).contains(&(index % chat::WIDTH as usize)) {
                assert_eq!(a, b);
            }
            if a[3] == 0 && b[3] > 4 {
                assert!(b[2] > b[0] && b[2] > b[1]);
            }
        }
    }
    let Event::Message(regular) = viewer("moderator", "Hello world!") else {
        panic!()
    };
    let lines = [std::sync::Arc::new(regular)];
    assert_eq!(frame(0, 0, &lines).data(), frame(4, 50, &lines).data());
}

#[test]
fn full_gallery_expands_on_upgrade_and_custom_selections_survive() {
    use chat::{ChatStyle, ALL_PAINTS, PAINTS};
    assert_eq!(ALL_PAINTS.count_ones() as usize, PAINTS.len());
    let old_all = (1_u32 << 24) - 1;
    for (before, after) in [(0, 0), (3, 3), (old_all, ALL_PAINTS)] {
        let mut saved: ChatStyle = serde_json::from_value(json!({"paints":before})).unwrap();
        saved.clean();
        assert_eq!(saved.paints, after);
        assert_eq!(saved.glow, 1);
    }
    let custom = ChatStyle {
        paints: old_all,
        glow: 0,
        ..Default::default()
    };
    let mut reload: ChatStyle =
        serde_json::from_value(serde_json::to_value(&custom).unwrap()).unwrap();
    reload.clean();
    assert_eq!(custom, reload);
}

#[test]
fn names_follow_sixty_hz_without_speed_changes_or_backlog() {
    let Event::Message(l) = viewer("subscriber", "Hello") else {
        panic!()
    };
    let lines = [std::sync::Arc::new(l)];
    for speed in 1..=4 {
        let s = chat::ChatStyle {
            speed,
            ..Default::default()
        };
        let sample = |elapsed| chat::Motion::at(&s, &lines, elapsed, Duration::from_secs(1));
        for fps in [30, 60] {
            let mut last = None;
            for step in 0..fps {
                let elapsed = Duration::from_secs_f64(step as f64 / fps as f64);
                let motion = sample(elapsed);
                assert_ne!(last, Some(motion));
                assert_eq!(motion.phase, elapsed.as_micros() as u32 * speed as u32);
                last = Some(motion);
            }
        }
        let after_stall = Duration::from_micros(1_234_567);
        assert_eq!(
            sample(after_stall),
            sample(after_stall + Duration::from_secs(5))
        );
    }
}

fn entry_line(id: &str, text: &str) -> LineRef {
    let Event::Message(mut l) = viewer(id, "Message") else {
        panic!()
    };
    l.text = text.into();
    std::sync::Arc::new(l)
}

fn centre_of_ink(tile: &tiny_skia::Pixmap) -> f64 {
    // All chat tiles are anchored to the bottom, including newest-first ones.
    // The test uses an empty incoming line to isolate the moving old text.
    let mut total = 0.;
    let mut moment = 0.;
    for (y, row) in tile
        .data()
        .as_chunks::<{ chat::WIDTH as usize * 4 }>()
        .0
        .iter()
        .enumerate()
    {
        let weight = row
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[3] as u32)
            .sum::<u32>() as f64;
        total += weight;
        moment += weight * (y as f64 - tile.height() as f64);
    }
    assert!(total > 0.);
    moment / total
}

#[test]
fn full_line_slides_ease_at_both_ends_and_preserve_subpixel_positions() {
    let lines = [
        entry_line("b", ""),
        entry_line("a", "Stationary before the slide"),
    ];
    let style = chat::ChatStyle {
        names: false,
        shadow: 0,
        ..Default::default()
    };
    let mut renderer = chat::ChatRenderer::default();
    let mut render =
        |lines: &[LineRef], t| renderer.paint(&style, lines, chat::Motion::at(&style, lines, t, t));
    let old = render(&lines[1..], Duration::from_secs(1));
    let before = centre_of_ink(&old);
    let mut positions = Vec::new();
    for frame in 0..=20 {
        let tile = render(&lines, Duration::from_secs_f64(frame as f64 / 60.));
        positions.push(before - centre_of_ink(&tile));
    }
    let distance = positions[20];
    assert!((57. ..=59.).contains(&distance));
    assert!(positions[0].abs() < 0.001);
    let steps: Vec<_> = positions.windows(2).map(|p| p[1] - p[0]).collect();
    assert!(steps.iter().all(|v| *v > 0. && *v < 4.5));
    assert!(steps[0] < 0.5 && steps[19] < 0.5);
    assert!(steps[..10].windows(2).all(|s| s[0] < s[1]));
    assert!(steps[10..].windows(2).all(|s| s[0] > s[1]));
    for i in 0..=10 {
        assert!((positions[i] + positions[20 - i] - distance).abs() < 0.03);
    }
}

#[test]
fn incoming_messages_fade_from_transparent_and_stop_in_both_directions() {
    let lines = [entry_line("moderator", "Testing entry")];
    for reverse in [false, true] {
        let style = chat::ChatStyle {
            reverse,
            ..Default::default()
        };
        let mut renderer = chat::ChatRenderer::default();
        let mut frames = vec![];
        for frame in 0..=21 {
            let t = Duration::from_secs_f64(frame as f64 / 60.);
            let motion = chat::Motion::at(&style, &lines, t, t);
            assert_eq!(motion.active(&style, &lines), frame < 20);
            let image = renderer.paint(&style, &lines, motion);
            assert!(image
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|&v| v <= p[3])));
            frames.push(image);
        }
        assert!(frames[0].data().iter().all(|&v| v == 0));
        assert!(frames[10..=20].windows(2).all(|f| f[0] != f[1]));
        assert!(frames[20] == frames[21]);
        let max_alpha = |i: usize| {
            frames[i]
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|px| px[3])
                .max()
                .unwrap()
        };
        assert!((126..=129).contains(&max_alpha(10)));
        assert_eq!(max_alpha(20), 255);
    }
}

#[test]
fn a_second_arrival_preserves_the_in_flight_position_and_velocity() {
    let lines = [
        entry_line("c", ""),
        entry_line("b", ""),
        entry_line("a", "Track this line"),
    ];
    let mut renderer = chat::ChatRenderer::default();
    let style = chat::ChatStyle {
        names: false,
        shadow: 0,
        ..Default::default()
    };
    let frame = |renderer: &mut chat::ChatRenderer, lines: &[LineRef], us: u64, entered: u64| {
        let t = Duration::from_micros(us);
        let motion = chat::Motion::at(&style, lines, t, Duration::from_micros(entered));
        centre_of_ink(&renderer.paint(&style, lines, motion))
    };
    let start = frame(&mut renderer, &lines[2..], 500_000, 500_000);
    let _ = frame(&mut renderer, &lines[1..], 600_000, 0);
    let first = frame(&mut renderer, &lines[1..], 749_000, 149_000);
    let second = frame(&mut renderer, &lines[1..], 750_000, 150_000);
    let same = frame(&mut renderer, &lines, 750_000, 0);
    // An emote finishing its download must not reset either slide.
    renderer.invalidate();
    let next = frame(&mut renderer, &lines, 751_000, 1_000);
    assert!((second - same).abs() < 0.01);
    assert!(first - second > 0.2 && same - next > 0.2);
    assert!(((first - second) - (same - next)).abs() < 0.02);
    let end = frame(&mut renderer, &lines, 1_100_000, 350_000);
    assert!((start - end - 115.).abs() <= 1.);
}

#[test]
fn full_stack_scrolls_out_but_moderated_messages_are_removed_immediately() {
    let now = Instant::now();
    for reverse in [false, true] {
        let mut board = Board::default();
        let mut s = Settings::default();
        s.overlay.chat = true;
        s.chat_style.names = false;
        s.chat_style.messages = 1;
        s.chat_style.reverse = reverse;
        let mut renderer = chat::ChatRenderer::default();
        let mut draw = |board: &mut Board, ms| {
            let display = board
                .configured_display(&s, false, now + Duration::from_millis(ms))
                .unwrap();
            assert_eq!(display.messages.len(), 1);
            std::sync::Arc::unwrap_or_clone(
                Tiles::render(&display, None, &mut renderer).chat.unwrap(),
            )
            .bitmap
        };
        board.apply(viewer("a", "Leaving the stack"));
        let _ = draw(&mut board, 0);
        let old = draw(&mut board, 500);
        board.apply(Event::Message((*entry_line("b", "")).clone()));
        let first = draw(&mut board, 600);
        assert!(first == old);
        let halfway = draw(&mut board, 745);
        let delta = centre_of_ink(&halfway) - centre_of_ink(&old);
        assert!(if reverse { delta > 10. } else { delta < -10. });
        board.apply(Event::Remove(0, "a".into()));
        let gone = draw(&mut board, 746);
        assert!(gone.data().iter().all(|&v| v == 0));
    }
}

#[test]
fn a_wrapped_arrival_moves_the_background_and_text_together_and_can_be_disabled() {
    let lines = [
        entry_line("b", &"Here is a wrapped line ".repeat(4)),
        entry_line("a", "Before"),
    ];
    let mut style = chat::ChatStyle {
        opacity: 60,
        ..Default::default()
    };
    let mut renderer = chat::ChatRenderer::default();
    let mut render = |style: &chat::ChatStyle, lines: &[LineRef], age| {
        let t = Duration::from_millis(age);
        renderer.paint(
            style,
            lines,
            chat::Motion::at(style, lines, Duration::from_secs(2) + t, t),
        )
    };
    let before = render(&style, &lines[1..], 500);
    let at_start = render(&style, &lines, 0);
    let middle = render(&style, &lines, 167);
    let end = render(&style, &lines, 334);
    let background = |tile: &tiny_skia::Pixmap| {
        tile.data()
            .as_chunks::<{ chat::WIDTH as usize * 4 }>()
            .0
            .iter()
            .map(|row| row[3] as f32 / 153.)
            .sum::<f32>()
    };
    assert!(end.height() > before.height() + 100);
    assert_eq!(background(&at_start), background(&before));
    assert!((background(&middle) - (background(&before) + background(&end)) / 2.).abs() < 1.);
    style.animate = false;
    assert!(render(&style, &lines, 0) == end);
}

#[test]
fn cached_messages_match_fresh_render_after_new_lines_and_removals() {
    let mut renderer = chat::ChatRenderer::default();
    let mut lines = vec![];
    for i in 0..6 {
        let Event::Message(mut l) = viewer("subscriber", &"Test the wrap ".repeat(i + 1)) else {
            panic!()
        };
        l.name = format!("Viewer{i}");
        lines.push(std::sync::Arc::new(l));
    }
    for (reverse, scale) in [(true, 100), (false, 150), (false, 10)] {
        let style = chat::ChatStyle {
            reverse,
            scale,
            shadow: 0,
            ..Default::default()
        };
        for subset in [
            &lines[1..3],
            &lines[0..4],
            &lines[2..6],
            &lines[1..],
            &lines[4..5],
        ] {
            let motion = chat::Motion::at(
                &style,
                subset,
                Duration::from_millis(327),
                Duration::from_secs(1),
            );
            let warm = renderer.paint(&style, subset, motion);
            let fresh = chat::ChatRenderer::default().paint(&style, subset, motion);
            assert!(warm.data() == fresh.data());
            assert!(warm.height() <= chat::HEIGHT);
            assert!(warm
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[..3].iter().all(|&c| c <= px[3])));
        }
    }
}

#[test]
fn designer_animation_is_confined_to_its_dirty_rectangle_and_sleeps_for_static_names() {
    use capture_studio::{
        draw::Canvas,
        editor::{Editor, Page},
        studio::Studio,
    };
    let mut ui = Editor::new(Studio::default());
    ui.open(Page::Audience(Tab::ChatDesign));
    let mut canvas = Canvas::new(1211, 769, 1.25);
    for section in [2, 3] {
        ui.audience.chat_section = section;
        ui.render(&mut canvas);
        let mut preview = ui.audience.chat_preview.borrow_mut();
        assert!(preview.animated());
        // Simulate a desktop backing store after the full paint.
        canvas.pixels.data_mut().fill(0);
        let [l, t, r, b] = preview
            .refresh(&mut canvas, &ui.doc.audience.chat_style)
            .unwrap();
        assert!(r - l < canvas.pixels.width() && b - t < canvas.pixels.height());
        let w = canvas.pixels.width();
        for (i, p) in canvas.pixels.data().as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            if (l..r).contains(&x) && (t..b).contains(&y) {
                assert_ne!(p[3], 0);
            } else {
                assert_eq!(*p, [0; 4]);
            }
        }
    }
    ui.audience.chat_section = 2;
    ui.doc.audience.chat_style.effect = 0;
    ui.render(&mut canvas);
    assert!(!ui.audience.chat_preview.borrow().animated());
}

#[test]
fn glass_and_motion_choices_survive_reload_and_replay_stays_local() {
    use capture_studio::{
        draw::Canvas,
        editor::{Action::Audience, Editor, Effect, Page},
        studio::Studio,
    };
    use chat::{Control::*, Direction::*, MessageEffect::*};
    let mut ui = Editor::new(Studio::default());
    let mut c = Canvas::new(920, 560, 1.);
    ui.open(Page::Audience(Tab::ChatDesign));
    ui.doc.audience.chat_style.effect = 0;
    use capture_studio::editor::{
        Action::{Choose, ShowChoices},
        Dropdown::GlassOpacity,
    };
    let mut click = |ui: &mut Editor, a| {
        ui.render(&mut c);
        let b = ui.area(a).unwrap_or_else(|| panic!("{a:?}"));
        assert_eq!(ui.hit(b.cx(), b.cy()), Some(a));
        ui.action(a, "")
    };
    for (action, effect) in [
        (Audience(Command::ChatSection(1)), Effect::Redraw),
        (Audience(Command::ChatAdjust(Glass)), Effect::Persist),
        (ShowChoices(GlassOpacity), Effect::Redraw),
        (Choose(GlassOpacity, 90), Effect::Persist),
        (Audience(Command::ChatSection(5)), Effect::Redraw),
    ] {
        assert_eq!(click(&mut ui, action), effect);
    }
    for field in [Entrance(Slide), From(Right), To(Top), Exit(Fade)] {
        assert_eq!(
            click(&mut ui, Audience(Command::ChatAdjust(field))),
            Effect::Persist
        );
    }
    ui.render(&mut c);
    assert!(ui.area(Audience(Command::ChatAdjust(To(Top)))).is_none());
    let saved = serde_json::to_string(&ui.doc).unwrap();
    let s = Studio::read(&saved, || panic!()).audience.chat_style;
    assert!(s.glass);
    assert_eq!(s.glass_opacity, 90);
    assert_eq!(
        (s.entrance, s.from, s.exit, s.to),
        (Slide, Right, Fade, Top)
    );
    assert!(!ui.audience.chat_preview.borrow().animated());
    assert_eq!(ui.action(Audience(Command::ChatReplay), ""), Effect::Redraw);
    ui.render(&mut c);
    assert!(ui.audience.chat_preview.borrow().animated());
    assert_eq!(serde_json::to_string(&ui.doc).unwrap(), saved);
    assert!(ui.audience.board.lock().unwrap().chat.is_empty());

    let old: chat::ChatStyle = serde_json::from_value(json!({"animate":false})).unwrap();
    assert!(!old.glass && !old.animate);
    assert_eq!(
        (old.entrance, old.exit, old.from, old.to),
        (SlideFade, SlideFade, Auto, Auto)
    );
}

#[test]
fn glass_wraps_the_message_without_tinting_the_canvas_or_painting_over_type() {
    let mut s = chat::ChatStyle {
        glass: true,
        opacity: 100,
        ..Default::default()
    };
    let lines = [entry_line("subscriber", "One more run!")];
    let mut renderer = chat::ChatRenderer::default();
    let mut render = |style: &chat::ChatStyle, lines: &[LineRef]| {
        renderer.paint(style, lines, chat::Motion::default())
    };
    let glass = render(&s, &lines);
    let alpha = |p: &tiny_skia::Pixmap, x: u32| {
        p.data()[((p.height() / 2 * chat::WIDTH + x) * 4 + 3) as usize]
    };
    assert!(alpha(&glass, 20) > 160);
    assert_eq!(alpha(&glass, chat::WIDTH - 20), 0);
    assert_eq!(glass.data()[3], 0);
    s.glass_opacity = 50;
    let dim = render(&s, &lines);
    assert!((alpha(&glass, 20) as i32 - 2 * alpha(&dim, 20) as i32).abs() <= 2);
    assert!(dim.data().as_chunks::<4>().0.contains(&[255; 4]));
    assert!(dim
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[..3].iter().all(|v| *v <= p[3])));
    s.centre = true;
    let centred = render(&s, &lines);
    assert_eq!(alpha(&centred, 20), 0);
    assert!(alpha(&centred, chat::WIDTH / 2) > 80);
    let wrapped = render(&s, &[entry_line("b", &"long text ".repeat(100))]);
    assert!(wrapped.height() > glass.height() && wrapped.height() <= chat::HEIGHT);
    s.glass = false;
    assert_eq!(alpha(&render(&s, &lines), 20), 255);
}

fn peak_alpha(image: &tiny_skia::Pixmap) -> u8 {
    image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3])
        .max()
        .unwrap()
}

#[test]
fn slides_respect_all_four_sides_and_fade_and_pop_ease_without_a_slide() {
    use chat::{Direction::*, MessageEffect::*};
    let lines = [entry_line("a", "Chat")];
    let mut renderer = chat::ChatRenderer::default();
    let mut frame = |entrance, from, step| {
        let s = chat::ChatStyle {
            glass: true,
            centre: true,
            entrance,
            from,
            ..Default::default()
        };
        let t = chat::ENTRY_DURATION * step / 20;
        renderer.paint(&s, &lines, chat::Motion::at(&s, &lines, t, t))
    };
    let bounds = |img: &tiny_skia::Pixmap| {
        let (mut l, mut r) = (chat::WIDTH, 0);
        for (i, p) in img.data().as_chunks::<4>().0.iter().enumerate() {
            if p[3] > 4 {
                let x = i as u32 % chat::WIDTH;
                l = l.min(x);
                r = r.max(x);
            }
        }
        (l, r)
    };
    let still = frame(Off, Auto, 0);
    let (l, r) = bounds(&still);
    for side in [Left, Right, Top, Bottom] {
        assert_eq!(peak_alpha(&frame(Slide, side, 0)), 0);
        let mid = frame(Slide, side, 10);
        assert!(peak_alpha(&mid) > 230);
        match side {
            Left => assert!(bounds(&mid).1 < l),
            Right => assert!(bounds(&mid).0 > r),
            Top => assert!(centre_of_ink(&mid) < centre_of_ink(&still) - 10.),
            Bottom => assert!(centre_of_ink(&mid) > centre_of_ink(&still) + 10.),
            Auto => unreachable!(),
        }
        assert!(frame(Slide, side, 20) == still);
    }
    for effect in [Fade, Pop] {
        let a = [0, 5, 10, 15, 20].map(|i| peak_alpha(&frame(effect, Right, i)));
        assert_eq!(a, [0, 40, 128, 215, 255]);
        let (left, right) = bounds(&frame(effect, Right, 10));
        assert_eq!(right - left < r - l - 8, effect == Pop);
        assert!((left + right).abs_diff(l + r) <= 2);
    }
}

#[test]
fn timed_chat_eases_out_at_the_deadline_and_sleeps_during_the_hold() {
    let mut s = Settings::default();
    s.overlay.chat = true;
    s.chat_style.glass = true;
    s.chat_style.lifetime = 1;
    s.chat_style.exit = chat::MessageEffect::Fade;
    let mut board = Board::default();
    board.apply(viewer("a", "Good night!"));
    let start = Instant::now();
    board.configured_display(&s, false, start).unwrap();
    let mut frame = |now| {
        let d = board.configured_display(&s, false, now)?;
        let wait = d.next_frame(now, Duration::from_secs(10));
        Some((peak_alpha(&Tiles::new(&d, None).chat.unwrap().bitmap), wait))
    };
    let hold = start + Duration::from_secs(1);
    let (alpha, wait) = frame(hold).unwrap();
    assert_eq!(alpha, 255);
    assert!((Duration::from_secs(3)..Duration::from_secs(4)).contains(&wait));
    let end = hold + wait + chat::ENTRY_DURATION;
    for (step, alpha) in [(1, 215), (2, 128), (3, 40)] {
        let (actual, wait) = frame(hold + wait + chat::ENTRY_DURATION * step / 4).unwrap();
        assert!(actual.abs_diff(alpha) <= 1);
        assert!(wait.is_zero());
    }
    assert!(frame(end).is_none());
    assert_eq!(board.chat.len(), 1);
    s.chat_style.animate = false;
    let d = board
        .configured_display(&s, false, end - Duration::from_millis(50))
        .unwrap();
    assert!(!d.motion.active(&s.chat_style, &d.messages));
    assert_eq!(peak_alpha(&Tiles::new(&d, None).chat.unwrap().bitmap), 255);
}

#[test]
fn an_arrival_does_not_restart_the_fade_of_a_timed_outgoing_row() {
    let mut s = Settings::default();
    s.overlay.chat = true;
    s.chat_style.messages = 1;
    s.chat_style.names = false;
    s.chat_style.lifetime = 1;
    s.chat_style.exit = chat::MessageEffect::Fade;
    let mut board = Board::default();
    board.apply(viewer("a", "Leaving"));
    let start = Instant::now();
    board.configured_display(&s, false, start).unwrap();
    let hold = start + Duration::from_secs(1);
    let d = board.configured_display(&s, false, hold).unwrap();
    let midway = hold + d.next_frame(hold, Duration::from_secs(10)) + chat::ENTRY_DURATION / 2;
    let mut renderer = chat::ChatRenderer::default();
    let mut draw = |board: &mut Board, now| {
        let d = board.configured_display(&s, false, now).unwrap();
        std::sync::Arc::unwrap_or_clone(Tiles::render(&d, None, &mut renderer).chat.unwrap()).bitmap
    };
    let before = draw(&mut board, midway);
    assert!(peak_alpha(&before).abs_diff(128) <= 1);
    board.apply(Event::Message((*entry_line("b", "")).clone()));
    assert!(draw(&mut board, midway) == before);
    assert!(peak_alpha(&draw(&mut board, midway + chat::ENTRY_DURATION / 4)).abs_diff(40) <= 1);
    board.apply(Event::Remove(0, "a".into()));
    assert_eq!(
        peak_alpha(&draw(&mut board, midway + Duration::from_millis(90))),
        0
    );
}
