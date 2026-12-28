use super::{json, value, Api, Cancel, Failure, Result, SecretUpdate, Worker};
use crate::audience::{plain, subscriptions, twitch};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::ErrorKind,
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};
use tungstenite::{
    client::client_with_config, protocol::WebSocketConfig, Error as WsError, Message, WebSocket,
};

const DEVICE: &str = "https://id.twitch.tv/oauth2/device";
const TOKEN: &str = "https://id.twitch.tv/oauth2/token";
const SCOPES: &str = "user:read:chat moderator:read:followers channel:read:subscriptions bits:read";
const EVENTSUB: &str = "wss://eventsub.wss.twitch.tv/ws";
const PAIR_ERROR: &str = "Twitch sign-in failed. Check the public client ID or retry.";
const REJECTED: &str = "Twitch sign-in expired or was declined. Try again.";

/// Serialized only into the credential vault, never the Studio document.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Login {
    pub client: String,
    pub name: String,
    access: String,
    refresh: String,
    user: String,
}
struct Account {
    user: String,
    name: String,
    scopes: Vec<String>,
    check: Instant,
}

pub enum Pairing {
    Code(String),
    Connected(Login),
    Failed(&'static str),
}

fn validation(api: &Api, login: &Login) -> Result<Account> {
    let data = json(
        api.request("GET", "https://id.twitch.tv/oauth2/validate")
            .set("Authorization", &format!("OAuth {}", login.access))
            .call(),
    )?;
    let user = value(&data, "user_id")?;
    if data["client_id"] != login.client
        || (!login.user.is_empty() && login.user != user)
        || !user.bytes().all(|c| c.is_ascii_digit())
    {
        return Err(Failure::Denied);
    }
    let ttl = data["expires_in"].as_u64().unwrap_or(3600);
    if ttl < 60 {
        return Err(Failure::Expired);
    }
    Ok(Account {
        user: user.into(),
        name: plain(value(&data, "login")?, 48),
        scopes: data["scopes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        check: Instant::now() + Duration::from_secs((ttl - 40).min(3500)),
    })
}

fn login(client: String, reply: &Value) -> Result<Login> {
    Ok(Login {
        client,
        access: value(reply, "access_token")?.into(),
        refresh: value(reply, "refresh_token")?.into(),
        user: String::new(),
        name: String::new(),
    })
}

fn code(api: &Api, client: &str) -> Result<(String, String, Duration, Instant)> {
    if !(8..=96).contains(&client.len()) || !client.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(Failure::Invalid);
    }
    let response = json(
        api.request("POST", DEVICE)
            .send_form(&[("client_id", client), ("scopes", SCOPES)]),
    )?;
    let user = value(&response, "user_code")?;
    if user.len() > 24 || !user.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(Failure::Invalid);
    }
    let interval = response["interval"].as_u64().unwrap_or(5).clamp(1, 600);
    let time = response["expires_in"].as_u64().unwrap_or(300).min(1800);
    Ok((
        user.into(),
        value(&response, "device_code")?.into(),
        Duration::from_secs(interval),
        Instant::now() + Duration::from_secs(time),
    ))
}
fn exchange(api: &Api, client: &str, device: &str) -> Result<Login> {
    let data = json(api.request("POST", TOKEN).send_form(&[
        ("client_id", client),
        ("device_code", device),
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
    ]))?;
    let mut entry = login(client.to_owned(), &data)?;
    let account = validation(api, &entry)?;
    entry.name = account.name;
    entry.user = account.user;
    Ok(entry)
}

/// User-initiated OAuth device authorization. The private code never leaves this worker.
pub fn pair(client: String, cancel: Cancel, notify: impl Fn(Pairing)) {
    let Some(api) = Api::new() else {
        return notify(Pairing::Failed(PAIR_ERROR));
    };
    let Ok((user, device, mut interval, until)) = code(&api, client.trim()) else {
        return notify(Pairing::Failed(PAIR_ERROR));
    };
    if cancel.stopped() {
        return;
    }
    notify(Pairing::Code(user));
    while Instant::now() + interval < until {
        if !cancel.wait(interval) {
            return;
        }
        let result = exchange(&api, client.trim(), &device);
        if cancel.stopped() {
            return;
        }
        match result {
            Ok(entry) => return notify(Pairing::Connected(entry)),
            Err(Failure::Pending) => {}
            Err(Failure::Slow | Failure::Limit | Failure::Network) => {
                interval += Duration::from_secs(5)
            }
            Err(_) => return notify(Pairing::Failed(REJECTED)),
        }
    }
    notify(Pairing::Failed(REJECTED))
}

