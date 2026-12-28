//! Map Streamer.bot events to the same moderated history and overlay rules
//! used by the direct clients. No raw payloads or remote image URLs survive.
use super::{add_emote, event, number, plain, s, Channel, Event};
use crate::audience::{stats::Payment, Board};
use serde_json::Value;
use std::{
    borrow::Cow,
    sync::atomic::{AtomicU64, Ordering},
};

const WAITING: &str = "Waiting for chat";
const RECEIVING: &str = "Receiving chat";
const UNAVAILABLE: &str = "Chat subscription missing";

#[derive(Default)]
pub(crate) struct Feeds {
    broadcasts: [String; 2],
    chat: [Option<&'static str>; 3],
}

fn field<'a>(data: &'a Value, names: &[&str]) -> &'a str {
    names
        .iter()
        .map(|name| s(&data[*name]))
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

fn identifier<'a>(data: &'a Value, names: &[&str]) -> Option<Cow<'a, str>> {
    names.iter().find_map(|name| match &data[*name] {
        Value::String(v) if !v.is_empty() => Some(Cow::Borrowed(v.as_str())),
        Value::Number(v) if v.is_u64() => Some(Cow::Owned(v.to_string())),
        _ => None,
    })
}

// Older Twitch packets nest message.message, newer ones send text and user
// alongside each other. Only use public message content, never a raw packet.
fn message_text<'a>(data: &'a Value, m: &'a Value) -> Cow<'a, str> {
    let text = [s(&m["message"]), s(&m["text"]), s(&data["text"])]
        .into_iter()
        .find(|t| !t.trim().is_empty());
    if let Some(text) = text {
        return Cow::Borrowed(text);
    }
    let Some(parts) = m["parts"].as_array().or_else(|| data["parts"].as_array()) else {
        return Cow::Borrowed("");
    };
    Cow::Owned(
        parts
            .iter()
            .take(320)
            .flat_map(|p| s(&p["text"]).chars())
            .take(320)
            .collect(),
    )
}

impl Feeds {
    pub(crate) fn subscribed(&mut self, board: &mut Board, events: &Value) {
        for (i, (platform, tag)) in [("Twitch", "ChatMessage"), ("YouTube", "Message")]
            .into_iter()
            .enumerate()
        {
            if let Some(events) = events.as_object() {
                let accepted = events.iter().any(|(key, types)| {
                    key.eq_ignore_ascii_case(platform)
                        && types.as_array().is_some_and(|tags| {
                            tags.iter()
                                .any(|v| s(v).eq_ignore_ascii_case(tag) || v == "*")
                        })
                });
                if !accepted {
                    self.chat[i].get_or_insert(UNAVAILABLE);
                }
            }
            board.channels[i].status = self.chat[i].unwrap_or(WAITING);
        }
        board.channels[2].status = self.chat[2].unwrap_or("Waiting for a second feed");
    }

    fn youtube_slot(&mut self, data: &Value) -> Option<usize> {
        let mut id = field(data, &["broadcastId", "videoId"]);
        if id.is_empty() {
            id = s(&data["broadcast"]["id"]);
        }
        // Channel-wide events (e.g. NewSubscriber) don't identify a stream.
        if id.is_empty() {
            return Some(1);
        }
        if id.len() > 128 {
            return None;
        }
        let i = self
            .broadcasts
            .iter()
            .position(|v| v == id)
            .or_else(|| self.broadcasts.iter().position(String::is_empty))?;
        if self.broadcasts[i].is_empty() {
            self.broadcasts[i] = id.to_owned();
        }
        Some(i + 1)
    }

