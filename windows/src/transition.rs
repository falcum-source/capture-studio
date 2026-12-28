//! Shared timing and source geometry for the editor and every encoder.
//! Resolve Fit against the actual input before interpolating, including on 9:16.
use crate::{
    draw::{rect, Rect},
    editor::Editor,
    studio::{Effects, Placement, Source},
    transform::{Frame, Orientation},
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Transition {
    Fade = 1,
    Move = 2,
    #[default]
    #[serde(other)]
    Cut = 0,
}

pub(crate) const DURATION: Duration = Duration::from_millis(400);

impl Transition {
    pub const ALL: [Self; 3] = [Self::Cut, Self::Fade, Self::Move];

    /// The caller draws the ordinary destination scene when the mix ends.
    pub fn progress(self, elapsed: Duration) -> f32 {
        if self == Self::Cut {
            return 1.;
        }
        // Quintic smootherstep starts and ends with zero speed and acceleration.
        // Ease once so placement, crop and opacity stay in sync on reversal.
        let t = elapsed.div_duration_f64(DURATION).min(1.);
        (t * t * t * (10. + t * (6. * t - 15.))) as f32
    }
}

#[derive(Clone)]
pub struct Plane {
    pub index: usize,
    pub source: Source,
    pub effects: Effects,
    // Uncropped, so a change of crop can reveal previously hidden pixels.
    pub art: Option<(Pixmap, f32)>,
    start: [Placement; 2],
    end: [Placement; 2],
}

impl Plane {
    pub fn orientation(&self, side: usize) -> Orientation {
        self.start[side].orientation
    }

    pub fn frame(&self, side: usize, stage: Rect, aspect: f32, t: f32) -> Frame {
        let resolve = |p: Placement| {
            if matches!(self.source, Source::Video(_)) {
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

#[derive(Clone)]
pub struct Snapshot {
    pub scene: usize,
    pub planes: Vec<Plane>,
    pub order: [Vec<usize>; 2],
}

impl Snapshot {
    pub fn new(ui: &Editor) -> Self {
        let mut planes = Vec::new();
        for (index, layer) in ui.doc.scene().layers.iter().enumerate() {
            if (!layer.shown(0) && !layer.shown(1)) || layer.effects.opacity == 0 {
                continue;
            }
            let art = match layer.source {
                Source::Video(_) => None,
                Source::Audience(_) if ui.live.is_some() && !ui.doc.preview => None,
                _ => Some(ui.transition_art(index)),
            };
            planes.push(Plane {
                index,
                source: layer.source.clone(),
                effects: layer.effects,
                art,
                start: layer.positions,
                end: layer.positions,
            });
        }
        let scene = ui.doc.scene();
        let order = [0, 1].map(|side| {
            scene
                .order(side)
                .filter(|&i| scene.layers[i].shown(side))
                .filter_map(|i| planes.iter().position(|p| p.index == i))
                .collect()
        });
        Self {
            scene: ui.doc.active,
            order,
            planes,
        }
    }
}

#[derive(Clone)]
pub struct Switch {
    pub mode: Transition,
    pub scenes: [Snapshot; 2],
}

impl Switch {
    /// Only static art crosses this boundary. Camera and display pixels stay
    /// on the GPU. Live chat and alerts are supplied by the output's own feed.
    pub fn prepare_capture(&mut self) {
        for plane in self.scenes.iter_mut().flat_map(|s| &mut s.planes) {
            if matches!(plane.source, Source::Audience(_)) {
                plane.art = None;
            } else if let Some((image, _)) = &mut plane.art {
                crate::audience::to_bgra(image);
            }
        }
    }

    /// Match each occurrence once, front to back. Video identity comes from
    /// the actual reader, so Webcam and Device can share the same camera.
    pub fn match_sources(&mut self, same_reader: impl Fn(usize, usize) -> bool) {
        if self.mode != Transition::Move {
            return;
        }
        let [before, after] = &mut self.scenes;
        for side in 0..2 {
            let mut used = [false; crate::studio::MAX_LAYERS];
            for &j in &after.order[side] {
                let dst = &mut after.planes[j];
                let Some(&k) = before.order[side].iter().find(|&&k| {
                    let src = &before.planes[k];
                    !used[src.index]
                        && match (&src.source, &dst.source) {
                            (Source::Video(_), Source::Video(_)) => {
                                same_reader(src.index, dst.index)
                            }
                            (a, b) => a == b,
                        }
                }) else {
                    continue;
                };
                let src = &mut before.planes[k];
                used[src.index] = true;
                // Different orientations crossfade in place. Never interpolate
                // between crops that refer to different edges of the input.
                if src.orientation(side) == dst.orientation(side) {
                    src.end[side] = dst.end[side];
                    dst.start[side] = src.start[side];
                }
            }
        }
    }
}

/// Give newly opened inputs a short chance to deliver a first picture.
/// An unavailable device must never prevent the switch from finishing.
pub struct Timeline {
    pub switch: Switch,
    opened: Instant,
    started: Option<Instant>,
    elapsed: Duration,
}

impl Timeline {
    pub fn new(switch: Switch, previous: Option<&Self>) -> Self {
        let opened = Instant::now();
        // Reversing the same switch halfway through should retrace the path
        // from the last displayed position, not snap to the far endpoint.
        let reverse = previous.filter(|last| {
            switch.mode == last.switch.mode
                && switch.scenes[0].scene == last.switch.scenes[1].scene
                && switch.scenes[1].scene == last.switch.scenes[0].scene
        });
        let elapsed = reverse.map_or(Duration::ZERO, |last| DURATION.saturating_sub(last.elapsed));
        Self {
            switch,
            opened,
            started: reverse.map(|_| opened),
            elapsed,
        }
    }

    pub fn sample(&mut self, now: Instant, ready: bool) -> f32 {
        if self.started.is_none()
            && !ready
            && now.duration_since(self.opened) < Duration::from_millis(250)
        {
            return 0.;
        }
        let last = self.started.replace(now).unwrap_or(now);
        self.elapsed = (self.elapsed + now.duration_since(last)).min(DURATION);
        self.switch.mode.progress(self.elapsed)
    }
}
