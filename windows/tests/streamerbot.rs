use capture_studio::{
    audience::{
        network::{Connection, Shared, StreamerBot},
        Board, Command, Options, Settings, Tab,
    },
    draw::Canvas,
    editor::{Action, Editor, Effect, Field, Page},
    live::{Live, Mode},
    studio::{Feed, Studio},
    transition::{Snapshot, Switch, Transition},
};
use serde_json::{json, Value};
use std::{
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

#[test]
fn local_settings_keep_direct_accounts_and_hide_secrets_and_live_controls() {
    for (port, path) in [
        ("0", "/"),
        ("65536", "/"),
        ("8080", "//example.com"),
        ("8080", "/?password=x"),
        ("8080", "ws://example.com/"),
        ("8080", "/a\r\nb"),
    ] {
        assert!(StreamerBot::parse(port, path).is_err());
    }
    let mut ui = Editor::new(Studio::default());
    let mut canvas = Canvas::new(920, 560, 1.);
    let accounts = Page::Audience(Tab::Accounts);
    let save = Action::Audience(Command::SaveStreamerBot);
    let direct = Action::Open(Page::Audience(Tab::Direct));
    ui.open(accounts);
    ui.render(&mut canvas);
    assert_eq!(ui.edit_value(Field::Name), "8080");
    assert_eq!(ui.edit_value(Field::Server), "/");
    assert!(ui.area(save).is_some());
    assert!(ui.area(direct).is_some());
    assert!(ui.area(Action::Audience(Command::Pair)).is_none());
    assert!(!ui.doc.audience.configured());
    ui.doc.audience.streamerbot = Some(StreamerBot::parse("9999", "/studio").unwrap());
    assert!(ui.doc.audience.configured());
    assert!(ui.doc.audience.includes_twitch());
    ui.doc.audience.videos.push("abcdefghijk".into());
    let saved = serde_json::to_string(&ui.doc).unwrap();
    assert!(!saved.contains("password"));
    ui.doc = Studio::read(&saved, || panic!());
    ui.render(&mut canvas);
    assert_eq!(ui.edit_value(Field::Server), "/studio");
    assert_eq!(ui.edit_value(Field::Name), "9999");
    assert_eq!(ui.edit_value(Field::Key), "");
    assert!(ui.area(direct).is_none());
    assert!(ui
        .area(Action::Audience(Command::ForgetStreamerBot))
        .is_some());
    ui.doc.audience.streamerbot = None;
    ui.action(direct, "");
    ui.render(&mut canvas);
    assert_eq!(ui.edit_value(Field::Server), "abcdefghijk");
    assert!(ui
        .area(Action::Open(Page::Audience(Tab::Subscribers)))
        .is_some());
    ui.open(Page::Audience(Tab::Chat));
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    assert_eq!(ui.action(save, ""), Effect::None);
    assert_eq!(ui.action(direct, ""), Effect::None);
    let old: Settings = serde_json::from_value(json!({"twitch":true})).unwrap();
    assert!(old.configured() && old.streamerbot.is_none());
}

type Socket = WebSocket<TcpStream>;

fn send(ws: &mut Socket, packet: Value) {
    ws.send(Message::Text(packet.to_string().into())).unwrap();
}

fn receive(ws: &mut Socket) -> Value {
    serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap()
}

fn setup(password: Option<&str>, auth: bool) -> (Connection, TcpListener, Socket) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = StreamerBot {
        port: server.local_addr().unwrap().port(),
        endpoint: "/studio".into(),
    };
    let connection =
        Connection::streamerbot(Default::default(), config, password.map(str::to_owned));
    let socket = accept(&server, auth);
    (connection, server, socket)
}