    pub(crate) fn apply(&mut self, board: &mut Board, packet: &Value) {
        if packet["id"] == "accounts" && packet["status"] == "ok" {
            if let Some(connected) = packet["connected"].as_array() {
                for (i, platform) in ["twitch", "youtube"].iter().enumerate() {
                    if self.chat[i].is_none()
                        && !connected
                            .iter()
                            .any(|v| s(v).eq_ignore_ascii_case(platform))
                    {
                        board.channels[i] = Channel {
                            count: None,
                            status: "Sign in via Streamer.bot",
                        };
                    }
                }
            }
            return;
        }
        let data = &packet["data"];
        let platform = s(&packet["event"]["source"]);
        let source = if platform.eq_ignore_ascii_case("Twitch") {
            0
        } else if platform.eq_ignore_ascii_case("YouTube") {
            match self.youtube_slot(data) {
                Some(i) => i,
                None => return,
            }
        } else {
            return;
        };
        let tag = s(&packet["event"]["type"]);
        let chat_tag = if source == 0 {
            "ChatMessage"
        } else {
            "Message"
        };
        let chat = tag.eq_ignore_ascii_case(chat_tag);
        let tag = if chat { chat_tag } else { tag };
        let channel = &mut board.channels[source];
        match (source, tag) {
            (0, "StreamOffline" | "BroadcasterChatDisconnected") | (1.., "BroadcastEnded") => {
                *channel = Channel {
                    count: None,
                    status: "Offline",
                };
                if source != 0 {
                    self.broadcasts[source - 1].clear();
                    board.history.views[source - 1] = None;
                }
                if self.chat[source] != Some(UNAVAILABLE) {
                    self.chat[source] = None;
                }
            }
            (0, "BroadcasterChatConnected") | (1.., "BroadcastStarted") => {
                *channel = Channel {
                    count: None,
                    status: self.chat[source].unwrap_or(WAITING),
                };
            }
            (0, "ViewerCountUpdate") | (1.., "StatisticsUpdated") => {
                if source != 0 {
                    if let Some(views) = number(&data["viewCount"])
                        .or_else(|| number(&data["statistics"]["viewCount"]))
                    {
                        board.history.views[source - 1] = Some(views);
                    }
                }
                // A video view count or a list of present chatters isn't a live audience count.
                let count = if source == 0 {
                    number(&data["viewers"]).or_else(|| number(&data["viewerCount"]))
                } else {
                    number(&data["concurrentViewers"])
                        .or_else(|| number(&data["statistics"]["concurrentViewers"]))
                };
                *channel = Channel {
                    count,
                    status: self.chat[source].unwrap_or(WAITING),
                };
            }
            _ => {
                let parsed = message(source, tag, data, packet);
                if chat {
                    let status = match &parsed {
                        Some(Event::Message(line)) if !line.text.is_empty() => RECEIVING,
                        _ => "Unreadable chat message",
                    };
                    self.chat[source] = Some(status);
                    channel.status = status;
                }
                if let Some(e) = parsed {
                    board.apply(e);
                }
            }
        }
    }
}

fn super_payment(data: &Value) -> Option<Payment> {
    let details = if data["superChat"].is_object() {
        &data["superChat"]
    } else if data["superSticker"].is_object() {
        &data["superSticker"]
    } else {
        data
    };
    let mut code = field(details, &["currency", "currencyCode"]);
    let amount = number(&details["amountMicros"]).or_else(|| {
        let value = &details["amount"];
        let mut text = field(details, &["amount", "amountDisplayString"]).trim();
        if code.is_empty() {
            for (symbol, currency) in [("$", "USD"), ("€", "EUR"), ("£", "GBP")] {
                if text.starts_with(symbol) {
                    code = currency;
                    break;
                }
            }
            if let Some((prefix, _)) = text.split_once(' ') {
                if prefix.len() == 3 && prefix.bytes().all(|b| b.is_ascii_alphabetic()) {
                    code = prefix;
                }
            }
        }
        text = text
            .trim_start_matches(code)
            .trim_start_matches(['$', '€', '£'])
            .trim();
        let units = value.as_f64().or_else(|| text.parse().ok())?;
        (units.is_finite() && units > 0.).then(|| (units * 1_000_000.).round() as u64)
    })?;
    Payment::youtube(code, amount)
}

