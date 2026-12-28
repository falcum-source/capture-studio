//! Camera and capture card inputs share Windows' video capture device class.
//! Keep the reader and its samples in the MTA. Only D3D textures leave it.
use super::{Input, Target};
use crate::hardware::Media;
use crossbeam_channel::{bounded, select, Receiver, Sender, TryRecvError};
use std::{
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{implement, Interface, Result, GUID, HRESULT, HSTRING},
    Graphics::SizeInt32,
    Win32::{
        Foundation::*,
        Graphics::{Direct3D11::*, Dxgi::Common::*},
        Media::MediaFoundation::*,
        System::Com::CoTaskMemFree,
    },
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

unsafe fn device_attributes() -> Result<IMFAttributes> {
    let mut attrs = None;
    MFCreateAttributes(&mut attrs, 2)?;
    let attrs = attrs.ok_or(E_FAIL)?;
    attrs.SetGUID(
        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    )?;
    Ok(attrs)
}

unsafe fn string(device: &IMFActivate, key: &GUID) -> Option<String> {
    let len = device.GetStringLength(key).ok()? as usize;
    if !(1..=32768).contains(&len) {
        return None;
    }
    let mut buf = vec![0; len + 1];
    device.GetString(key, &mut buf, None).ok()?;
    String::from_utf16(&buf[..len]).ok()
}

pub(super) fn choices(webcam: bool) -> Result<Vec<Target>> {
    unsafe {
        // The picker is already in a COM apartment. Enumeration never activates a camera.
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let result = enumerate(webcam);
        let _ = MFShutdown();
        result
    }
}

unsafe fn enumerate(webcam: bool) -> Result<Vec<Target>> {
    let mut list = std::ptr::null_mut();
    let mut count = 0;
    MFEnumDeviceSources(&device_attributes()?, &mut list, &mut count)?;
    let mut out = Vec::new();
    if !list.is_null() {
        for index in 0..count {
            let Some(device) = list.add(index as usize).read() else {
                continue;
            };
            let Some(id) = string(
                &device,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            ) else {
                continue;
            };
            let name = string(&device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                .unwrap_or_else(|| format!("Video device {}", index + 1));
            out.push(Target {
                name,
                pid: 0,
                input: Input::Video { id, webcam },
            });
        }
        CoTaskMemFree(Some(list.cast()));
    }
    Ok(out)
}

pub(super) fn available(id: &str) -> bool {
    choices(false).is_ok_and(|list| {
        list.iter()
            .any(|t| matches!(&t.input, Input::Video { id: key, .. } if key == id))
    })
}

// One outstanding read. MF invokes the callback on its own MTA work queue.
// Transfer exclusive ownership of the sample reference to our MTA worker.
struct Sample(Option<IMFSample>, bool);
unsafe impl Send for Sample {}

#[implement(IMFSourceReaderCallback)]
struct Callback(Sender<Result<Sample>>);
impl IMFSourceReaderCallback_Impl for Callback_Impl {
    fn OnReadSample(
        &self,
        status: HRESULT,
        _: u32,
        flags: u32,
        _: i64,
        sample: Option<&IMFSample>,
    ) -> Result<()> {
        let fatal = MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0;
        // A reader may announce the negotiated type with the very first frame.
        let changed = flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0;
        let result = status.ok().and_then(|_| {
            if flags & fatal as u32 != 0 {
                Err(E_FAIL.into())
            } else {
                Ok(Sample(sample.cloned(), changed))
            }
        });
        let _ = self.0.try_send(result);
        Ok(())
    }
    fn OnFlush(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnEvent(&self, _: u32, _: Option<&IMFMediaEvent>) -> Result<()> {
        Ok(())
    }
}

struct Device(IMFMediaSource);
impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Shutdown();
        }
    }
}

