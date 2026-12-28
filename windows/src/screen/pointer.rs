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
    embedded: bool,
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
        Ok(Some(Self::with_texture(texture)))
    }

    fn with_texture(texture: Option<ID3D11Texture2D>) -> Self {
        Self {
            raw: vec![0; CAPACITY].into_boxed_slice(),
            sprite: Sprite::default(),
            x: 0,
            y: 0,
            visible: false,
            handle: 0,
            embedded: false,
            hot: [0; 2],
            texture,
        }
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
        bounds: RECT,
        size: SizeInt32,
    ) -> bool {
        let before = self.state();
        if info.LastMouseUpdateTime != 0 {
            self.visible = info.PointerPosition.Visible.as_bool();
            self.embedded = !self.visible;
            self.x = info.PointerPosition.Position.x;
            self.y = info.PointerPosition.Position.y;
        }
        if info.PointerShapeBufferSize > 0 {
            self.handle = 0;
            self.sprite.clear();
            if info.PointerShapeBufferSize as usize <= self.raw.len() {
                self.read(frames, context);
            }
        }
        if info.LastMouseUpdateTime == 0 || self.sprite.width == 0 {
            self.idle_display(bounds, size, context);
        }
        self.state() != before
    }

    pub fn idle_display(
        &mut self,
        bounds: RECT,
        size: SizeInt32,
        context: &ID3D11DeviceContext,
    ) -> bool {
        // An explicit hidden DXGI plane can mean the cursor is already in
        // the pixels. Never superimpose a second cursor in that case.
        if self.embedded {
            return false;
        }
        self.track(None, bounds, size, Some(context))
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
        let context = self
            .texture
            .as_ref()
            .and_then(|_| unsafe { device.GetImmediateContext().ok() });
        self.track(Some(window), RECT::default(), size, context.as_ref())
    }

    fn track(
        &mut self,
        window: Option<HWND>,
        mut bounds: RECT,
        size: SizeInt32,
        context: Option<&ID3D11DeviceContext>,
    ) -> bool {
        let mut cursor = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if GetCursorInfo(&mut cursor).is_err() {
                return false;
            }
            if cursor.flags != CURSOR_SHOWING || cursor.hCursor.is_invalid() {
                return self.hide();
            }
            if let Some(window) = window {
                // Both the DWM bounds and the cursor sample are in physical
                // desktop coordinates. Include the app's client and child
                // controls as well as the non-client area used for dragging.
                let hit = WindowFromPhysicalPoint(cursor.ptScreenPos);
                if hit != window && !IsChild(window, hit).as_bool() {
                    return self.hide();
                }
                let extended = DwmGetWindowAttribute(
                    window,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&mut bounds as *mut RECT).cast(),
                    size_of::<RECT>() as u32,
                )
                .is_ok()
                    && bounds.right > bounds.left
                    && bounds.bottom > bounds.top;
                if !extended && GetWindowRect(window, &mut bounds).is_err() {
                    return self.hide();
                }
            }
        }
        self.place(cursor, bounds, size, context)
    }

    fn hide(&mut self) -> bool {
        let was = self.shown();
        self.visible = false;
        was
    }

    fn place(
        &mut self,
        cursor: CURSORINFO,
        bounds: RECT,
        size: SizeInt32,
        context: Option<&ID3D11DeviceContext>,
    ) -> bool {
        let before = self.state();
        let pos = cursor.ptScreenPos;
        if !(bounds.left..bounds.right).contains(&pos.x)
            || !(bounds.top..bounds.bottom).contains(&pos.y)
        {
            return self.hide();
        }
        if self.handle != cursor.hCursor.0 as isize || self.sprite.width == 0 {
            self.sprite.clear();
            self.handle = cursor.hCursor.0 as isize;
            unsafe {
                self.load_icon(cursor.hCursor);
                // A custom cursor handle may belong to another process and
                // fail to rasterize. A genuinely hidden OS cursor exits above.
                if self.sprite.width == 0 {
                    if let Ok(arrow) = LoadCursorW(None, IDC_ARROW) {
                        self.load_icon(arrow);
                    }
                }
            }
            if self.sprite.width != 0 {
                if let Some(ctx) = context {
                    self.upload(ctx);
                } else {
                    self.sprite.premultiply();
                }
            }
        }
        if let Some([x, y]) = capture_studio::cursor::window_position(
            [pos.x, pos.y],
            self.hot,
            [bounds.left, bounds.top, bounds.right, bounds.bottom],
            [size.Width, size.Height],
        ) {
            self.x = x;
            self.y = y;
            self.visible = true;
        } else {
            self.visible = false;
        }
        before != self.state()
    }

    // Ask Windows to rasterize only the small icon on black and white. Their
    // difference recovers transparency even for legacy AND/XOR cursors.
    unsafe fn load_icon(&mut self, cursor: HCURSOR) {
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
                    }
                }
                SelectObject(dc, old);
            }
            let _ = DeleteObject(dib);
        }
        let _ = DeleteDC(dc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::POINT;

    #[test]
    fn stationary_preview_title_drag_and_release_keep_visible_pixels() {
        let mut p = Pointer::with_texture(None);
        let arrow = unsafe { LoadCursorW(None, IDC_ARROW).unwrap() };
        let sample = |x, y| CURSORINFO {
            flags: CURSOR_SHOWING,
            hCursor: arrow,
            ptScreenPos: POINT { x, y },
            ..Default::default()
        };
        let bounds = |left, top| RECT {
            left,
            top,
            right: left + 640,
            bottom: top + 360,
        };
        let size = SizeInt32 {
            Width: 640,
            Height: 360,
        };
        let stationary = bounds(-980, 100);
        assert!(p.place(sample(-780, 260), stationary, size, None));
        assert!(p.shown());
        assert!(p
            .sprite
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] != 0));
        let state = p.state();
        for _ in 0..120 {
            assert!(!p.place(sample(-780, 260), stationary, size, None));
            assert_eq!(p.state(), state);
        }
        // Move inside a static client area, then drag from its title bar.
        assert!(p.place(sample(-770, 260), stationary, size, None));
        assert!(p.place(sample(-780, 112), stationary, size, None));
        let anchored = p.state();
        for d in 1..=90 {
            p.place(
                sample(-780 + d, 112 + d),
                bounds(-980 + d, 100 + d),
                size,
                None,
            );
            assert_eq!(p.state(), anchored);
        }
        let stopped = bounds(-890, 190);
        assert!(p.place(sample(-690, 350), stopped, size, None));
        assert_eq!(p.state(), state);
        assert!(p.place(sample(20, 350), stopped, size, None));
        assert!(!p.shown());
        assert!(p.place(sample(-690, 350), stopped, size, None));
        assert_eq!(p.state(), state);
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires an isolated interactive desktop and a title-bar drag"]
fn interactive_cursor_with_stationary_and_dragged_window() {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    use windows::{
        core::w,
        Win32::Foundation::{LPARAM, LRESULT, WPARAM},
    };
    unsafe extern "system" fn fixture(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(h, msg, w, l)
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let gui = thread::spawn(move || unsafe {
        use windows::Win32::{Foundation::HINSTANCE, System::LibraryLoader::GetModuleHandleW};
        let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
        let class = w!("StudioCursorFixture");
        assert_ne!(
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                lpfnWndProc: Some(fixture),
                ..Default::default()
            }),
            0
        );
        let h = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!("Capture cursor fixture"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            80,
            80,
            640,
            360,
            None,
            None,
            instance,
            None,
        )
        .unwrap();
        let _child = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!("Test area"),
            WS_CHILD | WS_VISIBLE,
            20,
            20,
            500,
            220,
            h,
            None,
            None,
            None,
        )
        .unwrap();
        tx.send(h.0 as usize).unwrap();
        let mut msg = MSG::default();
        while IsWindow(h).as_bool() && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    let target = HWND(rx.recv_timeout(Duration::from_secs(3)).unwrap() as _);
    let mut p = Pointer::with_texture(None);
    let mut counts = [0; 3];
    let mut visible = [0; 3];
    let mut last = RECT::default();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) {
        let mut r = RECT::default();
        unsafe { GetWindowRect(target, &mut r).unwrap() };
        p.track(
            Some(target),
            RECT::default(),
            SizeInt32 {
                Width: 640,
                Height: 360,
            },
            None,
        );
        let stage = if r.left != last.left {
            1
        } else if r.left >= 175 {
            2
        } else {
            0
        };
        last = r;
        if start.elapsed() > Duration::from_millis(450) {
            counts[stage] += 1;
            if p.shown()
                && p.sprite
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|px| px[3] != 0)
            {
                visible[stage] += 1;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    unsafe { PostMessageW(target, WM_CLOSE, None, None).unwrap() };
    gui.join().unwrap();
    eprintln!(
        "Stationary / moving / stopped: {visible:?} visible of {counts:?}, final bounds {last:?}"
    );
    for (n, v) in counts.into_iter().zip(visible) {
        assert!(n >= 5 && v * 10 >= n * 9);
    }
}
