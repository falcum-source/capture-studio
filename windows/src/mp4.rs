//! Recoverable fragments while recording, an indexed MP4 once stopped.
//! Both use the same sample descriptions. No second encode or movie copy.
mod index;
use crate::studio::Quality;
pub use index::Index;
use std::io::{self, Write};

const CLOCK: u32 = 1_000_000;
pub const ASC: [u8; 2] = [0x11, 0x90]; // MPEG-4 AAC LC, 48 kHz, stereo.

#[derive(Default)]
// The second field counts table bytes streamed directly from a temporary
// file. Box sizes include them even though the bytes never live in this Vec.
struct Boxes(Vec<u8>, u32);
impl Boxes {
    fn u16(&mut self, v: u16) {
        self.raw(&v.to_be_bytes())
    }
    fn u32(&mut self, v: u32) {
        self.raw(&v.to_be_bytes())
    }
    fn raw(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b)
    }
    fn pad(&mut self, n: usize) {
        self.0.resize(self.0.len() + n, 0)
    }
    fn atom(&mut self, name: &[u8; 4], body: impl FnOnce(&mut Self)) {
        let at = self.0.len();
        let before = self.1;
        self.u32(0);
        self.raw(name);
        body(self);
        let len = (self.0.len() - at) as u32 + (self.1 - before);
        self.0[at..at + 4].copy_from_slice(&len.to_be_bytes());
    }
    fn matrix(&mut self) {
        for word in [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000] {
            self.u32(word);
        }
    }
    fn time_header(&mut self, flags: u32, duration: u64) {
        let wide = duration > u32::MAX as u64;
        self.u32(flags | if wide { 1 << 24 } else { 0 });
        self.pad(if wide { 16 } else { 8 });
    }
    fn duration(&mut self, duration: u64) {
        if duration > u32::MAX as u64 {
            self.raw(&duration.to_be_bytes());
        } else {
            self.u32(duration as u32);
        }
    }
    fn movie_header(&mut self, clock: u32, duration: u64) {
        self.atom(b"mvhd", |b| {
            b.time_header(0, duration);
            b.u32(clock);
            b.duration(duration);
            b.u32(1 << 16);
            b.u16(256);
            b.pad(10);
            b.matrix();
            b.pad(24);
            b.u32(3);
        });
    }
    fn track(&mut self, video: bool, q: Quality, avcc: &[u8], finalised: Option<&index::Track>) {
        let duration = finalised.map_or(0, |t| t.movie_time());
        let media = finalised.map_or(0, |t| t.length);
        let delay = finalised.map_or(0, |t| t.delay);
        let id = if video { 1 } else { 2 };
        self.atom(b"trak", |b| {
            b.atom(b"tkhd", |b| {
                b.time_header(7, duration);
                b.u32(id);
                b.u32(0);
                b.duration(duration);
                b.pad(12);
                b.u16(if video { 0 } else { 256 });
                b.u16(0);
                b.matrix();
                b.u32(if video { q.width << 16 } else { 0 });
                b.u32(if video { q.height << 16 } else { 0 });
            });
            if delay > 0 {
                b.atom(b"edts", |b| {
                    b.atom(b"elst", |b| {
                        let wide = duration > u32::MAX as u64;
                        b.u32(if wide { 1 << 24 } else { 0 });
                        b.u32(2);
                        for (span, start) in [(delay, -1i64), (duration - delay, 0)] {
                            if wide {
                                b.raw(&span.to_be_bytes());
                                b.raw(&start.to_be_bytes());
                            } else {
                                b.u32(span as u32);
                                b.u32(start as u32);
                            }
                            b.u32(1 << 16);
                        }
                    })
                });
            }
            b.atom(b"mdia", |b| {
                b.atom(b"mdhd", |b| {
                    b.time_header(0, media);
                    b.u32(finalised.map_or(CLOCK, |t| t.clock));
                    b.duration(media);
                    b.u16(0x55c4);
                    b.u16(0);
                });
                b.atom(b"hdlr", |b| {
                    b.pad(8);
                    b.raw(if video { b"vide" } else { b"soun" });
                    b.pad(12);
                    b.raw(b"Capture Studio\0");
                });
                b.atom(b"minf", |b| {
                    if video {
                        b.atom(b"vmhd", |b| {
                            b.u32(1);
                            b.pad(8);
                        });
                    } else {
                        b.atom(b"smhd", |b| b.pad(8));
                    }
                    b.atom(b"dinf", |b| {
                        b.atom(b"dref", |b| {
                            b.u32(0);
                            b.u32(1);
                            b.atom(b"url ", |b| b.u32(1));
                        })
                    });
                    b.atom(b"stbl", |b| {
                        b.atom(b"stsd", |b| {
                            b.u32(0);
                            b.u32(1);
                            if video {
                                b.atom(b"avc1", |b| {
                                    b.pad(6);
                                    b.u16(1);
                                    b.pad(16);
                                    b.u16(q.width as u16);
                                    b.u16(q.height as u16);
                                    b.u32(72 << 16);
                                    b.u32(72 << 16);
                                    b.pad(4);
                                    b.u16(1);
                                    b.pad(32);
                                    b.u16(24);
                                    b.u16(0xffff);
                                    b.atom(b"avcC", |b| b.raw(avcc));
                                });
                            } else {
                                b.atom(b"mp4a", |b| {
                                    b.pad(6);
                                    b.u16(1);
                                    b.pad(8);
                                    b.u16(2);
                                    b.u16(16);
                                    b.pad(4);
                                    b.u32(48000 << 16);
                                    b.atom(b"esds", |b| {
                                        b.u32(0);
                                        b.raw(&[3, 25, 0, 2, 0, 4, 17, 0x40, 0x15, 0, 0x18, 0]);
                                        b.u32(q.audio);
                                        b.u32(q.audio);
                                        b.raw(&[5, 2]);
                                        b.raw(&ASC);
                                        b.raw(&[6, 1, 2]);
                                    });
                                });
                            }
                        });
                        if let Some(track) = finalised {
                            b.1 += track.table_bytes();
                            return;
                        }
                        for name in [b"stts", b"stsc", b"stco"] {
                            b.atom(name, |b| b.pad(8));
                        }
                        b.atom(b"stsz", |b| b.pad(12));
                    });
                });
            });
        });
    }
}
pub fn init(q: Quality, avcc: &[u8]) -> Vec<u8> {
    let mut b = Boxes::default();
    b.atom(b"ftyp", |b| b.raw(b"iso6\0\0\0\x01iso6isommp41avc1"));
    b.atom(b"moov", |b| {
        b.movie_header(CLOCK, 0);
        b.track(true, q, avcc, None);
        b.track(false, q, avcc, None);
        b.atom(b"mvex", |b| {
            for id in [1, 2] {
                b.atom(b"trex", |b| {
                    b.u32(0);
                    b.u32(id);
                    b.u32(1);
                    b.pad(12);
                });
            }
        });
    });
    b.0
}

