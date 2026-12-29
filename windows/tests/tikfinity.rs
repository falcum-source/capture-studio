use capture_studio::{
    audience::{
        controls::{Control, TIKTOK_FILTER},
        network::{Connection, StreamerBot},
        twitch, youtube, Command, Options, Settings, Tab, TikTokChat, TIKTOK_CHAT,
    },
    draw::Canvas,
    editor::{Action, Editor, Effect, Page},
    live::{Live, Mode},
    panels::Panel,
    studio::Studio,
};
use serde_json::json;
use std::{
    io::ErrorKind,
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

fn wait(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !ready() {
        assert!(Instant::now() < deadline, "Timed out waiting for TikFinity");
        thread::sleep(Duration::from_millis(15));
    }
}

fn accept(server: &TcpListener) -> WebSocket<TcpStream> {
    let mut stream = None;
    wait(|| match server.accept() {
        Ok((client, _)) => {
            stream = Some(client);
            true
        }
        Err(e) if e.kind() == ErrorKind::WouldBlock => false,
        Err(e) => panic!("{e}"),
    });
    let stream = stream.unwrap();
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    tungstenite::accept(stream).unwrap()
}

#[test]
fn chat_reconnects_keeps_youtube_and_twitch_separate_and_stays_private() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut connection = Connection::default();
    let board = connection.board.clone();
    connection.tikfinity(listener.local_addr().unwrap().port());
    let mut ws = accept(&listener);
    wait(|| board.lock().unwrap().channels[TIKTOK_CHAT].status == "Waiting for chat");
    let comment = json!({"event":"chat","data":{
        "uniqueId":"user","nickname":"Kit\nKat","comment":"hi\u{202e}  there","msgId":"42"
    }})
    .to_string();
    for text in [
        "{",
        r#"{"event":"gift","data":{"comment":"ignore gift"}}"#,
        r#"{"event":"chat","data":{"comment":"   "}}"#,
        &comment,
        &comment,
    ] {
        ws.send(Message::text(text)).unwrap();
    }
    wait(|| !board.lock().unwrap().chat.is_empty());
    {
        let mut b = board.lock().unwrap();
        assert_eq!(b.channels[TIKTOK_CHAT].status, "Receiving chat");
        assert_eq!(b.chat.len(), 1);
        let line = b.chat.front().unwrap();
        assert_eq!(line.source, TIKTOK_CHAT);
        assert_eq!(line.name, "Kit Kat");
        assert_eq!(line.text, "hi there");
        assert!(!line.moderatable());
        assert!(b.alerts.is_empty());
        assert!(b.page(false, 0).viewers().is_none());
        let opts = Options {
            chat: true,
            alerts: true,
            ..Default::default()
        };
        assert!(b.display(opts, false, Instant::now()).is_none());
        b.apply(twitch(&json!({
            "metadata":{"message_type":"notification","subscription_type":"channel.chat.message"},
            "payload":{"event":{"message_id":"id-42","message":{"text":"Hello from Twitch"}}}
        })).unwrap());
        for source in [1, 2] {
            for event in youtube(&json!({"items":[
                {"id":"id-42","snippet":{"type":"textMessageEvent","displayMessage":"First live"}},
                {"id":format!("room-{source}"),"snippet":{"type":"textMessageEvent","displayMessage":"Check"}}
            ]}), source, false).messages {
                b.apply(event);
            }
        }
        assert_eq!(b.chat.len(), 5);
        let visible = b.display(opts, false, Instant::now()).unwrap();
        assert!(visible.messages.iter().all(|l| l.source != TIKTOK_CHAT));
    }
    ws.close(None).unwrap();
    drop(ws);
    wait(|| {
        board.lock().unwrap().channels[TIKTOK_CHAT]
            .status
            .contains("retrying")
    });
    let mut ws = accept(&listener);
    ws.send(Message::text(comment)).unwrap();
    for _ in 0..2 {
        ws.send(Message::text(
            r#"{"event":"chat","data":{"user":{"uniqueId":"sky"},"comment":"again"}}"#,
        ))
        .unwrap();
    }
    wait(|| board.lock().unwrap().chat.len() >= 7);
    let mut ui = Editor::new(Studio::default());
    ui.doc.audience.tiktok = TikTokChat::TikFinity;
    ui.audience.use_board(board.clone());
    ui.audience.view(false);
    assert_eq!(ui.audience.snapshot.total, 7);
    assert_eq!(ui.audience.snapshot.lines[0].name, "sky");
    let mut canvas = Canvas::new(320, 600, 1.);
    ui.render_panel(Panel::Chat, &mut canvas);
    ui.open(Page::Audience(Tab::Chat));
    ui.render(&mut Canvas::new(920, 560, 1.));
    drop(connection);
    assert_eq!(board.lock().unwrap().channels[TIKTOK_CHAT].status, "Ended");
}