fn accept(server: &TcpListener, auth: bool) -> Socket {
    server.set_nonblocking(true).unwrap();
    let start = Instant::now();
    let tcp = loop {
        match server.accept() {
            Ok((tcp, _)) => break tcp,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "no WebSocket client"
                );
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("{e}"),
        }
    };
    tcp.set_nonblocking(false).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut socket = tungstenite::accept(tcp).unwrap();
    let mut hello = json!({"request":"Hello","info":{"name":"Streamer.bot"}});
    if auth {
        hello["authentication"] = json!({"salt":"c2FsdA==","challenge":"Y2hhbGxlbmdl"});
    }
    send(&mut socket, hello);
    socket
}

fn subscribed(ws: &mut Socket) {
    let request = receive(ws);
    assert_eq!(request["request"], "Subscribe");
    for (platform, event) in [("Twitch", "ChatMessage"), ("YouTube", "Message")] {
        assert!(request["events"][platform]
            .as_array()
            .unwrap()
            .contains(&json!(event)));
    }
    assert!(!request.to_string().contains("Whisper"));
    send(
        ws,
        json!({"id":request["id"], "status":"ok","events":request["events"]}),
    );
    let accounts = receive(ws);
    assert_eq!(accounts["request"], "GetBroadcaster");
    send(
        ws,
        json!({"id":accounts["id"], "status":"ok","connected":["twitch"]}),
    );
}

fn wait(connection: &Connection, done: impl Fn(&Board) -> bool) {
    wait_for_board(&connection.board, done)
}

fn wait_for_board(board: &Shared, done: impl Fn(&Board) -> bool) {
    let start = Instant::now();
    while !done(&board.lock().unwrap()) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timed out waiting for audience event"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn emit(ws: &mut Socket, source: &str, tag: &str, data: Value) {
    send(
        ws,
        json!({"timeStamp":"2026-02-01T10:00:00Z", "event":{"source":source, "type":tag}, "data":data}),
    );
}

