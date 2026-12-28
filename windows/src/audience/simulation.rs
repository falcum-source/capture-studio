//! Synthetic input for the editor. This board is never shared with a capture,
//! the account workers, the alert sound player or the saved studio document.
use super::{Board, Event, Line, Settings, Tiles, KINDS};
use crate::{
    editor::{Editor, Effect, Page},
    studio::Feed,
};
use std::time::{Duration, Instant};

const CHAT: [(usize, &str, &str); 8] = [
    (0, "RinPlays", "Hey everyone!"),
    (1, "Milo", "Just in time for the next round!"),
    (0, "Jules", "That last save was so close!"),
    (2, "nightowl42", "Which map is next?"),
    (0, "Kai", "One more run!"),
    (1, "Ada", "First time here, hi! How’s everyone doing?"),
    (0, "Luca", "Welcome, Ada!"),
    (1, "Skye", "Good luck on the next one"),
];

pub(super) fn sample_chat(i: usize, now: Instant) -> Line {
    let (source, name, text) = CHAT[i % CHAT.len()];
    let mut line = Line {
        source,
        name: name.into(),
        text: text.into(),
        alert: String::new(),
        kind: 0,
        id: format!("chat-{i}"),
        user: format!("guest-{}", i % CHAT.len()),
        received: now,
        ..Line::example()
    };
    if i % CHAT.len() == 2 {
        line.text.push_str(" :grin:");
        line.emotes.push((":grin:".into(), "sample".into()));
    }
    line.author.supporter = matches!(i % 8, 1 | 2 | 5 | 6);
    line.author.moderator = matches!(i % 8, 0 | 3);
    line.author.colour = Some(
        [
            0x42c7f5, 0xffab68, 0xb577ff, 0xf17dcd, 0xace873, 0xfac25c, 0x94cbff, 0xfd6682,
        ][i % 8],
    );
    line
}

pub struct Simulation {
    pub board: Board,
    settings: Settings,
    pub(crate) tiles: Tiles,
    pub(super) renderer: super::chat::ChatRenderer,
    alerts: super::AlertRenderer,
    last: Option<super::Display>,
    revision: u64,
    message: usize,
    blocked: std::collections::HashMap<String, Option<Instant>>,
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
            renderer: super::chat::ChatRenderer::samples(),
            alerts: Default::default(),
            last: None,
            revision: 0,
            message: 0,
            blocked: Default::default(),
            kind: first,
            art_path: None,
            art: None,
            next_chat: now,
            next_alert: now,
        };
        // Only the private simulation board gets example viewer history.
        for i in 0..=90_u64 {
            let Some(at) = now.checked_sub(Duration::from_secs((90 - i) * 30)) else {
                continue;
            };
            let wave = (i as f64 * 0.19).sin() * 11. + (i as f64 * 0.56).cos() * 6.;
            sim.board.channels[0].count = Some(10 + i / 6 + (i * i * 7 % 17));
            sim.board.channels[1].count = Some((32. + wave) as u64 + i / 4 + (i * 17 % 9));
            sim.board.sample_viewers(at);
        }
        sim.board.history.views[0] = Some(1738);
        // Start with a full chat block so both canvases can be sized immediately.
        if sim.settings.overlay.chat {
            for _ in 0..3 {
                sim.add_message(now);
            }
        }
        sim.add_alert(now);
        // The initial sample block is already in place. Animate subsequent arrivals.
        sim.board.configured_display(&sim.settings, false, now);
        if let Some((_, start)) = &mut sim.board.newest {
            *start = now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
        }
        sim.render(now);
        sim
    }

    fn add_message(&mut self, now: Instant) {
        let line = sample_chat(self.message, now);
        if !self
            .blocked
            .get(&line.user)
            .is_some_and(|until| until.is_none_or(|t| t > now))
        {
            self.board.apply(Event::Message(line));
        }
        self.message += 1;
        self.next_chat = now + Duration::from_secs(2);
    }

    fn add_alert(&mut self, now: Instant) {
        let Some(n) = self.kind else { return };
        let mut line = Line::sample(n);
        line.name = CHAT[(n + self.revision as usize) % CHAT.len()].1.into();
        line.received = now;
        use super::stats::Payment;
        line.payment = match n {
            2 => Payment::subs("1000", 1),
            3 => Payment::subs("1000", 5),
            4 => Payment::bits(500),
            9 => Payment::youtube("USD", 5_000_000),
            _ => None,
        };
        let path = self
            .settings
            .overlay
            .alerts
            .then(|| self.settings.design(n).image)
            .flatten();
        if path != self.art_path {
            self.art = path.as_deref().and_then(crate::editor::picture);
            self.art_path = path;
        }
        line.id = format!("alert-{}", self.board.revision);
        // A manual advance replaces the current event immediately.
        self.board.showing = None;
        self.board.apply(Event::Message(line));
        self.next_alert = now + Duration::from_secs(self.settings.resolve(n).seconds as u64 + 1);
        self.kind = self.settings.next_enabled(n + 1);
    }

    fn render(&mut self, now: Instant) -> bool {
        let display = self.board.configured_display(&self.settings, false, now);
        if self.last == display {
            return false;
        }
        self.tiles = match &display {
            Some(d) => {
                Tiles::render_cached(d, self.art.as_ref(), &mut self.renderer, &mut self.alerts)
            }
            None => Tiles::default(),
        };
        self.last = display;
        self.revision += 1;
        true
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
        if chat {
            self.add_message(now);
        }
        if alert {
            self.add_alert(now);
        }
        self.render(now) || chat || alert
    }
    pub(super) fn remove(&mut self, event: Event, seconds: Option<u32>) {
        let now = Instant::now();
        if let Event::Ban(_, user) = &event {
            self.blocked.insert(
                user.clone(),
                seconds.map(|s| now + Duration::from_secs(s as u64)),
            );
        }
        self.board.apply(event);
        self.render(now);
    }
    pub(super) fn send(&mut self, source: usize, text: String) {
        let now = Instant::now();
        let mut line = sample_chat(self.message, now);
        self.message += 1;
        line.name = "You".into();
        line.user = "local".into();
        line.source = source;
        line.text = text;
        line.author = super::Author {
            owner: true,
            ..Default::default()
        };
        line.emotes.clear();
        self.board.apply(Event::Message(line));
        self.render(now);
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
        // Events still reach private windows when only a chat source is on canvas.
        let kind = settings.next_enabled(self.audience.kind);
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
        assert!(sim
            .tiles
            .alerts
            .as_ref()
            .unwrap()
            .bitmap
            .data()
            .iter()
            .all(|&b| b == 0));
        assert!(ui.simulation_tick(now + Duration::from_millis(500)));
        let sim = ui.simulation.as_ref().unwrap();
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
    fn chat_only_still_drives_private_events_without_an_account() {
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
        assert_eq!(sim.board.alerts.len(), 1);
        assert!(sim.tiles.alerts.is_none());
    }
}
