//! Windows account storage and a frame-paced, single-slot overlay producer.
use crate::{capture::State, secrets};
use capture_studio::audience::{
    network::{Connection, Login, Shared},
    AlertRenderer, Channel, OverlayRouting, Settings, StreamTiles, Tiles,
};
use crossbeam_channel::{Receiver, Sender};
use std::sync::{atomic::Ordering::Relaxed, Arc, Mutex};
use std::time::{Duration, Instant};

const TWITCH: &str = "app.capturestudio/audience/twitch";
const YOUTUBE: &str = "app.capturestudio/audience/youtube";
const STREAMERBOT: &str = "app.capturestudio/audience/streamerbot";
static VAULT: Mutex<()> = Mutex::new(());

pub fn twitch() -> Option<Login> {
    let mut blob = secrets::read(TWITCH)?;
    let login = serde_json::from_slice(&blob).ok();
    blob.fill(0);
    login
}

fn write_login(login: &Login) -> bool {
    serde_json::to_vec(login).is_ok_and(|mut bytes| secrets::write(TWITCH, &mut bytes).is_ok())
}
pub fn save(login: &Login) -> bool {
    let Ok(_lock) = VAULT.lock() else {
        return false;
    };
    write_login(login)
}
pub fn forget(google: bool) -> bool {
    let Ok(_lock) = VAULT.lock() else {
        return false;
    };
    secrets::remove(if google { YOUTUBE } else { TWITCH })
}
fn renew(old: &Login, login: &Login) -> bool {
    let Ok(_lock) = VAULT.lock() else {
        return false;
    };
    if twitch().as_ref() != Some(old) {
        return false;
    }
    write_login(login)
}
pub fn google() -> Option<String> {
    String::from_utf8(secrets::read(YOUTUBE)?).ok()
}
pub fn bot_password() -> Option<String> {
    String::from_utf8(secrets::read(STREAMERBOT)?).ok()
}
pub fn set_bot_password(password: Option<String>) -> bool {
    match password {
        Some(value) => secrets::write(STREAMERBOT, &mut value.into_bytes()).is_ok(),
        None => secrets::remove(STREAMERBOT),
    }
}
pub fn save_google(key: &str) -> bool {
    (16..=256).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        && secrets::write(YOUTUBE, &mut key.as_bytes().to_vec()).is_ok()
}
use capture_studio::audience::network::subscribers::Owner;
const OWNERS: [&str; 2] = [
    "app.capturestudio/subscribers/1",
    "app.capturestudio/subscribers/2",
];
pub fn owner(slot: usize) -> Option<Owner> {
    let mut blob = secrets::read(OWNERS[slot])?;
    let result = serde_json::from_slice(&blob).ok();
    blob.fill(0);
    result
}
pub fn set_owner(slot: usize, owner: Option<&Owner>) -> bool {
    if let Some(data) = owner {
        serde_json::to_vec(data)
            .is_ok_and(|mut bytes| secrets::write(OWNERS[slot], &mut bytes).is_ok())
    } else {
        secrets::remove(OWNERS[slot])
    }
}
pub fn listen(board: Shared, settings: &Settings) -> Connection {
    let mut connection = listen_channels(board, settings);
    if settings.tiktok == capture_studio::audience::TikTokChat::TikFinity {
        connection.tikfinity(21213);
    }
    connection
}

fn listen_channels(board: Shared, settings: &Settings) -> Connection {
    if let Some(bot) = &settings.streamerbot {
        return Connection::streamerbot(board, bot.clone(), bot_password());
    }
    let login = if settings.twitch { twitch() } else { None };
    if settings.twitch && login.is_none() {
        if let Ok(mut b) = board.lock() {
            b.channels[0] = Channel {
                count: None,
                status: "Sign in again",
            };
        }
    }
    let key = if settings.videos.is_empty() {
        None
    } else {
        google()
    };
    let mut connection = Connection::start(board, login, renew, settings.videos.clone(), key);
    for (i, enabled) in settings.subscribers.iter().enumerate() {
        if *enabled {
            if let Some(owner) = owner(i) {
                connection.subscribers(i, owner);
            } else if let Ok(mut b) = connection.board.lock() {
                b.subscriber_status[i] = "Reconnect channel";
            }
        }
    }
    connection
}