unsafe fn dimensions(ty: &IMFMediaType) -> Result<(u32, u32)> {
    let size = ty.GetUINT64(&MF_MT_FRAME_SIZE)?;
    let (w, h) = ((size >> 32) as u32, size as u32);
    if w == 0 || h == 0 || w > 4096 || h > 2160 || (w | h) & 1 != 0 {
        return Err(MF_E_INVALIDMEDIATYPE.into());
    }
    Ok((w, h))
}

// Use the closest native mode, letting Media Foundation decode MJPEG or convert
// YUY2 to NV12. Retry other modes when a device advertises an unusable one.
unsafe fn configure(
    reader: &IMFSourceReader,
    fps: u32,
    compatibility: bool,
) -> Result<IMFMediaType> {
    let mut modes = Vec::new();
    for index in 0..512 {
        let Ok(ty) = reader.GetNativeMediaType(VIDEO, index) else {
            break;
        };
        let Ok((w, h)) = dimensions(&ty) else {
            continue;
        };
        let rate = ty.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or_default();
        let hz = ((rate >> 32) as u32)
            .checked_div(rate as u32)
            .unwrap_or_default();
        let subtype = ty.GetGUID(&MF_MT_SUBTYPE).ok();
        let native = subtype == Some(MFVideoFormat_NV12);
        let packed = subtype == Some(MFVideoFormat_YUY2);
        modes.push((
            (
                hz < fps.min(30).saturating_sub(1),
                compatibility && !(native || packed),
                h.abs_diff(if compatibility { 720 } else { 1080 }),
                hz.abs_diff(fps),
                !native,
                !packed,
                w.abs_diff(1920),
            ),
            ty,
        ));
    }
    modes.sort_by_key(|m| m.0);
    let output = MFCreateMediaType()?;
    output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
    for (_, ty) in modes {
        if reader.SetCurrentMediaType(VIDEO, None, &ty).is_err() {
            continue;
        }
        let subtype = ty.GetGUID(&MF_MT_SUBTYPE)?;
        // Native NV12 needs no transform. Some USB cameras and capture cards
        // offer YUY2 but reject the reader's colour converter.
        if subtype == MFVideoFormat_NV12 || (compatibility && subtype == MFVideoFormat_YUY2) {
            return reader.GetCurrentMediaType(VIDEO);
        }
        // In normal mode try conversion first, falling back to native YUY2.
        if reader.SetCurrentMediaType(VIDEO, None, &output).is_ok() || subtype == MFVideoFormat_YUY2
        {
            return reader.GetCurrentMediaType(VIDEO);
        }
    }
    Err(MF_E_INVALIDMEDIATYPE.into())
}

unsafe fn texture(
    dev: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    dev.CreateTexture2D(
        &D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            // Video processor inputs need no shader views. Some YUY2 drivers reject them.
            BindFlags: 0,
            ..Default::default()
        },
        None,
        Some(&mut texture),
    )?;
    Ok(texture.ok_or(E_FAIL)?)
}

unsafe fn copy_frame(
    context: &ID3D11DeviceContext,
    sample: &IMFSample,
    dst: &ID3D11Texture2D,
    width: u32,
    height: u32,
    stride: u32,
    format: DXGI_FORMAT,
) -> Result<()> {
    let buffer = sample.GetBufferByIndex(0)?;
    if let Ok(dxgi) = buffer.cast::<IMFDXGIBuffer>() {
        let mut raw = std::ptr::null_mut();
        dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
        let src = ID3D11Texture2D::from_raw(raw);
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        src.GetDesc(&mut desc);
        if desc.Format != format || desc.Width < width || desc.Height < height {
            return Err(MF_E_INVALIDMEDIATYPE.into());
        }
        let area = D3D11_BOX {
            right: width,
            bottom: height,
            back: 1,
            ..Default::default()
        };
        context.CopySubresourceRegion(
            dst,
            0,
            0,
            0,
            0,
            &src,
            dxgi.GetSubresourceIndex()?,
            Some(&area),
        );
        return Ok(());
    }
    // USB drivers can deliver system memory. Upload it once, without a GPU
    // readback or a per-frame staging allocation.
    let mut data = std::ptr::null_mut();
    let mut len = 0;
    buffer.Lock(&mut data, None, Some(&mut len))?;
    let (row_bytes, rows) = if format == DXGI_FORMAT_YUY2 {
        (width * 2, height)
    } else {
        (width, height + height / 2)
    };
    let pitch = if len == row_bytes * rows {
        row_bytes
    } else {
        stride
    };
    let valid =
        !data.is_null() && pitch >= row_bytes && pitch.checked_mul(rows).is_some_and(|n| n <= len);
    if valid {
        context.UpdateSubresource(dst, 0, None, data.cast(), pitch, 0);
    }
    buffer.Unlock()?;
    if !valid {
        return Err(MF_E_BUFFERTOOSMALL.into());
    }
    Ok(())
}

