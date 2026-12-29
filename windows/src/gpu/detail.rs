//! Filter the primary screen or window before chroma subsampling. Keep the entire
//! scale graph on the same D3D11 device and reuse it across frames.
use super::*;
use crate::screen::ScaleRevision;
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    Dxgi::IDXGISurface,
};

#[derive(Default)]
pub(super) struct Downscale {
    enabled: bool,
    failed: bool,
    pass: Option<Pass>,
}

impl Downscale {
    pub fn reset(&mut self) {
        self.pass = None;
        self.failed = false;
    }

    pub fn enabled(&self) -> bool {
        self.enabled && !self.failed
    }
}

struct Pass {
    size: [u32; 2],
    scale: Cubic,
    view: ID3D11VideoProcessorInputView,
}

struct Cubic {
    context: ID2D1DeviceContext,
    input_size: [u32; 2],
    desktop: Option<(ID3D11Texture2D, ID2D1Bitmap1)>,
    last: Option<ScaleRevision>,
    output: ID2D1Bitmap1,
    effect: ID2D1Effect,
}

impl Cubic {
    unsafe fn bitmap(&self, source: &ID3D11Texture2D) -> Result<ID2D1Bitmap1> {
        // Capture alpha may be undefined. Treat captured RGB as opaque, even
        // for applications which write zero into the high byte.
        let input = self.context.CreateBitmapFromDxgiSurface(
            &source.cast::<IDXGISurface>()?,
            Some(&D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            }),
        )?;
        // Never sample outside a window's content area during a resize.
        let size = input.GetPixelSize();
        if [size.width, size.height] != self.input_size {
            return Err(E_INVALIDARG.into());
        }
        Ok(input)
    }

    unsafe fn new(
        context: ID2D1DeviceContext,
        input_size: [u32; 2],
        output: &ID3D11Texture2D,
        [w, h]: [u32; 2],
    ) -> Result<Self> {
        let output = blur::bitmap(
            &context,
            output,
            D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        )?;
        let ratio = [
            w as f32 / input_size[0] as f32,
            h as f32 / input_size[1] as f32,
        ];
        let effect = context.CreateEffect(&CLSID_D2D1Scale)?;
        effect.SetValue(
            D2D1_SCALE_PROP_SCALE.0 as u32,
            D2D1_PROPERTY_TYPE_VECTOR2,
            ratio.map(f32::to_ne_bytes).as_flattened(),
        )?;
        effect.SetValue(
            D2D1_SCALE_PROP_INTERPOLATION_MODE.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &D2D1_SCALE_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC
                .0
                .to_ne_bytes(),
        )?;
        effect.SetValue(
            D2D1_SCALE_PROP_BORDER_MODE.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &D2D1_BORDER_MODE_HARD.0.to_ne_bytes(),
        )?;
        effect.SetValue(
            D2D1_SCALE_PROP_SHARPNESS.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &0.25f32.to_ne_bytes(),
        )?;
        Ok(Self {
            context,
            input_size,
            desktop: None,
            last: None,
            output,
            effect,
        })
    }

    unsafe fn draw(&self, input: &ID2D1Bitmap1) -> Result<()> {
        self.effect.SetInput(0, input, true);
        blur::render(&self.context, &self.output, &self.effect.GetOutput()?)
    }

    unsafe fn update(&mut self, source: &ID3D11Texture2D, revision: ScaleRevision) -> Result<bool> {
        if matches!(revision, ScaleRevision::Desktop(_)) {
            if self.desktop.as_ref().is_none_or(|(old, _)| old != source) {
                self.desktop = Some((source.clone(), self.bitmap(source)?));
                self.last = None;
            }
        } else {
            self.desktop = None;
        }
        // A pointer or chat update alone can reuse the scaled pixels.
        if self.last == Some(revision) {
            return Ok(false);
        }
        if let Some((_, input)) = &self.desktop {
            self.draw(input)?;
        } else {
            // Wrap the borrowed WGC surface directly, without copying a
            // full-resolution frame. Unbind even when EndDraw fails.
            let input = self.bitmap(source)?;
            let result = self.draw(&input);
            self.effect.SetInput(0, None, true);
            result?;
        }
        self.last = Some(revision);
        Ok(true)
    }
}

impl Processor {
    pub fn set_detail(&mut self, enabled: bool) -> bool {
        if self.detail.enabled == enabled {
            return false;
        }
        self.detail.enabled = enabled;
        self.detail.reset();
        true
    }

