//! Saved panel positions and hit testing in the editor's logical coordinates.
//! Floating bounds use physical desktop pixels, including negative monitor origins.
use crate::draw::{rect, Rect};
use serde::{Deserialize, Serialize};

pub const WINDOWS_MENU: usize = 5;
pub const CAMERA_MENU: usize = 6;
pub const COUNT: usize = 5 + FEEDS.len();
pub const FEEDS: [Panel; 5] = [
    Panel::Chat,
    Panel::Events,
    Panel::Twitch,
    Panel::YouTube,
    Panel::Stats,
];
const BOTTOM: usize = COUNT - FEEDS.len();
pub fn windows() -> impl Iterator<Item = Panel> {
    Panel::ALL.into_iter().chain(FEEDS)
}
pub const GAP: f32 = 4.;
const MIN_WIDTH: f32 = 218.;
const MIN_CENTER: f32 = 850.;
const MIN_HEIGHT: f32 = 210.;
const TOP: f32 = 30.;
const FOOTER: f32 = 36.;
const MIN_BOTTOM_HEIGHT: f32 = 156.;
const BOTTOM_GRIP: f32 = 8.;
const MIN_PREVIEW_HEIGHT: f32 = 160.;
const DEFAULT_WEIGHT: u16 = 1000;

mod dividers;
pub use dividers::{Divider, Resize};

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
    Stats,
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
            Self::Stats => "Stream stats",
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
    Stack {
        panel: Panel,
        target: Panel,
        below: bool,
    },
    Width(Panel, i16),
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    order: [Panel; BOTTOM],
    positions: [Position; BOTTOM],
    // None keeps the original automatic sizing until the user drags the divider.
    bottom_height: Option<u16>,
    // Separate arrays keep existing five-panel layouts readable.
    feeds: [Position; FEEDS.len()],
    left: [bool; FEEDS.len()],
    // Order includes hidden/floating panels so they return to the same slot.
    columns: [Panel; FEEDS.len()],
    // Each feed belongs to a column. Left/right and width are per column.
    // Older layouts have one column per feed.
    column_ids: [usize; FEEDS.len()],
    height_weights: [u16; FEEDS.len()],
    widths: [u16; FEEDS.len()],
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            order: Panel::ALL,
            positions: [Position::Docked; BOTTOM],
            bottom_height: None,
            feeds: [Position::Hidden; FEEDS.len()],
            left: [false; FEEDS.len()],
            columns: FEEDS,
            column_ids: std::array::from_fn(|i| i),
            height_weights: [DEFAULT_WEIGHT; FEEDS.len()],
            widths: [320; FEEDS.len()],
        }
    }
}

