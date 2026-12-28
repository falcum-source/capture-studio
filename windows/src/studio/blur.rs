//! Use the layer's size so the strength follows it from the preview to the
//! encoder. A 1920-pixel source has a 6 px standard deviation at 25%.
use super::Effects;
use tiny_skia::{BlendMode, FilterQuality, Pixmap, PixmapPaint, Transform};

impl Effects {
    pub fn blur_sigma(self, width: f32, height: f32) -> f32 {
        width.max(height) * f32::from(self.blur.min(100)) / 8000.
    }

    /// Quarter-size video is economical at higher strengths, but resampling
    /// alone can obscure more detail than a very small blur is meant to.
    pub fn blur_dimensions(self, width: u32, height: u32) -> (u32, u32) {
        let sigma = self.blur_sigma(width as f32, height as f32);
        if sigma < 2. {
            return (width, height);
        }
        let divisor = if sigma < 4. { 2 } else { 4 };
        let scaled = |n: u32| n.div_ceil(divisor).next_multiple_of(2).min(n);
        (scaled(width), scaled(height))
    }

    /// Static art and the editor's chat tiles already contain premultiplied
    /// pixels. Average all four channels together to preserve transparent edges.
    pub(super) fn blur_artwork(self, image: &mut Pixmap) {
        let (w, h) = (image.width(), image.height());
        let sigma = self.blur_sigma(w as f32, h as f32);
        // Preserve enough samples for distinct strengths on smaller layers.
        let step = (sigma as u32 / 2).clamp(1, 4);
        if step == 1 {
            soften(image, sigma);
            return;
        }
        let (sw, sh) = (w.div_ceil(step), h.div_ceil(step));
        let mut small = Pixmap::new(sw, sh).unwrap();
        let stride = w as usize * 4;
        for (y, band) in image.data().chunks(stride * step as usize).enumerate() {
            for x in 0..sw as usize {
                let left = x * step as usize * 4;
                let right = (left + step as usize * 4).min(stride);
                let mut sum = [0u32; 4];
                for row in band.chunks_exact(stride) {
                    for pixel in row[left..right].as_chunks::<4>().0 {
                        for i in 0..4 {
                            sum[i] += u32::from(pixel[i]);
                        }
                    }
                }
                let count = ((right - left) / 4 * (band.len() / stride)) as u32;
                let start = (y * sw as usize + x) * 4;
                small.data_mut()[start..start + 4]
                    .copy_from_slice(&sum.map(|n| ((n + count / 2) / count) as u8));
            }
        }
        soften(&mut small, sigma / step as f32);
        let paint = PixmapPaint {
            blend_mode: BlendMode::Source,
            quality: FilterQuality::Bilinear,
            ..Default::default()
        };
        image.draw_pixmap(
            0,
            0,
            small.as_ref(),
            &paint,
            Transform::from_scale(w as f32 / sw as f32, h as f32 / sh as f32),
            None,
        );
    }
}

fn soften(small: &mut Pixmap, sigma: f32) {
    let (sw, sh) = (small.width(), small.height());
    // Two sliding boxes per axis approximate a Gaussian. The work per
    // pixel stays constant even at the strongest setting.
    // A pair of radius-r boxes has variance 2r(r+1)/3. Interpolate
    // between adjacent box sizes, including radius zero, by weighting
    // just the two outer samples. This avoids a minimum one-pixel blur.
    let variance = sigma * sigma;
    let radius = ((1.5 * variance + 0.25).sqrt() - 0.5).floor() as usize;
    let r = radius as f32;
    let mix = ((1.5 * variance - r * (r + 1.)) / (2. * (r + 1.))).clamp(0., 1.);
    let outer = (mix * 65536. / (2. * r + 3.)).round() as u32;
    let mut scratch = vec![0; small.data().len()];
    for _ in 0..2 {
        box_pass(
            small.data(),
            &mut scratch,
            sw as usize,
            sh as usize,
            radius,
            outer,
        );
        box_pass(
            &scratch,
            small.data_mut(),
            sh as usize,
            sw as usize,
            radius,
            outer,
        );
    }
}

// Transpose while writing, then reuse the horizontal pass for the other axis.
// Extend the nearest pixel past the edge rather than sampling other layers.
fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, radius: usize, outer: u32) {
    let count = (2 * radius + 1) as u32;
    let inner = (65536 - 2 * outer + count / 2) / count;
    let weight = inner * count + outer * 2;
    let out = dst.as_chunks_mut::<4>().0;
    for (y, row) in src.as_chunks::<4>().0.chunks_exact(w).enumerate() {
        let mut sum = [0u32; 4];
        for i in 0..count as usize {
            let pixel = row[i.saturating_sub(radius).min(w - 1)];
            for c in 0..4 {
                sum[c] += u32::from(pixel[c]);
            }
        }
        for x in 0..w {
            let left = row[x.saturating_sub(radius + 1)];
            let add = row[(x + radius + 1).min(w - 1)];
            let sub = row[x.saturating_sub(radius)];
            for c in 0..4 {
                let edge = u32::from(left[c]) + u32::from(add[c]);
                out[x * h + y][c] = ((sum[c] * inner + edge * outer + weight / 2) / weight) as u8;
                sum[c] = sum[c] + u32::from(add[c]) - u32::from(sub[c]);
            }
        }
    }
}