fn renew(api: &Api, old: &Login) -> Result<Login> {
    let reply = json(api.request("POST", TOKEN).send_form(&[
        ("client_id", &old.client),
        ("grant_type", "refresh_token"),
        ("refresh_token", &old.refresh),
    ]))?;
    let mut next = login(old.client.clone(), &reply)?;
    next.name = old.name.clone();
    next.user = old.user.clone();
    Ok(next)
}
fn authorised(api: &Api, login: &Login, method: &str, url: &str) -> ureq::Request {
    api.request(method, url)
        .set("Client-Id", &login.client)
        .set("Authorization", &format!("Bearer {}", login.access))
}
fn viewers(api: &Api, login: &Login) -> Result<Option<u64>> {
    let reply = json(
        authorised(api, login, "GET", "https://api.twitch.tv/helix/streams")
            .query("user_id", &login.user)
            .call(),
    )?;
    let data = reply["data"].as_array().ok_or(Failure::Invalid)?;
    if data.is_empty() {
        return Ok(None);
    }
    data.iter()
        .find(|row| row["user_id"] == login.user)
        .and_then(|row| row["viewer_count"].as_u64())
        .map(Some)
        .ok_or(Failure::Invalid)
}

fn subscribe(
    api: &Api,
    who: &Login,
    account: &Account,
    session: &str,
    cancel: &Cancel,
) -> Result<&'static str> {
    let mut count = 0;
    let mut chat = false;
    let all = subscriptions(&account.user, session, &account.scopes);
    for item in &all {
        if cancel.stopped() {
            return Err(Failure::Network);
        }
        let response = authorised(
            api,
            who,
            "POST",
            "https://api.twitch.tv/helix/eventsub/subscriptions",
        )
        .send_json(item);
        match json(response) {
            Ok(_) => {
                count += 1;
                chat |= item["type"] == "channel.chat.message";
            }
            Err(Failure::Expired) => return Err(Failure::Expired),
            Err(Failure::Limit) => return Err(Failure::Limit),
            Err(_) => {}
        }
    }
    if count == 0 {
        return Err(Failure::Denied);
    }
    Ok(if !chat {
        "Chat unavailable"
    } else if count != all.len() {
        "Some alerts off"
    } else {
        "Connected"
    })
}

type Socket = WebSocket<native_tls::TlsStream<TcpStream>>;
fn destination(address: &str) -> Result<String> {
    let url = url::Url::parse(address).map_err(|_| Failure::Invalid)?;
    let host = url.host_str().ok_or(Failure::Invalid)?;
    if url.scheme() != "wss"
        || url.path() != "/ws"
        || url.port().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || !(host == "eventsub.wss.twitch.tv" || host.ends_with(".eventsub.wss.twitch.tv"))
    {
        return Err(Failure::Invalid);
    }
    Ok(host.into())
}
fn connect(api: &Api, url: &str) -> Result<Socket> {
    let host = destination(url)?;
    let tcp = (host.as_str(), 443)
        .to_socket_addrs()
        .map_err(|_| Failure::Network)?
        .take(4)
        .find_map(|s| TcpStream::connect_timeout(&s, Duration::from_secs(4)).ok())
        .ok_or(Failure::Network)?;
    let timeout = Some(Duration::from_secs(8));
    tcp.set_read_timeout(timeout)
        .map_err(|_| Failure::Network)?;
    tcp.set_write_timeout(timeout)
        .map_err(|_| Failure::Network)?;
    let tls = api.tls.connect(&host, tcp).map_err(|_| Failure::Network)?;
    let config = WebSocketConfig::default()
        .read_buffer_size(16_384)
        .write_buffer_size(4096)
        .max_write_buffer_size(65536)
        .max_message_size(Some(256 * 1024))
        .max_frame_size(Some(256 * 1024));
    let (ws, _) = client_with_config(url, tls, Some(config)).map_err(|_| Failure::Network)?;
    ws.get_ref()
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| Failure::Network)?;
    Ok(ws)
}

