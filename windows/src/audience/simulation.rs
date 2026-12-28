//! Synthetic input for the editor. This board is never shared with a capture,
//! the account workers, the alert sound player or the saved studio document.
use super::{Board, Event, Line, Settings, Tiles, KINDS};
use crate::{
    editor::{Editor, Effect, Page},
    studio::Feed,
};
use std::time::{Duration, Instant};

const CHAT: [(usize, &str, &str); 8] = [
    (0, "Rin", "Hey everyone!"),
    (1, "Milo", "Just in time for the next round"),
    (0, "Jules", "That last save was so close!"),
    (2, "Sage", "Which map is next?"),
    (0, "Kai", "One more run!"),
    (1, "Ada", "First time here, hi!"),
    (0, "Luca", "Welcome, Ada!"),
    (1, "Skye", "Good luck on the next one"),
];

pub struct Simulation {
    pub board: Board,
    settings: Settings,
    pub(crate) tiles: Tiles,
    revision: u64,
    message: usize,
    kind: Option<usize>,
    art_path: Option<std::path::PathBuf>,
    art: Option<tiny_skia::Pixmap>,
    next_chat: Instant,
    next_alert: Instant,
}

impl Simulation {
    fn new(settings: Settings, first: Option<usize>, now: Instant) -> Self {
        let mut sim = Self {
            board: Board::default(),
            settings,
            tiles: Tiles::default(),
            revision: 0,
            message: 0,
            kind: first,
            art_path: None,
            art: None,
            next_chat: now,
            next_alert: now,
        };
        // Start with a full chat block so both canvases can be sized immediately.
        if sim.settings.overlay.chat {
            for _ in 0..3 {
                sim.add_message(now);
            }
        }
        sim.add_alert(now);
        sim.render(now);
        sim
    }

    fn add_message(&mut self, now: Instant) {
        let (source, name, text) = CHAT[self.message % CHAT.len()];
        self.board.apply(Event::Message(Line {
            source,
            name: name.into(),
            text: text.into(),
            alert: String::new(),
            kind: 0,
            id: format!("chat-{}", self.message),
            ..Line::example()
        }));
        self.message += 1;
        self.next_chat = now + Duration::from_secs(2);
    }

    fn add_alert(&mut self, now: Instant) {
        let Some(n) = self.kind else { return };
        let mut line = Line::sample(n);
        line.name = CHAT[(n + self.revision as usize) % CHAT.len()].1.into();
        let path = self.settings.design(n).image;
        if path != self.art_path {
            self.art = path.as_deref().and_then(crate::editor::picture);
            self.art_path = path;
        }
        line.id = format!("alert-{}", self.revision);
        // A manual advance replaces the current event immediately.
        self.board.showing = None;
        self.board.apply(Event::Message(line));
        self.next_alert = now + Duration::from_secs(self.settings.resolve(n).seconds as u64 + 1);
        self.kind = self.settings.next_enabled(n + 1);
    }

    fn render(&mut self, now: Instant) {
        self.tiles = match self.board.configured_display(&self.settings, false, now) {
            Some(display) => Tiles::new(&display, self.art.as_ref()),
            None => Tiles::default(),
        };
        self.revision += 1;
    }

    pub fn has_alerts(&self) -> bool {
        self.kind.is_some()
    }

    pub fn has_chat(&self) -> bool {
        self.settings.overlay.chat
    }

    fn advance(&mut self, now: Instant, manual: Option<Feed>) -> bool {
        let chat =
            self.settings.overlay.chat && (manual == Some(Feed::Chat) || now >= self.next_chat);
        let alert = self.kind.is_some() && (manual == Some(Feed::Alerts) || now >= self.next_alert);
        // Leave a one-second gap between alerts, just as an empty queue would.
        let expired = self.tiles.alerts.is_some()
            && self.next_alert.saturating_duration_since(now) <= Duration::from_secs(1);
        if !chat && !alert && !expired {
            return false;
        }
        if chat {
            self.add_message(now);
        }
        if alert {
            self.add_alert(now);
        }
        self.render(now);
        true
    }
}

