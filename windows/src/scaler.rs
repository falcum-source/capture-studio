//! Reusable video processor for the preview and reduced GPU blur inputs.
//! The conversion also accepts NV12 and YUY2 camera frames.
use windows::{
    core::{Interface, Result},
    Graphics::SizeInt32,
    Win32::{
        Foundation::*,
        Graphics::{Direct3D11::*, Dxgi::Common::*},
    },
};

pub(crate) struct Scaler {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    output: ID3D11VideoProcessorOutputView,
    pub image: ID3D11Texture2D,
    pub size: SizeInt32,
}

impl Scaler {
    pub unsafe fn new(context: &ID3D11DeviceContext, src: SizeInt32, lines: u32) -> Result<Self> {
        let width = ((src.Width as u32 * lines / src.Height as u32) & !1).max(2);
        Self::with_size(context, src, width, lines, D3D11_BIND_RENDER_TARGET)
    }

    pub unsafe fn with_size(
        context: &ID3D11DeviceContext,
        src: SizeInt32,
        width: u32,
        height: u32,
        bind: D3D11_BIND_FLAG,
    ) -> Result<Self> {
        let dev = context.GetDevice()?;
        let device: ID3D11VideoDevice = dev.cast()?;
        let context: ID3D11VideoContext = context.cast()?;
        let rate = DXGI_RATIONAL {
            Numerator: 60,
            Denominator: 1,
        };
        let enumerator =
            device.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                OutputFrameRate: rate,
                InputWidth: src.Width as u32,
                InputHeight: src.Height as u32,
                OutputWidth: width,
                OutputHeight: height,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            })?;
        let processor = device.CreateVideoProcessor(&enumerator, 0)?;
        context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
        let mut image = None;
        dev.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                ArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: bind.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut image),
        )?;
        let image = image.ok_or(E_FAIL)?;
        let mut output = None;
        device.CreateVideoProcessorOutputView(
            &image,
            &enumerator,
            &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            },
            Some(&mut output),
        )?;
        Ok(Self {
            device,
            context,
            processor,
            enumerator,
            output: output.ok_or(E_FAIL)?,
            image,
            size: SizeInt32 {
                Width: width as i32,
                Height: height as i32,
            },
        })
    }
    pub unsafe fn scale(&self, src: &ID3D11Texture2D) -> Result<()> {
        use std::mem::ManuallyDrop;
        let mut view = None;
        self.device.CreateVideoProcessorInputView(
            src,
            &self.enumerator,
            &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                ..Default::default()
            },
            Some(&mut view),
        )?;
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: TRUE,
            pInputSurface: ManuallyDrop::new(view),
            ..Default::default()
        };
        let result = self.context.VideoProcessorBlt(
            &self.processor,
            &self.output,
            0,
            std::slice::from_ref(&stream),
        );
        ManuallyDrop::drop(&mut stream.pInputSurface);
        result
    }
}
