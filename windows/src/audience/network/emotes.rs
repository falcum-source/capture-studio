//! Static Twitch emotes. Download only IDs present in visible EventSub
//! fragments. A missing, unsupported or slow image leaves its text in chat.
use super::Api;
use crate::audience::{chat::ChatRenderer, Display};
use crossbeam_channel::{bounded, Receiver, Sender};
use std::{collections::VecDeque, io::Read};
use tiny_skia::Pixmap;

fn image(api: &Api, id: &str) -> Option<Pixmap> {
    if id.is_empty()
        || id.len() > 96
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    let url = format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/static/dark/2.0");
    let mut bytes = Vec::new();
    let limit = 128 * 1024;
    api.request("GET", &url)
        .call()
        .ok()?
        .into_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > limit as usize || bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    for offset in [16, 20] {
        let dim = u32::from_be_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?);
        if !(1..=128).contains(&dim) {
            return None;
        }
    }
    Pixmap::decode_png(&bytes).ok()
}

pub struct Emotes {
    requests: Sender<String>,
    results: Receiver<(String, Option<Pixmap>)>,
    recent: VecDeque<String>,
}
impl Emotes {
    pub fn start() -> Option<Self> {
        let (requests, rx) = bounded::<String>(12);
        let (tx, results) = bounded(12);
        std::thread::Builder::new()
            .name("Twitch emotes".into())
            .spawn(move || {
                let Some(api) = Api::new() else {
                    return;
                };
                while let Ok(id) = rx.recv() {
                    let art = image(&api, &id);
                    if tx.send((id, art)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            requests,
            results,
            recent: VecDeque::new(),
        })
    }
    pub fn update(&mut self, display: Option<&Display>, renderer: &mut ChatRenderer) -> bool {
        let mut changed = false;
        for (id, art) in self.results.try_iter() {
            if let Some(bitmap) = art {
                if self.recent.contains(&id) {
                    renderer.images.insert(id, bitmap);
                    changed = true;
                }
            }
        }
        if changed {
            renderer.invalidate();
        }
        if let Some(d) = display.filter(|d| d.chat_style.emotes) {
            for (_, id) in d.messages.iter().flat_map(|l| &l.emotes).take(48) {
                if !self.recent.contains(id) && self.requests.try_send(id.clone()).is_ok() {
                    self.recent.push_back(id.clone());
                    if self.recent.len() > 64 {
                        if let Some(old) = self.recent.pop_front() {
                            renderer.images.remove(&old);
                        }
                    }
                }
            }
        }
        changed
    }
}
