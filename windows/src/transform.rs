//! Shared geometry for source editing, the preview and the video processor.
mod orientation;
use crate::{
    draw::{rect, Rect},
    studio::{Crop, Placement},
};
pub use orientation::Orientation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceId {
    Video(usize),
    Layer(usize),
}

impl SourceId {
    pub fn index(self) -> usize {
        match self {
            Self::Video(i) | Self::Layer(i) => i,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Handle {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    /// Signed directions from the centre. Zero means the midpoint of an edge.
    fn axes(self) -> (f32, f32) {
        use Handle::*;
        match self {
            TopLeft => (-1., -1.),
            Top => (0., -1.),
            TopRight => (1., -1.),
            Right => (1., 0.),
            BottomRight => (1., 1.),
            Bottom => (0., 1.),
            BottomLeft => (-1., 1.),
            Left => (-1., 0.),
        }
    }

    pub fn point(self, r: Rect) -> (f32, f32) {
        let (x, y) = self.axes();
        (r.cx() + x * r.w / 2., r.cy() + y * r.h / 2.)
    }
}

// Limit extreme crops so there is always a recoverable piece of the source.
const MIN_FRACTION: f32 = 0.02;
const MAX_ZOOM: f32 = 4.;

impl Placement {
    /// Auto-fit follows the input aspect until the first manual transform.
    pub const FIT: Self = Self {
        x: 0.,
        y: 0.,
        width: 0.,
        height: 0.,
        orientation: Orientation::IDENTITY,
        crop: Crop {
            left: 0.,
            right: 0.,
            top: 0.,
            bottom: 0.,
        },
    };
    pub fn video_frame(self, stage: Rect, aspect: f32) -> Frame {
        Frame::capture(stage, aspect, (self != Self::FIT).then_some(self))
    }

    pub(crate) fn normalise(&mut self, capture: bool) {
        for (start, end) in [
            (&mut self.crop.left, &mut self.crop.right),
            (&mut self.crop.top, &mut self.crop.bottom),
        ] {
            *start = start.clamp(0., 1. - MIN_FRACTION);
            *end = end.clamp(0., (1. - MIN_FRACTION - *start).max(0.));
        }
        let max = if capture { MAX_ZOOM } else { 1. };
        self.width = self
            .width
            .clamp(0.001, max / (1. - self.crop.left - self.crop.right));
        self.height = if self.height > 0. {
            self.height
                .clamp(0.001, max / (1. - self.crop.top - self.crop.bottom))
        } else {
            0.
        };
        self.x = self.x.clamp(-max, 1.);
        self.y = self.y.clamp(-max, 1.);
    }

    pub fn frame(self, stage: Rect, aspect: f32, capture: bool) -> Frame {
        let c = self.crop;
        let aspect = if self.orientation.swaps_axes() {
            1. / aspect
        } else {
            aspect
        };
        let mut width = stage.w * self.width;
        let height = if self.height > 0. {
            stage.h * self.height
        } else {
            let max = if capture { MAX_ZOOM } else { 1. };
            width = width.min(stage.h * aspect * max / (1. - c.top - c.bottom));
            width / aspect
        };
        let mut visible = rect(
            stage.x + stage.w * self.x,
            stage.y + stage.h * self.y,
            width * (1. - c.left - c.right),
            height * (1. - c.top - c.bottom),
        );
        constrain(&mut visible, stage, capture);
        Frame {
            full: rect(
                visible.x - width * c.left,
                visible.y - height * c.top,
                width,
                height,
            ),
            visible,
        }
    }
}

// A display filling the entire canvas must still be movable. Keep a strip in
// reach even after the captured window changes aspect ratio. Overlays stay inside.
fn constrain(r: &mut Rect, stage: Rect, capture: bool) {
    let overflow = |size: f32, span: f32| {
        if capture {
            (size - span * 0.05).max(0.)
        } else {
            0.
        }
    };
    let dx = overflow(r.w, stage.w);
    let dy = overflow(r.h, stage.h);
    r.x =
        r.x.clamp(stage.x - dx, (stage.r() - r.w + dx).max(stage.x - dx));
    r.y =
        r.y.clamp(stage.y - dy, (stage.b() - r.h + dy).max(stage.y - dy));
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub full: Rect,
    pub visible: Rect,
}

impl Frame {
    // Limit a common translation by each member so the selection stays rigid.
    pub(crate) fn limit_move(self, stage: Rect, video: bool, dx: &mut f32, dy: &mut f32) {
        let r = self.visible;
        let requested = rect(r.x + *dx, r.y + *dy, r.w, r.h);
        let mut moved = requested;
        constrain(&mut moved, stage, video);
        // Unconstrained members must not round a shared delta away from the edge.
        if moved.x != requested.x {
            *dx = (moved.x - r.x).clamp(dx.min(0.), dx.max(0.));
        }
        if moved.y != requested.y {
            *dy = (moved.y - r.y).clamp(dy.min(0.), dy.max(0.));
        }
    }

    pub fn capture(stage: Rect, aspect: f32, placement: Option<Placement>) -> Self {
        match placement {
            Some(p) => p.frame(stage, aspect, true),
            None => {
                let full = stage.fit(aspect);
                Self {
                    full,
                    visible: full,
                }
            }
        }
    }

    pub fn clip(self, stage: Rect) -> Rect {
        let r = self.visible;
        let (x, y) = (r.x.max(stage.x), r.y.max(stage.y));
        rect(x, y, r.r().min(stage.r()) - x, r.b().min(stage.b()) - y)
    }

    /// Map the clipped output back to the original capture pixels. NV12
    /// destinations need even coordinates. RGB source pixels can be odd.
    pub fn video_rects(self, stage: Rect, width: i32, height: i32) -> ([i32; 4], [i32; 4]) {
        self.oriented_rects(stage, width, height, Orientation::IDENTITY)
    }

    pub fn oriented_rects(
        self,
        stage: Rect,
        width: i32,
        height: i32,
        orientation: Orientation,
    ) -> ([i32; 4], [i32; 4]) {
        let r = self.clip(stage);
        let full = self.full;
        let source = if orientation == Orientation::IDENTITY {
            r
        } else {
            orientation.source_rect(full, r)
        };
        let input = |a: f32, b: f32, start: f32, size: f32, pixels: i32| {
            let map = |p: f32| ((p - start) / size * pixels as f32).round() as i32;
            let l = map(a).clamp(0, pixels - 1);
            (l, map(b).clamp(l + 1, pixels))
        };
        let (l, u) = input(source.x, source.r(), full.x, full.w, width);
        let (t, v) = input(source.y, source.b(), full.y, full.h, height);
        let even = |p: f32| (p.round() as i32) & !1;
        let w = even(r.w).max(2);
        let h = even(r.h).max(2);
        let x = even(r.x - stage.x).min(stage.w as i32 - w);
        let y = even(r.y - stage.y).min(stage.h as i32 - h);
        ([l, t, u, v], [x, y, x + w, y + h])
    }
}

/// Snapshot on mouse down. Redrawing or hitting a limit mid-drag must not
/// change the anchor or accumulate rounding errors.
#[derive(Clone, Copy)]
pub struct SourceDrag {
    pub id: SourceId,
    pub side: usize,
    pub stage: Rect,
    pub frame: Frame,
    pub crop: Crop,
    pub handle: Option<Handle>,
}

impl SourceDrag {
    pub fn placement(self, dx: f32, dy: f32, alt: bool) -> Placement {
        let stage = self.stage;
        let capture = matches!(self.id, SourceId::Video(_));
        let mut r = self.frame.visible;
        let mut width = self.frame.full.w;
        let mut crop = self.crop;
        match self.handle {
            None => {
                r.x += dx;
                r.y += dy;
            }
            Some(handle) if alt => {
                // Change only the dragged insets. Keep all remaining pixels
                // at their original coordinates, including when uncropping.
                let full = self.frame.full;
                let (sx, sy) = handle.axes();
                let trim = |old: f32, opposite: f32, delta: f32, size: f32, room: f32| {
                    let min = if capture {
                        0.
                    } else {
                        (old - room.max(0.) / size).max(0.)
                    };
                    let keep = (10. / size).clamp(MIN_FRACTION, 0.25);
                    let max = (1. - opposite - keep).max(old);
                    (old + delta / size).clamp(min, max)
                };
                if sx < 0. {
                    crop.left = trim(crop.left, crop.right, dx, full.w, r.x - stage.x);
                } else if sx > 0. {
                    crop.right = trim(crop.right, crop.left, -dx, full.w, stage.r() - r.r());
                }
                if sy < 0. {
                    crop.top = trim(crop.top, crop.bottom, dy, full.h, r.y - stage.y);
                } else if sy > 0. {
                    crop.bottom = trim(crop.bottom, crop.top, -dy, full.h, stage.b() - r.b());
                }
                r.x = full.x + crop.left * full.w;
                r.y = full.y + crop.top * full.h;
                r.w = full.w * (1. - crop.left - crop.right);
                r.h = full.h * (1. - crop.top - crop.bottom);
            }
            Some(handle) => {
                let (sx, sy) = handle.axes();
                // Project the pointer onto the resize direction. Anchor the
                // opposite corner, or the opposite midpoint for an edge.
                let (vx, vy) = (sx * r.w, sy * r.h);
                let scale = 1. + (dx * vx + dy * vy) / (vx * vx + vy * vy);
                let ax = (1. - sx) * 0.5;
                let ay = (1. - sy) * 0.5;
                let mut max = (stage.w / r.w).min(stage.h / r.h);
                if capture {
                    max *= MAX_ZOOM;
                } else {
                    for (space, extent) in [
                        (r.x - stage.x, ax * r.w),
                        (stage.r() - r.r(), (1. - ax) * r.w),
                        (r.y - stage.y, ay * r.h),
                        (stage.b() - r.b(), (1. - ay) * r.h),
                    ] {
                        if extent > 0. {
                            max = max.min(1. + space / extent);
                        }
                    }
                }
                let min = (0.04 * stage.w / r.w).max(10. / r.h).min(1.);
                let scale = scale.clamp(min, max.max(1.));
                r.x += ax * r.w * (1. - scale);
                r.y += ay * r.h * (1. - scale);
                r.w *= scale;
                r.h *= scale;
                width *= scale;
            }
        }
        constrain(&mut r, stage, capture);
        Placement {
            x: (r.x - stage.x) / stage.w,
            y: (r.y - stage.y) / stage.h,
            width: width / stage.w,
            crop,
            ..Placement::FIT
        }
    }
}

/// Transform from the same mouse-down geometry on every pointer event. A
/// member hitting a limit stops the whole selection on that axis.
pub(crate) fn transform_selection(
    items: &[(SourceDrag, Placement)],
    bounds: Rect,
    layers: &mut [crate::studio::Layer],
    mut dx: f32,
    mut dy: f32,
    alt: bool,
) {
    let drag = items[0].0;
    let stage = drag.stage;
    let mut scale = 1.;
    if items.len() > 1 {
        if let Some(handle) = drag.handle {
            let (sx, sy) = handle.axes();
            let (vx, vy) = (sx * bounds.w, sy * bounds.h);
            let requested = 1. + (dx * vx + dy * vy) / (vx * vx + vy * vy);
            let (ax, ay) = (bounds.cx() - vx / 2., bounds.cy() - vy / 2.);
            // Intersect the permitted scales about the fixed opposite handle.
            let (mut min, mut max) = (0_f32, f32::INFINITY);
            for (item, _) in items {
                let r = item.frame.visible;
                let video = matches!(item.id, SourceId::Video(_));
                let limit = if video { MAX_ZOOM } else { 1. };
                min = min.max(0.04 * stage.w / r.w).max(10. / r.h);
                max = max.min(limit * stage.w / r.w).min(limit * stage.h / r.h);
                for (start, end, anchor, lo, hi) in [
                    (r.x, r.r(), ax, stage.x, stage.r()),
                    (r.y, r.b(), ay, stage.y, stage.b()),
                ] {
                    // Overlays stay inside. For video keep a reachable strip,
                    // just as when dragging an individual input.
                    let strip = 0.05 * (hi - lo);
                    let limits = if video && end - start >= strip {
                        [
                            (end - lo - strip, anchor - end),
                            (hi - strip - start, start - anchor),
                        ]
                    } else {
                        [(start - lo, anchor - start), (hi - end, end - anchor)]
                    };
                    for (space, rate) in limits {
                        if rate > 0. {
                            max = max.min(1. + space / rate);
                        } else if rate < 0. {
                            min = min.max(1. + space / rate);
                        }
                    }
                }
            }
            scale = requested.clamp(min.min(1.), max.max(1.));
            dx = ax * (1. - scale);
            dy = ay * (1. - scale);
        } else {
            for (item, _) in items {
                item.frame.limit_move(
                    stage,
                    matches!(item.id, SourceId::Video(_)),
                    &mut dx,
                    &mut dy,
                );
            }
        }
    }
    for &(item, original) in items {
        let r = item.frame.visible;
        let pos = if dx == 0. && dy == 0. && scale == 1. {
            original // A click must leave auto-fit intact.
        } else if items.len() == 1 {
            let mut placed = item.placement(dx, dy, alt);
            placed.orientation = original.orientation;
            if original.height > 0. {
                placed.height = original.height * (placed.width / original.width);
            }
            placed
        } else {
            Placement {
                x: (r.x * scale + dx - stage.x) / stage.w,
                y: (r.y * scale + dy - stage.y) / stage.h,
                width: item.frame.full.w * scale / stage.w,
                height: original.height * scale,
                ..original
            }
        };
        layers[item.id.index()].positions[drag.side] = pos;
    }
}
