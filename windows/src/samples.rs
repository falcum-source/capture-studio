//! Fixed Media Foundation buffer pools. Tracked samples become available
//! only after the transform releases them, even on an asynchronous encoder.
use crossbeam_channel::{bounded, Receiver, Sender};
use std::mem::ManuallyDrop;
use windows::{
    core::{implement, Interface, Result},
    Win32::{Foundation::*, Media::MediaFoundation::*},
};

struct Returned(usize, IMFSample);
// Both endpoints run in the same COM multithreaded apartment. These
// MFCreateTrackedSample objects move exclusively via the allocator callback.
unsafe impl Send for Returned {}

#[implement(IMFAsyncCallback)]
struct Recycle {
    slot: usize,
    tx: Sender<Returned>,
}
impl IMFAsyncCallback_Impl for Recycle_Impl {
    fn GetParameters(&self, _: *mut u32, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(&self, done: Option<&IMFAsyncResult>) -> Result<()> {
        let sample = unsafe { done.ok_or(E_POINTER)?.GetObject()?.cast()? };
        let _ = self.tx.try_send(Returned(self.slot, sample));
        Ok(())
    }
}
pub struct Inputs {
    samples: Vec<Option<IMFSample>>,
    callbacks: Vec<IMFAsyncCallback>,
    ready: Receiver<Returned>,
}
impl Inputs {
    pub fn new(buffers: impl IntoIterator<Item = IMFMediaBuffer>) -> Result<Self> {
        let mut samples = Vec::new();
        for b in buffers {
            unsafe {
                let s: IMFSample = MFCreateTrackedSample()?.cast()?;
                s.AddBuffer(&b)?;
                samples.push(Some(s));
            }
        }
        let (tx, ready) = bounded(samples.len());
        let callbacks = (0..samples.len())
            .map(|slot| {
                Recycle {
                    slot,
                    tx: tx.clone(),
                }
                .into()
            })
            .collect();
        Ok(Self {
            samples,
            callbacks,
            ready,
        })
    }
    pub fn take(&mut self) -> Result<Option<(usize, IMFSample)>> {
        while let Ok(Returned(slot, sample)) = self.ready.try_recv() {
            self.samples[slot] = Some(sample);
        }
        let Some((index, item)) = self
            .samples
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.is_some())
        else {
            return Ok(None);
        };
        let s = item.take().unwrap();
        unsafe {
            s.cast::<IMFTrackedSample>()?
                .SetAllocator(&self.callbacks[index], None)?;
        }
        Ok(Some((index, s)))
    }
}

pub struct Output {
    stream: u32,
    owned: Option<IMFSample>,
}
impl Output {
    pub fn new(mft: &IMFTransform, stream: u32, min_size: u32) -> Result<Self> {
        unsafe {
            let info = mft.GetOutputStreamInfo(stream)?;
            let mut owned = None;
            if info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0)
                    as u32
                == 0
            {
                let s = MFCreateSample()?;
                let size = info.cbSize.max(min_size);
                if size > 16 * 1024 * 1024 {
                    return Err(E_OUTOFMEMORY.into());
                }
                s.AddBuffer(&MFCreateAlignedMemoryBuffer(
                    size,
                    info.cbAlignment.saturating_sub(1),
                )?)?;
                owned = Some(s);
            }
            Ok(Self { stream, owned })
        }
    }
    // Consume every reference the MFT gives us, including change events and
    // incomplete buffers. The caller processes a sample before the next read.
    pub fn read(&self, mft: &IMFTransform) -> Result<Option<IMFSample>> {
        unsafe {
            if let Some(s) = &self.owned {
                s.GetBufferByIndex(0)?.SetCurrentLength(0)?;
            }
            let mut buffer = MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: self.stream,
                pSample: ManuallyDrop::new(self.owned.clone()),
                ..Default::default()
            };
            let result = mft.ProcessOutput(0, std::slice::from_mut(&mut buffer), &mut 0);
            let sample = ManuallyDrop::take(&mut buffer.pSample);
            drop(ManuallyDrop::take(&mut buffer.pEvents));
            match result {
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
                Err(e) => Err(e),
                Ok(()) => Ok(sample),
            }
        }
    }
}

pub fn with_bytes<T>(
    sample: &IMFSample,
    scratch: &mut Option<IMFMediaBuffer>,
    limit: u32,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T> {
    unsafe {
        let buffer = if sample.GetBufferCount()? == 1 {
            sample.GetBufferByIndex(0)?
        } else {
            // Only fragmented samples need a contiguous scratch buffer.
            // Grow geometrically and keep the original hard size limit.
            let size = sample.GetTotalLength()?;
            if size > limit {
                return Err(MF_E_BUFFERTOOSMALL.into());
            }
            if scratch
                .as_ref()
                .map(|b| b.GetMaxLength())
                .transpose()?
                .unwrap_or(0)
                < size.max(1)
            {
                *scratch = Some(MFCreateMemoryBuffer(
                    size.max(1).next_power_of_two().min(limit),
                )?);
            }
            let buffer = scratch.as_ref().unwrap();
            buffer.SetCurrentLength(0)?;
            sample.CopyToBuffer(buffer)?;
            buffer.clone()
        };
        let mut data = std::ptr::null_mut();
        let mut size = 0;
        buffer.Lock(&mut data, None, Some(&mut size))?;
        let result = read(if size == 0 || data.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(data, size as usize)
        });
        buffer.Unlock()?;
        Ok(result)
    }
}
