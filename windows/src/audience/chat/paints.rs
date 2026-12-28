//! Name colours are sampled in em units, so all canvases share the same pattern.
use super::{ChatStyle, Line};
use crate::draw::mix;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Paint {
    Wave,
    Rainbow,
    Aurora,
    Embers,
    Gold,
    Crystal,
    Mint,
    Galaxy,
    Sunset,
    Chrome,
    Candy,
    Lightning,
    Ocean,
    Glitch,
    Confetti,
    Honey,
    Peppermint,
    Lava,
    Disco,
    Blossom,
    Peacock,
    Matrix,
    Comet,
    Neon,
    Stardust,
    Fireflies,
    Hearts,
    Meteor,
    Frost,
    Solar,
    Bubbles,
    PixelPop,
}

// Indices are saved in the project. Append new entries without reordering.
pub const PAINTS: [(Paint, &str); 32] = [
    (Paint::Wave, "Silk wave"),
    (Paint::Rainbow, "Rainbow"),
    (Paint::Aurora, "Aurora"),
    (Paint::Embers, "Embers"),
    (Paint::Gold, "Liquid gold"),
    (Paint::Crystal, "Crystal"),
    (Paint::Mint, "Mint pulse"),
    (Paint::Galaxy, "Galaxy"),
    (Paint::Sunset, "Sunset"),
    (Paint::Chrome, "Chrome"),
    (Paint::Candy, "Cotton candy"),
    (Paint::Lightning, "Lightning"),
    (Paint::Ocean, "Ocean"),
    (Paint::Glitch, "Glitch"),
    (Paint::Confetti, "Confetti"),
    (Paint::Honey, "Honeycomb"),
    (Paint::Peppermint, "Peppermint"),
    (Paint::Lava, "Lava"),
    (Paint::Disco, "Disco"),
    (Paint::Blossom, "Blossom"),
    (Paint::Peacock, "Peacock"),
    (Paint::Matrix, "Matrix"),
    (Paint::Comet, "Comet"),
    (Paint::Neon, "Neon"),
    (Paint::Stardust, "Stardust"),
    (Paint::Fireflies, "Fireflies"),
    (Paint::Hearts, "Sweetheart"),
    (Paint::Meteor, "Meteor"),
    (Paint::Frost, "Snowfall"),
    (Paint::Solar, "Solar flare"),
    (Paint::Bubbles, "Bubbles"),
    (Paint::PixelPop, "Pixel pop"),
];
pub const ALL_PAINTS: u32 = u32::MAX;

// A stable pseudo-random score for each viewer / effect pair. Disabling
// an effect only changes the assignments of people who were using it.
fn score(mut n: u32) -> u32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb352d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x846ca68b);
    n ^ (n >> 16)
}

impl ChatStyle {
    pub fn name_paint(&self, line: &Line) -> Option<Paint> {
        if !self.animated_name(line) {
            return None;
        }
        // Both YouTube input slots can carry the same channel ID.
        let mut key = self.shuffle ^ if line.source == 0 { 0x54 } else { 0x59 };
        let id = if line.user.is_empty() {
            &line.name
        } else {
            &line.user
        };
        for b in id.bytes() {
            key = key.wrapping_mul(16777619) ^ u32::from(b);
        }
        (0..PAINTS.len())
            .filter(|&i| self.paints & (1 << i) != 0)
            .max_by_key(|&i| score(key ^ (i as u32).wrapping_mul(0x9e3779b9)))
            .map(|i| PAINTS[i].0)
    }
}

fn blend(a: u32, b: u32, amount: f32) -> u32 {
    mix(a, b, (100. * amount.clamp(0., 1.) + 0.5) as u32)
}
fn wave(t: f32) -> f32 {
    (t * std::f32::consts::TAU).sin()
}
fn loop_colour(stops: [u32; 4], t: f32) -> u32 {
    let v = t.rem_euclid(1.) * 4.;
    let i = v as usize;
    blend(stops[i % 4], stops[(i + 1) % 4], v.fract())
}
fn stripe(t: f32) -> f32 {
    (t.rem_euclid(1.) - 0.5).abs() * 2.
}
const RAINBOW: [u32; 4] = [0xff6282, 0xffe44b, 0x35ffd0, 0x9c81ff];

