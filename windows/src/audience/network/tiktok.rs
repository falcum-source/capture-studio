//! Optional public LIVE comments. Do not send TikTok sessions, signed-in
//! browser data or stream credentials to this third-party connector.
use super::{Cancel, Connection, Worker};
use crate::audience::{events::tiktok, TikTokChat, TIKTOK_CHAT};
use std::{sync::Arc, thread, time::Duration};
use tiktok_live_connector_rust::{
    CancellationToken, ConnectionOptions, DeduplicationConfig, DeserializeConfig, Error,
    EulerProvider, Event, TikTokLiveClient, WebcastEvent,
};

pub(super) struct Reader {
    username: String,
    cancel: Cancel,
    connect: CancellationToken,
    handle: thread::JoinHandle<()>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.cancel.stop();
        self.connect.cancel();
        self.handle.thread().unpark();
    }
}

impl Connection {
    /// This worker can stop without interrupting the other platforms.
    pub fn tiktok(&mut self, username: Option<&str>) {
        if self.tiktok.as_ref().map(|r| r.username.as_str()) == username {
            return;
        }
        self.tiktok = None;
        let worker = Worker {
            board: self.board.clone(),
            cancel: Cancel::default(),
        };
        let Some(name) = username else {
            worker.status(TIKTOK_CHAT, "Idle");
            return;
        };
        let Ok(TikTokChat::Username(username)) = TikTokChat::from_username(name) else {
            worker.status(TIKTOK_CHAT, "Check username");
            return;
        };
        worker.status(TIKTOK_CHAT, "Connecting");
        let connect = CancellationToken::new();
        let token = connect.clone();
        let task = worker.clone();
        let user = username.clone();
        match thread::Builder::new()
            .name("TikTok chat".into())
            .spawn(move || {
                run(&task, &user, &token);
            }) {
            Ok(handle) => {
                self.tiktok = Some(Reader {
                    username,
                    cancel: worker.cancel,
                    connect,
                    handle,
                })
            }
            Err(_) => worker.status(TIKTOK_CHAT, "Cannot start"),
        }
    }
}

