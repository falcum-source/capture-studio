//! The editor and the connection test share a listener. The stream has its
//! own board so a pre-stream message or alert cannot enter the encoder.
use super::{
    chat::ChatRenderer,
    network::{Connection, Emotes, Shared},
    Desk, Display, Settings, Tiles,
};
use crate::{editor::Editor, live::Mode};
use std::time::Instant;

#[derive(Default)]
pub(super) struct SceneChat {
    settings: Settings,
    renderer: ChatRenderer,
    emotes: Option<Emotes>,
    last: Option<Display>,
    tiles: Tiles,
    revision: u64,
}

impl Desk {
    pub fn listening(&self) -> bool {
        self.listener.is_some()
    }

    pub fn reset_listener(&mut self) {
        self.listener = None;
        self.scene_chat = None;
        self.use_board(Shared::default());
    }

    pub fn chat_frame(&self) -> Option<u64> {
        self.scene_chat.as_ref().map(|chat| chat.revision)
    }

    pub(crate) fn chat_tiles(&self) -> Option<&Tiles> {
        self.scene_chat.as_ref().map(|chat| &chat.tiles)
    }
}

impl Editor {
    /// Docks reuse available artwork without starting another emote worker.
    pub(crate) fn feed_emote(&self, id: &str) -> Option<&tiny_skia::Pixmap> {
        let renderer = match &self.simulation {
            Some(sim) => &sim.renderer,
            None => &self.audience.scene_chat.as_ref()?.renderer,
        };
        renderer.images.get(id)
    }

    /// A visible private feed shares one connection with the connection test
    /// and local preview. A live stream already supplies its own board.
    pub fn sync_chat_preview(
        &mut self,
        listen: impl FnOnce(Shared, &Settings) -> Connection,
    ) -> bool {
        let desk = &mut self.audience;
        if self.live.is_some() {
            desk.testing = false;
        }
        let preview = self.doc.preview
            && self.doc.audience.streamerbot.is_some()
            && !self.live.as_ref().is_some_and(|l| l.active(Mode::Stream))
            && self.doc.audience_options().chat;
        if preview {
            desk.scene_chat.get_or_insert_with(Default::default);
        } else {
            desk.scene_chat = None;
        }
        let panels = self.doc.panels.feeds_visible()
            && self.doc.audience.configured()
            && !self.live.as_ref().is_some_and(|l| l.active(Mode::Stream));
        let needed = preview || desk.testing || panels;
        if needed == desk.listening() {
            return false;
        }
        if needed {
            desk.use_board(Shared::default());
            desk.listener = Some(listen(desk.board.clone(), &self.doc.audience));
        } else {
            desk.listener = None;
        }
        true
    }

    /// A preview for another platform should never start a TikTok lookup.
    pub fn sync_tiktok_chat(&mut self) {
        use crate::panels::{Panel, Position};
        let desk = &mut self.audience;
        if let Some(listener) = desk.listener.as_mut() {
            let chat = self.doc.panels.position(Panel::Chat) != Position::Hidden;
            listener.tiktok(if chat || desk.testing {
                self.doc.audience.tiktok.username()
            } else {
                None
            });
        }
    }

    /// Sample the board on the editor frame clock. Release its lock before
    /// rendering and only invalidate the canvas when its pixels change.
    pub fn chat_preview_tick(&mut self, now: Instant) -> bool {
        if self.simulation.is_some() {
            return false;
        }
        let Some(chat) = &mut self.audience.scene_chat else {
            return false;
        };
        let style = &self.doc.audience.chat_style;
        if &chat.settings.chat_style != style {
            chat.settings.chat_style.clone_from(style);
        }
        // This is a local chat-only view. Leave alert audio and public
        // simulcast decisions to the stream producer.
        chat.settings.overlay.chat = true;
        let display = {
            let Ok(mut board) = self.audience.board.try_lock() else {
                return false;
            };
            board.configured_display(&chat.settings, false, now)
        };
        if chat.emotes.is_none()
            && style.emotes
            && display
                .as_ref()
                .is_some_and(|d| d.messages.iter().any(|line| !line.emotes.is_empty()))
        {
            chat.emotes = Emotes::start();
        }
        let images_changed = chat
            .emotes
            .as_mut()
            .is_some_and(|cache| cache.update(display.as_ref(), &mut chat.renderer));
        if !images_changed && display == chat.last {
            return false;
        }
        chat.tiles = display.as_ref().map_or_else(Tiles::default, |d| {
            Tiles::render(d, None, &mut chat.renderer)
        });
        chat.last = display;
        chat.revision = chat.revision.wrapping_add(1);
        true
    }
}
