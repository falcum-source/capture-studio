//! Optional per-layer blur. Only the filtered result is sampled by the existing
//! compositor. Leave the input texture intact for sharp copies of this source.
use super::*;
use crate::scaler::Scaler;
use std::collections::HashMap;
use windows::{
    Graphics::SizeInt32,
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::{IDXGIDevice, IDXGISurface},
    },
};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum Slot {
    Video(usize),
    Live(usize),
    Transition(usize, usize),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Opaque,
    Browser,
    Overlay,
}

#[derive(Default)]
pub(super) struct Blur {
    context: Option<ID2D1DeviceContext>,
    passes: HashMap<Slot, Pass>,
}

impl Blur {
    pub fn clear(&mut self) {
        self.passes.clear();
    }

    pub fn finish_switch(&mut self) {
        self.passes
            .retain(|slot, _| !matches!(slot, Slot::Transition(..)));
    }

    pub(super) fn context(&mut self, device: &ID3D11Device) -> Result<ID2D1DeviceContext> {
        if let Some(ctx) = &self.context {
            return Ok(ctx.clone());
        }
        let ctx = unsafe {
            D2D1CreateDevice(&device.cast::<IDXGIDevice>()?, None)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
        };
        self.context = Some(ctx.clone());
        Ok(ctx)
    }
}

struct Pass {
    kind: Kind,
    amount: u8,
    size: SizeInt32,
    reduced: SizeInt32,
    scaler: Option<Scaler>,
    input: ID3D11Texture2D,
    output: ID2D1Bitmap1,
    effect: ID2D1Image,
    view: ID3D11VideoProcessorInputView,
}

pub(super) unsafe fn bitmap(
    ctx: &ID2D1DeviceContext,
    texture: &ID3D11Texture2D,
    options: D2D1_BITMAP_OPTIONS,
) -> Result<ID2D1Bitmap1> {
    let properties = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.,
        dpiY: 96.,
        bitmapOptions: options,
        ..Default::default()
    };
    ctx.CreateBitmapFromDxgiSurface(&texture.cast::<IDXGISurface>()?, Some(&properties))
}

unsafe fn blur_effect(
    ctx: &ID2D1DeviceContext,
    input: &ID3D11Texture2D,
    kind: Kind,
    size: SizeInt32,
    (w, h): (u32, u32),
    fx: Effects,
) -> Result<ID2D1Image> {
    let mut source: ID2D1Image = bitmap(ctx, input, D2D1_BITMAP_OPTIONS_NONE)?.cast()?;
    if kind == Kind::Overlay {
        let premultiply = ctx.CreateEffect(&CLSID_D2D1Premultiply)?;
        premultiply.SetInput(0, &source, true);
        source = premultiply.GetOutput()?;
    }
    if kind != Kind::Opaque && (w, h) != (size.Width as u32, size.Height as u32) {
        let scale = ctx.CreateEffect(&CLSID_D2D1Scale)?;
        let ratio = [w as f32 / size.Width as f32, h as f32 / size.Height as f32];
        scale.SetValue(
            D2D1_SCALE_PROP_SCALE.0 as u32,
            D2D1_PROPERTY_TYPE_VECTOR2,
            ratio.map(f32::to_ne_bytes).as_flattened(),
        )?;
        scale.SetValue(
            D2D1_SCALE_PROP_INTERPOLATION_MODE.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &D2D1_SCALE_INTERPOLATION_MODE_MULTI_SAMPLE_LINEAR
                .0
                .to_ne_bytes(),
        )?;
        scale.SetValue(
            D2D1_SCALE_PROP_BORDER_MODE.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &D2D1_BORDER_MODE_HARD.0.to_ne_bytes(),
        )?;
        scale.SetInput(0, &source, true);
        source = scale.GetOutput()?;
    }
    let gaussian = ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?;
    gaussian.SetInput(0, &source, true);
    gaussian.SetValue(
        D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
        D2D1_PROPERTY_TYPE_FLOAT,
        &fx.blur_sigma(w as f32, h as f32).to_ne_bytes(),
    )?;
    gaussian.SetValue(
        D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32,
        D2D1_PROPERTY_TYPE_ENUM,
        &D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED.0.to_ne_bytes(),
    )?;
    gaussian.SetValue(
        D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
        D2D1_PROPERTY_TYPE_ENUM,
        &D2D1_BORDER_MODE_HARD.0.to_ne_bytes(),
    )?;
    let mut effect = gaussian.GetOutput()?;
    if kind != Kind::Opaque {
        // The final video processor composites straight BGRA.
        let straight = ctx.CreateEffect(&CLSID_D2D1UnPremultiply)?;
        straight.SetInput(0, &effect, true);
        effect = straight.GetOutput()?;
    }
    Ok(effect)
}

