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
                json(request("POST",MESSAGES).query("part","snippet").send_json(json!({"snippet":{
                    "liveChatId":chat,"type":"textMessageEvent","textMessageDetails":{"messageText":text}
                }})))?;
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