impl Layout {
    // A newer build may add panels. Unsupported layouts must not reset scenes,
    // output settings or shortcuts when reading the rest of the studio file.
    pub(crate) fn read<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let mut value = serde_json::Value::deserialize(input)?;
        // Earlier layouts saved four audience slots. Append only the new
        // defaults, keeping column order, stacks and detached bounds intact.
        if let Some(fields) = value.as_object_mut() {
            let defaults =
                serde_json::to_value(Self::default()).map_err(serde::de::Error::custom)?;
            for (key, field) in fields {
                if let (Some(saved), Some(initial)) =
                    (field.as_array_mut(), defaults[key.as_str()].as_array())
                {
                    if saved.len() == 4 && !matches!(key.as_str(), "order" | "positions") {
                        saved.extend_from_slice(&initial[4..]);
                    }
                }
            }
        }
        Ok(serde_json::from_value(value).unwrap_or_default())
    }
    pub fn normalise(&mut self) {
        if !FEEDS.iter().all(|p| self.columns.contains(p)) {
            self.columns = FEEDS;
        }
        if self.column_ids.iter().any(|&id| id >= FEEDS.len()) {
            self.column_ids = std::array::from_fn(|i| i);
        }
        for width in &mut self.widths {
            *width = (*width).max(MIN_WIDTH as u16);
        }
        for weight in &mut self.height_weights {
            *weight = (*weight).clamp(1, 16000);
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

    fn column(&self, panel: Panel) -> usize {
        self.column_ids[panel.feed().unwrap()]
    }

    fn members(&self, id: usize) -> impl Iterator<Item = Panel> + '_ {
        self.columns
            .iter()
            .copied()
            .filter(move |&p| self.column(p) == id && self.position(p) == Position::Docked)
    }

    fn visible_columns(&self) -> impl Iterator<Item = usize> + '_ {
        let mut seen = [false; FEEDS.len()];
        self.columns.iter().copied().filter_map(move |p| {
            let id = self.column(p);
            (self.position(p) == Position::Docked && !std::mem::replace(&mut seen[id], true))
                .then_some(id)
        })
    }

    pub fn min_width(&self) -> f32 {
        920. + self.visible_columns().count() as f32 * (MIN_WIDTH + GAP)
    }

    pub fn min_height(&self) -> f32 {
        let rows = self
            .visible_columns()
            .map(|id| self.members(id).count())
            .max()
            .unwrap_or(0);
        (TOP + FOOTER + rows as f32 * (MIN_HEIGHT + GAP) - GAP).max(560.)
    }

    fn place_column(&mut self, panel: Panel, left: bool, before: Option<Panel>) {
        let Some(i) = panel.feed() else { return };
        let old = self.column_ids[i];
        // Never move another member when pulling a panel out of a stack.
        let before = if before == Some(panel) {
            self.columns
                .iter()
                .copied()
                .find(|&p| p != panel && self.column(p) == old)
                .or(before)
        } else {
            before
        };
        if self.column_ids.iter().filter(|&&id| id == old).count() > 1 {
            let free = (0..FEEDS.len())
                .find(|id| !self.column_ids.contains(id))
                .unwrap();
            self.widths[free] = self.widths[old];
            self.column_ids[i] = free;
            self.height_weights[i] = DEFAULT_WEIGHT;
        }
        let before = before.filter(|p| p.feed().is_some()).and_then(|next| {
            self.columns
                .iter()
                .copied()
                .find(|&p| self.column(p) == self.column(next))
        });
        self.left[self.column_ids[i]] = left;
        self.feeds[i] = Position::Docked;
        move_before(&mut self.columns, panel, before);
    }

    fn stack(&mut self, panel: Panel, target: Panel, below: bool) {
        let (Some(i), Some(j)) = (panel.feed(), target.feed()) else {
            return;
        };
        if panel == target || self.position(target) != Position::Docked {
            return;
        }
        if self.column_ids[i] != self.column_ids[j] {
            self.height_weights[i] = DEFAULT_WEIGHT;
        }
        self.column_ids[i] = self.column_ids[j];
        self.feeds[i] = Position::Docked;
        let before = if below {
            let index = self.columns.iter().position(|&p| p == target).unwrap();
            self.columns.get(index + 1).copied()
        } else {
            Some(target)
        };
        move_before(&mut self.columns, panel, before);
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
                    let width = &mut self.widths[self.column_ids[i]];
                    *width = width.saturating_add_signed(delta).max(MIN_WIDTH as u16);
                }
            }
            Side {
                panel,
                left,
                before,
            } => self.place_column(panel, left, before),
            Stack {
                panel,
                target,
                below,
            } => self.stack(panel, target, below),
            Insert { panel, before } => {
                self.set(panel, Position::Docked);
                move_before(&mut self.order, panel, before);
            }
            Reset => *self = Self::default(),
        }
    }

    fn clamp_bottom_height(bounds: Rect, height: f32) -> f32 {
        // Leave room for preview even with both the menu and capture bar visible.
        let max = bounds.h - FOOTER - 2. * TOP - MIN_PREVIEW_HEIGHT - BOTTOM_GRIP;
        height.clamp(MIN_BOTTOM_HEIGHT, max.max(MIN_BOTTOM_HEIGHT))
    }

    pub fn row(&self, bounds: Rect) -> Row {
        let automatic = (bounds.h * 0.22).clamp(176., 204.);
        let preferred = self.bottom_height.map_or(automatic, f32::from);
        let height = Self::clamp_bottom_height(bounds, preferred);
        let y = bounds.b() - height - FOOTER;
        let mut row = Row {
            area: rect(0., y, bounds.w, height),
            slots: [None; COUNT],
            bounds,
        };
        let count = self.visible_columns().count() as f32;
        let extra = |id: usize| self.widths[id] as f32 - MIN_WIDTH;
        let desired = self.visible_columns().map(extra).sum::<f32>();
        let room = bounds.w - MIN_CENTER - count * (MIN_WIDTH + GAP);
        let ratio = (room / desired.max(1.)).clamp(0., 1.);
        let width = |id| MIN_WIDTH + extra(id) * ratio;
        let reserve = |side| {
            self.visible_columns()
                .filter(|&id| self.left[id] == side)
                .map(|id| width(id) + GAP)
                .sum::<f32>()
        };
        row.area.x = reserve(true);
        row.area.w -= row.area.x + reserve(false);
        for side in [true, false] {
            let mut x = if side { GAP } else { row.area.r() };
            for id in self.visible_columns().filter(|&id| self.left[id] == side) {
                let n = self.members(id).count() as f32;
                let available = row.area.b() - TOP - GAP * (n - 1.);
                let minimum = MIN_HEIGHT.min(available / n);
                let weight = |p: Panel| self.height_weights[p.feed().unwrap()] as f32;
                let total = self.members(id).map(weight).sum::<f32>();
                let mut y = TOP;
                for p in self.members(id) {
                    let h = minimum + (available - minimum * n) * weight(p) / total;
                    row.slots[p as usize] = Some(rect(x, y, width(id), h));
                    y += h + GAP;
                }
                x += width(id) + GAP;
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
    fn bottom_divider(&self) -> Option<Rect> {
        if self.slots[..BOTTOM].iter().all(Option::is_none) {
            return None;
        }
        Some(rect(
            self.area.x + GAP,
            self.area.y - BOTTOM_GRIP,
            self.area.w - 2. * GAP,
            BOTTOM_GRIP,
        ))
    }

    pub fn top(&self) -> f32 {
        self.bottom_divider().map_or(self.area.b(), |r| r.y)
    }

    pub fn guide(&self, command: Command, edge: f32) -> Rect {
        match command {
            Command::Stack { target, .. } => {
                let r = self.slots[target as usize].unwrap();
                rect(r.x, edge - 2., r.w, 4.)
            }
            Command::Side { .. } => rect(edge - 2., TOP, 4., self.area.b() - TOP),
            _ => rect(edge - 2., self.area.y, 4., self.area.h),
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
                    // Reserve the outer strips for side-by-side insertion, even at a corner.
                    let zone = (r.h * 0.28).min(120.);
                    if p != panel
                        && x >= r.x + r.w * 0.18
                        && x <= r.r() - r.w * 0.18
                        && y >= r.y
                        && y <= r.b()
                        && (y <= r.y + zone || y >= r.b() - zone)
                    {
                        let below = y > r.cy();
                        return Some((
                            Command::Stack {
                                panel,
                                target: p,
                                below,
                            },
                            if below { r.b() } else { r.y },
                        ));
                    }
                    if r.y == TOP && (r.x < self.area.x) == left && r.cx() > x && r.x < edge {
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
