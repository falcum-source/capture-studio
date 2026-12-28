use capture_studio::{
    audience::{
        network::{Connection, StreamerBot},
        Board, Command, Options, Settings, Tab,
    },
    draw::Canvas,
    editor::{Action, Editor, Effect, Field, Page},
    live::{Live, Mode},
    studio::Studio,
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
    let start = Instant::now();
    while !done(&connection.board.lock().unwrap()) {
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
}