#[test]
fn streamerbot_updates_both_canvases_before_during_and_after_a_test() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut ui = Editor::new(Studio::default());
    ui.doc.audience.streamerbot = Some(StreamerBot {
        port: server.local_addr().unwrap().port(),
        ..Default::default()
    });
    ui.doc.audience.chat_style.animate = false;
    ui.doc.vertical = true;
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    let draw = |ui: &Editor, side: usize| {
        let (w, h) = [(640, 360), (360, 640)][side];
        let mut canvas = Canvas::new(w, h, 1.);
        let stage = canvas.bounds();
        ui.draw_layer(&mut canvas, stage, 0, side);
        canvas.pixels
    };
    let saved = serde_json::to_string(&ui.doc).unwrap();
    // Opening the scene starts a single connection without pressing Test.
    assert!(
        ui.sync_chat_preview(|board, settings| Connection::streamerbot(
            board,
            settings.streamerbot.clone().unwrap(),
            None
        ))
    );
    let mut ws = accept(&server, false);
    subscribed(&mut ws);
    let empty = [draw(&ui, 0), draw(&ui, 1)];
    for (i, text) in ["before", "during", "after"].into_iter().enumerate() {
        ui.audience.testing = i == 1;
        ui.open(if i == 1 {
            Page::Audience(Tab::Chat)
        } else {
            Page::Studio
        });
        assert!(!ui.sync_chat_preview(|_, _| panic!("duplicate listener")));
        emit(
            &mut ws,
            "Twitch",
            "ChatMessage",
            json!({
                "internal":true, "user":{"name":"Host"}, "text":text
            }),
        );
        wait_for_board(&ui.audience.board, |b| b.chat.len() == i + 1);
        let frame = ui.audience.chat_frame();
        assert!(ui.chat_preview_tick(Instant::now()));
        assert_ne!(frame, ui.audience.chat_frame());
        assert!(!ui.chat_preview_tick(Instant::now()));
        for (side, blank) in empty.iter().enumerate() {
            assert_ne!(draw(&ui, side).data(), blank.data());
        }
    }

    // Transforming pre-stream chat changes only the active canvas, and undo
    // restores the original pixels without losing the live conversation.
    let original = [draw(&ui, 0), draw(&ui, 1)];
    ui.select_source(capture_studio::transform::SourceId::Layer(0));
    for command in [
        capture_studio::editor::TransformCommand::Clockwise,
        capture_studio::editor::TransformCommand::Stretch,
    ] {
        ui.action(Action::Transform(command), "");
        let transformed = draw(&ui, 0);
        assert!(transformed.data() != original[0].data());
        assert!(transformed.data() != empty[0].data());
        assert!(draw(&ui, 1).data() == original[1].data());
        assert!(ui.overlay_at(640, 360).unwrap().is_none());
        ui.action(Action::Undo, "");
        assert!(draw(&ui, 0).data() == original[0].data());
    }

    // Samples temporarily replace the preview without consuming real messages.
    let real = draw(&ui, 0);
    ui.action(Action::Simulate, "");
    assert_ne!(draw(&ui, 0).data(), real.data());
    assert!(!ui.chat_preview_tick(Instant::now()));
    ui.action(Action::StopSimulation, "");
    assert_eq!(draw(&ui, 0).data(), real.data());
    assert_eq!(serde_json::to_string(&ui.doc).unwrap(), saved);
    for mode in [Mode::Record, Mode::Buffer] {
        ui.live = Some(Live::new(mode, &ui.doc));
        assert!(!ui.sync_chat_preview(|_, _| panic!("duplicate listener")));
        assert_eq!(draw(&ui, 0).data(), real.data());
        assert!(ui.overlay_at(640, 360).unwrap().is_none());
    }
    let mut transition = Switch {
        mode: Transition::Fade,
        scenes: [Snapshot::new(&ui), Snapshot::new(&ui)],
    };
    assert!(transition.scenes[0].planes[0].art.is_some());
    transition.prepare_capture();
    assert!(transition.scenes.iter().all(|s| s.planes[0].art.is_none()));
    ui.live = None;
    ui.doc.audience.chat_style.blocked = "Host".into();
    assert!(ui.chat_preview_tick(Instant::now()));
    assert_eq!(draw(&ui, 0).data(), empty[0].data());
    ui.doc.audience.chat_style.blocked.clear();
    assert!(ui.chat_preview_tick(Instant::now()));
    assert_eq!(draw(&ui, 0).data(), real.data());
    emit(&mut ws, "Twitch", "ChatCleared", json!({}));
    wait_for_board(&ui.audience.board, |b| b.chat.is_empty());
    assert!(ui.chat_preview_tick(Instant::now()));
    assert_eq!(draw(&ui, 0).data(), empty[0].data());

    ui.doc.audience.chat_style.animate = true;
    ui.doc.audience.chat_style.lifetime = 1;
    emit(
        &mut ws,
        "YouTube",
        "Message",
        json!({"user":{"name":"Sky"},"text":"hello"}),
    );
    wait_for_board(&ui.audience.board, |b| b.chat.len() == 1);
    let now = Instant::now();
    assert!(ui.chat_preview_tick(now));
    assert!(ui.chat_preview_tick(now + Duration::from_millis(100)));
    let moving = draw(&ui, 1);
    assert_ne!(moving.data(), empty[1].data());
    assert!(ui.chat_preview_tick(now + Duration::from_millis(400)));
    assert_ne!(draw(&ui, 1).data(), moving.data());
    assert!(ui.chat_preview_tick(now + Duration::from_secs(6)));
    assert_eq!(draw(&ui, 1).data(), empty[1].data());
    assert_eq!(ui.audience.board.lock().unwrap().chat.len(), 1);
}

