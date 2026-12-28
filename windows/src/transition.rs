//! Shared timing and source geometry for the editor and every encoder.
//! Resolve Fit against the actual input before interpolating, including on 9:16.
use crate::{
    draw::{rect, Rect},
    editor::Editor,
    studio::{Layer, Placement, Source},
    transform::Frame,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Transition {
    Fade = 1,
    Move = 2,
    #[default]
    #[serde(other)]
    Cut = 0,
}

impl Transition {
    pub const ALL: [Self; 3] = [Self::Cut, Self::Fade, Self::Move];

    /// The caller draws the ordinary destination scene when the mix ends.
    pub fn progress(self, elapsed: Duration) -> f32 {
        if self == Self::Cut {
            return 1.;
        }
        let t = (elapsed.as_secs_f32() / 0.4).min(1.);
        t * t * (3. - 2. * t)
    }
}

pub struct Plane {
    pub index: usize,
    pub layer: Layer,
    // Uncropped, so a change of crop can reveal previously hidden pixels.
    pub art: Option<(Pixmap, f32)>,
    start: [Placement; 2],
    end: [Placement; 2],
}

impl Plane {
    pub fn frame(&self, side: usize, stage: Rect, aspect: f32, t: f32) -> Frame {
        let resolve = |p: Placement| {
            if self.layer.video().is_some() {
                p.video_frame(stage, aspect)
            } else {
                p.frame(stage, aspect, false)
            }
        };
        let a = resolve(self.start[side]);
        if t <= 0. || self.start[side] == self.end[side] {
            return a;
        }
        let b = resolve(self.end[side]);
        if t >= 1. {
            return b;
        }
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let interpolate = |a: Rect, b: Rect| {
            rect(
                lerp(a.x, b.x),
                lerp(a.y, b.y),
                lerp(a.w, b.w),
                lerp(a.h, b.h),
            )
        };
        Frame {
            full: interpolate(a.full, b.full),
            visible: interpolate(a.visible, b.visible),
        }
    }
}

pub struct Snapshot {
    pub scene: usize,
    pub planes: Vec<Plane>,
}

impl Snapshot {
    pub fn new(ui: &Editor) -> Self {
        let mut planes = Vec::new();
        for (index, layer) in ui.doc.scene().layers.iter().enumerate() {
            if !layer.visible {
                continue;
            }
            let art = match layer.source {
                Source::Video(_) => None,
                Source::Audience(_) if ui.live.is_some() => None,
                _ => {
                    let (mut pixels, aspect) = ui.transition_art(index);
                    if ui.live.is_some() {
                        crate::audience::to_bgra(&mut pixels);
                    } else {
                        for p in pixels.data_mut().as_chunks_mut::<4>().0 {
                            p.swap(0, 2);
                        }
                    }
                    Some((pixels, aspect))
                }
            };
            planes.push(Plane {
                index,
                layer: layer.clone(),
                art,
                start: layer.positions,
                end: layer.positions,
            });
        }
        Self {
            scene: ui.doc.active,
            planes,
        }
    }
}

pub struct Switch {
    pub mode: Transition,
    pub scenes: [Snapshot; 2],
}

impl Switch {
    /// Match each occurrence once, front to back. Video identity comes from
    /// the actual reader, so Webcam and Device can share the same camera.
    pub fn match_sources(&mut self, same_reader: impl Fn(usize, usize) -> bool) {
        if self.mode != Transition::Move {
            return;
        }
        let [before, after] = &mut self.scenes;
        let mut used = [false; crate::studio::MAX_LAYERS];
        for dst in &mut after.planes {
            let Some(src) = before.planes.iter_mut().find(|src| {
                !used[src.index]
                    && match (&src.layer.source, &dst.layer.source) {
                        (Source::Video(_), Source::Video(_)) => same_reader(src.index, dst.index),
                        (a, b) => a == b,
                    }
            }) else {
                continue;
            };
            used[src.index] = true;
            src.end = dst.end;
            dst.start = src.start;
        }
    }
}

/// Give newly opened inputs a short chance to deliver a first picture.
/// An unavailable device must never prevent the switch from finishing.
pub struct Timeline {
    pub switch: Switch,
    opened: std::time::Instant,
    started: Option<std::time::Instant>,
}

impl Timeline {
    pub fn new(switch: Switch) -> Self {
        Self {
            switch,
            opened: std::time::Instant::now(),
            started: None,
        }
    }

    pub fn sample(&mut self, now: std::time::Instant, ready: bool) -> f32 {
        if self.started.is_none()
            && !ready
            && now.duration_since(self.opened) < Duration::from_millis(250)
        {
            return 0.;
        }
        let start = *self.started.get_or_insert(now);
        self.switch.mode.progress(now.duration_since(start))
    }
}
