//! All sizes are logical editor pixels. Use the layout at pointer-down for
//! every move so a long drag can return to its original position exactly.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Divider {
    Column(Panel),
    Rows(Panel, Panel),
    Bottom,
}

impl Row {
    /// Each column owns its edge facing the canvas. A shared divider trades
    /// space between neighbours, the innermost divider resizes the workspace.
    pub fn dividers(&self) -> impl Iterator<Item = (Divider, Rect)> + '_ {
        let feeds = FEEDS.into_iter().filter_map(|p| {
            let r = self.slots[p as usize]?;
            if r.y == TOP {
                let x = if r.x < self.area.x {
                    r.r() + GAP / 2.
                } else {
                    r.x - GAP / 2.
                };
                Some((
                    Divider::Column(p),
                    rect(x - 4., TOP, 8., self.area.b() - TOP),
                ))
            } else {
                let above = FEEDS.into_iter().find(|&q| {
                    self.slots[q as usize]
                        .is_some_and(|a| a.x == r.x && (a.b() + GAP - r.y).abs() < 0.1)
                })?;
                Some((
                    Divider::Rows(above, p),
                    rect(r.x + 3., r.y - GAP / 2. - 4., r.w - 6., 8.),
                ))
            }
        });
        feeds.chain(self.bottom_divider().map(|r| (Divider::Bottom, r)))
    }
}

pub struct Resize {
    pub original: Layout,
    row: Row,
    divider: Divider,
    x: f32,
    y: f32,
}

impl Resize {
    pub fn begin(layout: &Layout, row: Row, divider: Divider, x: f32, y: f32) -> Option<Self> {
        row.dividers()
            .any(|(d, r)| d == divider && r.contains(x, y))
            .then(|| Self {
                original: layout.clone(),
                row,
                divider,
                x,
                y,
            })
    }

    pub fn update(&self, layout: &mut Layout, x: f32, y: f32) {
        layout.clone_from(&self.original);
        let slot = |p: Panel| self.row.slots[p as usize].unwrap();
        match self.divider {
            Divider::Bottom => {
                let delta = self.y - y;
                if delta.abs() >= 0.5 {
                    let requested = self.row.area.h + delta;
                    let height = Layout::clamp_bottom_height(self.row.bounds, requested);
                    layout.bottom_height = Some(height.round() as u16);
                }
            }
            Divider::Column(p) => {
                let id = layout.column(p);
                let r = slot(p);
                let left = layout.left[id];
                let delta = if left { x - self.x } else { self.x - x };
                if delta.abs() < 0.5 {
                    return;
                }
                let mut widths = layout.widths;
                let mut neighbour = None;
                // Start from displayed widths, including on narrower screens
                // where saved widths were scaled to fit.
                for other in layout.visible_columns() {
                    let s = slot(layout.members(other).next().unwrap());
                    widths[other] = s.w.round() as u16;
                    let gap = if left { s.x - r.r() } else { r.x - s.r() };
                    if (gap - GAP).abs() < 0.1 {
                        neighbour = Some(other)
                    }
                }
                let room = neighbour.map_or(self.row.area.w - MIN_CENTER, |i| {
                    widths[i] as f32 - MIN_WIDTH
                });
                let change = delta.clamp(MIN_WIDTH - r.w, room.max(0.)).round() as i32;
                widths[id] = (widths[id] as i32 + change) as u16;
                if let Some(other) = neighbour {
                    widths[other] = (widths[other] as i32 - change) as u16;
                }
                layout.widths = widths;
            }
            Divider::Rows(above, below) => {
                let a = above.feed().unwrap();
                let b = below.feed().unwrap();
                let available = slot(above).h + slot(below).h - 2. * MIN_HEIGHT;
                if available <= 0. {
                    return;
                }
                let total = (layout.height_weights[a] + layout.height_weights[b]).min(16000);
                let pixels = slot(above).h - MIN_HEIGHT + y - self.y;
                let share = (pixels / available * total as f32)
                    .round()
                    .clamp(1., total as f32 - 1.) as u16;
                layout.height_weights[a] = share;
                layout.height_weights[b] = total - share;
            }
        }
    }
}
