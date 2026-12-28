//! One explicit action per request. Never retry a write on uncertain delivery.
use super::{
    json,
    subscribers::{self, Owner},
    twitch, value, Api, Failure, Login, Result,
};
use crate::audience::controls::{Moderation, Operation, Request};
use serde_json::json;

impl Request {
    pub fn execute(
        &self,
        login: Option<Login>,
        owner: Option<Owner>,
    ) -> std::result::Result<(), &'static str> {
        let api = Api::new().ok_or("Secure connection unavailable.")?;
        let result = if self.source == 0 {
            self.twitch(&api, &login.ok_or("Reconnect Twitch.")?)
        } else {
            self.youtube(&api, &owner.ok_or("Link this YouTube owner.")?)
        };
        result.map_err(|e| match e {
            Failure::Limit => "Rate limit reached.",
            Failure::Expired | Failure::Denied => "Denied. Check chat permissions.",
            Failure::Invalid => "Chat or account changed.",
            _ => "Check connection and chat.",
        })?;
        self.applied();
        Ok(())
    }
    fn twitch(&self, api: &Api, login: &Login) -> Result<()> {
        if login.user != self.destination || !self.current() {
            return Err(Failure::Invalid);
        }
        let channel = &login.user;
        let moderator = |method, url| {
            twitch::authorised(api, login, method, url)
                .query("broadcaster_id", channel)
                .query("moderator_id", channel)
        };
        match &self.operation {
            Operation::Send(text) => {
                let body = json(
                    twitch::authorised(
                        api,
                        login,
                        "POST",
                        "https://api.twitch.tv/helix/chat/messages",
                    )
                    .send_json(
                        json!({"broadcaster_id":channel,"sender_id":channel,"message":text}),
                    ),
                )?;
                if body["data"][0]["is_sent"] != true {
                    return Err(Failure::Denied);
                }
            }
            Operation::Moderate(line, action) => {
                if line.user == *channel {
                    return Err(Failure::Denied);
                }
                if *action == Moderation::Delete {
                    delete(
                        moderator("DELETE", "https://api.twitch.tv/helix/moderation/chat")
                            .query("message_id", &line.id),
                    )?;
                } else {
                    let mut data = json!({"user_id":line.user});
                    if let Moderation::Timeout(seconds) = action {
                        data["duration"] = json!(seconds)
                    }
                    json(
                        moderator("POST", "https://api.twitch.tv/helix/moderation/bans")
                            .send_json(json!({"data":data})),
                    )?;
                }
            }
        }
        Ok(())
    }

    fn youtube(&self, api: &Api, owner: &Owner) -> Result<()> {
        if owner.channel.is_empty()
            || !self
                .board
                .lock()
                .is_ok_and(|b| b.owners[self.source - 1] == owner.channel)
        {
            return Err(Failure::Invalid);
        }
        let grant = subscribers::access(api, owner)?;
        let token = value(&grant, "access_token")?;
        if !self.current() {
            return Err(Failure::Invalid);
        }
        let chat = &self.destination;
        let request = |method, url| {
            api.request(method, url)
                .set("Authorization", &format!("Bearer {token}"))
        };
        const MESSAGES: &str = "https://youtube.googleapis.com/youtube/v3/liveChat/messages";
        match &self.operation {
            Operation::Send(text) => {
                let payload = json!({"snippet":{
                    "liveChatId": chat,
                    "type": "textMessageEvent",
                    "textMessageDetails": {"messageText": text}
                }});
                json(
                    request("POST", MESSAGES)
                        .query("part", "snippet")
                        .send_json(payload),
                )?;
            }
            Operation::Moderate(line, action) => {
                if line.user == owner.channel {
                    return Err(Failure::Denied);
                }
                if *action == Moderation::Delete {
                    delete(request("DELETE", MESSAGES).query("id", &line.id))?;
                } else {
                    let mut snippet = json!({"liveChatId":chat,"type":"permanent","bannedUserDetails":{"channelId":line.user}});
                    if let Moderation::Timeout(seconds) = action {
                        snippet["type"] = json!("temporary");
                        snippet["banDurationSeconds"] = json!(seconds);
                    }
                    json(
                        request(
                            "POST",
                            "https://youtube.googleapis.com/youtube/v3/liveChat/bans",
                        )
                        .query("part", "snippet")
                        .send_json(json!({"snippet":snippet})),
                    )?;
                }
            }
        }
        Ok(())
    }
}

