//! Some display drivers send the mouse on its own plane. Only the small
//! shape and position ever cross the CPU. Upload each new shape once.
use capture_studio::cursor::{Format, Sprite, CAPACITY, EDGE, STRIDE};
use windows::{
    core::Result,
    Win32::{
        Foundation::E_FAIL,
        Graphics::{
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
};

#[derive(Clone, Copy, PartialEq)]
pub enum CursorMode {
    Hidden,
    Preview,
    Record,
}

pub struct Pointer {
    raw: Box<[u8]>,
    pub sprite: Sprite,
    pub x: i32,
    pub y: i32,
    visible: bool,
    handle: isize,
    hot: [i32; 2],
    pub texture: Option<ID3D11Texture2D>,
}

impl Pointer {
    pub fn new(device: &ID3D11Device, mode: CursorMode) -> Result<Option<Self>> {
        if mode == CursorMode::Hidden {
            return Ok(None);
        }
        let mut texture = None;
        if mode == CursorMode::Record {
            let td = D3D11_TEXTURE2D_DESC {
                Width: EDGE as u32,
                Height: EDGE as u32,
                ArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            unsafe {
                device.CreateTexture2D(&td, None, Some(&mut texture))?;
            }
            if texture.is_none() {
                return Err(E_FAIL.into());
            }
        }
        Ok(Some(Self {
            raw: vec![0; CAPACITY].into_boxed_slice(),
            sprite: Sprite::default(),
            x: 0,
            y: 0,
            visible: false,
            handle: 0,
            hot: [0; 2],
            texture,
        }))
    }

    pub fn shown(&self) -> bool {
        self.visible && self.sprite.width > 0
    }

    fn state(&self) -> Option<(i32, i32, u64)> {
        self.shown()
            .then_some((self.x, self.y, self.sprite.revision))
    }

    pub fn update(
        &mut self,
        frames: &IDXGIOutputDuplication,
        info: &DXGI_OUTDUPL_FRAME_INFO,
        context: &ID3D11DeviceContext,
    ) -> bool {
        let before = self.state();
        if info.LastMouseUpdateTime != 0 {
            self.visible = info.PointerPosition.Visible.as_bool();
            self.x = info.PointerPosition.Position.x;
            self.y = info.PointerPosition.Position.y;
        }
        if info.PointerShapeBufferSize > 0 {
            self.sprite.clear();
            if info.PointerShapeBufferSize as usize <= self.raw.len() {
                self.read(frames, context);
            }
        }
        // Some DXGI drivers report position before sending any shape.
        // Leave embedded cursors alone when the separate plane is hidden.
        if self.visible && self.sprite.width == 0 {
            let mut cursor = CURSORINFO {
                cbSize: size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            unsafe {
                if GetCursorInfo(&mut cursor).is_ok() && cursor.flags == CURSOR_SHOWING {
                    self.load_icon(cursor.hCursor, context);
                }
            }
        }
        self.state() != before
    }

    fn read(&mut self, frames: &IDXGIOutputDuplication, context: &ID3D11DeviceContext) {
        let mut shape = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
        let mut bytes = 0;
        unsafe {
            if frames
                .GetFramePointerShape(
                    self.raw.len() as u32,
                    self.raw.as_mut_ptr().cast(),
                    &mut bytes,
                    &mut shape,
                )
                .is_err()
            {
                return;
            }
        }
        let Some(data) = self.raw.get(..bytes as usize) else {
            return;
        };
        let format = match DXGI_OUTDUPL_POINTER_SHAPE_TYPE(shape.Type as i32) {
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR => Format::Color,
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME => Format::Mono,
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR => Format::Masked,
            _ => return,
        };
        if !self.sprite.decode(
            format,
            shape.Width as usize,
            shape.Height as usize,
            shape.Pitch as usize,
            data,
        ) {
            return;
        }
        self.upload(context);
    }
    fn upload(&mut self, context: &ID3D11DeviceContext) {
        if let Some(texture) = &self.texture {
            let bounds = D3D11_BOX {
                right: self.sprite.width as u32,
                bottom: self.sprite.height as u32,
                back: 1,
                ..Default::default()
            };
            unsafe {
                context.UpdateSubresource(
                    texture,
                    0,
                    Some(&bounds),
                    self.sprite.pixels.as_ptr().cast(),
                    STRIDE as u32,
                    0,
                );
            }
        } else {
            self.sprite.premultiply();
        }
    }
}

use std::mem::size_of;
use windows::{
    Graphics::SizeInt32,
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{
            Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS},
            Gdi::*,
        },
        UI::WindowsAndMessaging::*,
    },
};

impl Pointer {
    pub fn track_window(&mut self, window: HWND, size: SizeInt32, device: &ID3D11Device) -> bool {
        let before = self.state();
        self.visible = false;
        unsafe {
            let mut cursor = CURSORINFO {
                cbSize: size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            if GetCursorInfo(&mut cursor).is_ok()
                && cursor.flags == CURSOR_SHOWING
                && GetAncestor(WindowFromPoint(cursor.ptScreenPos), GA_ROOT) == window
            {
                let mut bounds = RECT::default();
                if DwmGetWindowAttribute(
                    window,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&mut bounds as *mut RECT).cast(),
                    size_of::<RECT>() as u32,
                )
                .is_err()
                    && GetWindowRect(window, &mut bounds).is_err()
                {
                    return before.is_some();
                }
                if self.handle != cursor.hCursor.0 as isize || self.sprite.width == 0 {
                    self.sprite.clear();
                    self.handle = cursor.hCursor.0 as isize;
                    if let Ok(context) = device.GetImmediateContext() {
                        self.load_icon(cursor.hCursor, &context);
                    }
                }
                if let Some([x, y]) = capture_studio::cursor::window_position(
                    [cursor.ptScreenPos.x, cursor.ptScreenPos.y],
                    self.hot,
                    [bounds.left, bounds.top, bounds.right, bounds.bottom],
                    [size.Width, size.Height],
                ) {
                    self.x = x;
                    self.y = y;
                    self.visible = true;
                }
            }
        }
        before != self.state()
    }

    // Ask Windows to rasterize only the small icon on black and white. Their
    // difference recovers transparency even for legacy AND/XOR cursors.
    unsafe fn load_icon(&mut self, cursor: HCURSOR, context: &ID3D11DeviceContext) {
        let icon = HICON(cursor.0);
        let mut info = ICONINFO::default();
        if GetIconInfo(icon, &mut info).is_err() {
            return;
        }
        let mut mask = BITMAP::default();
        let mono = info.hbmColor.is_invalid();
        let bitmap = if mono { info.hbmMask } else { info.hbmColor };
        GetObjectW(
            bitmap,
            size_of::<BITMAP>() as i32,
            Some((&mut mask as *mut BITMAP).cast()),
        );
        for b in [info.hbmColor, info.hbmMask] {
            if !b.is_invalid() {
                let _ = DeleteObject(b);
            }
        }
        let (w, h) = (
            mask.bmWidth,
            if mono {
                mask.bmHeight / 2
            } else {
                mask.bmHeight
            },
        );
        if !(1..=EDGE as i32).contains(&w) || !(1..=EDGE as i32).contains(&h) {
            return;
        }
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -2 * h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        if let Ok(dib) = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(dc, dib);
            let len = (w * h * 4) as usize;
            if !bits.is_null() && !old.is_invalid() {
                let ptr = bits.cast::<u8>();
                ptr.write_bytes(0, len);
                ptr.add(len).write_bytes(255, len);
                if DrawIconEx(dc, 0, 0, icon, w, h, 0, None, DI_NORMAL).is_ok()
                    && DrawIconEx(dc, 0, h, icon, w, h, 0, None, DI_NORMAL).is_ok()
                    && GdiFlush().as_bool()
                {
                    let bgra = std::slice::from_raw_parts(ptr, len * 2);
                    capture_studio::cursor::icon_alpha(&mut self.raw[..len], bgra);
                    if self.sprite.decode(
                        Format::Color,
                        w as usize,
                        h as usize,
                        w as usize * 4,
                        &self.raw[..len],
                    ) {
                        self.hot = [info.xHotspot as i32, info.yHotspot as i32];
                        self.upload(context);
                    }
                }
                SelectObject(dc, old);
            }
            let _ = DeleteObject(dib);
        }
        let _ = DeleteDC(dc);
    }
}
