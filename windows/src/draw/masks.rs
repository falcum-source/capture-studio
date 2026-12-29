//! Reuse a glyph's coverage, never the text or the final coloured pixels.
//! Font references are stable for the whole process. Integer translation,
//! clipping and gradients are applied independently on every draw.
use ab_glyph::{Font, FontArc, Glyph};
use std::collections::{HashMap, VecDeque};

const MAX_GLYPHS: usize = 2048;
const MAX_BYTES: usize = 512 * 1024;
const MAX_AREA: usize = 4096;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Key {
    font: usize,
    size: u32,
    fraction: u32,
    glyph: u16,
}

#[derive(Default)]
pub(super) struct Masks {
    map: HashMap<Key, Mask>,
    insertion: VecDeque<Key>,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct Mask {
    left: i32,
    top: i32,
    width: usize,
    alpha: Box<[u8]>,
}

impl Masks {
    pub fn get(&mut self, font: &'static FontArc, glyph: &Glyph) -> Option<&Mask> {
        // Labels are uniformly scaled with a whole-pixel baseline. Large
        // source text goes through the normal direct raster path.
        if glyph.scale.y > 80.
            || glyph.scale.x != glyph.scale.y
            || glyph.position.y.fract() != 0.
            || glyph.position.x.abs().max(glyph.position.y.abs()) > 1_000_000.
        {
            return None;
        }
        let key = Key {
            font: std::ptr::from_ref(font) as usize,
            size: glyph.scale.x.to_bits(),
            fraction: glyph.position.x.fract().to_bits(),
            glyph: glyph.id.0,
        };
        if !self.map.contains_key(&key) {
            let mask = if let Some(outline) = font.outline_glyph(glyph.clone()) {
                let bounds = outline.px_bounds();
                let width = bounds.width() as usize;
                let len = width.checked_mul(bounds.height() as usize)?;
                if len > MAX_AREA {
                    return None;
                }
                let mut alpha = vec![0u8; len].into_boxed_slice();
                outline.draw(|x, y, value| {
                    alpha[y as usize * width + x as usize] =
                        (value * 255. + 0.5).clamp(0., 255.) as u8
                });
                Mask {
                    left: bounds.min.x as i32 - glyph.position.x as i32,
                    top: bounds.min.y as i32 - glyph.position.y as i32,
                    width,
                    alpha,
                }
            } else {
                Mask::default()
            };
            while self.map.len() >= MAX_GLYPHS || self.bytes + mask.alpha.len() > MAX_BYTES {
                let first = self.insertion.pop_front().unwrap();
                self.bytes -= self.map.remove(&first).unwrap().alpha.len();
            }
            self.bytes += mask.alpha.len();
            self.insertion.push_back(key);
            self.map.insert(key, mask);
        }
        self.map.get(&key)
    }
}

impl Mask {
    pub fn paint(
        &self,
        glyph: &Glyph,
        [left, top, right, bottom]: [i32; 4],
        mut blend: impl FnMut(i32, i32, u32),
    ) {
        if self.alpha.is_empty() {
            return;
        }
        let x = glyph.position.x as i32 + self.left;
        let y = glyph.position.y as i32 + self.top;
        let start = (left - x).max(0) as usize;
        let stop = self.width.min((right - x).max(0) as usize);
        if start >= stop {
            return;
        }
        for (dy, row) in self
            .alpha
            .chunks_exact(self.width)
            .enumerate()
            .take((bottom - y).max(0) as usize)
            .skip((top - y).max(0) as usize)
        {
            for (dx, &a) in row[start..stop].iter().enumerate() {
                if a != 0 {
                    blend(x + (dx + start) as i32, y + dy as i32, a as u32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Canvas;
    use ab_glyph::point;

    #[test]
    fn translated_and_clipped_masks_match_the_font_rasterizer() {
        let mut canvas = Canvas::new(72, 48, 1.);
        let mut masks = Masks::default();
        let clip = [3, 5, 65, 36];
        for chat in [false, true] {
            canvas.chat_type = chat;
            for bold in [false, true] {
                let font = canvas.font(bold);
                for size in [11., 19.25, 30.] {
                    for ch in ['A', 'g', 'é', '…', ' '] {
                        for (x, y) in [
                            (12.25, 24.),
                            (58.25, 40.),
                            (2.25, 9.),
                            (-2.5, 23.),
                            (1., 43.),
                        ] {
                            let glyph =
                                font.glyph_id(ch).with_scale_and_position(size, point(x, y));
                            let mut expected = Vec::new();
                            if let Some(outline) = font.outline_glyph(glyph.clone()) {
                                let pos = outline.px_bounds().min;
                                outline.draw(|dx, dy, value| {
                                    let px = pos.x as i32 + dx as i32;
                                    let py = pos.y as i32 + dy as i32;
                                    let a = (value * 255. + 0.5).clamp(0., 255.) as u32;
                                    if a != 0
                                        && (clip[0]..clip[2]).contains(&px)
                                        && (clip[1]..clip[3]).contains(&py)
                                    {
                                        expected.push((px, py, a));
                                    }
                                });
                            }
                            let mut cached = Vec::new();
                            masks
                                .get(font, &glyph)
                                .unwrap()
                                .paint(&glyph, clip, |x, y, a| cached.push((x, y, a)));
                            assert_eq!(cached, expected, "{ch} at {size} px and ({x},{y})");
                        }
                    }
                }
            }
        }
        // The three positions with the same fractional offset share one mask.
        assert_eq!(masks.map.len(), 2 * 2 * 3 * 5 * 3);
    }

    #[test]
    fn colours_and_backdrops_are_applied_after_mask_lookup() {
        let mut canvas = Canvas::new(300, 75, 1.25);
        canvas.text(6., 23., "Video 63%", 18., true, 0x997755);
        let count = canvas.masks.map.len();
        let mut fresh = Canvas::new(300, 75, 1.25);
        for c in [&mut canvas, &mut fresh] {
            c.clear(0x513711);
            c.text_in(
                (6., 23.),
                "Video 63%",
                18.,
                true,
                |x, y| if x + y > 2. { 0x124325 } else { 0xebc405 },
                crate::draw::rect(9., 7., 95., 26.),
            );
        }
        assert!(count > 0);
        assert_eq!(canvas.masks.map.len(), count);
        assert!(canvas.pixels.data() == fresh.pixels.data());
    }

    #[test]
    fn changing_text_has_a_bounded_cache_and_oversize_art_uses_direct_drawing() {
        let canvas = Canvas::new(32, 32, 1.);
        let font = canvas.font(false);
        let mut masks = Masks::default();
        for n in 0..MAX_GLYPHS + 10 {
            let glyph = font
                .glyph_id(' ')
                .with_scale_and_position(14., point(n as f32 / 4096., 12.));
            masks.get(font, &glyph).unwrap();
        }
        assert_eq!(masks.map.len(), MAX_GLYPHS);
        for n in 0..500 {
            let glyph = font
                .glyph_id('W')
                .with_scale_and_position(62., point(n as f32 / 512., 65.));
            masks.get(font, &glyph).unwrap();
        }
        assert!(masks.map.len() < 500);
        assert_eq!(masks.map.len(), masks.insertion.len());
        assert!(masks.bytes <= MAX_BYTES);
        assert_eq!(
            masks.bytes,
            masks.map.values().map(|m| m.alpha.len()).sum::<usize>()
        );
        for (size, y) in [(120., 40.), (16., 40.5)] {
            let glyph = font
                .glyph_id('A')
                .with_scale_and_position(size, point(10., y));
            assert!(masks.get(font, &glyph).is_none());
        }
    }
}
