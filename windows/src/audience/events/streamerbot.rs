//! Map Streamer.bot events to the same moderated history and overlay rules
//! used by the direct clients. No raw payloads or remote image URLs survive.
use super::{add_emote, ban, event, number, plain, remove, s, who, Channel, Event};
use crate::audience::Board;
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Feeds {
    broadcasts: [String; 2],
}

fn field<'a>(data: &'a Value, names: &[&str]) -> &'a str {
    names
        .iter()
        .map(|name| s(&data[*name]))
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

impl Feeds {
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
                    if !connected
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
        let tag = s(&packet["event"]["type"]);
        let data = &packet["data"];
        let source = match s(&packet["event"]["source"]) {
            "Twitch" => 0,
            "YouTube" => match self.youtube_slot(data) {
                Some(i) => i,
                None => return,
            },
            _ => return,
        };
        let channel = &mut board.channels[source];
        match (source, tag) {
            (0, "StreamOffline" | "BroadcasterChatDisconnected") | (1.., "BroadcastEnded") => {
                *channel = Channel {
                    count: None,
                    status: "Offline",
                };
                if source != 0 {
                    self.broadcasts[source - 1].clear();
                }
            }
            (0, "BroadcasterChatConnected") | (1.., "BroadcastStarted") => {
                *channel = Channel {
                    count: None,
                    status: "Streamer.bot connected",
                };
            }
            (0, "ViewerCountUpdate") | (1.., "StatisticsUpdated") => {
                // A video view count or a list of present chatters isn't a live audience count.
                let count = if source == 0 {
                    number(&data["viewers"]).or_else(|| number(&data["viewerCount"]))
                } else {
                    number(&data["concurrentViewers"])
                        .or_else(|| number(&data["statistics"]["concurrentViewers"]))
                };
                *channel = Channel {
                    count,
                    status: "Streamer.bot connected",
                };
            }
            _ => {
                if let Some(e) = message(source, tag, data, packet) {
                    channel.status = "Streamer.bot connected";
                    board.apply(e);
                }
            }
        }
    }
}

fn message(source: usize, tag: &str, data: &Value, packet: &Value) -> Option<Event> {
    let m = if data["message"].is_object() {
        &data["message"]
    } else {
        data
    };
    let user = &data["user"];
    let mut uid = field(m, &["from_broadcaster_user_id", "user_id", "userId"]);
    if uid.is_empty() {
        uid = s(&user["id"]);
    }
    let mut id = field(m, &["msgId", "messageId", "eventId", "id"]);
    if id.is_empty() {
        id = field(data, &["eventId", "messageId"]);
    }
    match (source, tag) {
        (0, "ChatCleared") => return Some(Event::Clear(0)),
        (0, "ChatMessageDeleted") | (1.., "MessageDeleted") => {
            let target = field(data, &["targetMessageId", "deletedMessageId"]);
            return remove(
                source,
                &Value::from(if target.is_empty() { id } else { target }),
            );
        }
        (0, "UserBanned" | "UserTimedOut") | (1.., "UserBanned") => {
            let target = field(data, &["target_user_id", "targetUserId"]);
            return ban(
                source,
                &Value::from(if target.is_empty() { uid } else { target }),
            );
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
    let name = if anonymous {
        "Anonymous".into()
    } else if name.is_empty() {
        who(&user["name"])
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
    // Follow, raid and subscription notifications can lack message IDs.
    let fallback;
    if id.is_empty() {
        let stamp = field(packet, &["timeStamp", "timestamp"]);
        if stamp.is_empty() || stamp.len() > 64 {
            return None;
        }
        fallback = format!("{tag}/{stamp}/{name}");
        id = &fallback;
    }
    let mut e = event(source, id, uid, name, alert, s(&m["message"]), true)?;
    if let Event::Message(line) = &mut e {
        line.kind = kind;
        let badge = |name: &str| {
            m["badges"]
                .as_array()
                .into_iter()
                .flatten()
                .take(32)
                .any(|b| s(&b["name"]).eq_ignore_ascii_case(name))
        };
        line.author.supporter = m["subscriber"] == true
            || badge("subscriber")
            || badge("founder")
            || user["isSponsor"] == true
            || matches!(kind, 2 | 7);
        line.author.owner = badge("broadcaster") || user["isOwner"] == true;
        line.author.moderator = badge("moderator") || user["isModerator"] == true;
        line.author.vip = badge("vip");
        line.author.prime = badge("premium");
        line.author.colour = s(&m["color"])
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