#[test]
fn auto_chat_requires_a_visible_source_and_yields_to_the_stream_board() {
    let mut ui = Editor::new(Studio::default());
    let unexpected = |_: Shared, _: &Settings| panic!("unexpected connection");
    ui.doc.audience.streamerbot = Some(StreamerBot::default());
    assert!(!ui.sync_chat_preview(unexpected));
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.doc.preview = false;
    assert!(!ui.sync_chat_preview(unexpected));
    ui.doc.preview = true;
    ui.doc.scene_mut().layers[0].visible = false;
    assert!(!ui.sync_chat_preview(unexpected));
    ui.doc.scene_mut().layers[0].visible = true;
    ui.doc.audience.streamerbot = None;
    ui.doc.audience.twitch = true;
    assert!(!ui.sync_chat_preview(unexpected));
    ui.doc.audience.streamerbot = Some(StreamerBot::default());
    ui.audience.testing = true;
    assert!(ui.sync_chat_preview(|_, _| Connection::default()));
    ui.audience.testing = false;
    assert!(!ui.sync_chat_preview(unexpected));
    assert!(ui.audience.chat_frame().is_some());
    ui.doc.scene_mut().layers[0].visible = false;
    assert!(ui.sync_chat_preview(unexpected));
    assert!(!ui.audience.listening() && ui.audience.chat_frame().is_none());
    ui.doc.scene_mut().layers[0].visible = true;
    assert!(ui.sync_chat_preview(|_, _| Connection::default()));
    let stream = Shared::default();
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    ui.audience.board = stream.clone();
    assert!(ui.sync_chat_preview(unexpected));
    assert!(!ui.audience.listening() && ui.audience.chat_frame().is_none());
    assert!(std::sync::Arc::ptr_eq(&ui.audience.board, &stream));
    ui.live = None;
    assert!(ui.sync_chat_preview(|_, _| Connection::default()));
    assert!(!std::sync::Arc::ptr_eq(&ui.audience.board, &stream));
    ui.doc.audience.streamerbot = None;
    ui.audience.reset_listener();
    assert!(!ui.sync_chat_preview(unexpected));
    assert!(!ui.audience.listening() && ui.audience.chat_frame().is_none());
}

#[test]
fn broadcaster_messages_reach_the_open_test_panel_in_both_chat_formats() {
    let (connection, _, mut ws) = setup(None, false);
    let mut ui = Editor::new(Studio::default());
    ui.doc.audience.streamerbot = Some(StreamerBot::default());
    ui.audience.board = connection.board.clone();
    ui.open(Page::Audience(Tab::Chat));
    ui.audience.testing = true;
    subscribed(&mut ws);
    wait(&connection, |b| {
        b.channels[1].status == "Sign in via Streamer.bot"
    });
    assert!(ui.audience.view(false));
    assert_eq!(ui.audience.snapshot.channels[0].status, "Waiting for chat");
    assert!(ui.audience.snapshot.lines.is_empty());

    // Both sent from the internal chat as the broadcaster, without server IDs.
    send(
        &mut ws,
        json!({"event":{"source":"Twitch","type":"ChatMessage"},
        "data":{"internal":true,"text":"test","user":{"id":12,"name":"Host",
        "login":"host","color":"#12AB34","badges":[{"name":"broadcaster"}]}}}),
    );
    send(
        &mut ws,
        json!({"event":{"source":"Twitch","type":"ChatMessage"},
        "data":{"message":{"internal":true,"isMe":true,"msgId":"","displayName":"Host",
        "userId":"12","message":"testttt"}}}),
    );
    emit(&mut ws, "Twitch", "ViewerCountUpdate", json!({"viewers":5}));
    wait(&connection, |b| b.channels[0].count == Some(5));
    assert!(ui.audience.view(false));
    let mut canvas = Canvas::new(920, 560, 1.);
    ui.render(&mut canvas);
    assert!(ui.area(Action::Audience(Command::Test)).is_some());
    let snapshot = &ui.audience.snapshot;
    assert_eq!(snapshot.channels[0].status, "Receiving chat");
    assert_eq!(snapshot.lines.len(), 2);
    assert_eq!(snapshot.lines[0].text, "testttt");
    assert_eq!(snapshot.lines[1].text, "test");
    assert_eq!(snapshot.lines[1].author.colour, Some(0x12ab34));
    assert!(snapshot.lines[1].author.owner);
    assert!(snapshot.lines.iter().all(|l| l.name == "Host"));
    emit(&mut ws, "Twitch", "UserBanned", json!({"targetUserId":12}));
    wait(&connection, |b| b.chat.is_empty());
}