impl Paint {
    // x spans four ems per repeat, y one em. All animations loop at t = 1.
    pub(crate) fn colour(self, style: &ChatStyle, x: f32, y: f32, t: f32) -> u32 {
        use Paint::*;
        match self {
            Wave => blend(
                style.colours[2],
                style.colours[3],
                0.5 + 4. * (0.49 + 0.14 * wave(x + t) - y),
            ),
            Rainbow => loop_colour(RAINBOW, x - t + y * 0.18),
            Aurora => loop_colour(
                [0x6a8bff, 0x41ffd1, 0xd4ff88, 0xb07fff],
                y * 0.63 + 0.24 * wave(x + t) + 0.09 * wave(4. * x - t),
            ),
            Embers => {
                let flame = wave(x * 5. + y + t) * 0.11 + wave(x * 13. - t) * 0.07;
                let heat = y + flame + 0.1 * wave(y * 2. + t);
                blend(
                    blend(0xff4961, 0xffa023, heat * 2. - 0.4),
                    0xfff9ad,
                    heat * 4. - 2.5,
                )
            }
            Gold => {
                let metal = blend(0xff9926, 0xffe971, 1. - y);
                blend(metal, 0xffffff, 1.2 - 5. * stripe(x + y * 0.14 - t))
            }
            Crystal => {
                let facets = stripe(4. * x + y) + stripe(4. * x - y);
                loop_colour([0x57b8ff, 0xf1ffff, 0x7fefff, 0xab9eff], facets * 0.4 + t)
            }
            Mint => blend(0x2ad994, 0xe7fff9, 0.5 + 0.5 * wave(t - x * 2.)),
            Galaxy => {
                let sky = loop_colour([0xa576ff, 0xf090ff, 0x6b9bff, 0x9b66ef], x + y * 0.4 - t);
                let stars = wave(x * 15. + y * 4.) * wave(y * 6. - x * 3.);
                blend(sky, 0xffffff, (stars + 0.21 * wave(x * 4. + t) - 0.78) * 5.)
            }
            Sunset => loop_colour(
                [0xff6587, 0xffdb79, 0xff986a, 0xc98bff],
                y * 0.8 - 0.16 + 0.15 * wave(x - t),
            ),
            Chrome => {
                let line = y + 0.08 * wave(x * 2. + t);
                if line < 0.5 {
                    blend(0x6399dc, 0xffffff, line * 3. - 0.43)
                } else {
                    blend(0x7787af, 0xf4ffff, (line - 0.5) * 3.)
                }
            }
            Candy => loop_colour(
                [0xff93d1, 0xffe1f4, 0x81edff, 0xd9c4ff],
                x * 2. + 0.16 * wave(y + t) - t,
            ),
            Lightning => {
                let bolt = y + 0.13 * stripe(7. * x - t) + 0.16 * wave(2. * x + t);
                blend(0x9286ff, 0xffffff, 1.35 - (bolt - 0.57).abs() * 10.)
            }
            Ocean => {
                let crest = y + 0.12 * wave(x * 3. + t) + 0.06 * wave(5. * x - t);
                blend(
                    blend(0x47f3ed, 0x479aff, crest),
                    0xe4ffff,
                    1. - stripe(crest * 2. + t) * 3.,
                )
            }
            Glitch => {
                let slice = (y * 9.).floor();
                let shift = wave(slice * 0.37 + t);
                let bar = stripe(x * 2. + 0.16 * shift - t);
                blend(
                    blend(0x61fbff, 0xff68bb, bar * 6. - 2.),
                    0xffffff,
                    1. - (bar - 0.5).abs() * 7.,
                )
            }
            Confetti => {
                let lane = (x * 16.).floor();
                let fall = (y * 4. + lane * 0.72 - t * 2.).floor();
                loop_colour(RAINBOW, lane * 0.63 + fall * 0.5 + 0.05)
            }
            Honey => {
                let a = stripe(x * 8. + y - t);
                let b = stripe(x * 8. - y + t);
                let cell = a.max(b).max(1. - a.min(b) * 1.6);
                blend(0xffad27, 0xfff5aa, 6. * cell - 4.4)
            }
            Peppermint => blend(0xff4568, 0xfffcf5, 6. * stripe(5. * x + y - t) - 2.5),
            Lava => {
                let magma = wave(3. * x - t + wave(y + t) * 0.24) + wave(y * 2. + x + t);
                blend(
                    blend(0xff4982, 0xff8037, magma),
                    0xffe761,
                    1. - magma.abs() * 1.9,
                )
            }
            Disco => {
                let col = (x * 12.).floor();
                let row = (y * 4.).floor();
                loop_colour(
                    [0xfe69d4, 0x9a8cff, 0x49ffdd, 0xffbd66],
                    (col + row) * 0.22 - t,
                )
            }
            Blossom => {
                let petals = wave(5. * x + y + t) * wave(2. * y - t);
                blend(0xff6fa4, 0xfff0e2, 0.5 + petals * 0.6)
            }
            Peacock => loop_colour(
                [0x4ab4ff, 0x56f5ab, 0xffde74, 0x8c86ff],
                y * 1.45 + 0.32 * wave(4. * x + t) - t,
            ),
            Matrix => {
                let column = (x * 15.).floor();
                let tail = (y - t + 0.47 * column).rem_euclid(1.);
                blend(0x42d876, 0xd0ffe1, (1. - tail).powi(3))
            }
            Comet => {
                let tail = (t - x - 0.06 * wave(y)).rem_euclid(1.);
                blend(
                    blend(0x7890ff, 0x55ecff, 1. - tail * 2.),
                    0xffffff,
                    1. - tail * 10.,
                )
            }
            Stardust => loop_colour(
                [0x9570ff, 0xffc7ff, 0xc98bff, 0x829aff],
                0.6 * y + x + 0.14 * wave(2. * x - t),
            ),
            Fireflies => {
                let gold = wave(2. * x + t) * 0.4 + (0.85 - y);
                blend(0x29e8aa, 0xfffa74, gold)
            }
            Hearts => blend(
                0xff438b,
                0xffcaca,
                1. - y + 0.19 * wave(3. * x - t) + 0.16 * wave(t * 2.),
            ),
            Meteor => {
                let sky = loop_colour([0x667cff, 0x75edff, 0x7894ff, 0x9767ff], x + y * 0.52 - t);
                blend(sky, 0xfff9ea, 1. - 6. * stripe(x - t - 0.2 * y))
            }
            Frost => {
                let frost = 1.1 - y + 0.15 * stripe(14. * x) + 0.14 * wave(2. * x + t);
                blend(0x289fff, 0xecffff, frost)
            }
            Solar => blend(
                0xff5d2f,
                0xffed80,
                1. - (y - 0.4).abs() * 1.8 + 0.28 * wave(x - t),
            ),
            Bubbles => loop_colour(
                [0x48f5f4, 0x5daaff, 0xae87ff, 0x72ffff],
                y + t + 0.1 * wave(3. * x + t),
            ),
            PixelPop => {
                let column = (x * 18.).floor();
                let level = 0.45
                    + 0.19 * wave(t * 2. + column * 0.13)
                    + 0.12 * wave(t * 3. - column * 0.21);
                let meter = blend(0x45ffb3, 0xffe369, 1. - y);
                blend(0x5c88f8, meter, (y - level) * 30. + 0.5)
            }
            Neon => {
                let beam = stripe(x * 2. - y * 0.42 + t);
                blend(
                    blend(0xeb69ff, 0x46fff2, beam),
                    0xfff8ff,
                    1. - (beam - 0.55).abs() * 9.,
                )
            }
        }
    }
}