fn delete(request: ureq::Request) -> Result<()> {
    match request.call() {
        Ok(r) if r.status() == 204 => Ok(()),
        Err(ureq::Error::Status(429, _)) => Err(Failure::Limit),
        Err(ureq::Error::Transport(_)) => Err(Failure::Network),
        _ => Err(Failure::Denied),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audience::{
        network::{fake, Shared},
        Event, Line,
    };

    fn request(source: usize, action: Option<Moderation>) -> Request {
        let board = Shared::default();
        let destination = if source == 0 { "42" } else { "live-chat" }.to_owned();
        let operation = {
            let mut b = board.lock().unwrap();
            b.destinations[source] = destination.clone();
            b.owners[0] = "UCowner".into();
            let line = Line {
                source,
                user: "88".into(),
                id: "message-1".into(),
                alert: String::new(),
                ..Line::example()
            };
            b.apply(Event::Message(line));
            if let Some(action) = action {
                Operation::Moderate(b.chat[0].clone(), action)
            } else {
                Operation::Send("hello".into())
            }
        };
        Request {
            source,
            destination,
            operation,
            board,
        }
    }
    #[test]
    fn twitch_routes_confirmed_writes_and_never_resends_dropped_messages() {
        let login:Login=serde_json::from_value(json!({"name":"test","client":"client","access":"access","refresh":"refresh","user":"42"})).unwrap();
        let (api, server) = fake(vec![
            (200, json!({"data":[{"is_sent":true}]})),
            (200, json!({})),
            (200, json!({})),
            (204, json!(null)),
            (200, json!({"data":[{"is_sent":false}]})),
        ]);
        for action in [
            None,
            Some(Moderation::Timeout(60)),
            Some(Moderation::Ban),
            Some(Moderation::Delete),
        ] {
            let req = request(0, action);
            req.twitch(&api, &login).unwrap();
            req.applied();
            assert_eq!(req.board.lock().unwrap().chat.is_empty(), action.is_some());
        }
        assert_eq!(request(0, None).twitch(&api, &login), Err(Failure::Denied));
        let reqs = server.join().unwrap();
        assert!(
            reqs[0].contains("POST /helix/chat/messages")
                && reqs[0].contains(r#""sender_id":"42""#)
        );
        assert!(
            reqs[1].contains("moderation/bans?broadcaster_id=42&moderator_id=42")
                && reqs[1].contains(r#""duration":60"#)
        );
        assert!(reqs[2].contains(r#""user_id":"88""#) && !reqs[2].contains("duration"));
        assert!(
            reqs[3].contains("DELETE /helix/moderation/chat?")
                && reqs[3].contains("message_id=message-1")
        );
    }

    #[test]
    fn youtube_authenticates_the_matching_slot_and_checks_for_stale_targets() {
        let owner:Owner=serde_json::from_value(json!({"name":"test","client":"client","secret":"secret","refresh":"refresh","channel":"UCowner"})).unwrap();
        let token = (200, json!({"access_token":"access"}));
        let (api, server) = fake(vec![
            token.clone(),
            (200, json!({})),
            token.clone(),
            (200, json!({})),
            token.clone(),
            (204, json!(null)),
            token,
            (403, json!({"error":{"code":403}})),
        ]);
        let wrong = request(2, Some(Moderation::Ban));
        assert_eq!(wrong.youtube(&api, &owner), Err(Failure::Invalid));
        let req = request(1, Some(Moderation::Timeout(600)));
        req.youtube(&api, &owner).unwrap();
        request(1, None).youtube(&api, &owner).unwrap();
        request(1, Some(Moderation::Delete))
            .youtube(&api, &owner)
            .unwrap();
        let rejected = request(1, Some(Moderation::Ban));
        assert_eq!(rejected.youtube(&api, &owner), Err(Failure::Denied));
        assert_eq!(rejected.board.lock().unwrap().chat.len(), 1);
        req.board.lock().unwrap().destinations[1].clear();
        assert!(!req.current());
        let reqs = server.join().unwrap();
        assert!(reqs[1].contains("POST /youtube/v3/liveChat/bans?part=snippet"));
        assert!(
            reqs[1].contains(r#""banDurationSeconds":600"#)
                && reqs[1].contains(r#""channelId":"88""#)
        );
        assert!(
            reqs[3].contains(r#""liveChatId":"live-chat""#) && reqs[3].contains("textMessageEvent")
        );
        assert!(reqs[5].contains("DELETE /youtube/v3/liveChat/messages?id=message-1"));
        assert!(reqs[7].contains(r#""type":"permanent""#));
    }
}