struct Reader<'a> {
    dev: &'a ID3D11Device,
    id: &'a str,
    fps: u32,
    frames: &'a Sender<Result<ID3D11Texture2D>>,
    stop: &'a Receiver<()>,
    delivered: bool,
}

impl Reader<'_> {
    unsafe fn run(&mut self, compatibility: bool) -> Result<()> {
        let dev = self.dev;
        let context = dev.GetImmediateContext()?;
        let _ = context
            .cast::<ID3D11Multithread>()
            .or_else(|_| dev.cast::<ID3D11Multithread>())?
            .SetMultithreadProtected(true);
        let attrs = device_attributes()?;
        attrs.SetString(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            &HSTRING::from(self.id),
        )?;
        let device = Device(MFCreateDeviceSource(&attrs)?);
        let (tx, samples) = bounded(1);
        let callback: IMFSourceReaderCallback = Callback(tx).into();
        let mut options = None;
        MFCreateAttributes(&mut options, 5)?;
        let options = options.ok_or(E_FAIL)?;
        options.SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, &callback)?;
        options.SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)?;
        if !compatibility {
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            options.SetUINT32(&MF_LOW_LATENCY, 1)?;
            let mut token = 0;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or(E_FAIL)?;
            manager.ResetDevice(dev, token)?;
            options.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
        }
        let reader = MFCreateSourceReaderFromMediaSource(&device.0, &options)?;
        let ty = configure(&reader, self.fps, compatibility)?;
        let (w, h) = dimensions(&ty)?;
        let subtype = ty.GetGUID(&MF_MT_SUBTYPE)?;
        let (format, pitch) = if subtype == MFVideoFormat_NV12 {
            (DXGI_FORMAT_NV12, w)
        } else if subtype == MFVideoFormat_YUY2 {
            (DXGI_FORMAT_YUY2, w * 2)
        } else {
            return Err(MF_E_INVALIDMEDIATYPE.into());
        };
        let mut stride = ty.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(pitch);
        let pool = [texture(dev, w, h, format)?, texture(dev, w, h, format)?];
        let mut next = 0;
        let mut last = Instant::now();
        loop {
            reader.ReadSample(VIDEO, 0, None, None, None, None)?;
            let limit = Duration::from_secs(if self.delivered { 5 } else { 3 });
            let sample = select! {
                recv(self.stop) -> _ => break,
                recv(samples) -> item => item.map_err(|_| E_FAIL)??,
                default(limit.saturating_sub(last.elapsed())) => return Err(HRESULT::from_win32(ERROR_TIMEOUT.0).into()),
            };
            if sample.1 {
                let current = reader.GetCurrentMediaType(VIDEO)?;
                if dimensions(&current)? != (w, h) || current.GetGUID(&MF_MT_SUBTYPE)? != subtype {
                    return Err(MF_E_INVALIDMEDIATYPE.into());
                }
                stride = current.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(pitch);
            }
            if sample.0.is_none() && last.elapsed() >= limit {
                return Err(HRESULT::from_win32(ERROR_TIMEOUT.0).into());
            }
            // At most one frame waiting and one held by the consumer. Only reuse
            // the old texture after the consumer has taken its replacement.
            if let Some(sample) = sample.0.filter(|_| self.frames.is_empty()) {
                copy_frame(&context, &sample, &pool[next], w, h, stride, format)?;
                last = Instant::now();
                self.delivered = true;
                if self.frames.try_send(Ok(pool[next].clone())).is_err() {
                    break;
                }
                next ^= 1;
            }
        }
        let _ = reader.Flush(VIDEO);
        Ok(())
    }

    unsafe fn start(&mut self) -> Result<()> {
        let _media = Media::start()?;
        match self.run(false) {
            Err(e) if !self.delivered && e.code() != E_ACCESSDENIED && self.stop.is_empty() => {
                self.run(true)
            }
            result => result,
        }
    }
}

