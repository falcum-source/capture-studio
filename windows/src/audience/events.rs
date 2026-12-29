pub(super) mod streamerbot;
use super::{plain, stats::Payment, Channel, Event, Line};
use serde_json::{json, Value};

fn s(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}
fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| s(value).parse().ok())
}
fn super_payment(data: &Value) -> Option<Payment> {
    let details = if data["superChat"].is_object() {
        &data["superChat"]
    } else if data["superSticker"].is_object() {
        &data["superSticker"]
    } else {
        data
    };
    let mut code = s(&details["currency"]);
    if code.is_empty() {
        code = s(&details["currencyCode"]);
    }
    let amount = number(&details["amountMicros"]).or_else(|| {
        let value = &details["amount"];
        let mut text = s(value).trim();
        if text.is_empty() {
            text = s(&details["amountDisplayString"]).trim()
        };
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

fn who(value: &Value) -> String {
    let n = plain(s(value), 60);
    if n.is_empty() {
        "Someone".into()
    } else {
        n
    }
}
fn event(
    source: usize,
    id: &str,
    user: &str,
    name: String,
    alert: String,
    text: &str,
    recent: bool,
) -> Option<Event> {
    let text = plain(text, 320);
    if id.is_empty() || id.len() > 512 || (alert.is_empty() && text.is_empty()) {
        return None;
    }
    Some(Event::Message(Line {
        kind: 0,
        payment: None,
        author: Default::default(),
        emotes: Vec::new(),
        received: std::time::Instant::now(),
        source,
        id: id.into(),
        user: plain(user, 128),
        name,
        alert: plain(&alert, 140),
        text,
        recent,
    }))
}
fn remove(source: usize, val: &Value) -> Option<Event> {
    let id = s(val);
    (!id.is_empty()).then(|| Event::Remove(source, id.into()))
}
fn ban(source: usize, val: &Value) -> Option<Event> {
    let id = s(val);
    (!id.is_empty()).then(|| Event::Ban(source, id.into()))
}

#[derive(Default, Debug)]
pub struct Video {
    pub views: Option<u64>,
    pub owner: String,
    pub channel: Channel,
    pub chat: String,
}
pub fn youtube_streams(body: &Value, ids: &[String]) -> Vec<Video> {
    let mut chats = Vec::new();
    ids.iter()
        .take(2)
        .map(|id| {
            let d = body["items"]
                .as_array()
                .and_then(|list| list.iter().find(|row| &row["id"] == id));
            let Some(video) = d else {
                return Video {
                    channel: Channel {
                        count: None,
                        status: "Check video ID",
                    },
                    ..Default::default()
                };
            };
            let details = &video["liveStreamingDetails"];
            let chat = s(&details["activeLiveChatId"]);
            let ended = !s(&details["actualEndTime"]).is_empty();
            let count = (!ended)
                .then(|| number(&details["concurrentViewers"]))
                .flatten();
            let status = if ended {
                "Ended"
            } else if chat.is_empty() {
                if s(&details["actualStartTime"]).is_empty() && count.is_none() {
                    "Waiting for live"
                } else {
                    "No live chat"
                }
            } else if chats.contains(&chat) {
                "Shared chat"
            } else {
                "Connected"
            };
            let chat = if status == "Connected" && chat.len() <= 1024 {
                chats.push(chat);
                chat.into()
            } else {
                String::new()
            };
            Video {
                views: number(&video["statistics"]["viewCount"]),
                owner: s(&video["snippet"]["channelId"]).into(),
                channel: Channel { count, status },
                chat,
            }
        })
        .collect()
}

#[derive(Debug)]
pub struct Page {
    pub messages: Vec<Event>,
    pub token: String,
    pub interval_ms: u64,
    pub ended: bool,
}
pub fn youtube(body: &Value, source: usize, history: bool) -> Page {
    let mut messages = Vec::new();
    let mut ended = !s(&body["offlineAt"]).is_empty();
    for row in body["items"].as_array().into_iter().flatten().take(200) {
        let snippet = &row["snippet"];
        let author = &row["authorDetails"];
        let name = who(&author["displayName"]);
        let id = s(&row["id"]);
        let user = s(&author["channelId"]);
        let line = |alert: String, text: &str| {
            event(source, id, user, name.clone(), alert, text, !history)
        };
        let amount = |key: &str| plain(s(&snippet[key]["amountDisplayString"]), 36);
        let msg = match s(&snippet["type"]) {
            "textMessageEvent" => line(
                String::new(),
                snippet["textMessageDetails"]["messageText"]
                    .as_str()
                    .unwrap_or_else(|| s(&snippet["displayMessage"])),
            ),
            "superChatEvent" => line(
                format!("sent a {} Super Chat", amount("superChatDetails")),
                s(&snippet["superChatDetails"]["userComment"]),
            ),
            "superStickerEvent" => line(
                format!("sent a {} Super Sticker", amount("superStickerDetails")),
                s(&snippet["superStickerDetails"]["superStickerMetadata"]["altText"]),
            ),
            "fanFundingEvent" => line(
                format!("donated {}", amount("fanFundingEventDetails")),
                s(&snippet["fanFundingEventDetails"]["userComment"]),
            ),
            "newSponsorEvent" => line(
                if snippet["newSponsorDetails"]["isUpgrade"] == true {
                    "upgraded their membership"
                } else {
                    "became a member"
                }
                .into(),
                "",
            ),
            "memberMilestoneChatEvent" => line(
                format!(
                    "celebrated {} months",
                    number(&snippet["memberMilestoneChatDetails"]["memberMonth"]).unwrap_or(1)
                ),
                s(&snippet["memberMilestoneChatDetails"]["userComment"]),
            ),
            "membershipGiftingEvent" => line(
                format!(
                    "gifted {} memberships",
                    number(&snippet["membershipGiftingDetails"]["giftMembershipsCount"])
                        .unwrap_or(1)
                ),
                "",
            ),
            "giftMembershipReceivedEvent" => line("received a membership".into(), ""),
            "giftEvent" => line("sent a gift".into(), s(&snippet["giftDetails"]["giftName"])),
            "messageDeletedEvent" => remove(
                source,
                &snippet["messageDeletedDetails"]["deletedMessageId"],
            ),
            "messageRetractedEvent" => remove(
                source,
                &snippet["messageRetractedDetails"]["retractedMessageId"],
            ),
            "userBannedEvent" => ban(
                source,
                &snippet["userBannedDetails"]["bannedUserDetails"]["channelId"],
            ),
            "tombstone" => remove(source, &row["id"]),
            "chatEndedEvent" => {
                ended = true;
                None
            }
            _ => None,
        };
        if let Some(mut msg) = msg {
            if let Event::Message(line) = &mut msg {
                line.author.supporter = author["isChatSponsor"] == true
                    || s(&snippet["type"]) == "memberMilestoneChatEvent";
                line.author.moderator = author["isChatModerator"] == true;
                line.author.owner = author["isChatOwner"] == true;
                line.payment = match s(&snippet["type"]) {
                    "superChatEvent" => super_payment(&snippet["superChatDetails"]),
                    "superStickerEvent" => super_payment(&snippet["superStickerDetails"]),
                    _ => None,
                };
                line.kind = match s(&snippet["type"]) {
                    "newSponsorEvent" | "memberMilestoneChatEvent" => 7,
                    "membershipGiftingEvent" | "giftMembershipReceivedEvent" | "giftEvent" => 8,
                    "superChatEvent" | "superStickerEvent" | "fanFundingEvent" => 9,
                    _ => 0,
                };
            }
            messages.push(msg);
        }
    }
    let next = s(&body["nextPageToken"]);
    Page {
        messages,
        token: if next.len() <= 4096 {
            next.into()
        } else {
            String::new()
        },
        interval_ms: number(&body["pollingIntervalMillis"])
            .unwrap_or(5000)
            .max(5000),
        ended,
    }
}

// Based on Destinova's StreamAlerts EventSub routes. Request only the
// broadcaster's own channel, and only the events covered by granted scopes.
pub fn subscriptions(user: &str, session: &str, scopes: &[String]) -> Vec<Value> {
    let mut result = Vec::new();
    let mut add = |name: &str, version: &str, condition: Value| {
        result.push(json!({"type":name,"version":version,"condition":condition,
            "transport":{"method":"websocket","session_id":session}}))
    };
    let has = |scope: &str| scopes.iter().any(|v| v == scope);
    if has("user:read:chat") {
        for name in [
            "channel.chat.message",
            "channel.chat.clear",
            "channel.chat.clear_user_messages",
            "channel.chat.message_delete",
        ] {
            add(
                name,
                "1",
                json!({"broadcaster_user_id":user,"user_id":user}),
            )
        }
    }
    add("channel.raid", "1", json!({"to_broadcaster_user_id":user}));
    if has("moderator:read:followers") {
        add(
            "channel.follow",
            "2",
            json!({"broadcaster_user_id":user,"moderator_user_id":user}),
        );
    }
    if has("channel:read:subscriptions") {
        for name in [
            "channel.subscribe",
            "channel.subscription.message",
            "channel.subscription.gift",
        ] {
            add(name, "1", json!({"broadcaster_user_id":user}));
        }
    }
    if has("bits:read") {
        add("channel.cheer", "1", json!({"broadcaster_user_id":user}));
    }
    result
}

pub fn twitch(msg: &Value) -> Option<Event> {
    let meta = &msg["metadata"];
    if meta["message_type"] != "notification" {
        return None;
    }
    let e = &msg["payload"]["event"];
    let name = if e["is_anonymous"] == true {
        "Anonymous".into()
    } else {
        who(&e["user_name"])
    };
    let msg_id = s(&meta["message_id"]);
    let line = |alert: String, text: &str| {
        event(0, msg_id, s(&e["user_id"]), name.clone(), alert, text, true)
    };
    let count = |key: &str| number(&e[key]).unwrap_or(1);
    let tag = s(&meta["subscription_type"]);
    let mut result = match tag {
        "channel.chat.message" => event(
            0,
            s(&e["message_id"]),
            s(&e["chatter_user_id"]),
            who(&e["chatter_user_name"]),
            String::new(),
            s(&e["message"]["text"]),
            true,
        ),
        "channel.chat.message_delete" => remove(0, &e["message_id"]),
        "channel.chat.clear_user_messages" => ban(0, &e["target_user_id"]),
        "channel.chat.clear" => Some(Event::Clear(0)),
        "channel.follow" => line("followed".into(), ""),
        "channel.subscribe" if e["is_gift"] != true => line("subscribed".into(), ""),
        "channel.subscription.gift" => line(format!("gifted {} subscriptions", count("total")), ""),
        "channel.subscription.message" => line(
            format!("subscribed for {} months", count("cumulative_months")),
            s(&e["message"]["text"]),
        ),
        "channel.cheer" => line(format!("cheered {} bits", count("bits")), s(&e["message"])),
        "channel.raid" => event(
            0,
            msg_id,
            s(&e["from_broadcaster_user_id"]),
            who(&e["from_broadcaster_user_name"]),
            format!("raided with {} viewers", count("viewers")),
            "",
            true,
        ),
        _ => None,
    };
    if let Some(Event::Message(line)) = &mut result {
        let badge = |name: &str| {
            e["badges"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|b| b["set_id"] == name)
        };
        line.author.supporter =
            badge("subscriber") || badge("founder") || tag == "channel.subscription.message";
        line.author.owner = badge("broadcaster");
        line.author.moderator = badge("moderator");
        line.author.vip = badge("vip");
        line.author.prime = badge("premium");
        line.author.colour = s(&e["color"])
            .strip_prefix('#')
            .filter(|v| v.len() == 6)
            .and_then(|v| u32::from_str_radix(v, 16).ok());
        for fragment in e["message"]["fragments"]
            .as_array()
            .into_iter()
            .flatten()
            .take(320)
        {
            if fragment["type"] != "emote" || line.emotes.len() >= 16 {
                continue;
            }
            let code = s(&fragment["text"]);
            let id = s(&fragment["emote"]["id"]);
            add_emote(line, code, id);
        }
        line.payment = match tag {
            "channel.cheer" => number(&e["bits"]).and_then(Payment::bits),
            "channel.subscribe" | "channel.subscription.message" => Payment::subs(s(&e["tier"]), 1),
            "channel.subscription.gift" => Payment::subs(s(&e["tier"]), count("total")),
            _ => None,
        };
        line.kind = match tag {
            "channel.follow" => 1,
            "channel.subscribe" | "channel.subscription.message" => 2,
            "channel.subscription.gift" => 3,
            "channel.cheer" => 4,
            "channel.raid" => 5,
            _ => 0,
        };
    }
    result
}

fn add_emote(line: &mut Line, code: &str, id: &str) {
    if line.emotes.len() < 16
        && !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        && !code.is_empty()
        && code.len() <= 80
        && !line.emotes.iter().any(|(c, _)| c == code)
    {
        line.emotes.push((code.into(), id.into()));
    }
}

pub(super) fn tikfinity(packet: &Value) -> Option<Event> {
    if packet["event"] != "chat" {
        return None;
    }
    let data = &packet["data"];
    tiktok(data, data["comment"].as_str()?, &packet["msgId"])
}

pub(super) fn tiktok(data: &Value, comment: &str, fallback_id: &Value) -> Option<Event> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    let field = |key: &str| {
        [&data[key], &data["user"][key]]
            .into_iter()
            .find_map(|v| v.as_str().filter(|s| !s.trim().is_empty()))
    };
    let user = field("uniqueId")
        .or_else(|| field("displayId"))
        .unwrap_or("");
    let name = plain(field("nickname").unwrap_or(user), 60);
    // Some versions omit msgId. Preserve repeated comments from the same user.
    let id = [&data["msgId"], &data["messageId"], fallback_id]
        .into_iter()
        .find_map(|v| match v {
            Value::String(s) if !s.is_empty() && s != "0" && s.len() <= 500 => {
                Some(format!("id-{s}"))
            }
            Value::Number(n) if n.as_u64().is_some_and(|id| id > 0) => Some(format!("id-{n}")),
            _ => None,
        })
        .unwrap_or_else(|| format!("local-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    event(
        super::TIKTOK_CHAT,
        &id,
        user,
        if name.is_empty() {
            "Someone".into()
        } else {
            name
        },
        String::new(),
        comment,
        false,
    )
}