#[test]
fn early_chat_survives_subscribe_and_missing_or_unreadable_chat_is_visible() {
    let (connection, _, mut ws) = setup(None, false);
    let sub = receive(&mut ws);
    assert_eq!(sub["request"], "Subscribe");
    let data = json!({"messageId":42,"user":{"login":"viewer"},"message":{"text":"first"}});
    emit(&mut ws, "twitch", "chatMessage", data.clone());
    send(
        &mut ws,
        json!({"id":sub["id"],"status":"ok",
        "events":{"twitch":["ChatMessage"],"youTube":["SuperChat"]}}),
    );
    let accounts = receive(&mut ws);
    send(
        &mut ws,
        json!({"id":accounts["id"],"status":"ok","connected":["twitch","youtube"]}),
    );
    wait(&connection, |b| {
        b.channels[1].status == "Chat subscription missing"
    });
    {
        let b = connection.board.lock().unwrap();
        assert_eq!(b.channels[0].status, "Receiving chat");
        assert_eq!(b.chat[0].text, "first");
        assert_eq!(b.chat[0].name, "viewer");
    }
    emit(&mut ws, "Twitch", "ChatMessage", data);
    emit(&mut ws, "Twitch", "Whisper", json!({"text":"private"}));
    emit(
        &mut ws,
        "Twitch",
        "ChatMessage",
        json!({"unknown":"do not display"}),
    );
    wait(&connection, |b| {
        b.channels[0].status == "Unreadable chat message"
    });
    assert_eq!(connection.board.lock().unwrap().chat.len(), 1);
    emit(
        &mut ws,
        "Twitch",
        "ChatMessageDeleted",
        json!({"messageId":42}),
    );
    emit(
        &mut ws,
        "Twitch",
        "ChatMessage",
        json!({"parts":[{"text":"hey "},{"text":"Kappa"}]}),
    );
    emit(
        &mut ws,
        "youTube",
        "Message",
        json!({"text":"new","user":{"name":"Sky"}}),
    );
    wait(&connection, |b| b.channels[1].status == "Receiving chat");
    let b = connection.board.lock().unwrap();
    assert_eq!(b.chat.len(), 2);
    assert_eq!(b.chat[0].text, "hey Kappa");
    assert_eq!(b.chat[1].text, "new");
    assert_eq!(b.channels[0].status, "Receiving chat");
}

