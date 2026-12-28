//! Decode the small pointer shape supplied by DXGI. The desktop itself
//! is never read back. Both output paths reuse the same fixed-size buffer.
pub const EDGE: usize = 256;
pub const STRIDE: usize = EDGE * 4;
pub const CAPACITY: usize = STRIDE * EDGE;

#[derive(Clone, Copy)]
pub enum Format {
    Color,
    Masked,
    Mono,
}

pub struct Sprite {
    pub pixels: Box<[u8]>,
    pub width: i32,
    pub height: i32,
    pub revision: u64,
}

impl Default for Sprite {
    fn default() -> Self {
        Self {
            pixels: vec![0; CAPACITY].into_boxed_slice(),
            width: 0,
            height: 0,
            revision: 0,
        }
    }
}

impl Sprite {
    pub fn clear(&mut self) {
        self.width = 0;
        self.height = 0;
    }
    pub fn decode(
        &mut self,
        format: Format,
        width: usize,
        rows: usize,
        pitch: usize,
        data: &[u8],
    ) -> bool {
        self.clear();
        let mono = matches!(format, Format::Mono);
        let height = if mono { rows / 2 } else { rows };
        if !(1..=EDGE).contains(&width)
            || !(1..=EDGE).contains(&height)
            || (mono && !rows.is_multiple_of(2))
            || pitch < if mono { width.div_ceil(8) } else { width * 4 }
            || pitch.saturating_mul(rows) > data.len()
        {
            return false;
        }
        // DXGI mono supplies the AND mask above the XOR mask. A true
        // inversion needs the desktop pixel. Approximate inverse colours
        // with a solid contrasting mark to avoid reading the game back.
        for y in 0..height {
            let at = y * pitch;
            let row = &mut self.pixels[y * STRIDE..y * STRIDE + 4 * width];
            if matches!(format, Format::Color) {
                row.copy_from_slice(&data[at..at + 4 * width]);
                continue;
            }
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if mono {
                    let bit = 0x80 >> (x & 7);
                    let and = data[at + x / 8] & bit != 0;
                    let xor = data[at + height * pitch + x / 8] & bit != 0;
                    let colour = if xor && (!and || (x + y) % 4 < 2) {
                        255
                    } else {
                        0
                    };
                    pixel.copy_from_slice(&[
                        colour,
                        colour,
                        colour,
                        if and && !xor { 0 } else { 255 },
                    ]);
                } else {
                    let offset = at + x * 4;
                    pixel.copy_from_slice(&data[offset..offset + 4]);
                    pixel[3] = if *pixel == [0, 0, 0, 255] { 0 } else { 255 };
                }
            }
        }
        self.width = width as i32;
        self.height = height as i32;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Convert just the new pointer shape for DirectComposition. This
    /// runs only in the editor. The video processor uses straight alpha.
    pub fn premultiply(&mut self) {
        for row in self
            .pixels
            .as_chunks_mut::<STRIDE>()
            .0
            .iter_mut()
            .take(self.height as usize)
        {
            for pixel in row[..self.width as usize * 4].as_chunks_mut::<4>().0 {
                let alpha = pixel[3] as u16;
                for v in &mut pixel[..3] {
                    *v = ((*v as u16 * alpha + 127) / 255) as u8;
                }
            }
        }
    }

    /// Clip to the visible source, including cursors straddling a monitor
    /// edge. The position reported by duplication is already the top left.
    pub fn clip(&self, x: i32, y: i32, source: [i32; 4]) -> Option<[i32; 4]> {
        let [l, t, r, b] = source;
        let left = l.saturating_sub(x).max(0);
        let top = t.saturating_sub(y).max(0);
        let right = r.saturating_sub(x).min(self.width);
        let bottom = b.saturating_sub(y).min(self.height);
        (left < right && top < bottom).then_some([left, top, right, bottom])
    }

    pub fn map_oriented(
        &self,
        x: i32,
        y: i32,
        source: [i32; 4],
        dest: [i32; 4],
        orientation: crate::transform::Orientation,
    ) -> Option<([i32; 4], [i32; 4])> {
        use crate::draw::rect;
        if orientation == crate::transform::Orientation::IDENTITY {
            return self.map(x, y, source, dest);
        }
        let [l, t, r, b] = dest;
        let (w, h) = (r - l, b - t);
        let (u, v) = if orientation.swaps_axes() {
            (h, w)
        } else {
            (w, h)
        };
        let (crop, [a, b, c, d]) = self.map(x, y, source, [0, 0, u, v])?;
        let area = orientation.region(
            rect(0., 0., u as f32, v as f32),
            rect(l as f32, t as f32, w as f32, h as f32),
            rect(a as f32, b as f32, (c - a) as f32, (d - b) as f32),
        );
        Some((
            crop,
            [area.x, area.y, area.r(), area.b()].map(|n| n.round() as i32),
        ))
    }