pub type Banner = Option<Arc<Tiles>>;
pub fn produce(
    state: Arc<State>,
    settings: Settings,
    routing: OverlayRouting,
    tx: Sender<Option<StreamTiles>>,
    pending: Receiver<Option<StreamTiles>>,
    frames: Receiver<()>,
    network: Arc<crate::capture::Network>,
) {
    let mut connection = listen(network.board.clone(), &settings);
    connection.tiktok(settings.tiktok.username());
    let mut previewing = false;
    let mut publishing = false;
    let mut last: Option<capture_studio::audience::Display> = None;
    let mut art = None;
    let mut alerts = AlertRenderer::default();
    let mut renderer = capture_studio::audience::chat::ChatRenderer::default();
    let mut emotes = settings
        .includes_twitch()
        .then(capture_studio::audience::network::Emotes::start)
        .flatten();
    while !state.control.stop.load(Relaxed) && !network.stop.load(Relaxed) {
        let Some(options) = state.display.lock().ok().map(|o| o.clone()) else {
            break;
        };
        let now = Instant::now();
        let visible = state.preview.enabled.load(Relaxed);
        let display = network
            .board
            .lock()
            .ok()
            .and_then(|mut b| routing.display(&mut b, &options, visible, now));
        let images_changed = emotes
            .as_mut()
            .is_some_and(|cache| cache.update(display.as_ref(), &mut renderer));
        if images_changed || display != last || visible != previewing {
            previewing = visible;
            let previous = last.as_ref().and_then(|d| d.alert.as_ref());
            let current = display.as_ref().and_then(|d| d.alert.as_ref());
            if current != previous {
                let samples = display
                    .as_ref()
                    .filter(|d| d.alert.is_some())
                    .and_then(|d| d.design.samples())
                    .unwrap_or_default();
                if let Ok(mut cue) = state.control.cue.lock() {
                    if !network.stop.load(Relaxed) {
                        *cue = Some(samples);
                    }
                }
            }
            // Decode artwork once per alert, even when chat changes every second.
            if current != previous
                || display.as_ref().map(|d| &d.design.image)
                    != last.as_ref().map(|d| &d.design.image)
            {
                art = display
                    .as_ref()
                    .filter(|d| d.alert.is_some())
                    .and_then(|d| d.design.image.as_deref())
                    .and_then(capture_studio::editor::picture);
            }
            let next = display.as_ref().map(|d| {
                Arc::new(Tiles::render_cached(
                    d,
                    art.as_ref(),
                    &mut renderer,
                    &mut alerts,
                ))
            });
            // The editor needs premultiplied RGBA. Keep only the latest tiles
            // and let every encoder share the converted copy as before.
            if let Ok(mut tiles) = state.preview.tiles.lock() {
                if network.stop.load(Relaxed) {
                    break;
                }
                *tiles = if previewing { next.clone() } else { None };
            }
            let next = next.and_then(|tiles| routing.publish(tiles, options.overlay));
            // Clear the last public tile once when a source becomes private.
            // Private animations must not force fresh GPU work on every frame.
            if publishing || next.is_some() {
                publishing = next.is_some();
                let _ = pending.try_recv();
                let _ = tx.try_send(next);
            }
            last = display;
        }
        let idle = Duration::from_millis(if options.overlay.chat { 100 } else { 1000 });
        let wait = last.as_ref().map_or(idle, |d| d.next_frame(now, idle));
        if wait.is_zero() {
            // The capture loop asks for the next frame as it takes this one.
            // A timeout also allows prompt shutdown if video has stopped.
            let _ = frames.recv_timeout(Duration::from_millis(100));
        } else {
            std::thread::park_timeout(wait.saturating_sub(now.elapsed()));
            // The queued request while idle belongs to an earlier video frame.
            let _ = frames.try_recv();
        }
    }
}