#[test]
fn authenticated_events_reach_overlays_once_and_respect_moderation() {
    let (connection, _, mut ws) = setup(Some("example password"), true);
    let proof = receive(&mut ws);
    assert_eq!(proof["request"], "Authenticate");
    assert_eq!(
        proof["authentication"],
        "PSFoK6CHyHKOtf5maDvakuDBI0n8IJzChzKZ7FFstfg="
    );
    assert!(!proof.to_string().contains("example password"));
    send(&mut ws, json!({"id":proof["id"],"status":"ok"}));
    subscribed(&mut ws);
    wait(&connection, |b| {
        b.channels[1].status == "Sign in via Streamer.bot"
    });
    let chat = json!({"message":{"msgId":"abc","displayName":"Sky","userId":"9","message":"hi\n Kappa",
        "subscriber":true,"color":"#12AB34","badges":[{"name":"moderator"}],
        "emotes":[{"name":"Kappa","imageUrl":"https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0"}]}});
    for _ in 0..2 {
        emit(&mut ws, "Twitch", "ChatMessage", chat.clone());
        emit(&mut ws, "Twitch", "Follow", json!({"user_name":"Sam"}));
        emit(
            &mut ws,
            "YouTube",
            "Message",
            json!({"eventId":"abc","user":{"id":"a","name":"Nova","isSponsor":true},"message":"hello"}),
        );
    }
    emit(&mut ws, "Twitch", "Whisper", chat);
    emit(
        &mut ws,
        "YouTube",
        "SuperChat",
        json!({"eventId":"tip","user":{"id":"b","name":"Alex"},"amount":"$2","message":"Hi"}),
    );
    wait(&connection, |b| b.chat.len() == 3 && b.alerts.len() == 2);
    {
        let mut b = connection.board.lock().unwrap();
        assert_eq!(b.chat[0].text, "hi Kappa");
        assert_eq!(b.chat[0].author.colour, Some(0x12ab34));
        assert!(b.chat[0].author.supporter && b.chat[0].author.moderator);
        assert_eq!(b.chat[0].emotes[0].1, "25");
        assert!(b.chat[1].author.supporter);
        assert_eq!(b.alerts[1].kind, 9);
        let opts = Options {
            chat: true,
            alerts: true,
            ..Default::default()
        };
        let display = b.display(opts, false, Instant::now()).unwrap();
        assert_eq!(display.alert.unwrap().name, "Sam");
        assert_eq!(display.messages[0].text, "Hi");
    }
    emit(
        &mut ws,
        "Twitch",
        "ChatMessageDeleted",
        json!({"targetMessageId":"abc"}),
    );
    emit(&mut ws, "YouTube", "UserBanned", json!({"user":{"id":"b"}}));
    wait(&connection, |b| b.chat.len() == 1 && b.alerts.len() == 1);
    assert_eq!(connection.board.lock().unwrap().chat[0].name, "Nova");
    let board = connection.board.clone();
    drop(connection);
    assert_eq!(board.lock().unwrap().channels[0].status, "Ended");
}

#[test]
fn unauthenticated_counts_are_concurrent_and_clear_on_disconnect() {
    let (connection, server, mut ws) = setup(None, false);
    subscribed(&mut ws);
    emit(
        &mut ws,
        "Twitch",
        "ViewerCountUpdate",
        json!({"viewers":12}),
    );
    for (id, count) in [("a", 9), ("b", 7), ("a", 10)] {
        emit(
            &mut ws,
            "YouTube",
            "StatisticsUpdated",
            json!({"broadcastId":id,"concurrentViewers":count,"viewCount":1234}),
        );
    }
    wait(&connection, |b| b.page(false, 0).viewers() == Some(29));
    {
        let board = connection.board.lock().unwrap();
        assert_eq!(board.stats(0).youtube_views, Some(2468));
        assert_eq!(board.stats(2).current, Some(17));
        assert_eq!(board.stats(1).current, Some(12));
        assert_eq!(board.stats(0).points.last().unwrap().1, 29);
    }
    emit(
        &mut ws,
        "YouTube",
        "BroadcastEnded",
        json!({"broadcastId":"a"}),
    );
    wait(&connection, |b| b.page(false, 0).viewers() == Some(19));
    ws.close(None).unwrap();
    wait(&connection, |b| {
        b.page(false, 0).viewers().is_none() && b.channels[0].status.contains("retrying")
    });
    // Restart with authentication advertised but optional for read-only subscriptions.
    let mut restarted = accept(&server, true);
    subscribed(&mut restarted);
    emit(
        &mut restarted,
        "Twitch",
        "ViewerCountUpdate",
        json!({"viewers":0}),
    );
    wait(&connection, |b| b.page(false, 0).viewers() == Some(0));
}

#[test]
fn password_errors_are_local_and_do_not_subscribe_after_rejection() {
    let (connection, _, mut ws) = setup(Some("wrong"), true);
    let auth = receive(&mut ws);
    send(
        &mut ws,
        json!({"id":auth["id"],"status":"error","error":"private error"}),
    );
    wait(&connection, |b| {
        b.channels[0].status == "Check WebSocket password"
    });
    assert!(ws.read().is_err());
}