fn read<S: std::io::Read + std::io::Write>(ws: &mut WebSocket<S>) -> Result<Option<Value>> {
    match ws.read() {
        Ok(Message::Text(text)) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| Failure::Invalid),
        Ok(Message::Close(_)) => Err(Failure::Network),
        Ok(_) => Ok(None),
        Err(WsError::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Ok(None)
        }
        Err(_) => Err(Failure::Network),
    }
}

fn stream(worker: &Worker, api: &Api, login: &Login, mut account: Account) -> Result<()> {
    let mut socket = connect(api, EVENTSUB)?;
    let mut old = None;
    let mut welcome = false;
    let mut stale = Duration::from_secs(12);
    let mut next_count = Instant::now();
    let mut notice = "Connecting";
    let mut last = Instant::now();
    while !worker.cancel.stopped() {
        let now = Instant::now();
        if last.elapsed() > stale {
            return Err(Failure::Network);
        }
        if now >= account.check {
            account = validation(api, login)?;
        }
        if now >= next_count && welcome {
            let count = viewers(api, login);
            next_count = Instant::now() + Duration::from_secs(30);
            match count {
                Ok(n) => worker.with(|b| {
                    b.channels[0] = super::Channel {
                        count: n,
                        status: if n.is_some() { notice } else { "Offline" },
                    }
                }),
                Err(Failure::Expired) => return Err(Failure::Expired),
                Err(_) => worker.status(0, "Viewers unavailable"),
            }
        }
        let Some(msg) = read(&mut socket)? else {
            continue;
        };
        last = Instant::now();
        let session = &msg["payload"]["session"];
        match msg["metadata"]["message_type"].as_str() {
            Some("session_welcome") if !welcome => {
                stale = Duration::from_secs(
                    session["keepalive_timeout_seconds"]
                        .as_u64()
                        .unwrap_or(10)
                        .clamp(5, 120)
                        + 7,
                );
                if old.take().is_none() {
                    notice =
                        subscribe(api, login, &account, value(session, "id")?, &worker.cancel)?;
                }
                // During a server handover subscriptions transfer with the connection.
                welcome = true;
                last = Instant::now();
                next_count = last;
            }
            Some("session_reconnect") if welcome => {
                let next = connect(api, value(session, "reconnect_url")?)?;
                old = Some(std::mem::replace(&mut socket, next));
                welcome = false;
                last = Instant::now();
            }
            Some("notification") if welcome => {
                if let Some(event) = twitch(&msg) {
                    worker.message(event)
                }
            }
            Some("revocation") => {
                if msg["payload"]["subscription"]["status"] == "authorization_revoked" {
                    return Err(Failure::Denied);
                }
                notice = "Permissions changed";
                worker.with(|b| b.channels[0].status = notice);
            }
            _ => {}
        }
    }
    let _ = socket.close(None);
    Ok(())
}

