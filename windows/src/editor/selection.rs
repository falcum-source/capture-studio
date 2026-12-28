use super::{Action, Editor, Effect, Page, Rect, SourceId};
use crate::studio::{Placement, Scene, MAX_LAYERS};

// Source IDs are row indices. A scene has at most 16 rows, including videos.
// Store group membership on the layer itself so it follows reordering.
const _: () = assert!(MAX_LAYERS <= u16::BITS as usize);

impl Scene {
    fn members(&self, index: usize, side: usize) -> u16 {
        let Some(layer) = self.layers.get(index).filter(|l| l.on(side)) else {
            return 0;
        };
        let Some(group) = layer.row(side).group else {
            return 1 << index;
        };
        self.layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.on(side) && l.row(side).group == Some(group))
            .fold(0, |mask, (i, _)| mask | (1 << i))
    }
}

impl Editor {
    pub fn selection(&self) -> u16 {
        self.selected
            .map_or(0, |id| self.others | (1 << id.index()))
    }

    pub fn is_selected(&self, i: usize) -> bool {
        self.selection() & (1 << i) != 0
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.others = 0;
    }

    pub(super) fn reveal_selection(&mut self) {
        if let Some(id) = self.selected {
            let Some(row) = self
                .doc
                .scene()
                .order(self.side)
                .position(|i| i == id.index())
            else {
                return;
            };
            self.source_offset = self
                .source_offset
                .min(row)
                .max((row + 1).saturating_sub(self.rows));
        }
    }

    pub fn select_source(&mut self, id: SourceId) {
        let members = self.doc.scene().members(id.index(), self.side);
        if members != 0 {
            self.selected = Some(id);
            self.others = members & !(1 << id.index());
            self.reveal_selection();
        }
    }

    /// Shift-click toggles the entire clicked group, or just one ungrouped row.
    pub fn shift_select(&mut self, id: SourceId, x: f32, y: f32) {
        if self.page != Page::Studio || !self.can_edit_sources() || self.drag.is_some() {
            return;
        }
        if let Some(side) = self.stages.iter().position(|r| r.contains(x, y)) {
            let scene = self.doc.scene();
            if side != self.side
                && (0..scene.layers.len()).any(|i| {
                    self.is_selected(i) && scene.members(i, side) != scene.members(i, self.side)
                })
            {
                self.clear_selection();
            }
            self.side = side;
        }
        let members = self.doc.scene().members(id.index(), self.side);
        if members == 0 {
            return;
        }
        let mask = self.selection() ^ members;
        if mask == 0 {
            self.clear_selection();
            return;
        }
        let primary = if mask & members != 0 {
            id.index()
        } else {
            mask.trailing_zeros() as usize
        };
        self.selected = Some(self.doc.scene().layers[primary].id(primary));
        self.others = mask & !(1 << primary);
        self.reveal_selection();
    }

    pub(crate) fn selection_bounds(&self, side: usize) -> Option<Rect> {
        self.doc
            .scene()
            .layers
            .iter()
            .enumerate()
            .filter(|(i, _)| self.is_selected(*i))
            .filter_map(|(i, l)| self.editable(l.id(i), side).map(|(f, _)| f.visible))
            .reduce(Rect::union)
    }

    pub(super) fn canvas_quality(&self) -> crate::studio::Quality {
        let side = self.side;
        if let Some(group) = self.live.as_ref().and_then(|live| {
            live.groups
                .iter()
                .find(|g| (g.quality.width < g.quality.height) == (side == 1))
        }) {
            return group.quality;
        }
        let mut profile = self
            .doc
            .outputs
            .active()
            .map(|(_, d)| d.profile)
            .find(|p| p.vertical == (side == 1))
            .unwrap_or_else(|| self.doc.outputs.local());
        profile.vertical = side == 1;
        profile.quality(self.doc.tier)
    }

    /// Move in output pixels, independently of the size and DPI of the preview.
    /// A held key records the starting layout only once.
    pub fn nudge(&mut self, step: (i32, i32), repeat: bool) -> bool {
        if self.page != Page::Studio
            || !self.can_edit_sources()
            || !self.doc.preview
            || self.drag.is_some()
            || self.selected.is_none()
            || matches!(
                self.focus,
                Some(Action::Gain(_) | Action::AppGain(_) | Action::Style(_) | Action::Field(_))
            )
        {
            return false;
        }
        let side = self.side;
        let stage = self.stages[side];
        if stage.w <= 0.
            || stage.h <= 0.
            || self.layer_frames[side].len() != self.doc.scene().layers.len()
        {
            return false;
        }
        let q = self.canvas_quality();
        let mut dx = step.0 as f32 * stage.w / q.width as f32;
        let mut dy = step.1 as f32 * stage.h / q.height as f32;
        let mut movable = self.selection();
        for (i, layer) in self.doc.scene().layers.iter().enumerate() {
            if !self.is_selected(i) {
                continue;
            }
            if let Some((frame, _)) = self.editable(layer.id(i), side) {
                frame.limit_move(stage, layer.video().is_some(), &mut dx, &mut dy);
            } else {
                movable &= !(1 << i);
            }
        }
        if movable == 0 || (dx == 0. && dy == 0.) {
            return false;
        }
        let before = (!repeat).then(|| self.snapshot());
        for (i, layer) in self.doc.scene_mut().layers.iter_mut().enumerate() {
            if movable & (1 << i) == 0 {
                continue;
            }
            // Several key messages can arrive before the next paint.
            let frame = &mut self.layer_frames[side][i];
            for r in [&mut frame.visible, &mut frame.full] {
                r.x += dx;
                r.y += dy;
            }
            let pos = &mut layer.positions[side];
            let auto = *pos == Placement::FIT;
            if auto {
                pos.width = frame.full.w / stage.w;
            }
            if auto || dx != 0. {
                pos.x = (frame.visible.x - stage.x) / stage.w;
            }
            if auto || dy != 0. {
                pos.y = (frame.visible.y - stage.y) / stage.h;
            }
        }
        if let Some(before) = before {
            self.record_edit(before);
        }
        true
    }

    pub fn can_group(&self) -> bool {
        self.selected
            .is_some_and(|id| self.selection() != self.doc.scene().members(id.index(), self.side))
    }

    pub fn can_ungroup(&self) -> bool {
        self.doc
            .scene()
            .layers
            .iter()
            .enumerate()
            .any(|(i, layer)| layer.row(self.side).group.is_some() && self.is_selected(i))
    }

    pub(super) fn group_sources(&mut self, group: bool) -> Effect {
        let enabled = if group {
            self.can_group()
        } else {
            self.can_ungroup()
        };
        if !enabled || self.page != Page::Studio || self.drag.is_some() {
            return Effect::None;
        }
        let mask = self.selection();
        let layers = &mut self.doc.scene_mut().layers;
        // Allocate a number unused by the rest of the scene.
        let number = group.then(|| {
            (1..=MAX_LAYERS as u8)
                .find(|&n| {
                    !layers.iter().enumerate().any(|(i, l)| {
                        mask & (1 << i) == 0 && l.on(self.side) && l.row(self.side).group == Some(n)
                    })
                })
                .unwrap()
        });
        for (i, layer) in layers.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                let mut row = layer.row(self.side);
                row.group = number;
                layer.set_row(self.side, row);
            }
        }
        Effect::Persist
    }
}
