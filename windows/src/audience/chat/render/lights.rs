//! Cached light masks for a single name. Never blur the whole chat frame or
//! use a badge, message or its shadow as a light source.
use super::{blur, AnimatedPixel, ChatStyle, Paint};
use std::f32::consts::TAU;

pub(super) struct Lights {
    stride: usize,
    origin: usize,
    w: usize,
    h: usize,
    em: f32,
    first_x: f32,
    paint: Paint,
    mask: Vec<u8>,
}

impl Lights {
    pub(super) fn new(
        pixels: &[AnimatedPixel],
        stride: usize,
        rows: std::ops::Range<usize>,
        em: f32,
        minimum_x: usize,
    ) -> Option<Self> {
        let paint = pixels.first()?.paint;
        let (mut left, mut right) = (stride, 0);
        for p in pixels {
            let x = p.index as usize / 4 % stride;
            left = left.min(x);
            right = right.max(x + 1);
        }
        let pad = (em * 0.19).ceil() as usize;
        left = left.saturating_sub(pad).max(minimum_x.min(left));
        right = (right + pad).min(stride);
        let w = right - left;
        let h = rows.len();
        if h == 0 {
            return None;
        }
        let mut mask = vec![0u8; w * h];
        let origin = rows.start * stride + left;
        for p in pixels {
            let i = p.index as usize / 4;
            if rows.contains(&(i / stride)) {
                let j = i - origin;
                mask[j / stride * w + j % stride] = p.alpha;
            }
        }
        let mut tmp = vec![0; mask.len()];
        let r = ((em * 0.11).round() as usize).max(1).min(w.min(h));
        for _ in 0..2 {
            blur(&mask, &mut tmp, w, h, r);
            blur(&tmp, &mut mask, h, w, r);
        }
        // Feather at the edges of the available space, including tightly
        // wrapped rows. The halo never needs a border or any extra line height.
        for (i, a) in mask.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            let edge = (x + 1).min(w - x).min(y + 1).min(h - y);
            *a = (*a as usize * edge.min(r) / r) as u8;
        }
        let first = &pixels[0];
        let first_x = first.x - (first.index as usize / 4 % stride - left) as f32 / (em * 4.);
        Some(Self {
            first_x,
            stride,
            origin,
            w,
            h,
            em,
            paint,
            mask,
        })
    }

    pub(super) fn draw(&self, data: &mut [u8], style: &ChatStyle, t: f32) {
        if style.glow != 0 {
            self.halo(data, style, t);
        }
        self.accents(data, t);
    }

    fn halo(&self, data: &mut [u8], style: &ChatStyle, t: f32) {
        let pulse = 0.5 + 0.5 * (TAU * t).sin();
        for x in 0..self.w {
            let u = x as f32 / self.w as f32;
            let gain = match style.glow {
                2 => 1.42,
                3 => 0.37 + pulse * 1.05,
                4 => 0.34 + 1.16 * (0.5 + 0.5 * (TAU * (u - t)).cos()).powi(5),
                _ => 0.69,
            };
            let rgb = self
                .paint
                .colour(style, self.first_x + x as f32 / (self.em * 4.), 0.68, t)
                .to_be_bytes();
            for y in 0..self.h {
                let mask = self.mask[y * self.w + x];
                if mask == 0 {
                    continue;
                }
                let i = 4 * (self.origin + y * self.stride + x);
                let px = &mut data[i..i + 4];
                // Source-over, with the original premultiplied glyph on top.
                let a =
                    ((mask as f32 * gain).min(255.) * (255 - px[3]) as f32 / 255.).round() as u16;
                for k in 0..3 {
                    px[k] += ((u16::from(rgb[k + 1]) * a + 127) / 255) as u8;
                }
                px[3] += a as u8;
            }
        }
    }

    fn accents(&self, data: &mut [u8], t: f32) {
        use Paint::*;
        use Shape::*;
        if !matches!(
            self.paint,
            Stardust | Fireflies | Hearts | Meteor | Frost | Solar | Bubbles | PixelPop
        ) {
            return;
        }
        let w = self.w as f32;
        let h = self.h as f32;
        let em = self.em.min(h);
        let mut stamp = |x: f32, y: f32, radius: f32, rgb: u32, strength: f32, shape: Shape| {
            let r = (radius * em).max(1.);
            let [_, red, green, blue] = rgb.to_be_bytes();
            for py in (y - r) as usize..((y + r).ceil() as usize).min(self.h) {
                for px in (x - r) as usize..((x + r).ceil() as usize).min(self.w) {
                    let dx = (px as f32 + 0.5 - x) / r;
                    let dy = (py as f32 + 0.5 - y) / r;
                    let edge = (px + 1).min(self.w - px).min(py + 1).min(self.h - py);
                    let fade = (edge as f32 / (0.09 * em)).min(1.);
                    let a = (shape.coverage(dx, dy, r) * strength * fade * 255.).round() as u16;
                    if a == 0 {
                        continue;
                    }
                    let i = 4 * (self.origin + py * self.stride + px);
                    let dst = &mut data[i..i + 4];
                    for (v, src) in dst.iter_mut().zip([red, green, blue, 255]) {
                        *v = ((u16::from(src) * a + u16::from(*v) * (255 - a) + 127) / 255) as u8;
                    }
                }
            }
        };
        let n = (w / em * 1.15).round().clamp(2., 12.) as usize;
        if matches!(self.paint, Solar | Meteor) {
            let x = t * w;
            let y = if self.paint == Solar {
                h * 0.3
            } else {
                h * (0.12 + 0.64 * t)
            };
            let fade = (t.min(1. - t) * 7.).min(1.);
            for j in 1..=16 {
                let q = j as f32 / 16.;
                if self.paint == Solar {
                    for side in [-1., 1.] {
                        stamp(
                            x + side * q * 0.72 * em,
                            y,
                            0.04,
                            0xffec8b,
                            0.65 * fade * (1. - q),
                            Dot,
                        );
                    }
                } else {
                    stamp(
                        x - q * 0.76 * em,
                        y - q * 0.18 * em,
                        0.06,
                        0x7effff,
                        0.74 * fade * (1. - q),
                        Dot,
                    );
                }
            }
            stamp(x, y, 0.18, 0xffffff, fade, Star);
            return;
        }
        for j in 0..n {
            let k = j as f32;
            let phase = (t + 0.618 * k).fract();
            let arc = (phase * std::f32::consts::PI).sin();
            let sway = (phase * TAU).sin();
            let x = w * ((k + 0.5) / n as f32);
            let y = if j % 2 == 0 { 0.16 * h } else { 0.81 * h };
            match self.paint {
                Stardust => {
                    let flash = arc.powi(6);
                    stamp(x, y, 0.05 + flash * 0.11, 0xfffaff, arc, Star);
                }
                Fireflies => {
                    let cx = x + 0.17 * em * sway;
                    let cy = y + 0.055 * em * (phase * TAU).cos();
                    stamp(cx, cy, 0.145, 0xbaff32, 0.8 * arc, Dot);
                    stamp(cx, cy, 0.06, 0xffffae, arc, Dot);
                }
                Hearts => stamp(
                    x + 0.08 * em * sway,
                    h * (0.85 - 0.77 * phase),
                    0.105,
                    0xff87b4,
                    arc,
                    Heart,
                ),
                Frost => stamp(x + 0.16 * em * sway, h * phase, 0.086, 0xf0ffff, arc, Snow),
                Bubbles => stamp(
                    x + 0.11 * em * sway,
                    h * (1. - phase),
                    0.065 + 0.055 * arc,
                    0xbdffff,
                    arc,
                    Ring,
                ),
                PixelPop => stamp(
                    x,
                    h * (0.78 - 0.66 * arc),
                    0.057,
                    if j % 2 == 0 { 0x6fffe0 } else { 0xffee8e },
                    arc,
                    Square,
                ),
                _ => {}
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Shape {
    Star,
    Heart,
    Dot,
    Snow,
    Ring,
    Square,
}

impl Shape {
    fn coverage(self, x: f32, y: f32, r: f32) -> f32 {
        let d = x * x + y * y;
        let edge = match self {
            Self::Dot => return (1. - d).max(0.).powi(2),
            Self::Star => 1. - x.abs() - y.abs() - 6. * (x * y).abs(),
            Self::Heart => 0.63 - x * x - (y + 0.64 * x.abs().sqrt() - 0.33).powi(2),
            Self::Snow => (1. - d).min(0.17 - x.abs().min((0.5 * x.abs() - 0.866 * y.abs()).abs())),
            Self::Ring => 0.15 - (d.sqrt() - 0.77).abs(),
            Self::Square => 0.85 - x.abs().max(y.abs()),
        };
        (edge * r + 0.5).clamp(0., 1.)
    }
}
