use super::{rect, Editor, Effect, Page, Rect, SourceId};
use crate::studio::{Scene, MAX_LAYERS};

// Source IDs are row indices. A scene has at most 16 rows, including videos.
// Store group membership on the layer itself so it follows reordering.
const _: () = assert!(MAX_LAYERS <= u16::BITS as usize);

impl Scene {
    fn members(&self, index: usize) -> u16 {
        let Some(layer) = self.layers.get(index) else {
            return 0;
        };
        let Some(group) = layer.group else {
            return 1 << index;
        };
        self.layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.group == Some(group))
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
            let row = id.index();
            self.source_offset = self
                .source_offset
                .min(row)
                .max((row + 1).saturating_sub(self.rows));
        }
    }

    pub fn select_source(&mut self, id: SourceId) {
        let members = self.doc.scene().members(id.index());
        if members != 0 {
            self.selected = Some(id);
            self.others = members & !(1 << id.index());
            self.reveal_selection();
        }
    }

    /// Shift-click toggles the entire clicked group, or just one ungrouped row.
    pub fn shift_select(&mut self, id: SourceId, x: f32, y: f32) {
        if self.page != Page::Studio || self.live.is_some() || self.drag.is_some() {
            return;
        }
        let members = self.doc.scene().members(id.index());
        if members == 0 {
            return;
        }
        if let Some(side) = self.stages.iter().position(|r| r.contains(x, y)) {
            self.side = side;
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
            .reduce(|a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                rect(x, y, a.r().max(b.r()) - x, a.b().max(b.b()) - y)
            })
    }

    pub fn can_group(&self) -> bool {
        self.selected
            .is_some_and(|id| self.selection() != self.doc.scene().members(id.index()))
    }

    pub fn can_ungroup(&self) -> bool {
        self.doc
            .scene()
            .layers
            .iter()
            .enumerate()
            .any(|(i, layer)| layer.group.is_some() && self.is_selected(i))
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
                    !layers
                        .iter()
                        .enumerate()
                        .any(|(i, l)| mask & (1 << i) == 0 && l.group == Some(n))
                })
                .unwrap()
        });
        for (i, layer) in layers.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                layer.group = number;
            }
        }
        Effect::Persist
    }
}
