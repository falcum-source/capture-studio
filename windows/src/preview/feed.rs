//! One reusable GPU snapshot per distinct input while the studio is visible.
//! Never send a WGC frame or a camera pool slot to the UI. The capture thread
//! can return them immediately, even when the editor stops polling.
use super::*;
use crate::display_access::PendingDamage;
use capture_studio::cursor::Sprite;
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    Mutex, OnceLock,
};

#[derive(Default)]
pub struct Feed {
    pub device: OnceLock<ID3D11Device>,
    pub(super) frames: Mutex<Vec<Frame>>,
    refresh: AtomicBool,
    pub enabled: AtomicBool,
    pub tiles: Mutex<crate::watch::Banner>,
}

pub(super) struct Frame {
    target: Target,
    pub texture: Option<ID3D11Texture2D>,
    context: Option<ID3D11DeviceContext>,
    pub size: SizeInt32,
    pub camera: bool,
    pub damage: PendingDamage,
    pub failed: bool,
    pub pointer: Option<PointerState>,
    pub sprite: Option<Sprite>,
}

impl Feed {
    pub(super) fn subscribe(&self, targets: impl Iterator<Item = Target>) {
        let mut frames = self.frames.lock().unwrap();
        frames.clear();
        frames.extend(targets.map(|target| Frame {
            target,
            texture: None,
            context: None,
            size: SizeInt32::default(),
            camera: false,
            damage: PendingDamage::Clean,
            failed: false,
            pointer: None,
            sprite: None,
        }));
    }

    pub fn publish(&self, tracks: &[Track<Option<Screen>>]) {
        if !self.enabled.load(Relaxed) {
            return;
        }
        // Never block encoding on a slow paint. If the last change was missed,
        // refresh even a completely still window on the next poll.
        let Ok(mut frames) = self.frames.try_lock() else {
            self.refresh.store(true, Relaxed);
            return;
        };
        let refresh = self.refresh.swap(false, Relaxed);
        for frame in frames.iter_mut() {
            let Some(track) = tracks.iter().find(|t| t.target.same_source(&frame.target)) else {
                continue; // Scene switch still in flight.
            };
            frame.failed = match &track.value {
                Some(screen) => frame.copy(screen, refresh).is_err(),
                None => true,
            };
        }
    }
}

impl Frame {
    fn copy(&mut self, screen: &Screen, refresh: bool) -> Result<()> {
        let Some(src) = &screen.texture else {
            return Ok(());
        };
        if refresh || screen.presented() || self.texture.is_none() || self.failed {
            unsafe {
                let allocate = self.texture.is_none()
                    || self.size != screen.size
                    || self.camera != screen.video_device();
                if allocate {
                    let dev = src.GetDevice()?;
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    src.GetDesc(&mut desc);
                    let mut td = crate::gpu::bgra_input_desc(desc.Width, desc.Height);
                    td.Format = desc.Format;
                    let mut texture = None;
                    dev.CreateTexture2D(&td, None, Some(&mut texture))?;
                    self.context = Some(dev.GetImmediateContext()?);
                    self.texture = texture;
                    self.size = screen.size;
                    self.camera = screen.video_device();
                }
                // Card::open enables multithread protection on this same device.
                let dirty = screen
                    .dirty_rect()
                    .filter(|_| !allocate && !refresh && !self.failed);
                crate::screen::copy_retained(
                    self.context.as_ref().ok_or(E_FAIL)?,
                    self.texture.as_ref().ok_or(E_FAIL)?,
                    src,
                    dirty,
                );
                self.damage.add(
                    [self.size.Width, self.size.Height],
                    dirty.map(|r| [r.left, r.top, r.right, r.bottom]),
                );
            }
        }
        let Some(pointer) = screen.pointer() else {
            self.pointer = None;
            return Ok(());
        };
        let next = PointerState::from(pointer);
        if self.pointer.is_none_or(|old| !old.same_image(next)) {
            let sprite = self.sprite.get_or_insert_with(Sprite::default);
            let shape = &pointer.sprite;
            let len = shape.height as usize * capture_studio::cursor::STRIDE;
            sprite.pixels[..len].copy_from_slice(&shape.pixels[..len]);
            sprite.width = shape.width;
            sprite.height = shape.height;
            sprite.premultiply();
        }
        self.pointer = Some(next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    // Exercise the real GPU copy commands, including the offset of a partial
    // update. Readback is confined to this WARP test.
    unsafe fn check_region_copy(dev: &ID3D11Device, src: &ID3D11Texture2D) -> Result<()> {
        let context = dev.GetImmediateContext()?;
        let mut read = None;
        dev.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..crate::gpu::bgra_input_desc(64, 32)
            },
            None,
            Some(&mut read),
        )?;
        let read = read.ok_or(E_FAIL)?;
        let patch = RECT {
            left: 3,
            top: 5,
            right: 24,
            bottom: 10,
        };
        for (byte, rect) in [(7u8, None), (43, Some(patch))] {
            let data = [byte; 64 * 32 * 4];
            context.UpdateSubresource(src, 0, None, data.as_ptr().cast(), 64 * 4, 0);
            crate::screen::copy_retained(&context, &read, src, rect);
        }
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        for y in 0..32 {
            let row = std::slice::from_raw_parts(
                map.pData.cast::<u8>().add(y * map.RowPitch as usize),
                64 * 4,
            );
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                let inside = (3..24).contains(&x) && (5..10).contains(&y);
                assert_eq!(*pixel, [if inside { 43 } else { 7 }; 4]);
            }
        }
        context.Unmap(&read, 0);
        Ok(())
    }

    #[test]
    fn capture_keeps_its_gpu_input_when_preview_skips_frames_and_reopens() -> Result<()> {
        // Use the Windows software D3D device so CI needs no monitor or camera.
        let mut dev = None;
        let mut texture = None;
        let dev = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                None,
            )?;
            let dev = dev.ok_or(E_FAIL)?;
            dev.CreateTexture2D(
                &crate::gpu::bgra_input_desc(64, 32),
                None,
                Some(&mut texture),
            )?;
            dev
        };
        let src = texture.ok_or(E_FAIL)?;
        unsafe {
            check_region_copy(&dev, &src)?;
        }
        let feed = Feed::default();
        let tracks = [Track {
            target: Target::default(),
            value: Some(Screen::still_frame(dev, src.clone())),
            layers: vec![0, 1],
            previous: vec![],
        }];
        for _ in 0..2 {
            feed.subscribe(std::iter::once(Target::default()));
            feed.enabled.store(true, Relaxed);
            feed.publish(&tracks);
            let mut frames = feed.frames.lock().unwrap();
            let copy = frames[0].texture.clone().unwrap();
            assert_ne!(copy, src);
            assert_eq!(std::mem::take(&mut frames[0].damage), PendingDamage::Full);
            drop(frames);
            feed.publish(&tracks);
            let frames = feed.frames.lock().unwrap();
            assert_eq!(frames[0].damage, PendingDamage::Clean);
            feed.publish(&tracks); // Editor busy, producer must not wait.
            drop(frames);
            feed.publish(&tracks);
            let frames = feed.frames.lock().unwrap();
            assert_eq!(frames[0].damage, PendingDamage::Full);
            assert_eq!(frames[0].texture.as_ref(), Some(&copy));
            drop(frames);
            feed.enabled.store(false, Relaxed);
            feed.subscribe(std::iter::empty());
            feed.publish(&tracks);
            assert!(feed.frames.lock().unwrap().is_empty());
            assert_eq!(
                tracks[0].value.as_ref().unwrap().texture.as_ref(),
                Some(&src)
            );
        }
        Ok(())
    }
}
