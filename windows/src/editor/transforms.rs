use super::*;
use crate::transform::Orientation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextMenu {
    pub x: i32,
    pub y: i32,
    pub source: Option<usize>,
    pub preview: bool,
    pub expanded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformCommand {
    Edit,
    Copy,
    Paste,
    Reset,
    Clockwise,
    Anticlockwise,
    HalfTurn,
    FlipHorizontal,
    FlipVertical,
    Fit,
    Stretch,
    Centre,
    CentreVertical,
    CentreHorizontal,
}

impl TransformCommand {
    fn orientation(self) -> Orientation {
        use TransformCommand::*;
        match self {
            Clockwise => Orientation::CLOCKWISE,
            Anticlockwise => Orientation::ANTICLOCKWISE,
            HalfTurn => Orientation::HALF,
            FlipHorizontal => Orientation::HORIZONTAL,
            FlipVertical => Orientation::VERTICAL,
            _ => Orientation::IDENTITY,
        }
    }
}

impl Editor {
    pub fn preview_menu(&mut self, x: f32, y: f32) -> bool {
        let Some(menu) = self.source_context(None, x, y) else {
            return false;
        };
        self.page = Page::PreviewMenu(menu);
        self.hover = None;
        self.focus = Some(if menu.source.is_some() {
            Action::TransformMenu
        } else {
            Action::TogglePreview
        });
        self.hits.clear();
        true
    }

    pub(super) fn in_source_list(&self, panel: Option<Panel>, x: f32, y: f32) -> bool {
        self.source_rows.contains(x, y)
            && match self.doc.panels.position(Panel::Sources) {
                panels::Position::Docked => panel.is_none(),
                panels::Position::Floating(_) => panel == Some(Panel::Sources),
                panels::Position::Hidden => false,
            }
    }

    pub fn source_context(&mut self, panel: Option<Panel>, x: f32, y: f32) -> Option<ContextMenu> {
        if self.draft.is_some()
            || self.drag.is_some()
            || !matches!(self.page, Page::Studio | Page::PreviewMenu(..))
        {
            return None;
        }
        let preview = panel.is_none() && self.preview_area.contains(x, y);
        let side = self
            .stages
            .iter()
            .position(|stage| preview && stage.contains(x, y));
        let layers = &self.doc.scene().layers;
        // The row includes its eye, lock and options buttons. A second right
        // click can retarget the menu even after it replaced the studio hit map.
        let source = if !self.can_edit_sources() {
            None
        } else if self.in_source_list(panel, x, y) {
            let row = ((y - self.source_rows.y) / LIST_ROW) as usize;
            let index = row + self.source_offset;
            (row < self.rows)
                .then(|| self.doc.scene().order(self.side).nth(index))
                .flatten()
        } else if preview {
            match self.hit(x, y) {
                Some(Action::Select(id)) => Some(id.index()),
                Some(Action::Resize(_)) => self.selected.map(SourceId::index),
                _ => side.and_then(|side| {
                    self.doc.scene().order(side).find(|&i| {
                        layers[i].shown(side)
                            && self.layer_frames[side]
                                .get(i)
                                .is_some_and(|f| f.visible.contains(x, y))
                    })
                }),
            }
        } else {
            None
        };
        if let Some(i) = source {
            let id = layers[i].id(i);
            if let Some(side) = side {
                self.choose_canvas(side);
            }
            if !self.is_selected(i) {
                self.select_source(id);
            }
        } else if !preview {
            return None;
        }
        Some(ContextMenu {
            x: x.round() as i32,
            y: y.round() as i32,
            source,
            preview,
            expanded: false,
        })
    }

    fn transform_targets(&self) -> impl Iterator<Item = (usize, &Layer)> {
        self.doc
            .scene()
            .layers
            .iter()
            .enumerate()
            .filter(|(i, l)| self.is_selected(*i) && l.shown(self.side) && !l.row(self.side).locked)
    }

    pub fn can_transform(&self, command: TransformCommand) -> bool {
        use TransformCommand::*;
        let count = self.transform_targets().count();
        count > 0
            && (!matches!(command, Edit | Copy | Paste) || self.selection().count_ones() == 1)
            && (command != Paste || self.copied_transform.is_some())
    }

    fn output_rect(&self) -> Rect {
        let q = self.canvas_quality();
        rect(0., 0., q.width as f32, q.height as f32)
    }

    fn layer_geometry(&self, i: usize, stage: Rect, canvas: &Canvas) -> (Frame, f32) {
        let layer = &self.doc.scene().layers[i];
        let pos = layer.positions[self.side];
        let aspect = self.layer_aspect(i, canvas);
        let frame = if layer.video().is_some() {
            pos.video_frame(stage, aspect)
        } else {
            pos.frame(stage, aspect, false)
        };
        (frame, aspect)
    }

    pub(super) fn transform(&mut self, command: TransformCommand) -> Effect {
        use TransformCommand::*;
        if self.page != Page::Studio
            || self.drag.is_some()
            || !self.can_edit_sources()
            || !self.can_transform(command)
        {
            return Effect::None;
        }
        if command == Edit {
            self.open(Page::EditTransform);
            return Effect::Redraw;
        }
        let side = self.side;
        let stage = self.output_rect();
        // Work in output pixels even with the preview disabled or between paints.
        let canvas = Canvas::new(1, 1, 1.);
        let items: Vec<_> = self
            .transform_targets()
            .map(|(i, _)| {
                let (frame, aspect) = self.layer_geometry(i, stage, &canvas);
                (i, frame, aspect)
            })
            .collect();
        let bounds = items
            .iter()
            .map(|(_, f, _)| f.visible)
            .reduce(Rect::union)
            .unwrap();
        let orientation = command.orientation();
        let mut dest = bounds;
        match command {
            Copy => {
                let (i, frame, _) = items[0];
                // Resolve auto-fit so pasting onto a different input copies its size.
                self.copied_transform = Some(Placement {
                    x: frame.visible.x / stage.w,
                    y: frame.visible.y / stage.h,
                    width: frame.full.w / stage.w,
                    height: frame.full.h / stage.h,
                    ..self.doc.scene().layers[i].positions[side]
                });
                self.notice("Transform copied", false);
                return Effect::Redraw;
            }
            Fit => {
                let aspect = if items.len() == 1 {
                    let (i, _, aspect) = items[0];
                    let pos = self.doc.scene().layers[i].positions[side];
                    let aspect = if pos.orientation.swaps_axes() {
                        1. / aspect
                    } else {
                        aspect
                    };
                    aspect * (1. - pos.crop.left - pos.crop.right)
                        / (1. - pos.crop.top - pos.crop.bottom)
                } else {
                    bounds.w / bounds.h
                };
                dest = stage.fit(aspect);
            }
            Stretch => dest = stage,
            Centre | CentreVertical | CentreHorizontal => {
                if command != CentreVertical {
                    dest.x = stage.cx() - bounds.w / 2.;
                }
                if command != CentreHorizontal {
                    dest.y = stage.cy() - bounds.h / 2.;
                }
                let (mut dx, mut dy) = (dest.x - bounds.x, dest.y - bounds.y);
                for (i, frame, _) in &items {
                    frame.limit_move(
                        stage,
                        self.doc.scene().layers[*i].video().is_some(),
                        &mut dx,
                        &mut dy,
                    );
                }
                if dx == 0. && dy == 0. {
                    return Effect::Redraw;
                }
                dest.x = bounds.x + dx;
                dest.y = bounds.y + dy;
            }
            Clockwise | Anticlockwise => {
                let scale = (stage.w / bounds.h).min(stage.h / bounds.w).min(1.);
                dest.w = bounds.h * scale;
                dest.h = bounds.w * scale;
                dest.x = (bounds.cx() - dest.w / 2.).clamp(0., (stage.w - dest.w).max(0.));
                dest.y = (bounds.cy() - dest.h / 2.).clamp(0., (stage.h - dest.h).max(0.));
            }
            _ => {}
        }
        let single = items.len() == 1;
        let layers = &mut self.doc.scene_mut().layers;
        for (i, frame, _) in items {
            let old = layers[i].positions[side];
            let video = layers[i].video().is_some();
            let mut pos = match command {
                Reset => match layers[i].source {
                    Source::Video(_) => Placement::FIT,
                    Source::Audience(feed) => {
                        feed.layer(if feed == Feed::Chat { 6 } else { 1 }).positions[side]
                    }
                    _ => Placement::overlay(
                        layers[i + 1..]
                            .iter()
                            .filter(|l| l.on(side) && l.video().is_none())
                            .count(),
                    )[side],
                },
                Paste => self.copied_transform.unwrap(),
                Fit if single
                    && video
                    && old.orientation == Orientation::IDENTITY
                    && old.crop == Crop::default() =>
                {
                    Placement::FIT
                }
                _ => {
                    let r = orientation.region(bounds, dest, frame.visible);
                    let crop = orientation.crop(old.crop);
                    let stretched =
                        command == Stretch || (old.height > 0. && !(single && command == Fit));
                    Placement {
                        x: r.x / stage.w,
                        y: r.y / stage.h,
                        width: r.w / stage.w / (1. - crop.left - crop.right),
                        height: if stretched {
                            r.h / stage.h / (1. - crop.top - crop.bottom)
                        } else {
                            0.
                        },
                        crop,
                        orientation: old.orientation.then(orientation),
                    }
                }
            };
            if pos != Placement::FIT {
                pos.normalise(video);
            }
            layers[i].positions[side] = pos;
        }
        Effect::Persist
    }

    pub fn transform_values(&self) -> [String; 8] {
        let Some((i, layer)) = self.transform_targets().next() else {
            return Default::default();
        };
        let (frame, _) = self.layer_geometry(i, self.output_rect(), &Canvas::new(1, 1, 1.));
        let crop = layer.positions[self.side].crop;
        [
            frame.visible.x,
            frame.visible.y,
            frame.full.w,
            frame.full.h,
            crop.left * 100.,
            crop.top * 100.,
            crop.right * 100.,
            crop.bottom * 100.,
        ]
        .map(|n| {
            format!("{:.3}", n)
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        })
    }

    pub(super) fn apply_transform(&mut self, input: &str) -> Effect {
        if !self.can_transform(TransformCommand::Edit) {
            return Effect::None;
        }
        let mut values = input
            .split('\n')
            .map(|s| s.trim().parse::<f32>().ok().filter(|n| n.is_finite()));
        let mut numbers = [0.; 8];
        for value in &mut numbers {
            let Some(n) = values.next().flatten() else {
                self.notice("Enter a number in every field.", true);
                return Effect::Redraw;
            };
            *value = n;
        }
        let [x, y, width, height, left, top, right, bottom] = numbers;
        if left.min(top).min(right).min(bottom) < 0. || left + right > 98. || top + bottom > 98. {
            self.notice("Leave at least 2% visible on each axis.", true);
            return Effect::Redraw;
        }
        let stage = self.output_rect();
        let i = self.selected.unwrap().index();
        let layer = &self.doc.scene().layers[i];
        let video = layer.video().is_some();
        let limit = if video { 4. } else { 1. };
        if width < 1.
            || height < 1.
            || width * (1. - (left + right) / 100.) > stage.w * limit + 0.01
            || height * (1. - (top + bottom) / 100.) > stage.h * limit + 0.01
        {
            self.notice("Size is outside the visible limits of this source.", true);
            return Effect::Redraw;
        }
        let mut pos = layer.positions[self.side];
        let original = self.transform_values();
        let changed = |i: usize| original[i].parse::<f32>().ok() != Some(numbers[i]);
        if (0..8).any(changed) {
            pos.x = x / stage.w;
            pos.y = y / stage.h;
            pos.width = width / stage.w;
            if changed(2) || changed(3) || pos.height > 0. {
                pos.height = height / stage.h;
            }
            pos.crop = Crop {
                left: left / 100.,
                top: top / 100.,
                right: right / 100.,
                bottom: bottom / 100.,
            };
            pos.normalise(video);
            self.doc.scene_mut().layers[i].positions[self.side] = pos;
        }
        self.open(Page::Studio);
        Effect::Persist
    }
}