impl Settings {
    // Shared defaults are a template, never a live event.
    fn next_enabled(&self, first: usize) -> Option<usize> {
        (first.max(1)..KINDS.len())
            .chain(1..first.min(KINDS.len()))
            .find(|&n| !self.rules[n].disabled)
    }
}

impl Editor {
    pub fn simulation_frame(&self) -> u64 {
        self.simulation.as_ref().map_or(0, |s| s.revision)
    }

    pub fn simulation_tick(&mut self, now: Instant) -> bool {
        self.simulation
            .as_mut()
            .is_some_and(|s| s.advance(now, None))
    }

    pub(crate) fn simulate(&mut self, now: Instant) -> Effect {
        let settings = self.doc.audience_settings();
        let kind = if settings.overlay.alerts {
            settings.next_enabled(self.audience.kind)
        } else {
            None
        };
        if self.draft.is_some() || self.simulation.is_some() {
            return Effect::None;
        }
        self.open(Page::Studio);
        if !self.doc.preview {
            self.notice("Show the editor preview to simulate overlays.", true);
        } else if !settings.overlay.chat && !settings.overlay.alerts {
            self.notice("Add or show a Chat or Alert overlay under Sources.", true);
        } else if settings.overlay.alerts && kind.is_none() && !settings.overlay.chat {
            self.notice(
                "Enable an event in Alert designer to simulate alerts.",
                true,
            );
        } else {
            self.simulation = Some(Simulation::new(settings, kind, now));
        }
        Effect::Redraw
    }

    pub(crate) fn sample(&mut self, feed: Feed, now: Instant) -> Effect {
        if let Some(sim) = &mut self.simulation {
            sim.advance(now, Some(feed));
            Effect::Redraw
        } else {
            Effect::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::Studio;

    #[test]
    fn designer_choice_uses_live_tiles_and_cycles_only_enabled_alerts() {
        let mut ui = Editor::new(Studio::default());
        ui.doc.scene_mut().add_feed(Feed::Alerts, 1);
        ui.doc.audience.rules[9].seconds = Some(2);
        ui.doc.audience.rules[9].title = "Thank you {name}!".into();
        ui.doc.audience.rules[9].style = Some(2);
        ui.doc.audience.rules[1].disabled = true;
        ui.audience.kind = 9;
        let now = Instant::now();
        ui.simulate(now);
        let sim = ui.simulation.as_ref().unwrap();
        let event = sim.board.alerts.back().unwrap();
        assert_eq!(event.kind, 9);
        let mut expected = ui.doc.audience.preview(9);
        expected.alert = Some(event.clone());
        assert_eq!(
            sim.tiles.alerts.as_ref().unwrap().bitmap.data(),
            super::super::paint(&expected).bitmap.data()
        );
        assert!(sim.tiles.chat.is_none());
        assert!(!ui.simulation_tick(now + Duration::from_secs(1)));
        assert!(ui.simulation_tick(now + Duration::from_secs(2)));
        assert!(ui.simulation.as_ref().unwrap().tiles.alerts.is_none());
        assert!(ui.simulation_tick(now + Duration::from_secs(3)));
        let sim = ui.simulation.as_ref().unwrap();
        assert_eq!(sim.board.alerts.back().unwrap().kind, 2);
        assert!(sim.tiles.alerts.is_some());
    }

    #[test]
    fn chat_refreshes_without_alerts_or_an_account() {
        let mut ui = Editor::new(Studio::default());
        ui.doc.scene_mut().add_feed(Feed::Chat, 6);
        let now = Instant::now();
        ui.simulate(now);
        let sim = ui.simulation.as_ref().unwrap();
        let before = sim.tiles.chat.as_ref().unwrap().bitmap.clone();
        assert_eq!(sim.board.chat.len(), 3);
        assert!(ui.simulation_tick(now + Duration::from_secs(2)));
        let sim = ui.simulation.as_ref().unwrap();
        assert_ne!(
            before.data(),
            sim.tiles.chat.as_ref().unwrap().bitmap.data()
        );
        assert_eq!(sim.board.chat.len(), 4);
        assert!(sim.board.alerts.is_empty());
        assert!(sim.tiles.alerts.is_none());
    }
}