pub(super) struct Camera {
    frames: Receiver<Result<ID3D11Texture2D>>,
    stop: Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
    last: Instant,
    pub size: SizeInt32,
    pub texture: Option<ID3D11Texture2D>,
    pub presented: bool,
}
impl Camera {
    pub fn open(dev: &ID3D11Device, id: &str, fps: u32) -> Result<Self> {
        let (tx, frames) = bounded(1);
        let (stop, rx) = bounded(1);
        let (dev, id) = (dev.clone(), id.to_owned());
        let worker = thread::Builder::new()
            .name("video-device".into())
            .spawn(move || unsafe {
                let mut reader = Reader {
                    dev: &dev,
                    id: &id,
                    fps,
                    frames: &tx,
                    stop: &rx,
                    delivered: false,
                };
                if let Err(e) = reader.start() {
                    let _ = tx.try_send(Err(e));
                }
            })
            .map_err(|_| E_FAIL)?;
        Ok(Self {
            frames,
            stop,
            worker: Some(worker),
            last: Instant::now(),
            size: SizeInt32::default(),
            texture: None,
            presented: false,
        })
    }

    pub fn acquire(&mut self) -> Result<bool> {
        self.presented = false;
        match self.frames.try_recv() {
            Ok(result) => {
                let texture = result?;
                if self.texture.is_none() {
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    unsafe { texture.GetDesc(&mut desc) };
                    self.size = SizeInt32 {
                        Width: desc.Width as i32,
                        Height: desc.Height as i32,
                    };
                }
                self.texture = Some(texture);
                self.last = Instant::now();
                self.presented = true;
                Ok(true)
            }
            Err(TryRecvError::Empty) if self.last.elapsed() < Duration::from_secs(9) => Ok(false),
            Err(TryRecvError::Empty) => Err(HRESULT::from_win32(ERROR_TIMEOUT.0).into()),
            _ => Err(E_FAIL.into()),
        }
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        let _ = self.stop.try_send(());
        // Release exclusive devices before handing preview over to recording.
        if let Some(worker) = self.worker.take() {
            // Some drivers hang inside activation or shutdown. Do not hang
            // the editor behind them. The worker owns all its COM references.
            let start = Instant::now();
            while !worker.is_finished() && start.elapsed() < Duration::from_millis(250) {
                thread::sleep(Duration::from_millis(2));
            }
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_type_notification_is_not_a_device_failure() {
        let (sender, samples) = bounded(1);
        let cb: IMFSourceReaderCallback = Callback(sender).into();
        unsafe {
            cb.OnReadSample(
                S_OK,
                0,
                MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32,
                0,
                None,
            )
            .unwrap();
            assert!(samples.recv().unwrap().unwrap().1);
            cb.OnReadSample(E_ACCESSDENIED, 0, MF_SOURCE_READERF_ERROR.0 as u32, 0, None)
                .unwrap();
            assert_eq!(
                samples.recv().unwrap().err().unwrap().code(),
                E_ACCESSDENIED
            );
        }
    }
}
