//! Windows OBS Virtual Camera transport. The DirectShow filter reads the
//! latest complete NV12 frame via the win-dshow shared-memory-queue ABI.
//! See obsproject/obs-studio/plugins/win-dshow/shared-memory-queue.c.
use capture_studio::live::CameraLayout;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        System::{Memory::*, Registry::*},
    },
};

const STARTING: u32 = 1;
const READY: u32 = 2;
const STOPPING: u32 = 3;
const FRAME_HEADER: usize = 32;

#[repr(C)]
struct Header {
    writing: AtomicU32,
    readable: AtomicU32,
    state: AtomicU32,
    offsets: [u32; 3],
    kind: u32,
    width: u32,
    height: u32,
    padding: u32,
    interval: u64,
    reserved: [u32; 8],
}

pub(super) struct Queue {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    // Use only our own sizes and offsets for pointer arithmetic. Another
    // process may have a writable view of the named mapping.
    width: usize,
    rows: usize,
    offsets: [usize; 3],
    sequence: u32,
}

impl Queue {
    pub fn open(layout: CameraLayout) -> Result<Self, &'static str> {
        unsafe {
            let mut key = HKEY::default();
            let class = w!("CLSID\\{A3FCE0F5-3493-419F-958A-ABA1250EC20B}\\InprocServer32");
            if RegOpenKeyExW(HKEY_CLASSES_ROOT, class, 0, KEY_READ, &mut key) != ERROR_SUCCESS {
                return Err("Install OBS Studio with the OBS Virtual Camera driver first.");
            }
            let _ = RegCloseKey(key);
        }
        Self::create(layout, w!("OBSVirtualCamVideo"))
    }

    fn create(layout: CameraLayout, name: PCWSTR) -> Result<Self, &'static str> {
        let q = layout.quality();
        let width = q.width as usize;
        let rows = q.height as usize * 3 / 2;
        let start = size_of::<Header>().next_multiple_of(32);
        let slot = (FRAME_HEADER + width * rows).next_multiple_of(32);
        let offsets = std::array::from_fn(|i| start + i * slot);
        let bytes = start + 3 * slot;
        unsafe {
            // CreateFileMapping atomically reports an existing producer.
            // Never initialize or resize a queue owned by another process.
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                bytes as u32,
                name,
            )
            .map_err(|_| "Cannot open the OBS Virtual Camera. Check camera permissions.")?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                return Err("Camera busy. Stop OBS Virtual Camera in the other app and retry.");
            }
            let view = MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, bytes);
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return Err("Windows could not allocate virtual camera frames.");
            }
            view.Value.cast::<Header>().write(Header {
                writing: AtomicU32::new(0),
                readable: AtomicU32::new(0),
                state: AtomicU32::new(STARTING),
                offsets: offsets.map(|offset| offset as u32),
                kind: 0,
                width: q.width,
                height: q.height,
                padding: 0,
                interval: 10_000_000 / u64::from(q.fps),
                reserved: [0; 8],
            });
            Ok(Self {
                handle,
                view,
                width,
                rows,
                offsets,
                sequence: 0,
            })
        }
    }

    // Safety: src must point to rows readable for width bytes at each pitch.
    // The D3D texture has one row pitch for both Y and UV, while the
    // DirectShow filter expects tightly packed planes even in portrait.
    pub unsafe fn publish(&mut self, src: *const u8, pitch: usize, ns: u64) {
        let header = &*self.view.Value.cast::<Header>();
        self.sequence = self.sequence.wrapping_add(1);
        header.writing.store(self.sequence, Ordering::SeqCst);
        let offset = self.offsets[self.sequence as usize % 3];
        let frame = self.view.Value.cast::<u8>().add(offset);
        frame.cast::<u64>().write(ns);
        let dest = frame.add(FRAME_HEADER);
        if pitch == self.width {
            dest.copy_from_nonoverlapping(src, self.width * self.rows);
        } else {
            for i in 0..self.rows {
                dest.add(i * self.width)
                    .copy_from_nonoverlapping(src.add(i * pitch), self.width);
            }
        }
        header.readable.store(self.sequence, Ordering::Release);
        header.state.store(READY, Ordering::Release);
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        unsafe {
            let header = &*self.view.Value.cast::<Header>();
            header.state.store(STOPPING, Ordering::Release);
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;

    #[test]
    #[ignore = "requires an idle OBS Virtual Camera and FFmpeg with DirectShow"]
    fn another_process_receives_both_layouts() {
        use std::{process::Command, thread, time::Duration};

        for layout in [CameraLayout::Horizontal, CameraLayout::Vertical] {
            let mut queue = Queue::open(layout).unwrap();
            let q = layout.quality();
            let size = format!("{}x{}", q.width, q.height);
            let area = (q.width * q.height) as usize;
            let mut pixels = vec![128; area * 3 / 2];
            pixels[..area / 2].fill(32);
            pixels[area / 2..area].fill(192);
            unsafe { queue.publish(pixels.as_ptr(), q.width as usize, 0) };
            let reader = thread::spawn(move || {
                let exe = std::env::var_os("FFMPEG").unwrap_or_else(|| "ffmpeg".into());
                Command::new(exe)
                    .args(["-nostdin", "-loglevel", "error", "-f", "dshow"])
                    .args(["-video_size", &size, "-pixel_format", "nv12"])
                    .args(["-i", "video=OBS Virtual Camera", "-frames:v", "1"])
                    .args(["-pix_fmt", "nv12", "-f", "rawvideo", "pipe:1"])
                    .output()
                    .unwrap()
            });
            for frame in 1..=450 {
                if reader.is_finished() {
                    break;
                }
                thread::sleep(Duration::from_millis(33));
                unsafe { queue.publish(pixels.as_ptr(), q.width as usize, frame * 33_333_333) };
            }
            assert!(reader.is_finished(), "DirectShow did not deliver a frame");
            let output = reader.join().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(output.stdout.len(), pixels.len());
            assert!(output.stdout == pixels, "unexpected {layout:?} pixels");
            println!("Verified {layout:?} through OBS Virtual Camera and FFmpeg");
        }
    }

    #[test]
    fn filter_reads_both_sizes_with_padding_and_one_producer() {
        let name = HSTRING::from(format!("CaptureStudioCameraTest-{}", std::process::id()));
        for layout in [CameraLayout::Horizontal, CameraLayout::Vertical] {
            let name = PCWSTR(name.as_ptr());
            let mut queue = Queue::create(layout, name).unwrap();
            assert!(Queue::create(layout, name).is_err());
            let q = layout.quality();
            let width = q.width as usize;
            let height = q.height as usize;
            let pitch = width.next_multiple_of(256);
            let mut pixels = vec![255; pitch * height * 3 / 2];
            for (i, row) in pixels.chunks_exact_mut(pitch).enumerate() {
                row[..width].fill((i % 251) as u8);
            }
            unsafe {
                // A second view survives the producer, just like a video call.
                let view = MapViewOfFile(queue.handle, FILE_MAP_READ, 0, 0, 0);
                assert!(!view.Value.is_null());
                let words = view.Value.cast::<u32>();
                let word = |i| words.add(i).read_volatile();
                assert_eq!(word(2), STARTING);
                assert_eq!((word(7), word(8)), (q.width, q.height));
                assert_eq!(word(10), 333_333);
                for i in 1..=4u32 {
                    queue.publish(pixels.as_ptr(), pitch, u64::from(i));
                    assert_eq!((word(0), word(1), word(2)), (i, i, READY));
                    let offset = word(3 + i as usize % 3) as usize;
                    assert_eq!(
                        offset,
                        96 + (i as usize % 3) * (32 + width * height * 3 / 2)
                    );
                    let frame = view.Value.cast::<u8>().add(offset);
                    assert_eq!(frame.cast::<u64>().read(), u64::from(i));
                    for row in [0, 1, height - 1, height, height * 3 / 2 - 1] {
                        let last = frame.add(32 + (row + 1) * width - 1);
                        assert_eq!(last.read(), (row % 251) as u8);
                    }
                }
                drop(queue);
                assert_eq!(word(2), STOPPING);
                UnmapViewOfFile(view).unwrap();
            }
        }
    }
}