fn message(source: usize, tag: &str, data: &Value, packet: &Value) -> Option<Event> {
    let m = if data["message"].is_object() {
        &data["message"]
    } else {
        data
    };
    let user = if m["user"].is_object() {
        &m["user"]
    } else {
        &data["user"]
    };
    let uid = identifier(m, &["from_broadcaster_user_id", "user_id", "userId"])
        .or_else(|| identifier(user, &["id"]));
    let keys = &["msgId", "messageId", "message_id", "eventId", "id"];
    let id = identifier(m, keys).or_else(|| identifier(data, keys));
    match (source, tag) {
        (0, "ChatCleared") => return Some(Event::Clear(0)),
        (0, "ChatMessageDeleted") | (1.., "MessageDeleted") => {
            let target = identifier(data, &["targetMessageId", "deletedMessageId"]).or(id)?;
            return Some(Event::Remove(source, target.into_owned()));
        }
        (0, "UserBanned" | "UserTimedOut") | (1.., "UserBanned") => {
            let target = identifier(data, &["target_user_id", "targetUserId"]).or(uid)?;
            return Some(Event::Ban(source, target.into_owned()));
        }
        _ => {}
    }
    let anonymous = m["isAnonymous"] == true || data["is_anonymous"] == true;
    let name = field(
        m,
        &[
            "from_broadcaster_user_name",
            "displayName",
            "user_name",
            "userName",
            "username",
        ],
    );
    let name = [
        name,
        field(user, &["display", "displayName", "name", "login"]),
        field(data, &["displayName", "userName", "username"]),
    ]
    .into_iter()
    .find(|v| !v.trim().is_empty())
    .unwrap_or("Someone");
    let name = if anonymous {
        "Anonymous".into()
    } else {
        plain(name, 60)
    };
    let count = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| number(&m[*k]).or_else(|| number(&data[*k])))
    };
    let (kind, alert) = match (source, tag) {
        (0, "ChatMessage") if count(&["bits"]).is_some_and(|n| n > 0) => {
            (4, format!("cheered {} bits", count(&["bits"])?))
        }
        (0, "ChatMessage") | (1.., "Message") => (0, String::new()),
        (0, "Follow") => (1, "followed".into()),
        (0, "Sub") => (2, "subscribed".into()),
        (0, "ReSub") => (
            2,
            count(&["cumulativeMonths", "months"]).map_or_else(
                || "resubscribed".into(),
                |n| format!("subscribed for {n} months"),
            ),
        ),
        (0, "GiftSub") if data["fromSubBomb"] != true => (3, "gifted a subscription".into()),
        (0, "GiftBomb") => (
            3,
            format!(
                "gifted {} subscriptions",
                count(&["gifts", "subBombCount", "count"])?
            ),
        ),
        (0, "Cheer") => (4, format!("cheered {} bits", count(&["bits"])?)),
        (0, "Raid") => (5, format!("raided with {} viewers", count(&["viewers"])?)),
        (1.., "NewSubscriber") => (6, "subscribed".into()),
        (1.., "NewSponsor") => (7, "became a member".into()),
        (1.., "MemberMileStone") => (7, format!("celebrated {} months", count(&["months"])?)),
        (1.., "MembershipGift") => (8, format!("gifted {} memberships", count(&["count"])?)),
        (1.., "GiftMembershipReceived") => (8, "received a membership".into()),
        (1.., "SuperChat" | "SuperSticker") => {
            let amount = plain(field(data, &["amount", "amountDisplayString"]), 36);
            let item = if tag == "SuperChat" {
                "Super Chat"
            } else {
                "Super Sticker"
            };
            (9, format!("sent a {amount} {item}"))
        }
        _ => return None,
    };
    // Broadcaster loopback can lack a server ID. Use a unique local ID in
    // that case, even for two messages from one user in the same second.
    let id = if let Some(id) =
        id.filter(|v| !matches!(v.as_ref(), "0" | "00000000-0000-0000-0000-000000000000"))
    {
        id
    } else if matches!((source, tag), (0, "ChatMessage") | (1.., "Message")) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Cow::Owned(format!(
            "local-chat/{}",
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    } else {
        // Deduplicate notifications that have only a timestamp.
        let stamp = field(packet, &["timeStamp", "timestamp"]);
        if stamp.is_empty() || stamp.len() > 64 {
            return None;
        }
        Cow::Owned(format!("{tag}/{stamp}/{name}"))
    };
    let mut e = event(
        source,
        &id,
        uid.as_deref().unwrap_or_default(),
        name,
        alert,
        &message_text(data, m),
        true,
    )?;
    if let Event::Message(line) = &mut e {
        line.kind = kind;
        let tier = field(data, &["tier", "subTier"]);
        line.payment = match kind {
            2 => Payment::subs(tier, 1),
            3 => Payment::subs(
                tier,
                count(&["gifts", "subBombCount", "count"]).unwrap_or(1),
            ),
            4 => count(&["bits"]).and_then(Payment::bits),
            9 => super_payment(data),
            _ => None,
        };
        let badge = |name: &str| {
            m["badges"]
                .as_array()
                .or_else(|| user["badges"].as_array())
                .into_iter()
                .flatten()
                .take(32)
                .any(|b| s(&b["name"]).eq_ignore_ascii_case(name))
        };
        line.author.supporter = m["subscriber"] == true
            || user["subscribed"] == true
            || badge("subscriber")
            || badge("founder")
            || user["isSponsor"] == true
            || matches!(kind, 2 | 7);
        line.author.owner = badge("broadcaster")
            || user["isOwner"] == true
            || s(&user["role"]).eq_ignore_ascii_case("broadcaster");
        line.author.moderator = badge("moderator") || user["isModerator"] == true;
        line.author.vip = badge("vip");
        line.author.prime = badge("premium");
        line.author.colour = m["color"]
            .as_str()
            .unwrap_or_else(|| s(&user["color"]))
            .strip_prefix('#')
            .filter(|v| v.len() == 6)
            .and_then(|v| u32::from_str_radix(v, 16).ok());
        if source == 0 {
            for emote in m["emotes"].as_array().into_iter().flatten().take(32) {
                let id = s(&emote["imageUrl"])
                    .strip_prefix("https://static-cdn.jtvnw.net/emoticons/v2/")
                    .and_then(|v| v.split('/').next())
                    .unwrap_or_else(|| s(&emote["id"]));
                add_emote(line, s(&emote["name"]), id);
            }
        }
    }
    Some(e)
}