#[test]
fn event_authors_and_public_messages_survive_streamerbot_packet_variants() {
    let (connection, _, mut ws) = setup(None, false);
    subscribed(&mut ws);
    for (platform, tag, data) in [
        (
            "Twitch",
            "Follow",
            json!({"user":{"name":"Host","id":1},"targetUser":{"name":"Sky","login":"sky","id":2}}),
        ),
        ("Twitch", "Follow", json!({"user_login":"nova"})),
        ("Twitch", "Sub", json!({"user":"Rin"})),
        (
            "Twitch",
            "ReSub",
            json!({"user_name":"Ada","user_id":"3","months":6,"message":{"text":"Six months!"}}),
        ),
        (
            "YouTube",
            "NewSubscriber",
            json!({"targetUser":{"displayName":"  Milo  ","login":"milo"}}),
        ),
        (
            "YouTube",
            "SuperChat",
            json!({"user":{"name":"Kai"},"superChat":{"amountDisplayString":"$5.00",
                "userComment":"Good\n luck!"}}),
        ),
        (
            "Twitch",
            "Cheer",
            json!({"isAnonymous":true,"user":{"name":"Hidden"},"bits":100,
                "message":{"parts":[{"text":"Nice "},{"text":"save!"}]}}),
        ),
    ] {
        emit(&mut ws, platform, tag, data);
    }
    wait(&connection, |b| {
        b.alerts.back().is_some_and(|l| l.kind == 4)
    });
    {
        let b = connection.board.lock().unwrap();
        let names = b.alerts.iter().map(|l| l.name.as_str()).collect::<Vec<_>>();
        assert_eq!(
            names,
            ["Sky", "nova", "Rin", "Ada", "Milo", "Kai", "Anonymous"]
        );
        assert_eq!(b.alerts[3].text, "Six months!");
        assert_eq!(b.alerts[5].alert, "sent a $5.00 Super Chat");
        assert_eq!(b.alerts[5].text, "Good luck!");
        assert_eq!(b.alerts[6].text, "Nice save!");
        assert_eq!(b.chat.len(), 3);
    }
    emit(&mut ws, "Twitch", "UserBanned", json!({"targetUserId":2}));
    emit(&mut ws, "Twitch", "UserBanned", json!({"targetUserId":3}));
    wait(&connection, |b| b.alerts.len() == 5 && b.chat.len() == 2);
}

#[test]
fn subscriptions_gifts_and_raids_use_the_existing_designer_rules() {
    let (connection, _, mut ws) = setup(None, false);
    subscribed(&mut ws);
    for (platform, tag, data) in [
        (
            "Twitch",
            "ReSub",
            json!({"displayName":"A","cumulativeMonths":6}),
        ),
        ("Twitch", "GiftBomb", json!({"displayName":"B","gifts":3})),
        (
            "Twitch",
            "GiftSub",
            json!({"displayName":"B","fromSubBomb":true}),
        ),
        (
            "Twitch",
            "Cheer",
            json!({"displayName":"C","isAnonymous":true,"bits":10}),
        ),
        (
            "Twitch",
            "Raid",
            json!({"from_broadcaster_user_name":"D","viewers":23}),
        ),
        ("YouTube", "NewSubscriber", json!({"user":{"name":"E"}})),
        ("YouTube", "NewSponsor", json!({"user":{"name":"F"}})),
        (
            "YouTube",
            "MembershipGift",
            json!({"user":{"name":"G"},"count":4}),
        ),
        (
            "YouTube",
            "SuperSticker",
            json!({"user":{"name":"H"},"amount":"$2"}),
        ),
    ] {
        emit(&mut ws, platform, tag, data);
    }
    wait(&connection, |b| {
        b.alerts.back().is_some_and(|l| l.kind == 9)
    });
    let b = connection.board.lock().unwrap();
    assert_eq!(
        b.alerts.iter().map(|l| l.kind).collect::<Vec<_>>(),
        [2, 3, 4, 5, 6, 7, 8, 9]
    );
    assert_eq!(b.alerts[2].name, "Anonymous");
    assert_eq!(b.alerts[3].name, "D");
    assert_eq!(b.stats(1).revenue, ["$10.08"]);
    assert_eq!(b.stats(2).revenue, ["$1.40"]);
}

