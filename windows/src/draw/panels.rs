//! Square panel outlines for the editor.
use tiny_skia::Pixmap;

/// Blend two independent pairs of premultiplied components at a time.
/// With 8-bit values the product plus rounding is at most 65,280, so
/// neither 16-bit lane can carry into its neighbour.
#[inline]
fn white_over(pixel: &mut [u8; 4], alpha: u32) {
    let inverse = 255 - alpha;
    let source = 0x01010101 * alpha;
    let dest = u32::from_ne_bytes(*pixel);
    const LOW: u32 = 0x00ff00ff;
    let low = (((dest & LOW) * inverse + LOW) >> 8) & LOW;
    let high = (((dest >> 8) & LOW) * inverse + LOW) & !LOW;
    *pixel = (source + low + high).to_ne_bytes();
}

/// Draw the square, translucent white outline on a panel. Only use
/// exact quarter-pixel edges on the 4x4 antialiasing grid. At 100%
/// scale, require whole pixels because the rasterizer uses hairlines.
pub(super) fn border(pixels: &mut Pixmap, edges: [f32; 4], scale: f32) -> bool {
    let width = scale * 4.;
    if !(4. ..=16.).contains(&width) || width.fract() != 0. {
        return false;
    }
    if scale == 1. && edges.iter().any(|v| v.fract() != 0.) {
        return false;
    }
    let positions = edges.map(|v| v * width);
    if positions
        .iter()
        .any(|&v| !(0. ..=32760.).contains(&v) || v.fract() != 0.)
    {
        return false;
    }
    let [l, t, r, b] = positions.map(|v| v as usize);
    let stride = pixels.width() as usize;
    let n = width as usize;
    if l + 4 * n > r || t + 4 * n > b || r > stride * 4 || b > pixels.height() as usize * 4 {
        return false;
    }
    // Coverage is the outer rectangle minus the inner one. The border
    // has opacity 20, so each covered sample contributes 20/16 to alpha,
    // rounded up once per pixel, like tiny-skia's source-over pipeline.
    let coverage = |start: usize, end: usize, at: usize| {
        end.min(at * 4 + 4).saturating_sub(start.max(at * 4)) as u32
    };
    let (begin, end) = (l / 4, r.div_ceil(4));
    let (inside_left, inside_right) = ((l + n).div_ceil(4), (r - n) / 4);
    let image = pixels.data_mut().as_chunks_mut::<4>().0;
    for y in t / 4..b.div_ceil(4) {
        let row = &mut image[y * stride..(y + 1) * stride];
        let outer = coverage(t, b, y);
        let inner = coverage(t + n, b - n, y);
        let mut edge = |x| {
            if n == 4 && inner == 0 {
                // Two half-covered line ends meet at each hairline corner.
                // Blend separately to keep the per-edge rounding.
                white_over(&mut row[x], 10);
                white_over(&mut row[x], 10);
                return;
            }
            let samples = outer * coverage(l, r, x) - inner * coverage(l + n, r - n, x);
            let alpha = (5 * samples).div_ceil(4);
            white_over(&mut row[x], alpha);
        };
        for x in begin..inside_left {
            edge(x);
        }
        for x in inside_right..end {
            edge(x);
        }
        if outer > inner {
            let alpha = (outer - inner) * 5;
            for pixel in &mut row[inside_left..inside_right] {
                white_over(pixel, alpha);
            }
        }
    }
    true
}
