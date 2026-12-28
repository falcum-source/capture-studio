//! Store only scene edits, never settings, decoded pictures or capture frames.
use super::{Action, Drag, Editor, Effect, Layer, Page, Source, SourceId};
use std::collections::VecDeque;

const LIMIT: usize = 64;

pub struct Snapshot {
    scene: usize,
    scene_count: usize,
    name: String,
    layers: Vec<Layer>,
    selected: Option<SourceId>,
    others: u16,
    side: usize,
}

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Snapshot>,
    redo: VecDeque<Snapshot>,
}

impl History {
    pub(super) fn remove_scene(&mut self, index: usize) {
        for stack in [&mut self.undo, &mut self.redo] {
            stack.retain_mut(|entry| {
                if entry.scene == index {
                    return false;
                }
                if entry.scene > index {
                    entry.scene -= 1;
                }
                true
            });
        }
    }
}

impl Snapshot {
    pub fn matches(&self, ui: &Editor) -> bool {
        self.scene == ui.doc.active
            && self.scene_count == ui.doc.scenes.len()
            && self.layers == ui.doc.scene().layers
    }

    /// A failed live edit must not leave the editor showing a different
    /// arrangement from the one still being broadcast.
    pub fn restore(&self, ui: &mut Editor) {
        ui.drag = None;
        ui.open(Page::Studio);
        ui.hits.clear();
        for hits in &mut ui.panel_hits {
            hits.clear();
        }
        if ui
            .history
            .undo
            .back()
            .is_some_and(|s| s.scene == self.scene && s.layers == self.layers)
        {
            ui.history.undo.pop_back();
        }
        // Removing the on-air scene can move an unrelated scene into its
        // old slot. Recover the accepted layout without overwriting that row.
        let index = if ui.doc.scenes.len() < self.scene_count {
            ui.doc
                .scenes
                .iter()
                .position(|s| s.name == self.name)
                .unwrap_or_else(|| {
                    ui.doc.scenes.push(super::Scene::new(self.name.clone()));
                    ui.doc.scenes.len() - 1
                })
        } else {
            self.scene
        };
        ui.doc.scenes[index].layers.clone_from(&self.layers);
        ui.select_scene(index);
        ui.layer_frames.iter_mut().for_each(Vec::clear);
        ui.video_status.fill(Default::default());
    }
}

