use super::{network::Shared, Snapshot, ROWS};
use crate::editor::{Editor, Effect, Page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Chat,
    Alerts,
    Overlay,
    ChatDesign,
    Accounts,
    TikTok,
    Direct,
    Subscribers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    ConnectTikTok,
    UseTikFinity,
    DisconnectTikTok,
    Permissions,
    ChatSection(usize),
    ChatFilters,
    ChatAdjust(super::chat::Control),
    ChatColour(usize),
    ChatPaint(usize),
    ChatAllPaints(bool),
    ChatShuffle,
    ChatFont,
    ChatReset,
    ChatReplay,
    ChatImport,
    SaveFilters,
    Newer,
    Older,
    Simulcast,
    Style(usize),
    Kind(usize),
    Advanced(bool),
    EnableKind,
    Restore,
    PickColour(usize),
    ResetColours,
    SaveTitle,
    Image,
    RemoveImage,
    Sound(bool),
    Wave,
    Play,
    Colour(usize),
    SaveStreamerBot,
    ForgetStreamerBot,
    SaveYouTube,
    ForgetYouTube,
    Pair,
    ConnectOwner(usize),
    DisconnectOwner(usize),
    Activate,
    ForgetTwitch,
    Test,
}

#[derive(Default)]
pub struct Desk {
    pub permissions: bool,
    pub feeds: [super::controls::FeedView; crate::panels::FEEDS.len()],
    pub feed_revision: u64,
    pub board: Shared,
    pub(super) listener: Option<super::network::Connection>,
    pub(super) scene_chat: Option<Box<super::preview::SceneChat>>,
    pub chat_section: usize,
    pub chat_preview: std::cell::RefCell<super::chat::Preview>,
    pub snapshot: Snapshot,
    pub offset: usize,
    pub testing: bool,
    pub kind: usize,
    pub advanced: bool,
    pub artwork: Option<tiny_skia::Pixmap>,
    pub account: String,
    pub google: bool,
    pub bot_password: bool,
    pub owners: [String; 2],
    pub linking: Option<usize>,
    pub code: String,
    pub pairing: bool,
    pub protected: bool,
}
impl Desk {
    /// Start each session at the newest message, even if the previous chat
    /// was scrolled back or had an open moderation confirmation.
    pub fn use_board(&mut self, board: Shared) {
        self.board = board;
        self.offset = 0;
        self.snapshot = Snapshot::default();
        self.feed_revision = 0;
        for feed in &mut self.feeds {
            feed.offset = 0;
            feed.reset_selection();
            feed.notice.clear();
        }
    }

    pub fn view(&mut self, alerts: bool) -> bool {
        let Ok(b) = self.board.try_lock() else {
            return false;
        };
        let total = if alerts { b.alerts.len() } else { b.chat.len() };
        if self.offset >= total {
            self.offset = 0;
        }
        let s = b.page(alerts, self.offset);
        if self.snapshot == s {
            return false;
        }
        self.snapshot = s;
        true
    }
}
impl Editor {
    pub fn audience_command(&mut self, cmd: Command) -> Effect {
        use Command::*;
        self.dismiss_dropdown();
        let n = self.audience.kind;
        let settings = &mut self.doc.audience.overlay;
        let rule = &mut self.doc.audience.rules[n];
        match cmd {
            Permissions => {
                self.audience.permissions = !self.audience.permissions;
                return Effect::Redraw;
            }
            ChatFilters => {
                self.audience.chat_section = 6;
                self.open(Page::Audience(Tab::ChatDesign));
                return Effect::Redraw;
            }
            ChatSection(i) => {
                self.audience.chat_section = i.min(7);
                return Effect::Redraw;
            }
            ChatReplay => {
                self.audience
                    .chat_preview
                    .borrow_mut()
                    .replay(&self.doc.audience.chat_style);
                return Effect::Redraw;
            }
            ChatAdjust(field) => self.doc.audience.chat_style.adjust(field),
            ChatPaint(i) if i < super::chat::PAINTS.len() => {
                self.doc.audience.chat_style.paints ^= 1 << i
            }
            ChatAllPaints(all) => {
                self.doc.audience.chat_style.paints = if all { super::chat::ALL_PAINTS } else { 0 }
            }
            ChatShuffle => {
                let style = &mut self.doc.audience.chat_style;
                style.shuffle = style.shuffle.wrapping_add(1);
            }
            ChatReset => self.doc.audience.chat_style = Default::default(),
            ChatColour(_) | ChatFont | ChatImport | SaveFilters => return Effect::Audience(cmd),
            Simulcast => settings.simulcast = !settings.simulcast,
            Kind(i) if i < super::KINDS.len() => {
                self.audience.kind = i;
                return Effect::Redraw;
            }
            Advanced(on) => {
                self.audience.advanced = on;
                return Effect::Redraw;
            }
            EnableKind if n != 0 => rule.disabled = !rule.disabled,
            Restore => rule.restore(),
            ResetColours => {
                rule.colours = Default::default();
                if n == 0 {
                    settings.colour = 0;
                }
            }
            Sound(on) => {
                rule.sound = Some(if on {
                    super::Sound::Chime
                } else {
                    super::Sound::Off
                })
            }
            RemoveImage => rule.image = None,
            Style(i) if n == 0 => settings.style = i,
            Style(i) => rule.style = Some(i.min(3)),
            Colour(i) if i < super::COLOURS.len() => {
                if n == 0 {
                    settings.colour = i;
                    rule.colours[0] = None;
                } else {
                    rule.colours[0] = Some(super::COLOURS[i]);
                }
            }
            PickColour(_) | SaveTitle | Image | Wave => return Effect::Audience(cmd),
            Newer | Older => {
                if cmd == Newer {
                    self.audience.offset = self.audience.offset.saturating_sub(ROWS);
                } else if self.audience.offset + ROWS < self.audience.snapshot.total {
                    self.audience.offset += ROWS;
                }
                self.audience.view(self.page == Page::Audience(Tab::Alerts));
                return Effect::Redraw;
            }
            _ if self.live.is_none() => return Effect::Audience(cmd),
            _ => return Effect::None,
        }
        settings.clean();
        Effect::Persist
    }
}