pub const HEADER: usize = 108;
pub fn header(seq: u32, us: u64, duration: u32, size: u32, video: bool, key: bool) -> [u8; HEADER] {
    // One sample per fragment. trun carries duration, byte length, sync flag
    // and an offset relative to the moof, so replay export can copy verbatim.
    let mut b = [0; HEADER];
    let words = [
        100,
        u32::from_be_bytes(*b"moof"),
        16,
        u32::from_be_bytes(*b"mfhd"),
        0,
        seq,
        76,
        u32::from_be_bytes(*b"traf"),
        16,
        u32::from_be_bytes(*b"tfhd"),
        0x020000,
        if video { 1 } else { 2 },
        20,
        u32::from_be_bytes(*b"tfdt"),
        0x01000000,
        (us >> 32) as u32,
        us as u32,
        32,
        u32::from_be_bytes(*b"trun"),
        0x701,
        1,
        HEADER as u32,
        duration,
        size,
        if key || !video {
            0x02000000
        } else {
            0x01010000
        },
        size + 8,
        u32::from_be_bytes(*b"mdat"),
    ];
    for (p, w) in b.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        p.copy_from_slice(&w.to_be_bytes());
    }
    b
}
pub fn rebase(h: &mut [u8; HEADER], seq: u32, base: u64) -> io::Result<u64> {
    let size = u32::from_be_bytes(h[92..96].try_into().unwrap()) as u64;
    let ts = u64::from_be_bytes(h[60..68].try_into().unwrap());
    if &h[4..8] != b"moof" || &h[104..] != b"mdat" || size > 8 * 1024 * 1024 || ts < base {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid replay fragment",
        ));
    }
    h[20..24].copy_from_slice(&seq.to_be_bytes());
    h[60..68].copy_from_slice(&(ts - base).to_be_bytes());
    Ok(size)
}
pub fn write(out: &mut impl Write, h: &[u8; HEADER], data: &[u8]) -> io::Result<()> {
    out.write_all(h)?;
    out.write_all(data)
}