impl Editor {
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            scene: self.doc.active,
            scene_count: self.doc.scenes.len(),
            name: self.doc.scene().name.clone(),
            layers: self.doc.scene().layers.clone(),
            selected: self.selected,
            others: self.others,
            side: self.side,
        }
    }

    pub(super) fn record_edit(&mut self, before: Snapshot) {
        if before.scene != self.doc.active || before.layers == self.doc.scene().layers {
            return;
        }
        let history = &mut self.history;
        history.redo.retain(|entry| entry.scene != before.scene);
        if history.undo.len() + history.redo.len() == LIMIT {
            // Evict the oldest undo, or the furthest redo if everything was undone.
            if history.undo.pop_front().is_none() {
                history.redo.pop_front();
            }
        }
        history.undo.push_back(before);
    }

    pub fn finish_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        if let Drag::Blur { index, initial, .. } = drag {
            let mut before = self.snapshot();
            before.layers[index].effects.blur = initial;
            self.record_edit(before);
        } else if let Drag::Source { items, clicked, .. } = drag {
            if items.iter().all(|(item, original)| {
                self.doc.scene().layers[item.id.index()].positions[item.side] == *original
            }) {
                // Keep a multi-selection for dragging, but a plain click selects only that source or group.
                if let Some(id) = clicked {
                    self.select_source(id);
                }
                return true;
            }
            let mut before = self.snapshot();
            for (item, original) in items {
                before.layers[item.id.index()].positions[item.side] = original;
            }
            self.record_edit(before);
        }
        true
    }

    pub fn action(&mut self, action: Action, input: &str) -> Effect {
        use Action::*;
        let edit = match action {
            Apply => matches!(
                self.page,
                Page::AddText | Page::EditText(_) | Page::EditTransform
            ),
            Delete => matches!(self.page, Page::RemoveLayer(_)),
            Group | Ungroup | Transform(_) | ResetCapture | Visible(_) | Lock(_) | Move(..)
            | Reorder(..) | AddFeed(_) | LinkHorizontal(_) | MakeIndependent(_)
            | DuplicateSource(_) | SetEffects(..) => true,
            _ => false,
        };
        let before = (edit && self.draft.is_none()).then(|| self.snapshot());
        let effect = self.apply_action(action, input);
        if let Some(before) = before.filter(|_| effect == Effect::Persist) {
            self.record_edit(before);
        }
        effect
    }

    /// When capture rejects a visibility change, roll it back without creating
    /// another edit that could later bring the rejected state back.
    pub fn reject_visibility(&mut self) {
        if let Some(before) = self.history.undo.pop_back() {
            self.doc.scene_mut().layers = before.layers;
        }
    }

    pub(crate) fn has_edit(&self, redo: bool) -> bool {
        let stack = if redo {
            &self.history.redo
        } else {
            &self.history.undo
        };
        stack.iter().any(|entry| entry.scene == self.doc.active)
    }

    pub(super) fn restore_edit(&mut self, redo: bool) -> Effect {
        if self.page != Page::Studio || !self.can_edit_sources() || self.drag.is_some() {
            return Effect::None;
        }
        let history = &mut self.history;
        let (from, to) = if redo {
            (&mut history.redo, &mut history.undo)
        } else {
            (&mut history.undo, &mut history.redo)
        };
        let Some(index) = from.iter().rposition(|s| s.scene == self.doc.active) else {
            return Effect::None;
        };
        let mut entry = from.remove(index).unwrap();
        let layers = &mut self.doc.scene_mut().layers;
        fn picture(layer: &Layer) -> Option<&std::path::PathBuf> {
            match &layer.source {
                Source::Picture(path) => Some(path),
                _ => None,
            }
        }
        let reload = layers
            .iter()
            .filter_map(picture)
            .ne(entry.layers.iter().filter_map(picture));
        // Row indices change on insertion, removal and reorder. Match preview
        // status by input so a camera never borrows another input's aspect.
        let previous = self.video_status;
        self.video_status = std::array::from_fn(|i| {
            entry
                .layers
                .get(i)
                .and_then(Layer::video)
                .and_then(|video| layers.iter().position(|l| l.video() == Some(video)))
                .map(|index| previous[index])
                .unwrap_or_default()
        });
        std::mem::swap(layers, &mut entry.layers);
        std::mem::swap(&mut self.selected, &mut entry.selected);
        std::mem::swap(&mut self.others, &mut entry.others);
        std::mem::swap(&mut self.side, &mut entry.side);
        to.push_back(entry);
        if !self.doc.vertical {
            self.choose_canvas(0);
        }
        self.reveal_selection();
        if reload {
            self.load_images();
        }
        self.simulation = None;
        self.focus = None;
        self.hover = None;
        self.layer_frames.iter_mut().for_each(Vec::clear);
        Effect::Persist
    }

    /// An opted-in browser may finish opening after a scene was duplicated,
    /// reordered or edited. Bind the session by protected device ID, never row.
    pub fn reconnect_browser(&mut self, device: &str, session: (usize, String)) {
        if device.is_empty() {
            return;
        }
        let scenes = std::iter::once(&mut self.doc)
            .chain(&mut self.draft)
            .flat_map(|doc| &mut doc.scenes)
            .map(|scene| &mut scene.layers);
        let history = self
            .history
            .undo
            .iter_mut()
            .chain(&mut self.history.redo)
            .map(|entry| &mut entry.layers);
        for layer in scenes.chain(history).flatten() {
            if let Source::Video(v) = &mut layer.source {
                if v.kind == super::SourceList::Browser && v.device == device && v.session.is_none()
                {
                    v.session = Some(session.clone());
                }
            }
        }
    }

    /// A window or browser may still be reachable via undo or redo.
    pub fn history_uses_session(&self, key: usize) -> bool {
        self.history
            .undo
            .iter()
            .chain(&self.history.redo)
            .any(|entry| {
                entry
                    .layers
                    .iter()
                    .filter_map(Layer::video)
                    .any(|v| v.session.as_ref().is_some_and(|(id, _)| *id == key))
            })
    }
}
