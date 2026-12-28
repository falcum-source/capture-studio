//! Saved panel positions and hit testing in the editor's logical coordinates.
//! Floating bounds use physical desktop pixels, including negative monitor origins.
use crate::draw::{rect, Rect};
use serde::{Deserialize, Serialize};

pub const WINDOWS_MENU: usize = 5;
pub const COUNT: usize = 5;
pub const GAP: f32 = 4.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Panel {
    Scenes,
    Sources,
    Mixer,
    Transitions,
    Controls,
}

impl Panel {
    pub const ALL: [Self; COUNT] = [
        Self::Scenes,
        Self::Sources,
        Self::Mixer,
        Self::Transitions,
        Self::Controls,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Scenes => "Scenes",
            Self::Sources => "Sources",
            Self::Mixer => "Audio mixer",
            Self::Transitions => "Scene Transitions",
            Self::Controls => "Controls",
        }
    }

    fn width(self) -> (f32, f32) {
        match self {
            Self::Scenes => (134., 17.),
            Self::Sources => (180., 27.),
            Self::Mixer => (180., 27.),
            Self::Transitions => (158., 10.),
            Self::Controls => (174., 19.),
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
    Insert { panel: Panel, before: Option<Panel> },
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    order: [Panel; COUNT],
    positions: [Position; COUNT],
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            order: Panel::ALL,
            positions: [Position::Docked; COUNT],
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
        if !Panel::ALL.iter().all(|p| self.order.contains(p)) {
            self.order = Panel::ALL;
        }
    }

    pub fn position(&self, panel: Panel) -> Position {
        self.positions[panel as usize]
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
                self.positions[panel as usize] = if self.position(panel) == Position::Hidden {
                    Position::Docked
                } else {
                    Position::Hidden
                };
            }
            Float(panel, bounds) => self.positions[panel as usize] = Position::Floating(bounds),
            Dock(panel) => self.positions[panel as usize] = Position::Docked,
            Insert { panel, before } => {
                self.positions[panel as usize] = Position::Docked;
                let index = |p| self.order.iter().position(|&item| p == item).unwrap();
                let from = index(panel);
                let to = before.map(index).unwrap_or(COUNT);
                if from < to {
                    self.order[from..to].rotate_left(1);
                } else {
                    self.order[to..=from].rotate_right(1);
                }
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
        };
        let mut room = bounds.w - GAP;
        let mut weight = 0.;
        let mut minimum = 0.;
        for panel in self.docked() {
            room -= GAP;
            minimum += panel.width().0;
            weight += panel.width().1;
        }
        let mut x = GAP;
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

#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    pub area: Rect,
    pub slots: [Option<Rect>; COUNT],
}

impl Row {
    pub fn top(&self) -> f32 {
        if self.slots.iter().all(Option::is_none) {
            self.area.b()
        } else {
            self.area.y
        }
    }

    /// The empty row is still a drop target when the last window floats.
    pub fn drop_at(&self, panel: Panel, x: f32, y: f32) -> Option<(Command, f32)> {
        if !self.area.contains(x, y) {
            return None;
        }
        let mut edge = self.area.w - GAP * 0.5;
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
