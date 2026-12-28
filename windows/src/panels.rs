//! Saved panel positions and hit testing in the editor's logical coordinates.
//! Floating bounds use physical desktop pixels, including negative monitor origins.
use crate::draw::{rect, Rect};
use serde::{Deserialize, Serialize};

pub const WINDOWS_MENU: usize = 5;
pub const COUNT: usize = 9;
pub const FEEDS: [Panel; 4] = [Panel::Chat, Panel::Events, Panel::Twitch, Panel::YouTube];
const BOTTOM: usize = COUNT - FEEDS.len();
pub fn windows() -> impl Iterator<Item = Panel> {
    Panel::ALL.into_iter().chain(FEEDS)
}
pub const GAP: f32 = 4.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Panel {
    Scenes,
    Sources,
    Mixer,
    Transitions,
    Controls,
    Chat,
    Events,
    Twitch,
    YouTube,
}

impl Panel {
    pub const ALL: [Self; BOTTOM] = [
        Self::Scenes,
        Self::Sources,
        Self::Mixer,
        Self::Transitions,
        Self::Controls,
    ];

    pub fn feed(self) -> Option<usize> {
        (self as usize).checked_sub(BOTTOM)
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Scenes => "Scenes",
            Self::Sources => "Sources",
            Self::Mixer => "Audio mixer",
            Self::Transitions => "Scene Transitions",
            Self::Controls => "Controls",
            Self::Chat => "Chat",
            Self::Events => "Stream events",
            Self::Twitch => "Twitch chat",
            Self::YouTube => "YouTube chat",
        }
    }

    fn width(self) -> (f32, f32) {
        match self {
            Self::Scenes => (134., 17.),
            Self::Sources => (180., 27.),
            Self::Mixer => (180., 27.),
            Self::Transitions => (158., 10.),
            Self::Controls => (174., 19.),
            _ => (210., 20.),
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Position {
    #[default]
    Docked,
    Floating(Bounds),
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Drag(Panel),
    Toggle(Panel),
    Float(Panel, Bounds),
    Dock(Panel),
    Insert {
        panel: Panel,
        before: Option<Panel>,
    },
    Side {
        panel: Panel,
        left: bool,
        before: Option<Panel>,
    },
    Width(Panel, i16),
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    order: [Panel; BOTTOM],
    positions: [Position; BOTTOM],
    // Separate arrays keep existing five-panel layouts readable.
    feeds: [Position; 4],
    left: [bool; 4],
    columns: [Panel; 4],
    widths: [u16; 4],
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            order: Panel::ALL,
            positions: [Position::Docked; BOTTOM],
            feeds: [Position::Hidden; 4],
            left: [false; 4],
            columns: FEEDS,
            widths: [320; 4],
        }
    }
}

