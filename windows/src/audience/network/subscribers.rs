//! Optional channel-owner access. Live chat never reports ordinary YouTube
//! subscriptions. Each linked owner is polled independently of ingest keys.
use super::{json, value, Api, Cancel, Connection, Failure, Result, Worker};
use crate::audience::{plain, Event, Line};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

const TOKEN: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/youtube.readonly";
const SUBS: &str = "https://www.googleapis.com/youtube/v3/subscriptions";

#[derive(Serialize, Deserialize)]
pub struct Owner {
    client: String,
    secret: String,
    refresh: String,
    pub name: String,
    pub channel: String,
}

fn random() -> Option<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(BASE64.encode(bytes))
}

fn code(line: &str, state: &str) -> Option<String> {
    let path = line.split_whitespace().nth(1)?;
    if !line.starts_with("GET /?") || !path.starts_with("/?") {
        return None;
    }
    let query: Vec<_> = url::form_urlencoded::parse(&path.as_bytes()[2..]).collect();
    let mut states = query.iter().filter(|(k, _)| k == "state");
    if states.next()?.1 != state || states.next().is_some() {
        return None;
    }
    let mut codes = query.iter().filter(|(k, _)| k == "code");
    let result = codes.next()?.1.to_string();
    (!result.is_empty() && codes.next().is_none()).then_some(result)
}

/// The desktop client file supplies only the application identity. All
/// authorization, token and API hosts are pinned here, never read from it.
pub fn link(
    data: &[u8],
    cancel: Cancel,
    manage: bool,
    launch: impl FnOnce(&str) -> bool,
) -> std::result::Result<Owner, &'static str> {
    const CONFIG: &str = "Choose a Google OAuth desktop client JSON file.";
    const NETWORK: &str = "YouTube access failed. Check consent and the YouTube Data API.";
    let config: Value = serde_json::from_slice(data).map_err(|_| CONFIG)?;
    let installed = &config["installed"];
    let client = value(installed, "client_id").map_err(|_| CONFIG)?;
    if !client.ends_with(".apps.googleusercontent.com") {
        return Err(CONFIG);
    }
    let secret = value(installed, "client_secret").map_err(|_| CONFIG)?;
    let state = random().ok_or(NETWORK)?;
    let verifier = random().ok_or(NETWORK)?;
    let challenge = BASE64.encode(Sha256::digest(verifier.as_bytes()));
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| NETWORK)?;
    listener.set_nonblocking(true).map_err(|_| NETWORK)?;
    let redirect = format!("http://{}/", listener.local_addr().map_err(|_| NETWORK)?);
    let mut auth = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    auth.query_pairs_mut().extend_pairs([
        ("client_id", client),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        (
            "scope",
            if manage {
                "https://www.googleapis.com/auth/youtube.force-ssl"
            } else {
                SCOPE
            },
        ),
        ("access_type", "offline"),
        ("prompt", "consent select_account"),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ]);
    if !launch(auth.as_str()) {
        return Err("Could not open your browser.");
    }
    let start = Instant::now();
    let grant = loop {
        if cancel.stopped() || start.elapsed() > Duration::from_secs(180) {
            return Err("YouTube sign-in cancelled or expired.");
        }
        let (mut stream, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(_) => return Err(NETWORK),
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut buf = Vec::new();
        let mut block = [0; 1024];
        while buf.len() < 8192 && !buf.windows(4).any(|s| s == b"\r\n\r\n") {
            let Ok(n) = stream.read(&mut block) else {
                break;
            };
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&block[..n]);
        }
        let Some(grant) = std::str::from_utf8(&buf).ok().and_then(|s| code(s, &state)) else {
            let _=stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nInvalid or cancelled sign-in.");
            continue;
        };
        let _=stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to Capture Studio to check the connection.");
        break grant;
    };
    let api = Api::new().ok_or(NETWORK)?;
    let tokens = json(api.request("POST", TOKEN).send_form(&[
        ("client_id", client),
        ("client_secret", secret),
        ("redirect_uri", &redirect),
        ("grant_type", "authorization_code"),
        ("code", &grant),
        ("code_verifier", &verifier),
    ]))
    .map_err(|_| NETWORK)?;
    let token = value(&tokens, "access_token").map_err(|_| NETWORK)?;
    let profile = json(
        api.request("GET", "https://www.googleapis.com/youtube/v3/channels")
            .query("mine", "true")
            .query("part", "snippet")
            .set("Authorization", &format!("Bearer {token}"))
            .call(),
    )
    .map_err(|_| NETWORK)?;
    let channel = &profile["items"][0];
    Ok(Owner {
        client: client.into(),
        secret: secret.into(),
        refresh: value(&tokens, "refresh_token").map_err(|_| NETWORK)?.into(),
        channel: value(channel, "id").map_err(|_| NETWORK)?.into(),
        name: plain(
            value(&channel["snippet"], "title").map_err(|_| NETWORK)?,
            60,
        ),
    })
}

