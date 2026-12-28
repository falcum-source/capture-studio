//! Classic MP4 sample tables, backed by two small delete-on-close files.
//! Only one pending sample per track. Offset and timing data are never
//! accumulated in RAM and finish() never scans or copies the video itself.
use super::{tags, Boxes, Codec, Quality};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};

const MOVIE: u32 = 1_000;
const LIMIT: u32 = 75_000_000; // Even two worst-case tables fit a 32-bit moov.

// Keep the same 32-byte ftyp footprint so no sample offsets change.
fn file_type(codec: Codec) -> [u8; 32] {
    let mut bytes = *b"\0\0\0\x20ftypisom\0\0\x02\0isomiso6    mp41";
    if codec == Codec::H264 {
        bytes[20..24].copy_from_slice(b"iso2");
    }
    bytes[24..28].copy_from_slice(tags(codec).0);
    bytes
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid recording index")
}
fn ticks(us: u64, clock: u32) -> u64 {
    ((us as u128 * clock as u128 + 500_000) / 1_000_000) as u64
}
struct Sample {
    time: u64,
    duration: u32,
    offset: u64,
    size: u32,
}
pub(super) struct Track {
    scratch: BufWriter<File>,
    pub(super) clock: u32,
    first: u64,
    pub(super) delay: u64,
    pub(super) length: u64,
    wide: bool,
    frames: u32,
    keys: u32,
    runs: u32,
    previous: u32,
    pending: Option<Sample>,
}

impl Track {
    fn new(file: File, clock: u32) -> Self {
        Self {
            scratch: BufWriter::with_capacity(32 * 1024, file),
            clock,
            first: 0,
            delay: 0,
            length: 0,
            wide: false,
            frames: 0,
            keys: 0,
            runs: 0,
            previous: 0,
            pending: None,
        }
    }

    fn push(
        &mut self,
        us: u64,
        duration: u32,
        offset: u64,
        size: u32,
        key: bool,
    ) -> io::Result<()> {
        if size == 0
            || size > 8 * 1024 * 1024
            || self.frames >= LIMIT
            || us > 31 * 24 * 60 * 60 * 1_000_000
        {
            return Err(invalid());
        }
        let mut time = 0;
        if let Some(last) = self.pending.take() {
            time = ticks(us.saturating_sub(self.first), self.clock).max(last.time + 1);
            self.store(&last, time)?;
        } else {
            self.first = us;
            self.delay = ticks(us, MOVIE);
        }
        self.wide |= offset > u32::MAX as u64;
        self.frames += 1;
        self.keys += u32::from(key);
        self.pending = Some(Sample {
            time,
            duration: ticks(duration as u64, self.clock).max(1) as u32,
            offset,
            size: size | (u32::from(key) << 31),
        });
        Ok(())
    }

    fn store(&mut self, s: &Sample, end: u64) -> io::Result<()> {
        // Use the next actual timestamp for duration. A still display or
        // encoder backpressure can legitimately leave gaps between samples.
        let delta = u32::try_from(end - s.time).map_err(|_| invalid())?;
        if self.previous != delta {
            self.runs += 1;
            self.previous = delta;
        }
        self.scratch.write_all(&delta.to_be_bytes())?;
        self.scratch.write_all(&s.size.to_be_bytes())?;
        self.scratch.write_all(&s.offset.to_be_bytes())?;
        self.length = end;
        Ok(())
    }

    fn seal(&mut self, hold_until: u64) -> io::Result<()> {
        if let Some(last) = self.pending.take() {
            let end = (last.time + last.duration as u64)
                .max(ticks(hold_until.saturating_sub(self.first), self.clock));
            self.store(&last, end)?;
            self.scratch.flush()?;
        }
        Ok(())
    }
    pub(super) fn movie_time(&self) -> u64 {
        self.delay + (self.length * MOVIE as u64).div_ceil(self.clock as u64)
    }
    pub(super) fn table_bytes(&self) -> u32 {
        16 + self.runs * 8
            + 28
            + 20
            + self.frames * 4
            + 16
            + self.frames * if self.wide { 8 } else { 4 }
            + if self.keys > 0 { 16 + self.keys * 4 } else { 0 }
    }