    pub fn map(
        &self,
        x: i32,
        y: i32,
        source: [i32; 4],
        dest: [i32; 4],
    ) -> Option<([i32; 4], [i32; 4])> {
        let crop = self.clip(x, y, source)?;
        let mut output = [0; 4];
        for i in 0..4 {
            let axis = i % 2;
            let position = if axis == 0 { x } else { y };
            let span = i64::from(source[axis + 2]) - i64::from(source[axis]);
            let size = i64::from(dest[axis + 2]) - i64::from(dest[axis]);
            if span <= 0 || size <= 0 {
                return None;
            }
            let pixel = i64::from(position) + i64::from(crop[i]) - i64::from(source[axis]);
            let scaled = pixel.checked_mul(size)?.checked_add(span / 2)? / span;
            output[i] = i32::try_from(i64::from(dest[axis]) + scaled).ok()?;
        }
        (output[0] < output[2] && output[1] < output[3]).then_some((crop, output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mono_and_xor_bits_are_msb_first_and_respect_pitch() {
        let mut sprite = Sprite::default();
        assert!(sprite.decode(Format::Mono, 4, 2, 2, &[0b00110000, 0xff, 0b01010000, 0]));
        assert_eq!(
            &sprite.pixels[..16],
            &[0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 255]
        );
        assert_eq!((sprite.width, sprite.height), (4, 1));
        assert!(sprite.decode(Format::Mono, 9, 2, 2, &[0, 0x80, 0, 0]));
        assert_eq!(sprite.pixels[35], 0);
    }
    #[test]
    fn shape_reuse_bad_pitch_and_masked_colours() {
        let mut sprite = Sprite::default();
        let address = sprite.pixels.as_ptr();
        assert!(sprite.decode(
            Format::Masked,
            3,
            1,
            12,
            &[0, 0, 0, 255, 1, 2, 3, 0, 0, 10, 20, 255]
        ));
        assert_eq!(
            &sprite.pixels[..12],
            &[0, 0, 0, 0, 1, 2, 3, 255, 0, 10, 20, 255]
        );
        assert!(sprite.decode(
            Format::Color,
            1,
            2,
            6,
            &[20, 0, 90, 128, 0, 0, 34, 11, 98, 255, 0, 0]
        ));
        sprite.premultiply();
        assert_eq!(&sprite.pixels[..4], &[10, 0, 45, 128]);
        assert_eq!(&sprite.pixels[STRIDE..STRIDE + 4], &[34, 11, 98, 255]);
        assert!(!sprite.decode(Format::Color, 1, 1, 3, &[0; 4]));
        assert!(!sprite.decode(Format::Mono, 8, 3, 2, &[0; 6]));
        assert!(!sprite.decode(Format::Masked, EDGE + 1, 1, STRIDE, &[0; STRIDE]));
        assert!(!sprite.decode(Format::Color, 2, 2, usize::MAX, &[0; 16]));
        assert_eq!(sprite.revision, 2);
        assert_eq!(sprite.height, 0);
        assert_eq!(address, sprite.pixels.as_ptr());
    }
    #[test]
    fn clipped_at_each_desktop_edge() {
        let sprite = Sprite {
            width: 32,
            height: 24,
            ..Default::default()
        };
        let screen = [0, 0, 1920, 1080];
        assert_eq!(sprite.clip(-5, -12, screen), Some([5, 12, 32, 24]));
        assert_eq!(sprite.clip(1916, 1079, screen), Some([0, 0, 4, 1]));
        assert_eq!(sprite.clip(1920, 0, screen), None);
        assert_eq!(sprite.clip(i32::MIN, 0, screen), None);
        assert_eq!(sprite.clip(5, 5, [20, 1, 40, 60]), Some([15, 0, 32, 24]));
    }
    #[test]
    fn projection_scales_with_the_visible_picture_on_either_canvas() {
        let sprite = Sprite {
            width: 32,
            height: 24,
            ..Default::default()
        };
        let screen = [0, 0, 1920, 1080];
        let portrait = [0, 656, 1080, 1264];
        assert_eq!(
            sprite.map(960, 540, screen, portrait),
            Some(([0, 0, 32, 24], [540, 960, 558, 974]))
        );
        assert_eq!(
            sprite.map(-8, 1072, screen, [0, 0, 1280, 720]),
            Some(([8, 0, 32, 8], [0, 715, 16, 720]))
        );
        assert_eq!(sprite.map(0, 0, [0, 0, 0, 0], portrait), None);
    }
}

/// Physical desktop pixels to capture coordinates. Windows can span displays
/// with negative origins. Clip the sprite separately so its edge stays visible.
pub fn window_position(
    [x, y]: [i32; 2],
    [hx, hy]: [i32; 2],
    [l, t, r, b]: [i32; 4],
    [w, h]: [i32; 2],
) -> Option<[i32; 2]> {
    if !(l..r).contains(&x) || !(t..b).contains(&y) || w <= 0 || h <= 0 {
        return None;
    }
    let map = |v: i32, a: i32, b: i32, n: i32, hot: i32| {
        (((v as i64 - a as i64) * n as i64) / (b as i64 - a as i64)) as i32 - hot
    };
    Some([map(x, l, r, w, hx), map(y, t, b, h, hy)])
}

pub fn icon_alpha(dest: &mut [u8], raster: &[u8]) {
    let (black, white) = raster.split_at(dest.len());
    for ((out, b), w) in dest
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(black.as_chunks::<4>().0.iter())
        .zip(white.as_chunks::<4>().0.iter())
    {
        let a = 255 - w[0].saturating_sub(b[0]);
        for i in 0..3 {
            out[i] = ((b[i] as u32 * 255 + a as u32 / 2) / a.max(1) as u32).min(255) as u8;
        }
        out[3] = a;
    }
}

#[test]
fn window_cursor_uses_physical_bounds_hotspot_and_alpha() {
    let pos = |x, y| window_position([x, y], [3, 4], [-1440, 100, -440, 600], [2000, 1000]);
    assert_eq!(pos(-1440, 100), Some([-3, -4]));
    assert_eq!(pos(-940, 350), Some([997, 496]));
    assert_eq!(pos(-440, 599), None);
    let mut out = [0; 12];
    icon_alpha(
        &mut out,
        &[
            0, 0, 0, 0, 0, 0, 0, 0, 128, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 255, 127, 127, 0,
        ],
    );
    assert_eq!(out, [0, 0, 0, 0, 0, 0, 0, 255, 255, 0, 0, 128]);
}