    pub(super) fn downscale(
        &mut self,
        screen: &Screen,
        texture: &ID3D11Texture2D,
        src: [i32; 4],
        dst: [i32; 4],
    ) -> Option<(ID3D11VideoProcessorInputView, RECT)> {
        let revision = screen.scale_revision()?;
        let size @ [w, h] = crate::visual_stack::detail_size(
            [screen.size.Width, screen.size.Height],
            src,
            dst,
            [self.q.width, self.q.height],
        )?;
        let input_size = [screen.size.Width as u32, screen.size.Height as u32];
        match unsafe { self.filtered_view(texture, revision, input_size, size) } {
            Ok(view) => Some((view, rect([0, 0, w as i32, h as i32]))),
            Err(_) => {
                // Unsupported format, insufficient memory or a rejected
                // effect: resume the ordinary one-pass path on this frame.
                self.detail.pass = None;
                self.detail.failed = true;
                None
            }
        }
    }

    unsafe fn filtered_view(
        &mut self,
        texture: &ID3D11Texture2D,
        revision: ScaleRevision,
        input_size: [u32; 2],
        size: [u32; 2],
    ) -> Result<ID3D11VideoProcessorInputView> {
        if let Some(pass) = &mut self.detail.pass {
            if pass.scale.input_size == input_size && pass.size == size {
                pass.scale.update(texture, revision)?;
                return Ok(pass.view.clone());
            }
        }
        let ctx = self.blur.context(&self.device)?;
        let desc = texture_desc(
            size[0],
            size[1],
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_RENDER_TARGET,
        );
        let mut output = None;
        self.device
            .CreateTexture2D(&desc, None, Some(&mut output))?;
        let output = output.ok_or(E_FAIL)?;
        let view = self.view(&output)?;
        let mut scale = Cubic::new(ctx, input_size, &output, size)?;
        scale.update(texture, revision)?;
        self.detail.pass = Some(Pass {
            size,
            scale,
            view: view.clone(),
        });
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::test_device::{texture, warp};
    use crate::screen::ScaleRevision::{Desktop, Pooled};

    #[test]
    fn desktop_filter_averages_fine_lines_and_updates_an_opaque_edge() -> Result<()> {
        // A replacement desktop can have the same local revision.
        check_filter(&[(0, Desktop(1)), (0, Desktop(2)), (1, Desktop(2))])
    }

    #[test]
    fn window_filter_releases_both_slots_and_handles_reuse_after_a_missed_tick() -> Result<()> {
        check_filter(&[
            (0, Desktop(1)),
            (0, Pooled(1)),
            (1, Pooled(2)),
            (1, Pooled(4)),
            (0, Pooled(5)),
            (1, Desktop(1)),
        ])
    }

    fn check_filter(frames: &[(usize, ScaleRevision)]) -> Result<()> {
        unsafe {
            let device = warp()?;
            let context = device.GetImmediateContext()?;
            let ctx = Blur::default().context(&device)?;
            let desc = texture_desc(
                192,
                96,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,
            );
            let pool = [texture(&device, desc)?, texture(&device, desc)?];
            let output = texture(
                &device,
                texture_desc(96, 48, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET),
            )?;
            let read = texture(
                &device,
                D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..bgra_input_desc(96, 48)
                },
            )?;
            let mut filter = Cubic::new(ctx, [192, 96], &output, [96, 48])?;
            let mut pixels = vec![0u8; 192 * 96 * 4];
            for (i, &(slot, revision)) in frames.iter().enumerate() {
                let input = &pool[slot];
                let edge = if i % 2 == 0 { 48 } else { 96 };
                for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let x = i % 192;
                    let v = if x < edge {
                        0
                    } else if x < 128 || x % 2 == 0 {
                        255
                    } else {
                        0
                    };
                    *pixel = [v, v, v, 0];
                }
                context.UpdateSubresource(input, 0, None, pixels.as_ptr().cast(), 192 * 4, 0);
                assert!(filter.update(input, revision)?);
                assert!(!filter.update(input, revision)?);
                if matches!(revision, Pooled(_)) {
                    assert!(filter.desktop.is_none());
                    assert!(filter.effect.GetInput(0).is_err());
                }
                context.CopyResource(&read, &output);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                let row = std::slice::from_raw_parts(
                    map.pData.cast::<u8>().add(24 * map.RowPitch as usize),
                    96 * 4,
                );
                let [left, right, stripes] = [edge / 2 - 8, edge / 2 + 8, 80].map(|x| row[x * 4]);
                context.Unmap(&read, 0);
                assert!(
                    left < 10 && right > 245 && (80..=175).contains(&stripes),
                    "edge {edge}, samples {left}, {right}, {stripes}"
                );
            }
            // A resized window must not expose pixels from the pool padding.
            let padded = texture(&device, D3D11_TEXTURE2D_DESC { Width: 200, ..desc })?;
            assert!(filter.update(&padded, Pooled(7)).is_err());
        }
        Ok(())
    }
}