pub(super) fn run(worker: Worker, api: Api, mut login: Login, save: SecretUpdate) {
    let mut backoff = 5;
    let mut recent_refresh = None;
    while !worker.cancel.stopped() {
        let start = Instant::now();
        let result =
            validation(&api, &login).and_then(|account| stream(&worker, &api, &login, account));
        if worker.cancel.stopped() {
            return;
        }
        let mut failure = match result {
            Ok(()) => return,
            Err(e) => e,
        };
        if failure == Failure::Expired {
            if recent_refresh.is_some_and(|t: Instant| t.elapsed().as_secs() < 30) {
                failure = Failure::Denied
            } else {
                match renew(&api, &login) {
                    Ok(next) => {
                        // The refresh token is single-use. Store its replacement
                        // before using it, unless the account has since changed.
                        if !save(&login, &next) {
                            worker.status(0, "Sign in again");
                            return;
                        }
                        login = next;
                        recent_refresh = Some(Instant::now());
                        continue;
                    }
                    Err(e) => failure = e,
                }
            }
        }
        if matches!(failure, Failure::Denied | Failure::Expired) {
            worker.status(0, "Sign in again");
            return;
        }
        if start.elapsed().as_secs() > 60 {
            backoff = 5;
        }
        let limited = failure == Failure::Limit;
        worker.status(
            0,
            if limited {
                "Rate limited"
            } else {
                "Reconnecting"
            },
        );
        if !worker
            .cancel
            .wait(Duration::from_secs(if limited { 90 } else { backoff }))
        {
            return;
        }
        backoff = (backoff * 2).min(60);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn device_login_and_helix_use_the_right_credential() {
        let client = "studio1234";
        let (api, server) = super::super::fake(vec![
            (
                200,
                json!({"device_code":"test-device","user_code":"ABC123","interval":5,"expires_in":300}),
            ),
            (400, json!({"message":"authorization_pending"})),
            (
                200,
                json!({"access_token":"test-access","refresh_token":"test-refresh"}),
            ),
            (
                200,
                json!({"client_id":client,"user_id":"93","login":"testchannel","scopes":["user:read:chat"],"expires_in":1234}),
            ),
            (200, json!({"data":[{"viewer_count":846,"user_id":"93"}]})),
            (202, json!({"data":[{}]})),
            (
                200,
                json!({"access_token":"new-access","refresh_token":"new-refresh"}),
            ),
        ]);
        let (user, device, interval, _) = code(&api, client).unwrap();
        assert_eq!(user, "ABC123");
        assert_eq!(interval, Duration::from_secs(5));
        assert!(matches!(
            exchange(&api, client, &device),
            Err(Failure::Pending)
        ));
        let login = exchange(&api, client, &device).unwrap();
        assert_eq!(login.user, "93");
        assert_eq!(viewers(&api, &login).unwrap(), Some(846));
        let account = Account {
            user: login.user.clone(),
            name: login.name.clone(),
            scopes: Vec::new(),
            check: Instant::now(),
        };
        assert_eq!(
            subscribe(&api, &login, &account, "socket-id", &Cancel::default()),
            Ok("Chat unavailable")
        );
        assert_eq!(renew(&api, &login).unwrap().refresh, "new-refresh");
        let req = server.join().unwrap();
        assert!(req[0].contains("scopes=user%3Aread%3Achat"));
        assert!(req[1].contains("device_code=test-device"));
        assert!(req[3].contains("OAuth test-access"));
        assert!(req[4].contains("Bearer test-access") && req[4].contains("user_id=93"));
        assert!(req[5].contains("socket-id") && req[5].contains("channel.raid"));
        assert!(req[6].contains("refresh_token=test-refresh"));
        assert!(req.iter().all(|r| !r.contains("client_secret")));
    }
    #[test]
    fn no_untrusted_reconnect() {
        assert!(destination(EVENTSUB).is_ok());
        assert!(destination("wss://eventsub.wss.twitch.tv/ws?reconnect=123").is_ok());
        for addr in [
            "ws://eventsub.wss.twitch.tv/ws",
            "wss://bad.site/ws",
            "wss://eventsub.wss.twitch.tv@evil.site/ws",
            "wss://eventsub.wss.twitch.tv:81/ws",
            "wss://127.0.0.1/ws",
        ] {
            assert!(destination(addr).is_err());
        }
    }
    #[test]
    fn loopback_websocket_feeds_the_moderated_board() {
        use std::{net::TcpListener, thread};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let local = listener.local_addr().unwrap();
        let thread = thread::spawn(move || {
            let (tcp, _) = listener.accept().unwrap();
            let mut tx = tungstenite::accept(tcp).unwrap();
            let data: Value =
                serde_json::from_str(include_str!("../../../../fixtures/audience.json")).unwrap();
            for e in data["twitch"]
                .as_array()
                .unwrap()
                .iter()
                .chain([&data["twClear"]])
            {
                tx.send(Message::Text(e.to_string().into())).unwrap();
            }
            tx.close(None).unwrap();
        });
        let (mut rx, _) = tungstenite::client(
            format!("ws://{local}/ws"),
            TcpStream::connect(local).unwrap(),
        )
        .unwrap();
        let mut b = crate::audience::Board::default();
        while let Ok(Some(message)) = read(&mut rx) {
            if let Some(e) = twitch(&message) {
                b.apply(e)
            }
        }
        thread.join().unwrap();
        assert_eq!(b.chat.len(), 2);
        assert_eq!(b.alerts.len(), 6);
    }
}