#[test]
fn setup_works_alone_or_with_streamerbot_and_never_redirects_replies() {
    let old: Settings = serde_json::from_value(json!({})).unwrap();
    assert!(!old.tiktok.enabled() && !old.configured());
    let mut ui = Editor::new(Studio::default());
    ui.doc.audience.tiktok = TikTokChat::TikFinity;
    assert!(ui.doc.audience.configured());
    assert!(!ui.doc.audience.includes_twitch());
    ui.doc.audience.streamerbot = Some(StreamerBot::default());
    let saved = serde_json::to_string(&ui.doc).unwrap();
    ui.doc = Studio::read(&saved, || panic!());
    assert!(ui.doc.audience.tiktok.enabled() && ui.doc.audience.streamerbot.is_some());

    let panel = Panel::Chat;
    let action = |ctrl| Action::FeedControl(panel, ctrl);
    let tab = action(Control::Filter(TIKTOK_FILTER));
    let setup = Action::Open(Page::Audience(Tab::TikTok));
    let toggle = Action::Audience(Command::ConnectTikTok);
    let mut dock = Canvas::new(218, 275, 1.);
    ui.render_panel(panel, &mut dock);
    for id in 0..=4 {
        let item = action(Control::Filter(id));
        let r = ui.area_in(Some(panel), item).unwrap();
        assert_eq!(ui.hit_in(Some(panel), r.cx(), r.cy()), Some(item));
    }
    ui.action(tab, "");
    ui.render_panel(panel, &mut dock);
    assert!(ui.area_in(Some(panel), setup).is_some());
    assert!(ui.area_in(Some(panel), action(Control::Compose)).is_none());
    assert!(ui
        .area_in(Some(panel), action(Control::Destination))
        .is_none());
    assert_eq!(
        ui.prepare_chat(panel, Some("hello".into())).err(),
        Some("TikTok chat is read-only.")
    );

    let mut canvas = Canvas::new(920, 560, 1.);
    ui.open(Page::Audience(Tab::Accounts));
    ui.render(&mut canvas);
    assert!(ui.area(setup).is_some());
    ui.action(setup, "");
    ui.render(&mut canvas);
    let r = ui.area(toggle).unwrap();
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(toggle));
    assert_eq!(
        ui.action(toggle, ""),
        Effect::Audience(Command::ConnectTikTok)
    );
    ui.open(Page::Audience(Tab::Chat));
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    assert_eq!(ui.action(setup, ""), Effect::None);
    assert_eq!(ui.action(toggle, ""), Effect::None);
}

#[test]
fn public_username_round_trips_with_other_feeds_and_requires_an_explicit_connection() {
    use capture_studio::editor::Field;
    for input in [
        "",
        "@",
        "a..b.",
        "@@abc",
        "not a username",
        "https://example.org/user",
        "aaaaaaaaaaaaaaaaaaaaaaaaa",
        "foo?token=bar",
    ] {
        assert!(TikTokChat::from_username(input).is_err());
    }
    let mut ui = Editor::new(Studio::default());
    ui.doc.audience.tiktok = TikTokChat::from_username(" @creator_1.live ").unwrap();
    ui.doc.audience.twitch = true;
    let saved = serde_json::to_string(&ui.doc).unwrap();
    ui.doc = Studio::read(&saved, || panic!());
    assert_eq!(ui.doc.audience.tiktok.username(), Some("creator_1.live"));
    assert!(ui.doc.audience.twitch);
    ui.open(Page::Audience(Tab::TikTok));
    assert_eq!(ui.edit_value(Field::Name), "@creator_1.live");
    let mut canvas = Canvas::new(920, 560, 1.);
    ui.render(&mut canvas);
    for a in [
        Action::Field(Field::Name),
        Action::Audience(Command::ConnectTikTok),
        Action::Audience(Command::UseTikFinity),
        Action::Audience(Command::DisconnectTikTok),
    ] {
        let r = ui.area(a).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(a));
    }
    assert!(!ui.audience.listening());
    ui.doc.audience.tiktok = TikTokChat::Username("https://invalid".into());
    ui.doc.audience.clean();
    assert_eq!(ui.doc.audience.tiktok, TikTokChat::Off);
}
