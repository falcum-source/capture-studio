use super::{chat::NameSetting, network::Shared, Snapshot, ROWS};
use crate::editor::{Action, Editor, Effect, Page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Chat,
    Alerts,
    Overlay,
    ChatDesign,
    Accounts,
    Direct,
    Subscribers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Permissions,
    ChatSection(usize),
    NameMenu(NameSetting),
    NamePick(NameSetting, usize),
    NameDismiss,
    ChatAdjust(super::chat::Control, i8),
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
    Volume(i8),
    Play,
    Colour(usize),
    Duration(i8),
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
    pub name_menu: Option<NameSetting>,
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
    pub fn dismiss_name_menu(&mut self) {
        if let Some(field) = self.audience.name_menu.take() {
            self.focus = Some(Action::Audience(Command::NameMenu(field)));
            self.hover = None;
        }
    }

    // Arrow keys only move the highlight. Enter/Space activate the focused row.
    pub fn name_menu_arrow(&mut self, down: bool) -> bool {
        use Command::{NameMenu, NamePick};
        if let Some(field) = self.audience.name_menu {
            let current = match self.focus {
                Some(Action::Audience(NamePick(f, i))) if f == field => i,
                _ => field.selected(&self.doc.audience.chat_style),
            };
            let next = if down {
                (current + 1).min(field.choices().len() - 1)
            } else {
                current.saturating_sub(1)
            };
            self.hover = None;
            self.focus = Some(Action::Audience(NamePick(field, next)));
            return true;
        }
        if let Some(Action::Audience(NameMenu(field))) = self.focus {
            self.audience_command(NameMenu(field));
            return true;
        }
        false
    }

    pub fn audience_command(&mut self, cmd: Command) -> Effect {
        use Command::*;
        let open = self.audience.name_menu;
        self.dismiss_name_menu();
        match cmd {
            Permissions => {
                self.audience.permissions = !self.audience.permissions;
                return Effect::Redraw;
            }
            NameMenu(field) => {
                if self.page == Page::Audience(Tab::ChatDesign)
                    && self.audience.chat_section == 2
                    && open != Some(field)
                {
                    self.audience.name_menu = Some(field);
                    let index = field.selected(&self.doc.audience.chat_style);
                    self.focus = Some(Action::Audience(NamePick(field, index)));
                }
                return Effect::Redraw;
            }
            NamePick(field, index) => {
                return if open == Some(field)
                    && field.select(&mut self.doc.audience.chat_style, index)
                {
                    Effect::Persist
                } else {
                    Effect::Redraw
                };
            }
            NameDismiss => return Effect::Redraw,
            _ => {}
        }
        let n = self.audience.kind;
        let current = self.doc.audience.resolve(n);
        let settings = &mut self.doc.audience.overlay;
        let volume = self.doc.audience.rules[0].volume.unwrap_or(70);
        let rule = &mut self.doc.audience.rules[n];
        match cmd {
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
            ChatAdjust(field, delta) => self.doc.audience.chat_style.adjust(field, delta.signum()),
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
            Volume(dx) => {
                rule.volume = Some(
                    rule.volume
                        .unwrap_or(volume)
                        .saturating_add_signed(dx)
                        .min(100),
                )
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
            Duration(dx) if n == 0 => settings.seconds = settings.seconds.saturating_add_signed(dx),
            Duration(dx) => {
                rule.seconds = Some(current.seconds.saturating_add_signed(dx).clamp(2, 15))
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
