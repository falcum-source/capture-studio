//! Private panel state stays out of Studio files. A selection pins the actual
//! message through scrolling, new arrivals and the confirmation step.
use super::{network::Shared, Board, Event, Line, LineRef};
use crate::{editor::Editor, panels::Panel};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

// Keep the existing Events filter at 3. Filter IDs differ from source slots.
pub const TIKTOK_FILTER: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moderation {
    Delete,
    Timeout(u32),
    Ban,
}

impl Moderation {
    pub fn label(self) -> &'static str {
        match self {
            Self::Delete => "Delete",
            Self::Timeout(60) => "Mute 1m",
            Self::Timeout(_) => "Mute 10m",
            Self::Ban => "Ban",
        }
    }
    fn event(self, line: &Line) -> Event {
        match self {
            Self::Delete => Event::Remove(line.source, line.id.clone()),
            _ => Event::Ban(line.source, line.user.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Filter(usize),
    Inspect(u16),
    Scroll(i8),
    Destination,
    Compose,
    Select(u64),
    Choose(Moderation),
    Confirm,
    Cancel,
    Styled,
}

#[derive(Default)]
pub struct FeedView {
    pub filter: usize,
    pub offset: usize,
    pub destination: usize,
    pub selected: Option<LineRef>,
    pub confirm: Option<Moderation>,
    pub simulated: bool,
    pub notice: String,
}
impl FeedView {
    pub fn reset_selection(&mut self) {
        self.selected = None;
        self.confirm = None;
    }
    pub fn sync(&mut self, simulated: bool) {
        if simulated != self.simulated {
            self.reset_selection();
            self.simulated = simulated;
            self.offset = 0;
            self.notice.clear();
        }
    }
}

impl Line {
    pub fn key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        (&self.id, self.source, self.received).hash(&mut h);
        h.finish()
    }
    pub fn moderatable(&self) -> bool {
        self.source < super::TIKTOK_CHAT
            && !self.author.owner
            && !self.user.is_empty()
            && self.alert.is_empty()
    }
}

pub struct Request {
    pub source: usize,
    pub(super) destination: String,
    pub(super) operation: Operation,
    pub(super) board: Shared,
}
pub(super) enum Operation {
    Send(String),
    Moderate(LineRef, Moderation),
}
impl Request {
    pub(super) fn current(&self) -> bool {
        self.board.lock().is_ok_and(|b| {
            b.destinations[self.source] == self.destination
                && match &self.operation {
                    Operation::Send(_) => true,
                    Operation::Moderate(line, _) => b.chat.iter().any(|l| Arc::ptr_eq(line, l)),
                }
        })
    }
    pub(super) fn applied(&self) {
        if let Operation::Moderate(line, action) = &self.operation {
            if let Ok(mut b) = self.board.lock() {
                if b.destinations[self.source] == self.destination {
                    b.apply(action.event(line))
                }
            }
        }
    }
}

impl Editor {
    pub fn with_feed<T>(&self, show: impl FnOnce(&Board) -> T) -> Option<T> {
        if let Some(sim) = &self.simulation {
            Some(show(&sim.board))
        } else {
            self.audience.board.lock().ok().map(|b| show(&b))
        }
    }

    pub fn feed_control(&mut self, panel: Panel, control: Control) {
        use Control::*;
        let Some(i) = panel.feed() else { return };
        let selected = match control {
            Select(key) => self
                .with_feed(|b| {
                    b.chat
                        .iter()
                        .find(|l| l.key() == key && l.moderatable())
                        .cloned()
                })
                .flatten(),
            _ => None,
        };
        let view = &mut self.audience.feeds[i];
        view.sync(self.simulation.is_some());
        view.notice.clear();
        match control {
            Filter(f) => {
                view.filter = f.min(if panel == Panel::Chat {
                    TIKTOK_FILTER
                } else {
                    3
                });
                view.destination = usize::from(f == 2);
                view.offset = 0;
                view.reset_selection();
            }
            Destination => {
                let youtube = panel == Panel::YouTube || view.filter == 2;
                view.destination = if youtube {
                    if view.destination == 1 {
                        2
                    } else {
                        1
                    }
                } else {
                    (view.destination + 1) % 3
                }
            }
            Scroll(delta) => view.offset = view.offset.saturating_add_signed(delta as isize),
            Select(_) => {
                view.selected = selected;
                view.confirm = None;
            }
            Choose(action) => view.confirm = Some(action),
            Cancel => view.reset_selection(),
            _ => {}
        }
    }

    /// The simulation returns before creating a request or accessing credentials.
    pub fn prepare_chat(
        &mut self,
        panel: Panel,
        message: Option<String>,
    ) -> Result<Option<Request>, &'static str> {
        let view = &mut self.audience.feeds[panel.feed().ok_or("Select a chat panel.")?];
        const STALE: &str = "Chat changed. Select again.";
        if view.simulated != self.simulation.is_some() {
            return Err(STALE);
        }
        if view.filter == TIKTOK_FILTER || view.destination >= super::TIKTOK_CHAT {
            return Err("TikFinity chat is read-only.");
        }
        let (source, operation) = if let Some(text) = message {
            let text = text.trim();
            let source = view.destination;
            if text.is_empty() || text.chars().count() > if source == 0 { 500 } else { 200 } {
                return Err("Check message length.");
            }
            (source, Operation::Send(text.to_owned()))
        } else {
            let line = view.selected.take().ok_or(STALE)?;
            let action = view.confirm.take().ok_or(STALE)?;
            if !line.moderatable() {
                return Err(STALE);
            }
            (line.source, Operation::Moderate(line, action))
        };
        if let Some(sim) = &mut self.simulation {
            match operation {
                Operation::Send(text) => sim.send(source, text),
                Operation::Moderate(line, action) => {
                    if !sim.board.chat.iter().any(|l| Arc::ptr_eq(l, &line)) {
                        return Err(STALE);
                    }
                    sim.remove(
                        action.event(&line),
                        if let Moderation::Timeout(s) = action {
                            Some(s)
                        } else {
                            None
                        },
                    );
                }
            }
            return Ok(None);
        }
        let board = self.audience.board.clone();
        let destination = board.lock().map_err(|_| STALE)?.destinations[source].clone();
        if destination.is_empty() {
            return Err("Connect a direct account first.");
        }
        let req = Request {
            source,
            destination,
            operation,
            board,
        };
        if !req.current() {
            return Err(STALE);
        }
        Ok(Some(req))
    }
}
