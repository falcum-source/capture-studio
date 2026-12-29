//! Filter the primary desktop before chroma subsampling. Keep the entire
//! scale graph on the same D3D11 device and reuse it across frames.
use super::*;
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
    source: ID3D11Texture2D,
    size: [u32; 2],
    last: u64,
    scale: Cubic,
    view: ID3D11VideoProcessorInputView,
}

pub(super) struct Cubic {
    context: ID2D1DeviceContext,
    input: ID2D1Bitmap1,
    output: ID2D1Bitmap1,
    effect: ID2D1Effect,
}

impl Cubic {
    pub(super) unsafe fn new(
        context: ID2D1DeviceContext,
        source: &ID3D11Texture2D,
        output: &ID3D11Texture2D,
        [w, h]: [u32; 2],
    ) -> Result<Self> {
        // Desktop alpha may be undefined. Treat captured RGB as opaque, even
        // for applications which write zero into the high byte.
        let input = context.CreateBitmapFromDxgiSurface(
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
        let output = blur::bitmap(
            &context,
            output,
            D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        )?;
        let size = input.GetPixelSize();
        let ratio = [w as f32 / size.width as f32, h as f32 / size.height as f32];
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
            input,
            output,
            effect,
        })
    }

    pub(super) unsafe fn draw(&self) -> Result<()> {
        self.effect.SetInput(0, &self.input, true);
        blur::render(&self.context, &self.output, &self.effect.GetOutput()?)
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
        let revision = screen.desktop_revision()?;
        let size @ [w, h] = crate::visual_stack::detail_size(
            [screen.size.Width, screen.size.Height],
            src,
            dst,
            [self.q.width, self.q.height],
        )?;
        match unsafe { self.filtered_view(texture, revision, size) } {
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
        revision: u64,
        size: [u32; 2],
    ) -> Result<ID3D11VideoProcessorInputView> {
        if let Some(pass) = &mut self.detail.pass {
            if &pass.source == texture && pass.size == size {
                // A pointer, camera or chat update alone doesn't need to
                // resample the desktop. A missed input tick still does.
                if pass.last != revision {
                    pass.scale.draw()?;
                    pass.last = revision;
                }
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
        let scale = Cubic::new(ctx, texture, &output, size)?;
        scale.draw()?;
        self.detail.pass = Some(Pass {
            source: texture.clone(),
            size,
            last: revision,
            scale,
            view: view.clone(),
        });
        Ok(view)
    }
}