fn options() -> ConnectionOptions {
    // Pin the public provider. In particular, never inherit an API key or
    // custom signer URL from another tool's environment.
    let provider = EulerProvider {
        base_url: "https://api.eulerstream.com".into(),
        api_key: None,
        authenticated_host: None,
        ..Default::default()
    };
    ConnectionOptions {
        provider: Some(Arc::new(provider)),
        connect_timeout: Duration::from_secs(20),
        command_timeout: Duration::from_secs(3),
        event_capacity: 128,
        process_initial_data: false,
        deserialize_config: DeserializeConfig {
            include_message_types: Some(vec!["WebcastChatMessage".into()]),
            show_base64_on_decode_error: false,
            max_decompressed_size: 4 * 1024 * 1024,
            ..Default::default()
        },
        deduplication: DeduplicationConfig {
            capacity: 256,
            max_bytes: 512 * 1024,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn run(worker: &Worker, user: &str, cancel: &CancellationToken) {
    while !worker.cancel.stopped() {
        // A new broadcast can have a different room ID. Start each attempt
        // with a fresh lookup and release the runtime while waiting offline.
        let Ok(mut client) = TikTokLiveClient::with_options(user, options()) else {
            worker.status(TIKTOK_CHAT, "Check username");
            return;
        };
        let mut events = client.subscribe();
        if let Err(e) = client.connect_with_cancellation(None, cancel) {
            drop(events);
            drop(client);
            let (message, wait) = problem(&e);
            worker.status(TIKTOK_CHAT, message);
            if wait.is_some_and(|delay| worker.cancel.wait(delay)) {
                continue;
            }
            break;
        }
        worker.status(TIKTOK_CHAT, "Waiting for chat");
        while !worker.cancel.stopped() {
            match events.recv_timeout(Duration::from_secs(1)) {
                Ok(Some(Event::Webcast {
                    event: WebcastEvent::Chat,
                    data,
                })) => {
                    if let Some(comment) = chat(&data) {
                        worker.with(|b| {
                            b.channels[TIKTOK_CHAT].status = "Receiving chat";
                            b.apply(comment);
                        });
                    }
                }
                Ok(Some(Event::Webcast {
                    event: WebcastEvent::StreamEnd,
                    ..
                })) => {
                    worker.status(TIKTOK_CHAT, "LIVE ended");
                    let _ = client.disconnect();
                    return;
                }
                Ok(Some(Event::Disconnected { .. })) | Ok(None) => break,
                Err(Error::EventReceiveTimeout | Error::EventLagged { .. }) => {
                    if !client.is_connected() {
                        break;
                    }
                }
                Err(_) => break,
                Ok(Some(_)) => {}
            }
        }
        let _ = client.disconnect();
        drop(events);
        drop(client);
        worker.status(TIKTOK_CHAT, "Reconnecting");
        if !worker.cancel.wait(Duration::from_secs(15)) {
            break;
        }
    }
}

fn chat(data: &serde_json::Value) -> Option<crate::audience::Event> {
    tiktok(data, data["content"].as_str()?, &data["common"]["msgId"])
}

// Never display network response text or URLs in the studio.
fn problem(error: &Error) -> (&'static str, Option<Duration>) {
    match error {
        Error::Composite { causes, route } => {
            // Room lookup may wrap a rate limit or permission failure.
            if let Some(e) = causes
                .iter()
                .filter(|e| matches!(e, Error::RateLimit { .. }))
                .max_by_key(|e| match e {
                    Error::RateLimit { retry_after, .. } => *retry_after,
                    _ => Duration::ZERO,
                })
            {
                return problem(e);
            }
            if causes.iter().any(|e| {
                matches!(
                    e,
                    Error::PremiumFeature(_)
                        | Error::SignApi {
                            status: 401..=403,
                            ..
                        }
                )
            }) {
                return ("Access unavailable", None);
            }
            if route == "fetchRoomId" {
                ("Checking for LIVE", Some(Duration::from_secs(60)))
            } else {
                ("Retrying chat", Some(Duration::from_secs(45)))
            }
        }
        Error::UserOffline => ("Waiting for LIVE", Some(Duration::from_secs(45))),
        Error::RateLimit { retry_after, .. } => (
            "Chat rate limited",
            ((*retry_after) <= Duration::from_secs(86400))
                .then_some((*retry_after).max(Duration::from_secs(60))),
        ),
        Error::PremiumFeature(_)
        | Error::SignApi {
            status: 401..=403, ..
        } => ("Access unavailable", None),
        Error::InvalidUniqueId(_) => ("Check username", None),
        Error::Cancelled => ("Idle", None),
        _ if error.is_retryable() => ("Retrying chat", Some(Duration::from_secs(30))),
        _ => ("Chat unavailable", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audience::{Board, Options};
    use serde_json::json;
    use std::time::Instant;
    use tiktok_live_connector_rust::protocol::{
        deserialize_message_with_config, serialize_message,
    };

    #[test]
    fn public_live_reader_decodes_comments_without_playing_history_or_leaking_to_video() {
        let options = options();
        assert!(!options.authenticate_ws && !options.process_initial_data);
        assert!(options.session.is_none() && options.oauth_token.is_none());
        assert!(options.sign_api_key.is_none());
        let schema = "WebcastChatMessage";
        assert!(options.deserialize_config.includes(schema));
        for other in [
            "WebcastLikeMessage",
            "WebcastGiftMessage",
            "WebcastMemberMessage",
        ] {
            assert!(!options.deserialize_config.includes(other));
        }

        let bytes = serialize_message(
            schema,
            &json!({
                "common": {"msgId": "1234567899876543210"},
                "user":{"displayId":"viewer_1","nickname":"Kit"},
                "content":"hello\nfrom TikTok"
            }),
        )
        .unwrap();
        let data =
            deserialize_message_with_config(schema, &bytes, &options.deserialize_config).unwrap();
        let mut board = Board::default();
        for _ in 0..2 {
            board.apply(chat(&data).unwrap());
        }
        assert_eq!(board.chat.len(), 1);
        let line = &board.chat[0];
        assert_eq!(line.name, "Kit");
        assert_eq!(line.text, "hello from TikTok");
        assert_eq!(line.source, TIKTOK_CHAT);
        assert!(!line.moderatable());
        assert!(board
            .display(
                Options {
                    chat: true,
                    ..Default::default()
                },
                false,
                Instant::now()
            )
            .is_none());
        assert!(chat(&json!({"content":"  "})).is_none());
        assert!(chat(&json!({"nickname":"no comment"})).is_none());
        board.apply(chat(&json!({"user":{"displayId":"viewer_2"},"content":"hi"})).unwrap());
        assert_eq!(board.chat.back().unwrap().name, "viewer_2");
    }

    #[test]
    fn public_chat_respects_provider_backoff_and_does_not_retry_access_denials() {
        assert_eq!(
            problem(&Error::UserOffline),
            ("Waiting for LIVE", Some(Duration::from_secs(45)))
        );
        assert_eq!(
            problem(&Error::PremiumFeature("sensitive".into())),
            ("Access unavailable", None)
        );
        let delay = Duration::from_secs(305);
        let limit = Error::RateLimit {
            retry_after: delay,
            reset_time_ms: None,
            message: "private".into(),
            request_id: None,
            agent_id: None,
        };
        assert_eq!(problem(&limit), ("Chat rate limited", Some(delay)));
        let wrapped = Error::Composite {
            route: "fetchRoomId".into(),
            causes: vec![limit],
        };
        assert_eq!(problem(&wrapped), ("Chat rate limited", Some(delay)));
        let mut connection = Connection::default();
        connection.tiktok(Some("https://example.org"));
        assert!(connection.tiktok.is_none());
        assert_eq!(
            connection.board.lock().unwrap().channels[TIKTOK_CHAT].status,
            "Check username"
        );
    }
}