    fn for_each(
        &mut self,
        mut visit: impl FnMut(u32, &[u8; 16]) -> io::Result<()>,
    ) -> io::Result<()> {
        let file = self.scratch.get_mut();
        file.rewind()?;
        let mut reader = BufReader::with_capacity(64 * 1024, file);
        let mut row = [0; 16];
        for i in 1..=self.frames {
            reader.read_exact(&mut row)?;
            visit(i, &row)?;
        }
        Ok(())
    }
    fn write(&mut self, out: &mut impl Write) -> io::Result<()> {
        fn header(out: &mut impl Write, name: &[u8; 4], count: u32, bytes: u32) -> io::Result<()> {
            out.write_all(&(16 + bytes).to_be_bytes())?;
            out.write_all(name)?;
            out.write_all(&[0; 4])?;
            out.write_all(&count.to_be_bytes())
        }
        header(out, b"stts", self.runs, self.runs * 8)?;
        let mut last = [0; 4];
        let mut length = 0u32;
        self.for_each(|_, row| {
            if length > 0 && last != row[..4] {
                out.write_all(&length.to_be_bytes())?;
                out.write_all(&last)?;
                length = 0;
            }
            last.copy_from_slice(&row[..4]);
            length += 1;
            Ok(())
        })?;
        out.write_all(&length.to_be_bytes())?;
        out.write_all(&last)?;
        if self.keys > 0 {
            header(out, b"stss", self.keys, self.keys * 4)?;
            self.for_each(|i, row| {
                if row[4] & 128 != 0 {
                    out.write_all(&i.to_be_bytes())?;
                }
                Ok(())
            })?;
        }
        // One sample per chunk, interleaved at the original file offsets.
        header(out, b"stsc", 1, 12)?;
        for _ in 0..3 {
            out.write_all(&1u32.to_be_bytes())?;
        }
        header(out, b"stsz", 0, 4 + self.frames * 4)?;
        out.write_all(&self.frames.to_be_bytes())?;
        self.for_each(|_, row| out.write_all(&[row[4] & 127, row[5], row[6], row[7]]))?;
        let start = if self.wide { 8 } else { 12 };
        if self.wide {
            header(out, b"co64", self.frames, self.frames * 8)?;
        } else {
            header(out, b"stco", self.frames, self.frames * 4)?;
        }
        self.for_each(|_, row| out.write_all(&row[start..]))
    }
}

pub struct Index {
    video: Track,
    audio: Track,
    position: u64,
    audio_end: u64,
}

impl Index {
    pub fn new(video: File, audio: File) -> Self {
        Self {
            video: Track::new(video, 90_000),
            audio: Track::new(audio, 48_000),
            position: 0,
            audio_end: 0,
        }
    }
    pub fn begin(&mut self, bytes: usize) {
        self.position = bytes as u64;
    }
    pub fn add(&mut self, h: &[u8; super::HEADER]) -> io::Result<()> {
        let offset = self.position + super::HEADER as u64;
        let us = u64::from_be_bytes(h[60..68].try_into().unwrap());
        let duration = u32::from_be_bytes(h[88..92].try_into().unwrap());
        let size = u32::from_be_bytes(h[92..96].try_into().unwrap());
        self.position = offset + size as u64;
        if h[47] == 1 {
            self.video.push(us, duration, offset, size, h[96] == 2)
        } else {
            self.audio_end = us.saturating_add(duration as u64);
            self.audio.push(us, duration, offset, size, false)
        }
    }

    pub fn finish(self, file: &mut File, q: Quality, avcc: &[u8]) -> io::Result<()> {
        self.finish_codec(file, q, Codec::H264, avcc)
    }

    pub fn finish_codec(
        mut self,
        file: &mut File,
        q: Quality,
        codec: Codec,
        config: &[u8],
    ) -> io::Result<()> {
        if self.video.keys == 0 || self.position != file.stream_position()? || self.position < 48 {
            return Err(invalid());
        }
        let out = &mut BufWriter::with_capacity(128 * 1024, file);
        self.audio.seal(0)?;
        self.video.seal(self.audio_end)?;
        let mut boxes = Boxes::default();
        let mut mid = 0;
        let has_audio = self.audio.frames > 0;
        boxes.atom(b"moov", |b| {
            b.movie_header(MOVIE, self.video.movie_time().max(self.audio.movie_time()));
            b.track(q, Some((codec, config)), Some(&self.video));
            mid = b.0.len();
            if has_audio {
                b.track(q, None, Some(&self.audio));
            }
        });
        out.write_all(&boxes.0[..mid])?;
        self.video.write(out)?;
        if has_audio {
            out.write_all(&boxes.0[mid..])?;
            self.audio.write(out)?;
        }
        // A filesystem can reorder writes. Commit the media and complete
        // index before replacing the recoverable fragment header.
        out.flush()?;
        out.get_ref().sync_data()?;
        // Until this last small write even an interrupted full recording
        // has its original playable fragments. Hide those internal headers
        // as padding inside one large mdat. Only the indexed samples play.
        out.rewind()?;
        let mut header = [0u8; 48];
        header[..32].copy_from_slice(&file_type(codec));
        header[32..40].copy_from_slice(b"\0\0\0\x01mdat");
        header[40..48].copy_from_slice(&(self.position - 32).to_be_bytes());
        out.write_all(&header)?;
        out.flush()?;
        out.get_ref().sync_data()
    }
}
