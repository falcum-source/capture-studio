use super::*;

impl Editor {
    /// Drawing and dragging use the same thumb, including its minimum grab size.
    pub(crate) fn source_thumb(&self, track: Rect, total: usize) -> Option<Rect> {
        if total <= self.rows || track.h <= 18. {
            return None;
        }
        let height = (track.h * self.rows as f32 / total as f32).max(18.);
        let travel = track.h - height;
        let top = track.y + travel * self.source_offset as f32 / (total - self.rows) as f32;
        Some(rect(track.cx() - 3.5, top, 7., height))
    }

    pub(super) fn editable_blur(&self, index: usize) -> Option<u8> {
        if self.page != Page::SourceEffects(index)
            || self.drag.is_some()
            || !self.can_edit_sources()
            || self.draft.is_some()
        {
            return None;
        }
        let layer = self.doc.scene().layers.get(index)?;
        (layer.on(self.side) && !layer.row(self.side).locked).then_some(layer.effects.blur)
    }

    /// Keep keyboard changes on the same undo and persistence path as Reset.
    pub fn blur_step(&self, increase: bool) -> Option<Action> {
        let Action::Blur(index) = self.focus? else {
            return None;
        };
        let current = self.editable_blur(index)?;
        let blur = current
            .saturating_add_signed(if increase { 1 } else { -1 })
            .min(100);
        (blur != current).then(|| {
            Action::SetEffects(
                index,
                Effects {
                    blur,
                    ..self.doc.scene().layers[index].effects
                },
            )
        })
    }

    pub fn can_duplicate(&self, index: usize) -> bool {
        let scene = self.doc.scene();
        scene.layers.get(index).is_some_and(|layer| {
            layer.on(self.side)
                && !layer.row(self.side).locked
                && if layer.video().is_some() {
                    scene.videos().count() < MAX_VIDEOS
                } else {
                    scene.overlay_room()
                }
        })
    }

    pub(super) fn choose_canvas(&mut self, side: usize) {
        if self.side != side {
            self.side = side;
            self.clear_selection();
            self.source_offset = 0;
            self.source_wheel_delta = 0;
            self.focus = None;
            self.hover = None;
        }
    }

    pub(super) fn duplicate_source(&mut self, index: usize, detach: bool) -> Effect {
        if !self.can_duplicate(index) || self.draft.is_some() {
            return Effect::None;
        }
        let side = self.side;
        let scene = self.doc.scene_mut();
        let mut copy = scene.layers[index].clone();
        copy.keep_side(side);
        let mut order: Vec<_> = scene.order(1).collect();
        if detach {
            if !scene.layers[index].linked() {
                return Effect::None;
            }
            scene.layers[index].keep_side(1 - side);
        } else {
            copy.group = None;
            copy.layout.copy_number = (1..=MAX_LAYERS as u8)
                .find(|&n| !scene.layers.iter().any(|l| l.layout.copy_number == n))
                .unwrap();
        }
        // Insert beside the original. Preserve both stacks, including the slot
        // occupied by the linked row when making it independent.
        for i in &mut order {
            if *i >= index {
                *i += 1;
            }
        }
        if side == 1 {
            let at = order.iter().position(|&i| i == index + 1).unwrap();
            if detach {
                order[at] = index;
            } else {
                order.insert(at, index);
            }
        }
        let id = copy.id(index);
        scene.layers.insert(index, copy);
        if side == 1 {
            scene.set_vertical_order(order.into_iter());
        }
        self.video_status[index..].rotate_right(1);
        self.video_status[index] = self.video_status[index + 1];
        self.select_source(id);
        self.open(Page::Studio);
        self.notice(
            if detach {
                "Source is now independent"
            } else {
                "Duplicate selected · Edit its effects in Sources"
            },
            false,
        );
        Effect::Persist
    }

    pub(super) fn link_source(&mut self, index: usize) -> Effect {
        if !self.doc.vertical || self.draft.is_some() || self.side != 1 {
            return Effect::None;
        }
        let scene = self.doc.scene_mut();
        let Some(layer) = scene
            .layers
            .get(index)
            .filter(|l| l.layout.scope == Scope::Horizontal)
        else {
            return Effect::None;
        };
        let id = layer.id(index);
        let order = scene.order(1);
        scene.set_vertical_order(order);
        scene.layers[index].link_vertical();
        self.select_source(id);
        self.open(Page::Studio);
        self.notice(
            "Linked to Horizontal · Source and effects are shared",
            false,
        );
        Effect::Persist
    }
}