/// Accept only this app's original, single-description movie header. The
/// generated template also fixes all nested lengths and track locations.
pub(crate) fn original(input: &mut impl io::Read) -> io::Result<(Quality, Vec<u8>)> {
    let bad = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Choose a Capture Studio recording with no timeline.",
        )
    };
    let mut prefix = [0; 40];
    input.read_exact(&mut prefix)?;
    let len = u32::from_be_bytes(prefix[32..36].try_into().unwrap()) as usize;
    if &prefix[4..8] != b"ftyp" || &prefix[36..] != b"moov" || !(512..=96 * 1024).contains(&len) {
        return Err(bad());
    }
    let mut bytes = vec![0; len + 32];
    bytes[..40].copy_from_slice(&prefix);
    input.read_exact(&mut bytes[40..])?;
    let mut q = Quality {
        width: 0,
        height: 0,
        fps: 0,
        bitrate: 0,
        audio: 0,
    };
    let template = init(q, &[]);
    let extra = bytes.len().checked_sub(template.len()).ok_or_else(bad)?;
    if !(7..=65535).contains(&extra) {
        return Err(bad());
    }
    let locate = |tag: &[u8; 4]| template.windows(4).rposition(|v| v == tag).unwrap();
    let at = locate(b"avc1") + 28;
    q.width = u16::from_be_bytes(bytes[at..at + 2].try_into().unwrap()) as u32;
    q.height = u16::from_be_bytes(bytes[at + 2..at + 4].try_into().unwrap()) as u32;
    let at = locate(b"esds") + extra + 20;
    q.audio = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    let at = locate(b"avcC") + 4;
    let avcc = &bytes[at..at + extra];
    if !(2..=8192).contains(&q.width)
        || !(2..=8192).contains(&q.height)
        || avcc[0] != 1
        || init(q, avcc) != bytes
    {
        return Err(bad());
    }
    Ok((q, avcc.to_vec()))
}

/// Recognise complete samples from the original recorder. Check the entire
/// header before using any offset or size from a user-selected file.
pub(crate) fn original_sample(h: &[u8; HEADER], seq: u32) -> io::Result<u32> {
    let us = u64::from_be_bytes(h[60..68].try_into().unwrap());
    let duration = u32::from_be_bytes(h[88..92].try_into().unwrap());
    let size = u32::from_be_bytes(h[92..96].try_into().unwrap());
    if !(1..=8 * 1024 * 1024).contains(&size)
        || duration == 0
        || duration > 1_000_000
        || (seq == 1 && (h[47] != 1 || h[96] != 2 || us != 0))
        || &header(seq, us, duration, size, h[47] == 1, h[96] == 2) != h
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid sample in recording.",
        ));
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rebase_long_session() {
        let mut h = header(282, 8_000_000_000, 16_667, 1000, true, true);
        assert_eq!(rebase(&mut h, 1, 7_999_900_000).unwrap(), 1000);
        assert_eq!(&h[60..68], &100000u64.to_be_bytes());
        assert_eq!(&h[20..24], &1u32.to_be_bytes());
        assert!(rebase(&mut h, 2, 100001).is_err());
    }
}