#[derive(Default)]
struct Recent {
    baseline: Option<Vec<String>>,
}
impl Recent {
    fn update(&mut self, data: &Value, slot: usize, owner: &Owner) -> Result<Vec<Event>> {
        let rows = data["items"].as_array().ok_or(Failure::Invalid)?;
        let mut messages = Vec::new();
        let mut ids = Vec::new();
        for row in rows.iter().take(50) {
            let Ok(id) = value(row, "id") else { continue };
            ids.push(id.to_owned());
            if self
                .baseline
                .as_ref()
                .is_none_or(|old| old.iter().any(|k| k == id))
            {
                continue;
            }
            let user = &row["subscriberSnippet"];
            let Ok(name) = value(user, "title") else {
                continue;
            };
            messages.push(Event::Message(Line {
                kind: 6,
                payment: None,
                author: Default::default(),
                emotes: Vec::new(),
                received: Instant::now(),
                source: 1 + slot,
                name: plain(name, 60),
                alert: format!("subscribed to {}", owner.name),
                text: String::new(),
                id: format!("subscription/{}/{id}", owner.channel),
                user: plain(user["channelId"].as_str().unwrap_or(""), 128),
                recent: true,
            }));
        }
        self.baseline = Some(ids);
        messages.reverse();
        Ok(messages)
    }
}
fn poll(api: &Api, token: &str) -> Result<Value> {
    json(
        api.request("GET", SUBS)
            .query("myRecentSubscribers", "true")
            .query("part", "subscriberSnippet")
            .query("maxResults", "50")
            .set("Authorization", &format!("Bearer {token}"))
            .call(),
    )
}
pub(super) fn access(api: &Api, owner: &Owner) -> Result<Value> {
    json(api.request("POST", TOKEN).send_form(&[
        ("client_id", &owner.client),
        ("client_secret", &owner.secret),
        ("grant_type", "refresh_token"),
        ("refresh_token", &owner.refresh),
    ]))
}

fn monitor(worker: Worker, api: Api, slot: usize, owner: Owner) {
    let mut recent = Recent::default();
    let mut access = String::new();
    let mut renew = Instant::now();
    while !worker.cancel.stopped() {
        let result = (|| {
            if Instant::now() >= renew {
                let body = self::access(&api, &owner)?;
                access = value(&body, "access_token")?.to_owned();
                renew = Instant::now()
                    + Duration::from_secs(
                        body["expires_in"].as_u64().unwrap_or(3600).clamp(120, 3600) - 60,
                    );
            }
            recent.update(&poll(&api, &access)?, slot, &owner)
        })();
        let (status, seconds) = match result {
            Ok(messages) => {
                for m in messages {
                    worker.message(m);
                }
                ("Connected", 60)
            }
            Err(Failure::Expired) => {
                renew = Instant::now();
                ("Refreshing access", 30)
            }
            Err(Failure::Denied) => ("Reconnect channel", 300),
            Err(Failure::Limit) => ("Quota reached", 600),
            Err(_) => ("Reconnecting", 90),
        };
        worker.with(|b| b.subscriber_status[slot] = status);
        if !worker.cancel.wait(Duration::from_secs(seconds)) {
            break;
        }
    }
}

impl Connection {
    pub fn subscribers(&mut self, slot: usize, owner: Owner) {
        if slot < 2 {
            self.spawn("YouTube subscribers", 0..0, move |w, a| {
                monitor(w, a, slot, owner)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn response_must_belong_to_local_consent() {
        assert_eq!(
            code("GET /?code=one%2Ftwo&state=abc HTTP/1.1", "abc").as_deref(),
            Some("one/two")
        );
        for url in [
            "/?state=no&code=x",
            "/?code=x",
            "/?state=abc&state=no&code=x",
            "/?state=abc&error=access_denied",
        ] {
            assert!(code(&format!("GET {url} HTTP/1.1"), "abc").is_none());
        }
    }
    #[test]
    fn only_fresh_public_subscriptions_enter_combined_events() {
        let user = |id: &str| json!({"id":id,"subscriberSnippet":{"title":id}});
        let first = json!({"items":[user("existing")]});
        let next = json!({"items":[user("new"),user("existing")]});
        let (api, server) = super::super::fake(vec![(200, first), (200, next)]);
        let mut recent = Recent::default();
        let owner = Owner {
            client: String::new(),
            secret: String::new(),
            refresh: String::new(),
            name: "Channel".into(),
            channel: "UC".into(),
        };
        assert!(recent
            .update(&poll(&api, "fixture").unwrap(), 1, &owner)
            .unwrap()
            .is_empty());
        let list = recent
            .update(&poll(&api, "fixture").unwrap(), 1, &owner)
            .unwrap();
        assert!(matches!(&list[..],[Event::Message(l)] if l.name=="new" && l.source==2));
        for req in server.join().unwrap() {
            assert!(req.contains("myRecentSubscribers=true") && req.contains("subscriberSnippet"));
        }
    }
}
