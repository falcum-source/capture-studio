//! One reusable GPU snapshot per distinct input while the studio is visible.
//! Never send a WGC frame or a camera pool slot to the UI. The capture thread
//! can return them immediately, even when the editor stops polling.
use super::*;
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
    pub size: SizeInt32,
    pub camera: bool,
    pub updated: bool,
    pub failed: bool,
    pub pointer: Option<PointerState>,
    pub sprite: Option<Sprite>,
}

impl Feed {
    pub(super) fn subscribe(&self, tracks: &[Track<Picture>]) {
        let mut frames = self.frames.lock().unwrap();
        frames.clear();
        frames.extend(tracks.iter().map(|t| Frame {
            target: t.target.clone(),
            texture: None,
            size: SizeInt32::default(),
            camera: false,
            updated: false,
            failed: false,
            pointer: None,
            sprite: None,
        }));
    }

    pub fn publish(&self, tracks: &[Track<Option<Screen>>]) {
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
        if refresh || screen.presented() || self.texture.is_none() {
            unsafe {
                let dev = src.GetDevice()?;
                if self.texture.is_none() || self.size != screen.size {
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    src.GetDesc(&mut desc);
                    let mut td = crate::gpu::bgra_input_desc(desc.Width, desc.Height);
                    td.Format = desc.Format;
                    let mut texture = None;
                    dev.CreateTexture2D(&td, None, Some(&mut texture))?;
                    self.texture = texture;
                    self.size = screen.size;
                    self.camera = screen.video_device();
                }
                // Card::open enables multithread protection on this same device.
                dev.GetImmediateContext()?
                    .CopyResource(self.texture.as_ref().ok_or(E_FAIL)?, src);
                self.updated = true;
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
