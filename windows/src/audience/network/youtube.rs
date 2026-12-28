use super::{json, Api, Failure, Result, Worker};
use crate::audience::{youtube, youtube_streams, Page, Video};
use std::time::{Duration, Instant};

fn streams(api: &Api, ids: &[String], key: &str) -> Result<Vec<Video>> {
    let request = api
        .request("GET", "https://youtube.googleapis.com/youtube/v3/videos")
        .query("part", "liveStreamingDetails,snippet,statistics")
        .query(
            "fields",
            "items(id,snippet(channelId),statistics(viewCount),liveStreamingDetails)",
        )
        .query("id", &ids.join(","))
        .set("X-Goog-Api-Key", key);
    let response = json(request.call())?;
    if !response["items"].is_array() {
        return Err(Failure::Invalid);
    }
    Ok(youtube_streams(&response, ids))
}

struct Cursor {
    id: String,
    next: String,
    due: Instant,
    problem: Option<&'static str>,
    ended: bool,
}
impl Cursor {
    fn new(id: String) -> Self {
        Self {
            id,
            next: String::new(),
            due: Instant::now(),
            problem: None,
            ended: false,
        }
    }
    fn read(&self, api: &Api, slot: usize, key: &str) -> Result<Page> {
        let mut request=api.request("GET","https://youtube.googleapis.com/youtube/v3/liveChat/messages")
            .query("part","id,snippet,authorDetails")
            .query("maxResults","200")
            .query("liveChatId",&self.id)
            .query("fields","items(id,snippet,authorDetails(channelId,displayName,isChatSponsor,isChatModerator,isChatOwner)),nextPageToken,pollingIntervalMillis,offlineAt")
            .set("X-Goog-Api-Key",key);
        if !self.next.is_empty() {
            request = request.query("pageToken", &self.next);
        }
        let reply = json(request.call())?;
        let page = youtube(&reply, slot, self.next.is_empty());
        if page.token.is_empty() && !page.ended {
            return Err(Failure::Invalid);
        }
        Ok(page)
    }
    fn poll(&mut self, worker: &Worker, api: &Api, slot: usize, key: &str) {
        if self.id.is_empty() || self.ended || Instant::now() < self.due {
            return;
        }
        match self.read(api, slot, key) {
            Ok(page) => {
                self.due = Instant::now()
                    .checked_add(Duration::from_millis(page.interval_ms))
                    .unwrap_or_else(|| Instant::now() + Duration::from_secs(86400));
                self.ended = page.ended;
                self.problem = page.ended.then_some("Ended");
                self.next = page.token;
                worker.with(|b| {
                    b.channels[slot].status = self.problem.unwrap_or("Connected");
                    if self.ended {
                        b.channels[slot].count = None;
                        b.destinations[slot].clear();
                    }
                    for msg in page.messages {
                        b.apply(msg);
                    }
                });
            }
            Err(e) => {
                let (message, seconds) = match e {
                    Failure::Denied | Failure::Expired => ("Check chat access", 90),
                    Failure::Limit => ("Quota reached", 300),
                    _ => ("Retrying chat", 15),
                };
                self.problem = Some(message);
                self.due = Instant::now() + Duration::from_secs(seconds);
                worker.with(|b| b.channels[slot].status = message);
            }
        }
    }
}

pub(super) fn run(worker: Worker, api: Api, mut ids: Vec<String>, key: String) {
    ids.truncate(2);
    let mut cursors: Vec<_> = ids.iter().map(|_| Cursor::new(String::new())).collect();
    let mut refresh = Instant::now();
    loop {
        if worker.cancel.stopped() {
            return;
        }
        if Instant::now() >= refresh {
            match streams(&api, &ids, &key) {
                Ok(results) => {
                    for (n, (cursor, v)) in cursors.iter_mut().zip(results).enumerate() {
                        if cursor.id != v.chat {
                            *cursor = Cursor::new(v.chat);
                        }
                        worker.with(|b| {
                            b.owners[n] = v.owner;
                            b.history.views[n] = v.views;
                            if b.destinations[n + 1] != cursor.id {
                                if !b.destinations[n + 1].is_empty() {
                                    b.apply(crate::audience::Event::Clear(n + 1));
                                }
                                b.destinations[n + 1].clone_from(&cursor.id);
                            }
                            b.channels[n + 1] = v.channel;
                            if let Some(status) = cursor.problem {
                                b.channels[n + 1].status = status;
                            }
                        });
                    }
                    refresh = Instant::now() + Duration::from_secs(30);
                }
                Err(e) => {
                    let (msg, delay) = match e {
                        Failure::Denied | Failure::Expired => ("Check API key", 120),
                        Failure::Limit => ("Quota reached", 300),
                        _ => ("Reconnecting", 20),
                    };
                    refresh = Instant::now() + Duration::from_secs(delay);
                    for i in 1..=ids.len() {
                        worker.status(i, msg)
                    }
                    if !worker.cancel.wait(Duration::from_secs(delay)) {
                        return;
                    }
                    continue;
                }
            }
        }
        let mut next = refresh;
        for (n, cursor) in cursors.iter_mut().enumerate() {
            if worker.cancel.stopped() {
                return;
            }
            cursor.poll(&worker, &api, n + 1, &key);
            if !cursor.id.is_empty() && !cursor.ended {
                next = next.min(cursor.due);
            }
        }
        if !worker
            .cancel
            .wait(next.saturating_duration_since(Instant::now()))
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    #[test]
    fn loopback_google_requests_advance_the_cursor_and_wait() {
        let data: Value =
            serde_json::from_str(include_str!("../../../../fixtures/audience.json")).unwrap();
        let (api, server) = super::super::fake(vec![
            (200, data["videos"].clone()),
            (200, data["youtube"].clone()),
            (
                200,
                json!({"items":[],"nextPageToken":"next","pollingIntervalMillis":300}),
            ),
            (
                403,
                json!({"error":{"errors":[{"reason":"quotaExceeded"}]}}),
            ),
        ]);
        let worker = Worker {
            cancel: Default::default(),
            board: Default::default(),
        };
        let ids = vec!["abcdefghijk".into(), "zzzzzzzzzzz".into()];
        let key = "private-google-key";
        let result = streams(&api, &ids, key).unwrap();
        let mut cursor = Cursor::new(result[0].chat.clone());
        let start = Instant::now();
        cursor.poll(&worker, &api, 1, key);
        assert!(cursor.due >= start + Duration::from_millis(6890));
        cursor.poll(&worker, &api, 1, key);
        assert_eq!(cursor.next, "continue-x");
        cursor.due = Instant::now();
        cursor.poll(&worker, &api, 1, key);
        assert_eq!(cursor.next, "next");
        assert_eq!(worker.board.lock().unwrap().alerts.len(), 7);
        cursor.due = Instant::now();
        cursor.poll(&worker, &api, 1, key);
        assert_eq!(cursor.problem, Some("Quota reached"));
        let requests = server.join().unwrap();
        assert!(requests[0].contains("/youtube/v3/videos?"));
        assert!(requests[1].contains("liveChatId=first"));
        assert!(requests[2].contains("pageToken=continue-x"));
        assert!(requests
            .iter()
            .all(|req| req.contains(key) && !req.lines().next().unwrap().contains(key)));
    }
}