pub(super) unsafe fn render(
    ctx: &ID2D1DeviceContext,
    target: &ID2D1Bitmap1,
    effect: &ID2D1Image,
) -> Result<()> {
    ctx.SetTarget(target);
    ctx.BeginDraw();
    ctx.DrawImage(
        effect,
        None,
        None,
        D2D1_INTERPOLATION_MODE_LINEAR,
        D2D1_COMPOSITE_MODE_SOURCE_COPY,
    );
    let result = ctx.EndDraw(None, None);
    ctx.SetTarget(None);
    result
}

impl Pass {
    unsafe fn new(
        gpu: &Processor,
        ctx: &ID2D1DeviceContext,
        kind: Kind,
        size: SizeInt32,
        fx: Effects,
    ) -> Result<Self> {
        let (w, h) = fx.blur_dimensions(size.Width as u32, size.Height as u32);
        let texture = |width, height, flags| -> Result<ID3D11Texture2D> {
            let desc = texture_desc(width, height, DXGI_FORMAT_B8G8R8A8_UNORM, flags);
            let mut image = None;
            gpu.device.CreateTexture2D(&desc, None, Some(&mut image))?;
            Ok(image.ok_or(E_FAIL)?)
        };

        // Let the hardware video scaler convert cameras and downsample opaque
        // screens directly into the small image. It discards alpha, so use a
        // premultiplied Direct2D scale for browser and audience images instead.
        let (scaler, input) = if kind == Kind::Opaque {
            let scaler = Scaler::with_size(
                &gpu.context,
                size,
                w,
                h,
                D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,
            )?;
            let image = scaler.image.clone();
            (Some(scaler), image)
        } else {
            (
                None,
                texture(
                    size.Width as u32,
                    size.Height as u32,
                    D3D11_BIND_SHADER_RESOURCE,
                )?,
            )
        };
        let effect = blur_effect(ctx, &input, kind, size, (w, h), fx)?;
        let result = texture(w, h, D3D11_BIND_RENDER_TARGET)?;
        let output = bitmap(
            ctx,
            &result,
            D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        )?;
        Ok(Self {
            kind,
            amount: fx.blur,
            size,
            reduced: SizeInt32 {
                Width: w as i32,
                Height: h as i32,
            },
            scaler,
            input,
            output,
            effect,
            view: gpu.view(&result)?,
        })
    }

    unsafe fn draw(
        &self,
        gpu: &Processor,
        ctx: &ID2D1DeviceContext,
        texture: &ID3D11Texture2D,
    ) -> Result<()> {
        if let Some(scaler) = &self.scaler {
            scaler.scale(texture)?;
        } else {
            let area = D3D11_BOX {
                right: self.size.Width as u32,
                bottom: self.size.Height as u32,
                back: 1,
                ..Default::default()
            };
            gpu.context
                .CopySubresourceRegion(&self.input, 0, 0, 0, 0, texture, 0, Some(&area));
        }
        render(ctx, &self.output, &self.effect)
    }
}

impl Processor {
    pub(super) fn blurred(
        &mut self,
        slot: Slot,
        kind: Kind,
        texture: &ID3D11Texture2D,
        size: SizeInt32,
        fx: Effects,
    ) -> Result<(ID3D11VideoProcessorInputView, SizeInt32)> {
        let ctx = self.blur.context(&self.device)?;
        unsafe {
            if self
                .blur
                .passes
                .get(&slot)
                .is_none_or(|p| p.size != size || p.amount != fx.blur || p.kind != kind)
            {
                let pass = Pass::new(self, &ctx, kind, size, fx)?;
                self.blur.passes.insert(slot, pass);
            }
            let pass = &self.blur.passes[&slot];
            pass.draw(self, &ctx, texture)?;
            Ok((pass.view.clone(), pass.reduced))
        }
    }

