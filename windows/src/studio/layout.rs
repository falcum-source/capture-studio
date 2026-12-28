//! A linked source owns its input and effects once. Membership, stacking and
//! editor state determine how that source is used by each canvas.
use super::{Layer, Scene, MAX_LAYERS};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    Horizontal,
    Vertical,
    // Existing scenes had a single list and two placements.
    #[default]
    Linked,
}

impl Scope {
    pub fn only(side: usize) -> Self {
        if side == 0 {
            Self::Horizontal
        } else {
            Self::Vertical
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub visible: bool,
    pub locked: bool,
    pub group: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub scope: Scope,
    pub copy_number: u8,
    // Old scenes inherit the primary row until the first canvas-specific edit.
    vertical: Option<Row>,
    // Horizontal order is the vector order. Equal ranks preserve that order.
    rank: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub opacity: u8,
    pub saturation: u8,
    pub blur: u8,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            opacity: 100,
            saturation: 100,
            blur: 0,
        }
    }
}

impl Effects {
    pub fn bounded(self) -> Self {
        Self {
            opacity: self.opacity.min(100),
            saturation: self.saturation.min(100),
            blur: self.blur.min(100),
        }
    }

    /// The editor and static artwork use premultiplied RGBA. Colour changes
    /// preserve coverage, then opacity scales all four channels together.
    pub fn apply(self, image: &mut tiny_skia::Pixmap) {
        if self.blur != 0 {
            self.blur_artwork(image);
        }
        if self.opacity == 100 && self.saturation == 100 {
            return;
        }
        let opacity = u32::from(self.opacity.min(100));
        let saturation = u32::from(self.saturation.min(100));
        for pixel in image.data_mut().as_chunks_mut::<4>().0 {
            let grey = (54 * u32::from(pixel[0])
                + 183 * u32::from(pixel[1])
                + 19 * u32::from(pixel[2])
                + 128)
                / 256;
            for c in &mut pixel[..3] {
                let colour = (u32::from(*c) * saturation + grey * (100 - saturation) + 50) / 100;
                *c = ((colour * opacity + 50) / 100) as u8;
            }
            pixel[3] = ((u32::from(pixel[3]) * opacity + 50) / 100) as u8;
        }
    }
}

impl Layer {
    pub fn label(&self) -> std::borrow::Cow<'_, str> {
        match self.layout.copy_number {
            0 => self.name().into(),
            n => format!("Copy {n} · {}", self.name()).into(),
        }
    }

    pub fn linked(&self) -> bool {
        self.layout.scope == Scope::Linked
    }

    pub fn on(&self, side: usize) -> bool {
        self.linked() || self.layout.scope == Scope::only(side)
    }

    pub fn row(&self, side: usize) -> Row {
        if side == 1 && self.linked() {
            if let Some(row) = self.layout.vertical {
                return row;
            }
        }
        Row {
            visible: self.visible,
            locked: self.locked,
            group: self.group,
        }
    }

    pub fn shown(&self, side: usize) -> bool {
        self.on(side) && self.row(side).visible
    }

    pub fn set_row(&mut self, side: usize, row: Row) {
        if self.linked() {
            let vertical = if side == 1 { row } else { self.row(1) };
            self.layout.vertical = Some(vertical);
        }
        if side == 0 || !self.linked() {
            self.visible = row.visible;
            self.locked = row.locked;
            self.group = row.group;
        }
        if self.layout.vertical == Some(self.row(0)) {
            self.layout.vertical = None;
        }
    }

    /// Keep a single canvas when removing a link or making an independent copy.
    pub fn keep_side(&mut self, side: usize) {
        let row = self.row(side);
        self.layout.scope = Scope::only(side);
        self.layout.vertical = None;
        self.set_row(side, row);
    }

    pub fn link_vertical(&mut self) {
        self.layout.scope = Scope::Linked;
        self.layout.rank = 0;
        self.set_row(
            1,
            Row {
                visible: self.visible,
                locked: false,
                group: None,
            },
        );
    }
}

impl Scene {
    /// Front to back. Return storage indices so selection, capture and preview
    /// can use the same source ID even when the two lists have different gaps.
    pub fn order(
        &self,
        side: usize,
    ) -> impl DoubleEndedIterator<Item = usize> + ExactSizeIterator + Clone {
        let mut indices = [0; MAX_LAYERS];
        let mut n = 0;
        for (i, layer) in self.layers.iter().enumerate() {
            if layer.on(side) {
                indices[n] = i;
                n += 1;
            }
        }
        if side == 1 {
            indices[..n].sort_by_key(|&i| self.layers[i].layout.rank);
        }
        indices.into_iter().take(n)
    }

    pub fn set_vertical_order(&mut self, indices: impl Iterator<Item = usize>) {
        for (rank, i) in indices.enumerate() {
            self.layers[i].layout.rank = (rank + 1) as u8;
        }
    }

    pub fn neighbour(&self, i: usize, forward: bool, side: usize) -> Option<usize> {
        let index = self.order(side).position(|k| k == i)?;
        self.order(side)
            .nth(index.checked_add_signed(if forward { -1 } else { 1 })?)
    }

    pub fn prune_groups(&mut self) {
        for side in 0..2 {
            let mut counts = [0u8; MAX_LAYERS + 1];
            for i in self.order(side) {
                if let Some(id) = self.layers[i].row(side).group {
                    if let Some(count) = counts.get_mut(id as usize) {
                        *count += 1;
                    }
                }
            }
            for i in self.order(side) {
                let layer = &mut self.layers[i];
                let mut row = layer.row(side);
                if row
                    .group
                    .is_some_and(|id| id == 0 || counts.get(id as usize).is_none_or(|&n| n < 2))
                {
                    row.group = None;
                    layer.set_row(side, row);
                }
            }
        }
    }
}
