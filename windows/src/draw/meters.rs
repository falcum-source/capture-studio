//! Only the meter bars and numeric readings change at the editor frame rate.
//! Retain the pixels behind each strip so translucent cards, hover highlights
//! and rounded sliders survive a falling peak without a full window repaint.
use super::*;

#[derive(Default)]
pub(super) struct Strip {
    pub(super) background: Vec<u8>,
    bounds: [u32; 4],
    bar: Rect,
    label: Option<f32>,
    peak: u16,
}

impl Canvas {
    fn draw_level(&mut self, r: Rect, label: Option<f32>, peak: u16) {
        let db = 20. * (peak.max(1) as f32 / 32768.).log10();
        let value = ((db + 60.) / 60.).clamp(0., 1.);
        self.round(r, 0x35373d, 2.);
        for (start, end, ink) in [(0., 0.8, MINT), (0.8, 0.95, 0xffc478), (0.95, 1., RED)] {
            if value > start {
                self.round(
                    rect(r.x + r.w * start, r.y, r.w * (value.min(end) - start), r.h),
                    ink,
                    1.,
                );
            }
        }
        if let Some(right) = label {
            let reading = if peak == 0 {
                "−∞ dB".to_owned()
            } else {
                format!("{} dB", db.round() as i32)
            };
            self.right(
                right,
                r.cy(),
                &reading,
                11.,
                false,
                if peak >= 32767 { RED } else { MUTED },
            );
        }
    }

    pub(crate) fn meter(
        &mut self,
        channel: usize,
        bar: Rect,
        label: Option<f32>,
        peak: u16,
        active: bool,
    ) {
        if active {
            let area = match label {
                Some(right) => rect(bar.x - 1., bar.cy() - 9., right - bar.x + 3., 18.),
                None => bar.inset(-1.),
            };
            let bounds @ [left, top, right, bottom] = self.bounds_px(area);
            let strip = &mut self.meters[channel];
            strip.bar = bar;
            strip.label = label;
            strip.peak = peak;
            strip.bounds = bounds;
            strip.background.clear();
            let stride = self.pixels.width() as usize * 4;
            if right > left && bottom > top {
                let width = (right - left) as usize * 4;
                strip.background.reserve(width * (bottom - top) as usize);
                for y in top..bottom {
                    let pos = y as usize * stride + left as usize * 4;
                    strip
                        .background
                        .extend_from_slice(&self.pixels.data()[pos..pos + width]);
                }
            }
        }
        self.draw_level(bar, label, peak);
    }

    /// Return the changed rectangle in physical pixels. A full render resets
    /// the cache so a hidden meter can never draw on top of a dialog.
    pub fn repaint_meter(&mut self, channel: usize, peak: u16) -> Option<[u32; 4]> {
        let strip = self.meters.get_mut(channel)?;
        if strip.background.is_empty() || peak == strip.peak {
            return None;
        }
        let bounds @ [left, top, right, _] = strip.bounds;
        let stride = self.pixels.width() as usize * 4;
        let width = (right - left) as usize * 4;
        for (row, src) in strip.background.chunks_exact(width).enumerate() {
            let pos = (top as usize + row) * stride + left as usize * 4;
            self.pixels.data_mut()[pos..pos + width].copy_from_slice(src);
        }
        strip.peak = peak;
        let (bar, label) = (strip.bar, strip.label);
        self.draw_level(bar, label, peak);
        Some(bounds)
    }
}