    // Only reprocess an audience tile when a new one is uploaded. Map its
    // crop to the reduced image, preserving one pixel even for narrow strips.
    pub(super) fn blur_tile(
        &mut self,
        slot: Slot,
        layer: &mut LayerView,
        tile: &Pixmap,
        fx: Effects,
    ) -> Result<()> {
        if fx.blur == 0 {
            return Ok(());
        }
        let texture = unsafe { layer.view.GetResource()?.cast()? };
        let size = SizeInt32 {
            Width: tile.width() as i32,
            Height: tile.height() as i32,
        };
        let (view, small) = self.blurred(slot, Kind::Overlay, &texture, size, fx)?;
        let src = layer.source;
        let x = |v: i32| v * small.Width / size.Width;
        let y = |v: i32| v * small.Height / size.Height;
        layer.source = rect([
            x(src.left),
            y(src.top),
            x(src.right).max(x(src.left) + 1),
            y(src.bottom).max(y(src.top) + 1),
        ]);
        layer.view = view;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::detail::Cubic;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    unsafe fn warp() -> Result<ID3D11Device> {
        let mut device = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
        Ok(device.ok_or(E_FAIL)?)
    }

    unsafe fn texture(
        device: &ID3D11Device,
        desc: D3D11_TEXTURE2D_DESC,
    ) -> Result<ID3D11Texture2D> {
        let mut tex = None;
        device.CreateTexture2D(&desc, None, Some(&mut tex))?;
        Ok(tex.ok_or(E_FAIL)?)
    }

    #[test]
    fn desktop_filter_averages_fine_lines_and_updates_an_opaque_edge() -> Result<()> {
        unsafe {
            let device = warp()?;
            let context = device.GetImmediateContext()?;
            let ctx = Blur::default().context(&device)?;
            let input = texture(
                &device,
                texture_desc(
                    192,
                    96,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,
                ),
            )?;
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
            let filter = Cubic::new(ctx, &input, &output, [96, 48])?;
            let mut pixels = vec![0u8; 192 * 96 * 4];
            for edge in [48, 96] {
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
                context.UpdateSubresource(&input, 0, None, pixels.as_ptr().cast(), 192 * 4, 0);
                filter.draw()?;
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
        }
        Ok(())
    }

    // Exercise the real GPU effect graph using synthetic pixels on Windows'
    // software device. Readback is confined to this test.
    #[test]
    fn gaussian_softens_a_moving_edge_and_preserves_transparency() -> Result<()> {
        unsafe {
            let device = warp()?;
            let context = device.GetImmediateContext()?;
            let ctx = Blur::default().context(&device)?;
            let texture = |desc| texture(&device, desc);
            let (w, h) = (160, 32);
            let output = texture(texture_desc(
                w,
                h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_BIND_RENDER_TARGET,
            ))?;
            let target = bitmap(
                &ctx,
                &output,
                D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            )?;
            let read = texture(D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..bgra_input_desc(w, h)
            })?;
            // Cover the full-resolution path for fine blur as well as
            // the scaled path for stronger blur on transparent inputs.
            for (kind, scale, blur) in [
                (Kind::Opaque, 1, 100),
                (Kind::Browser, 4, 100),
                (Kind::Overlay, 4, 100),
                (Kind::Browser, 1, 50),
                (Kind::Overlay, 1, 50),
            ] {
                let fx = Effects {
                    blur,
                    ..Effects::default()
                };
                let (width, height) = (w * scale, h * scale);
                let input = texture(texture_desc(
                    width,
                    height,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    D3D11_BIND_SHADER_RESOURCE,
                ))?;
                let size = SizeInt32 {
                    Width: width as i32,
                    Height: height as i32,
                };
                let filter = blur_effect(&ctx, &input, kind, size, (w, h), fx)?;
                for edge in [60u32, 100] {
                    let mut pixels = vec![
                        if kind == Kind::Opaque {
                            0xff000000u32
                        } else {
                            0
                        };
                        (width * height) as usize
                    ];
                    for row in pixels.chunks_exact_mut(width as usize) {
                        row[..(edge * scale) as usize].fill(0xffffffff);
                    }
                    context.UpdateSubresource(
                        &input,
                        0,
                        None,
                        pixels.as_ptr().cast(),
                        width * 4,
                        0,
                    );
                    render(&ctx, &target, &filter)?;
                    context.CopyResource(&read, &output);
                    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                    context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                    let row = std::slice::from_raw_parts(
                        map.pData.cast::<u8>().add(16 * map.RowPitch as usize),
                        w as usize * 4,
                    );
                    let channel = usize::from(kind != Kind::Opaque) * 3;
                    let samples =
                        [edge - 24, edge, edge + 24].map(|x| row[x as usize * 4 + channel]);
                    context.Unmap(&read, 0);
                    assert!(
                        samples[0] > 245 && (5..250).contains(&samples[1]) && samples[2] < 10,
                        "{samples:?}"
                    );
                }
            }
        }
        Ok(())
    }
}