impl Layout {
    // A newer build may add panels. Unsupported layouts must not reset scenes,
    // output settings or shortcuts when reading the rest of the studio file.
    pub(crate) fn read<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(input)?;
        Ok(serde_json::from_value(value).unwrap_or_default())
    }
    pub fn normalise(&mut self) {
        if !FEEDS.iter().all(|p| self.columns.contains(p)) {
            self.columns = FEEDS;
        }
        for width in &mut self.widths {
            *width = (*width).clamp(218, 640);
        }
        if !Panel::ALL.iter().all(|p| self.order.contains(p)) {
            self.order = Panel::ALL;
        }
    }

    pub fn position(&self, panel: Panel) -> Position {
        match panel.feed() {
            Some(i) => self.feeds[i],
            None => self.positions[panel as usize],
        }
    }

    fn set(&mut self, panel: Panel, pos: Position) {
        if let Some(i) = panel.feed() {
            self.feeds[i] = pos;
        } else {
            self.positions[panel as usize] = pos;
        }
    }

    pub fn feeds_visible(&self) -> bool {
        self.feeds.iter().any(|p| *p != Position::Hidden)
    }

    fn sides(&self) -> impl Iterator<Item = Panel> + '_ {
        self.columns
            .iter()
            .copied()
            .filter(|&p| self.position(p) == Position::Docked)
    }

    pub fn min_width(&self) -> f32 {
        920. + self.sides().count() as f32 * 222.
    }

    pub fn docked(&self) -> impl Iterator<Item = Panel> + '_ {
        self.order
            .iter()
            .copied()
            .filter(|&p| self.position(p) == Position::Docked)
    }

    pub fn apply(&mut self, command: Command) {
        use Command::*;
        match command {
            Drag(_) => (),
            Toggle(panel) => {
                self.set(
                    panel,
                    if self.position(panel) == Position::Hidden {
                        Position::Docked
                    } else {
                        Position::Hidden
                    },
                );
            }
            Float(panel, bounds) => self.set(panel, Position::Floating(bounds)),
            Dock(panel) => self.set(panel, Position::Docked),
            Width(panel, delta) => {
                if let Some(i) = panel.feed() {
                    self.widths[i] = self.widths[i].saturating_add_signed(delta).clamp(218, 640);
                }
            }
            Side {
                panel,
                left,
                before,
            } => {
                let Some(i) = panel.feed() else { return };
                self.left[i] = left;
                self.feeds[i] = Position::Docked;
                move_before(&mut self.columns, panel, before);
            }
            Insert { panel, before } => {
                self.set(panel, Position::Docked);
                move_before(&mut self.order, panel, before);
            }
            Reset => *self = Self::default(),
        }
    }

    pub fn row(&self, bounds: Rect) -> Row {
        let height = (bounds.h * 0.22).clamp(176., 204.);
        let y = bounds.b() - height - 36.;
        let mut row = Row {
            area: rect(0., y, bounds.w, height),
            slots: [None; COUNT],
            bounds,
        };
        let n = self.sides().count() as f32;
        let desired = |p: Panel| self.widths[p.feed().unwrap()] as f32;
        let extra = self.sides().map(|p| desired(p) - 218.).sum::<f32>();
        let ratio = ((bounds.w - 850. - n * 222.) / extra.max(1.)).clamp(0., 1.);
        let width = |p: Panel| 218. + (desired(p) - 218.) * ratio;
        let left = |p: Panel| self.left[p.feed().unwrap()];
        let reserve = |side| {
            self.sides()
                .filter(|&p| left(p) == side)
                .map(|p| width(p) + GAP)
                .sum::<f32>()
        };
        row.area.x = reserve(true);
        row.area.w -= row.area.x + reserve(false);
        for side in [true, false] {
            let mut x = if side { GAP } else { row.area.r() };
            for p in self.sides().filter(|&p| left(p) == side) {
                row.slots[p as usize] = Some(rect(x, 30., width(p), row.area.b() - 30.));
                x += width(p) + GAP;
            }
        }
        let mut room = row.area.w - GAP;
        let mut weight = 0.;
        let mut minimum = 0.;
        for panel in self.docked() {
            room -= GAP;
            minimum += panel.width().0;
            weight += panel.width().1;
        }
        let mut x = row.area.x + GAP;
        for panel in self.docked() {
            let (base, share) = panel.width();
            let width = if room >= minimum {
                base + (room - minimum) * share / weight
            } else {
                base * room / minimum
            };
            row.slots[panel as usize] = Some(rect(x, y, width, height));
            x += width + GAP;
        }
        row
    }
}

fn move_before(order: &mut [Panel], panel: Panel, before: Option<Panel>) {
    let index = |p| order.iter().position(|&item| p == item);
    let Some(from) = index(panel) else { return };
    let to = before.and_then(index).unwrap_or(order.len());
    if from < to {
        order[from..to].rotate_left(1);
    } else {
        order[to..=from].rotate_right(1);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    bounds: Rect,
    pub area: Rect,
    pub slots: [Option<Rect>; COUNT],
}

impl Row {
    pub fn top(&self) -> f32 {
        if self.slots[..BOTTOM].iter().all(Option::is_none) {
            self.area.b()
        } else {
            self.area.y
        }
    }

    /// The empty row is still a drop target when the last window floats.
    pub fn drop_at(&self, panel: Panel, x: f32, y: f32) -> Option<(Command, f32)> {
        if panel.feed().is_some() {
            if !self.bounds.contains(x, y) {
                return None;
            }
            let left = x < self.area.x + 76.;
            if !left && x < self.area.r() - 76. {
                return None;
            }
            let mut edge = if left {
                self.area.x
            } else {
                self.bounds.r() - GAP / 2.
            };
            let mut before = None;
            for p in FEEDS {
                if let Some(r) = self.slots[p as usize] {
                    if (r.x < self.area.x) == left && r.cx() > x && r.x < edge {
                        edge = r.x - GAP / 2.;
                        before = Some(p);
                    }
                }
            }
            return Some((
                Command::Side {
                    panel,
                    left,
                    before,
                },
                edge,
            ));
        }
        if !self.area.contains(x, y) {
            return None;
        }
        let mut edge = self.area.r() - GAP * 0.5;
        let mut before = None;
        for candidate in Panel::ALL {
            if let Some(slot) = self.slots[candidate as usize] {
                if slot.cx() > x && slot.x < edge {
                    edge = slot.x - GAP * 0.5;
                    before = Some(candidate);
                }
            }
        }
        Some((Command::Insert { panel, before }, edge))
    }
}
