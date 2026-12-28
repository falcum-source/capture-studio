//! Read-only client for Streamer.bot's local WebSocket server.
//! https://docs.streamer.bot/api/websocket/guide/authentication
use super::{read_socket, socket_config, value, Connection, Failure, Result, Shared, Worker};
use crate::audience::events::streamerbot::Feeds;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    net::{Ipv4Addr, TcpStream},
    time::{Duration, Instant},
};
use tungstenite::{client::client_with_config, Message, WebSocket};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StreamerBot {
    pub port: u16,
    pub endpoint: String,
}

impl Default for StreamerBot {
    fn default() -> Self {
        Self {
            port: 8080,
            endpoint: "/".into(),
        }
    }
}

impl StreamerBot {
    pub fn parse(port: &str, endpoint: &str) -> std::result::Result<Self, &'static str> {
        let port = port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or("Enter the WebSocket server port from 1 to 65535.")?;
        let bot = Self {
            port,
            endpoint: endpoint.trim().to_owned(),
        };
        if !bot.valid() {
            return Err("Enter the endpoint path starting with /, for example / or /studio.");
        }
        Ok(bot)
    }

    pub(crate) fn valid(&self) -> bool {
        self.port != 0
            && self.endpoint.len() <= 128
            && self.endpoint.starts_with('/')
            && !self.endpoint.starts_with("//")
            && self
                .endpoint
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/_-.".contains(&c))
    }
}

type Socket = WebSocket<TcpStream>;

fn send(socket: &mut Socket, packet: Value) -> Result<()> {
    socket
        .send(Message::Text(packet.to_string().into()))
        .map_err(|_| Failure::Network)
}

fn response(
    socket: &mut Socket,
    worker: &Worker,
    id: &str,
    mut on_event: impl FnMut(&Value),
) -> Result<Value> {
    let start = Instant::now();
    while !worker.cancel.stopped() && start.elapsed() < Duration::from_secs(5) {
        if let Some(reply) = read_socket(socket)? {
            if id == "hello" {
                return if reply["request"] == "Hello" && reply["info"].is_object() {
                    Ok(reply)
                } else {
                    Err(Failure::Invalid)
                };
            }
            if reply["id"] == id {
                return if reply["status"] == "ok" {
                    Ok(reply)
                } else {
                    Err(Failure::Denied)
                };
            }
            if reply["event"].is_object() {
                on_event(&reply);
            }
        }
    }
    Err(Failure::Network)
}

fn subscribe(socket: &mut Socket, worker: &Worker, password: Option<&str>) -> Result<Feeds> {
    let hello = response(socket, worker, "hello", |_| {})?;
    let auth = &hello["authentication"];
    // The server can advertise authentication but allow read-only requests
    // without it. Only authenticate when the user has supplied a password.
    if let Some(password) = password.filter(|_| !auth.is_null()) {
        let hash = |a: &str, b: &str| {
            STANDARD.encode(Sha256::new().chain_update(a).chain_update(b).finalize())
        };
        let secret = hash(password, value(auth, "salt")?);
        let proof = hash(&secret, value(auth, "challenge")?);
        send(
            socket,
            json!({"request":"Authenticate","id":"auth","authentication":proof}),
        )?;
        response(socket, worker, "auth", |_| {})?;
    }
    send(
        socket,
        json!({
            "request":"Subscribe", "id":"audience",
            "events":{
                "Twitch":["ChatMessage","ChatMessageDeleted","ChatCleared","UserBanned","UserTimedOut",
                    "Follow","Sub","ReSub","GiftSub","GiftBomb","Cheer","Raid","ViewerCountUpdate",
                    "StreamOffline","BroadcasterChatConnected","BroadcasterChatDisconnected"],
                "YouTube":["Message","MessageDeleted","UserBanned","NewSubscriber","NewSponsor",
                    "MemberMileStone","MembershipGift","GiftMembershipReceived","SuperChat",
                    "SuperSticker","StatisticsUpdated","BroadcastStarted","BroadcastEnded"]
            }
        }),
    )?;
    // The first chat event can arrive between Subscribe and its acknowledgement.
    let mut feeds = Feeds::default();
    let reply = response(socket, worker, "audience", |packet| {
        worker.with(|b| feeds.apply(b, packet))
    })
    .map_err(|e| {
        if e == Failure::Denied && auth.is_null() {
            Failure::Invalid
        } else {
            e
        }
    })?;
    worker.with(|b| feeds.subscribed(b, &reply["events"]));
    Ok(feeds)
}

fn session(worker: &Worker, bot: &StreamerBot, password: Option<&str>) -> Result<()> {
    let addr = (Ipv4Addr::LOCALHOST, bot.port).into();
    let timeout = Duration::from_secs(3);
    let tcp = TcpStream::connect_timeout(&addr, timeout).map_err(|_| Failure::Network)?;
    tcp.set_write_timeout(Some(timeout))
        .map_err(|_| Failure::Network)?;
    tcp.set_read_timeout(Some(timeout))
        .map_err(|_| Failure::Network)?;
    let url = format!("ws://{addr}{}", bot.endpoint);
    let (mut socket, _) =
        client_with_config(url, tcp, Some(socket_config())).map_err(|_| Failure::Invalid)?;
    socket
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| Failure::Network)?;
    let mut feeds = subscribe(&mut socket, worker, password)?;
    send(
        &mut socket,
        json!({"request":"GetBroadcaster","id":"accounts"}),
    )?;
    while !worker.cancel.stopped() {
        match read_socket(&mut socket) {
            Ok(Some(packet)) => worker.with(|b| feeds.apply(b, &packet)),
            Ok(None) | Err(Failure::Invalid) => {}
            Err(e) => return Err(e),
        }
    }
    let _ = socket.close(None);
    Ok(())
}

impl Connection {
    pub fn streamerbot(board: Shared, bot: StreamerBot, password: Option<String>) -> Self {
        let mut connection = Self::new(board);
        connection.spawn_worker("Streamer.bot", 0..3, move |worker| {
            while !worker.cancel.stopped() {
                let (message, retry) = match session(&worker, &bot, password.as_deref()) {
                    Ok(()) => break,
                    Err(Failure::Denied) => ("Check WebSocket password", false),
                    Err(Failure::Invalid) => ("Check Streamer.bot endpoint", false),
                    Err(_) => ("Streamer.bot offline · retrying", true),
                };
                for slot in 0..3 {
                    worker.status(slot, message);
                }
                if !retry || !worker.cancel.wait(Duration::from_secs(4)) {
                    break;
                }
            }
        });
        connection
    }
}
