use crate::{
    draw::{rect, Rect},
    studio::Crop,
};
use serde::{Deserialize, Serialize};

/// The eight axis-aligned orientations. Rotate clockwise, then mirror the output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orientation {
    turns: u8,
    mirrored: bool,
}

impl Orientation {
    pub const IDENTITY: Self = Self {
        turns: 0,
        mirrored: false,
    };
    pub const CLOCKWISE: Self = Self {
        turns: 1,
        mirrored: false,
    };
    pub const HALF: Self = Self {
        turns: 2,
        mirrored: false,
    };
    pub const ANTICLOCKWISE: Self = Self {
        turns: 3,
        mirrored: false,
    };
    pub const HORIZONTAL: Self = Self {
        turns: 0,
        mirrored: true,
    };
    pub const VERTICAL: Self = Self {
        turns: 2,
        mirrored: true,
    };

    pub fn turns(self) -> u8 {
        self.turns % 4
    }
    /// D3D can mirror either axis directly. A vertical flip needs no rotation.
    pub fn video_operations(self) -> (u8, bool, bool) {
        if self.mirrored && self.turns() == 2 {
            (0, false, true)
        } else {
            (self.turns(), self.mirrored, false)
        }
    }
    pub fn swaps_axes(self) -> bool {
        self.turns() % 2 == 1
    }
    pub fn then(self, next: Self) -> Self {
        let turns = if self.mirrored {
            4 - next.turns()
        } else {
            next.turns()
        };
        Self {
            turns: (self.turns() + turns) % 4,
            mirrored: self.mirrored ^ next.mirrored,
        }
    }
    fn inverse(self) -> Self {
        if self.mirrored {
            self
        } else {
            Self {
                turns: (4 - self.turns()) % 4,
                mirrored: false,
            }
        }
    }
    fn point(self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = match self.turns() {
            1 => (1. - y, x),
            2 => (1. - x, 1. - y),
            3 => (y, 1. - x),
            _ => (x, y),
        };
        (if self.mirrored { 1. - x } else { x }, y)
    }

    /// Row-vector affine matrix shared by DirectComposition and tiny-skia.
    pub fn matrix(self, width: f32, height: f32, dest: Rect) -> [f32; 6] {
        let (x, y) = self.point(0., 0.);
        let (u, v) = self.point(1., 0.);
        let (s, t) = self.point(0., 1.);
        [
            (u - x) * dest.w / width,
            (v - y) * dest.h / width,
            (s - x) * dest.w / height,
            (t - y) * dest.h / height,
            dest.x + x * dest.w,
            dest.y + y * dest.h,
        ]
    }

    /// Map an axis-aligned subregion of the input into the output box.
    pub fn region(self, src: Rect, dst: Rect, r: Rect) -> Rect {
        let map = |x, y| self.point((x - src.x) / src.w, (y - src.y) / src.h);
        let (x, y) = map(r.x, r.y);
        let (u, v) = map(r.r(), r.b());
        rect(
            dst.x + x.min(u) * dst.w,
            dst.y + y.min(v) * dst.h,
            (u - x).abs() * dst.w,
            (v - y).abs() * dst.h,
        )
    }

    pub fn crop(self, mut crop: Crop) -> Crop {
        for _ in 0..self.turns() {
            crop = Crop {
                left: crop.bottom,
                top: crop.left,
                right: crop.top,
                bottom: crop.right,
            };
        }
        if self.mirrored {
            std::mem::swap(&mut crop.left, &mut crop.right);
        }
        crop
    }

    /// Convert a crop on the rotated canvas back to the original texture.
    pub(super) fn source_rect(self, full: Rect, visible: Rect) -> Rect {
        self.inverse().region(full, full, visible)
    }
}