#[test]
fn live_messages_reach_the_dock_and_both_canvases_but_only_permitted_outputs() {
    use capture_studio::audience::{OverlayRouting, Tiles};
    use std::sync::Arc;

    let (connection, _server, mut socket) = setup(None, false);
    subscribed(&mut socket);
    let mut ui = Editor::new(Studio::default());
    ui.doc.audience.streamerbot = Some(StreamerBot::default());
    ui.doc.audience.chat_style.animate = false;
    ui.doc.vertical = true;
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.doc.outputs.streams[0].site = 2;
    ui.doc.outputs.streams[1].site = 2;
    ui.doc.outputs.streams[1].profile.vertical = true;
    ui.audience.feeds[0].offset = 8;
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    ui.audience.use_board(connection.board.clone());
    assert_eq!(ui.audience.feeds[0].offset, 0);
    assert!(!ui.sync_chat_preview(|_, _| panic!("second connection")));
    emit(
        &mut socket,
        "Twitch",
        "ChatMessage",
        json!({
            "user":{"name":"Viewer"}, "text":"Message sent after going live"
        }),
    );
    wait(&connection, |b| b.chat.len() == 1);
    assert_eq!(
        ui.with_feed(|b| b.chat[0].text.clone()).unwrap(),
        "Message sent after going live"
    );

    let draw = |ui: &Editor, side: usize| {
        let (w, h) = [(640, 360), (360, 640)][side];
        let mut c = Canvas::new(w, h, 1.);
        let stage = c.bounds();
        ui.draw_layer(&mut c, stage, 0, side);
        c.pixels.data().iter().any(|b| *b != 0)
    };
    for (twitch, consent, preview, published) in [
        (false, false, true, true),
        (true, false, true, false),
        (true, false, false, false),
        (true, true, true, true),
        (true, true, false, true),
        (true, false, true, false),
    ] {
        ui.doc.outputs.streams[0].site = if twitch { 1 } else { 2 };
        ui.doc.audience.overlay.simulcast = consent;
        let settings = ui.doc.audience_settings();
        let groups = ui.doc.groups();
        let routes = OverlayRouting::new(&ui.doc, &groups);
        let display = routes.display(
            &mut connection.board.lock().unwrap(),
            &settings,
            preview,
            Instant::now(),
        );
        let next = display.map(|d| Arc::new(Tiles::new(&d, None)));
        ui.live_tiles = next.clone().filter(|_| preview);
        let video = next
            .and_then(|t| routes.publish(t, settings.overlay))
            .unwrap();
        for (side, group) in groups.iter().enumerate() {
            assert_eq!(draw(&ui, side), preview);
            let pixels = video.for_group(group);
            // The portrait YouTube stream is independent of the wide Twitch video.
            assert_eq!(pixels.is_some(), side == 1 || published);
            if let Some(tiles) = pixels {
                let (w, h) = [(640, 360), (360, 640)][side];
                let pos = ui.doc.scene().layers[0].positions[side];
                let tile = tiles.get(Feed::Chat).unwrap();
                assert!(tile.regions(Feed::Chat, pos, w, h).is_some());
                assert!(tile.bitmap.data().iter().any(|b| *b != 0));
            }
        }
        let mut switch = Switch {
            mode: Transition::Fade,
            scenes: [Snapshot::new(&ui), Snapshot::new(&ui)],
        };
        switch.prepare_capture();
        assert!(switch.scenes.iter().all(|s| s.planes[0].art.is_none()));
    }
}
