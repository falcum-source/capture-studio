//! Write one stream of compressed samples to a movie and/or a disk ring.
//! The ring owns temporary file handles. Export pins handles, not packet data.
use crate::{
    codec::Codec,
    media::{Counters, Kind, Packet},
    mp4,
    outputs::Group,
    studio::{Quality, Studio, SECONDS},
};
use crossbeam_channel::{Receiver, Sender};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn reserve(q: Quality, seconds: u32) -> u64 {
    let rate = (q.bitrate as u64 + q.audio as u64) / 8 + 16_000;
    rate * (seconds as u64 * 2 + 16)
}

pub(crate) fn check_space(dir: &Path, budget: u64) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::{core::PCWSTR, Win32::Storage::FileSystem::GetDiskFreeSpaceExW};
        let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut available = 0;
        unsafe { GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut available), None, None) }?;
        // Reserve headroom for fragment overhead and simultaneous clip export.
        let needed = 128 * 1024 * 1024 + budget;
        if available < needed {
            return Err(io::Error::other(format!(
                "Free at least {} MB in Videos or reduce replay or stream delay.",
                needed.div_ceil(1_000_000)
            )));
        }
    }
    #[cfg(not(windows))]
    let _ = budget;
    Ok(())
}

pub(crate) fn make_file(dir: &Path, prefix: &str, temp: bool) -> io::Result<(PathBuf, File)> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    if temp {
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows::Win32::Storage::FileSystem::{
                FILE_ATTRIBUTE_HIDDEN, FILE_FLAG_DELETE_ON_CLOSE,
            };
            options
                .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
                .attributes(FILE_ATTRIBUTE_HIDDEN.0);
        }
    }
    for i in 0..100 {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!("-{i}")
        };
        let ext = if temp { "part" } else { "mp4" };
        let path = dir.join(format!("{prefix}-{stamp}{suffix}.{ext}"));
        match options.open(&path) {
            Ok(f) => {
                #[cfg(unix)]
                if temp {
                    fs::remove_file(&path)?;
                }
                return Ok((path, f));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("Choose a different recording folder."))
}

struct Movie {
    q: Quality,
    codec: Codec,
    path: PathBuf,
    out: BufWriter<File>,
    keep: bool,
    index: Option<mp4::Index>,
}
impl Movie {
    fn new(dir: &Path, name: &str, (q, codec): (Quality, Codec)) -> io::Result<Self> {
        let (_, video) = make_file(dir, ".index-v", true)?;
        let (_, audio) = make_file(dir, ".index-a", true)?;
        let (path, file) = make_file(dir, name, false)?;
        Ok(Self {
            q,
            codec,
            path,
            out: BufWriter::with_capacity(128 * 1024, file),
            keep: false,
            index: Some(mp4::Index::new(video, audio)),
        })
    }
    fn begin(&mut self, config: &[u8]) -> io::Result<()> {
        let header = mp4::init_codec(self.q, self.codec, config);
        self.index.as_mut().unwrap().begin(header.len());
        self.out.write_all(&header)
    }
    fn fragment(&mut self, header: &[u8; mp4::HEADER]) -> io::Result<()> {
        self.index.as_mut().unwrap().add(header)?;
        self.out.write_all(header)
    }
    fn finish(mut self, config: &[u8]) -> io::Result<String> {
        self.out.flush()?;
        self.index
            .take()
            .unwrap()
            .finish_codec(self.out.get_mut(), self.q, self.codec, config)?;
        self.keep = true;
        Ok(self
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned())
    }
}
impl Drop for Movie {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct Piece {
    start: u64,
    out: BufWriter<File>,
}
impl Piece {
    fn new(dir: &Path, start: u64) -> io::Result<Self> {
        let (_, file) = make_file(dir, ".replay", true)?;
        Ok(Self {
            start,
            out: BufWriter::with_capacity(32768, file),
        })
    }
}
struct Closed {
    start: u64,
    file: File,
}
struct Ring {
    parts: VecDeque<Closed>,
    open: Option<Piece>,
    span: u64,
    export: Option<JoinHandle<()>>,
}
impl Ring {
    fn close(&mut self) -> io::Result<()> {
        if let Some(piece) = self.open.take() {
            let file = piece.out.into_inner().map_err(|e| e.into_error())?;
            self.parts.push_back(Closed {
                start: piece.start,
                file,
            });
        }
        Ok(())
    }
    fn trim(&mut self, now: u64) {
        // Keep the key frame immediately before the cutoff.
        while self
            .parts
            .get(1)
            .is_some_and(|p| now.saturating_sub(p.start) >= self.span)
        {
            self.parts.pop_front();
        }
    }
    fn save(
        &mut self,
        dir: &Path,
        format: (Quality, Codec),
        init: &[u8],
        stats: &Arc<Counters>,
        notes: &Sender<String>,
    ) -> io::Result<()> {
        if self.parts.is_empty() || stats.exporting.load(Relaxed) {
            return Ok(());
        }
        if let Some(old) = self.export.take() {
            let _ = old.join();
        }
        let files = self
            .parts
            .iter()
            .map(|p| p.file.try_clone())
            .collect::<io::Result<Vec<_>>>()?;
        let base = self.parts.front().unwrap().start;
        let movie = Movie::new(dir, "Replay", format)?;
        let initial = init.to_vec();
        let (state, notes) = (stats.clone(), notes.clone());
        stats.exporting.store(true, Relaxed);
        match thread::Builder::new().name("replay".into()).spawn(move || {
            let result = export(movie, files, &initial, base);
            // Once the completion message is visible, the next request must
            // be able to start, even if this thread is immediately preempted.
            state.exporting.store(false, Relaxed);
            let _ = notes.try_send(match result {
                Ok(name) => format!("Saved {name}"),
                Err(_) => "Couldn’t save replay. Check disk space.".into(),
            });
        }) {
            Ok(h) => self.export = Some(h),
            Err(e) => {
                stats.exporting.store(false, Relaxed);
                return Err(e);
            }
        }
        Ok(())
    }
}
impl Drop for Ring {
    fn drop(&mut self) {
        if let Some(h) = self.export.take() {
            let _ = h.join();
        }
    }
}

/// Seek each immutable piece independently of its previous export. There is
/// at most one export, and the writer never accesses a closed file again.
fn export(mut movie: Movie, files: Vec<File>, init: &[u8], base: u64) -> io::Result<String> {
    use std::io::Seek;
    movie.begin(init)?;
    let mut seq = 1;
    let mut buf = [0u8; mp4::HEADER];
    for mut file in files {
        file.rewind()?;
        let mut input = BufReader::with_capacity(64 * 1024, file);
        while !input.fill_buf()?.is_empty() {
            input.read_exact(&mut buf)?;
            // An audio sample can arrive slightly after a video keyframe.
            let before = u64::from_be_bytes(buf[60..68].try_into().unwrap()) < base;
            let size = mp4::rebase(&mut buf, seq, if before { 0 } else { base })?;
            if !before {
                movie.fragment(&buf)?;
                seq += 1;
            }
            let mut left = size as usize;
            while left != 0 {
                let b = input.fill_buf()?;
                if b.is_empty() {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                let n = left.min(b.len());
                if !before {
                    movie.out.write_all(&b[..n])?;
                }
                input.consume(n);
                left -= n;
            }
        }
    }
    movie.finish(init)
}

pub struct Recorder {
    dir: PathBuf,
    full: Option<Movie>,
    ring: Option<Ring>,
    format: (Quality, Codec),
    init: Vec<u8>,
    base: Option<u64>,
    latest: u64,
    seq: u32,
    stats: Arc<Counters>,
    notes: Sender<String>,
}
impl Recorder {
    /// Budget all writers together, including just one replay ring and export.
    /// Create every file before starting capture so a failed preflight leaves
    /// no partial session. Results stay aligned with the encoder groups.
    pub fn prepare(
        dir: &Path,
        doc: &Studio,
        groups: &[Group],
        counters: &[Arc<Counters>; crate::outputs::MAX_FILES],
        notes: &Sender<String>,
    ) -> io::Result<Vec<Option<Self>>> {
        Self::prepare_writers(dir, doc, groups, counters, notes, true)
    }

    /// Use a separate subscriber for the replay so it can outlive a file.
    /// Include its disk budget in this combined check even when already open.
    pub fn movies(
        dir: &Path,
        doc: &Studio,
        groups: &[Group],
        counters: &[Arc<Counters>; crate::outputs::MAX_FILES],
        notes: &Sender<String>,
    ) -> io::Result<Vec<Option<Self>>> {
        Self::prepare_writers(dir, doc, groups, counters, notes, false)
    }

    fn prepare_writers(
        dir: &Path,
        doc: &Studio,
        groups: &[Group],
        counters: &[Arc<Counters>; crate::outputs::MAX_FILES],
        notes: &Sender<String>,
        include_ring: bool,
    ) -> io::Result<Vec<Option<Self>>> {
        let seconds = |i| if i == 0 { SECONDS[doc.replay] } else { 0 };
        let budget = groups
            .iter()
            .filter_map(|g| g.recording.map(|i| reserve(g.quality, seconds(i))))
            .sum();
        if budget > 0 {
            check_space(dir, budget)?;
        }
        let multiple = groups.iter().filter(|g| g.recording.is_some()).count() > 1;
        groups
            .iter()
            .map(|g| {
                let Some(i) = g.recording else {
                    return Ok(None);
                };
                let q = g.quality;
                let name = if multiple {
                    format!(
                        "Recording-{}-{}x{}-{}fps-{}kbps-{}",
                        i + 1,
                        q.width,
                        q.height,
                        q.fps,
                        q.bitrate / 1000,
                        g.codec.label()
                    )
                } else {
                    "Recording".to_owned()
                };
                Self::create(
                    dir.to_owned(),
                    doc.full,
                    if include_ring { seconds(i) } else { 0 },
                    (q, g.codec),
                    counters
                        .get(i)
                        .ok_or_else(|| io::Error::other("Too many recording outputs."))?
                        .clone(),
                    notes.clone(),
                    &name,
                )
                .map(Some)
            })
            .collect()
    }
    pub fn open(
        dir: PathBuf,
        full: bool,
        seconds: u32,
        q: Quality,
        stats: Arc<Counters>,
        notes: Sender<String>,
    ) -> io::Result<Self> {
        Self::open_codec(dir, full, seconds, q, Codec::H264, stats, notes)
    }
    pub fn check_replay_space(dir: &Path, q: Quality, seconds: u32) -> io::Result<()> {
        check_space(dir, reserve(q, seconds))
    }
    /// The caller supplies the encoder's codec. Both the temporary fragment
    /// header and final file index must describe those exact packets.
    pub fn open_codec(
        dir: PathBuf,
        full: bool,
        seconds: u32,
        q: Quality,
        codec: Codec,
        stats: Arc<Counters>,
        notes: Sender<String>,
    ) -> io::Result<Self> {
        check_space(&dir, reserve(q, seconds))?;
        Self::create(dir, full, seconds, (q, codec), stats, notes, "Recording")
    }
    fn create(
        dir: PathBuf,
        full: bool,
        seconds: u32,
        format: (Quality, Codec),
        stats: Arc<Counters>,
        notes: Sender<String>,
        name: &str,
    ) -> io::Result<Self> {
        if (!full && seconds == 0) || seconds > 600 {
            return Err(io::Error::other("Choose a recording or replay first."));
        }
        let full = if full {
            Some(Movie::new(&dir, name, format)?)
        } else {
            None
        };
        stats.replay_seconds.store(seconds.into(), Relaxed);
        let ring = (seconds > 0).then(|| Ring {
            open: None,
            span: seconds as u64 * 1_000_000,
            parts: VecDeque::new(),
            export: None,
        });
        Ok(Self {
            dir,
            full,
            ring,
            format,
            init: Vec::new(),
            base: None,
            latest: 0,
            seq: 0,
            stats,
            notes,
        })
    }
    fn save(&mut self) {
        if let Some(r) = &mut self.ring {
            if r.save(&self.dir, self.format, &self.init, &self.stats, &self.notes)
                .is_err()
            {
                let _ = self
                    .notes
                    .try_send("Couldn’t save replay. Check disk space.".into());
            }
        }
    }
    pub fn accept(&mut self, kind: Kind, us: u64, duration: u32, data: &[u8]) -> io::Result<()> {
        if kind == Kind::Config {
            if self.base.is_none() {
                self.init = data.to_vec();
            }
            return Ok(());
        }
        let key = kind == Kind::Key;
        if self.base.is_none() {
            if !key || self.init.is_empty() {
                return Ok(());
            }
            self.base = Some(us);
            if let Some(full) = &mut self.full {
                full.begin(&self.init)?;
            }
            self.stats.live.store(true, Relaxed);
        }
        let Some(ts) = us.checked_sub(self.base.unwrap()) else {
            return Ok(());
        };
        self.latest = self.latest.max(ts);
        self.seq = self.seq.wrapping_add(1);
        let h = mp4::header(
            self.seq,
            ts,
            duration,
            data.len() as u32,
            kind != Kind::Audio,
            key,
        );
        if let Some(full) = &mut self.full {
            full.fragment(&h)?;
            full.out.write_all(data)?;
            // Preserve all complete fragments even on a subsequent disk error.
            full.keep = true;
        }
        if self.ring.is_some() && !self.stats.replay_failed.load(Relaxed) {
            if let Err(e) = self.buffer(key, ts, &h, data) {
                self.disable_replay(e)?;
            }
        }
        self.stats.sent.fetch_add(data.len() as u64, Relaxed);
        Ok(())
    }
    fn disable_replay(&mut self, error: io::Error) -> io::Result<()> {
        self.stats.replay_failed.store(true, Relaxed);
        self.stats.save.store(false, Relaxed);
        self.stats.buffered.store(0, Relaxed);
        if self.full.is_none() {
            return Err(error);
        }
        // The export thread owns copies of its file handles. Retain its
        // join handle until shutdown so the full writer never waits here.
        if let Some(r) = &mut self.ring {
            r.open = None;
            r.parts.clear();
        }
        let _ = self
            .notes
            .try_send("Replay unavailable. Full recording continues.".into());
        Ok(())
    }
    fn buffer(&mut self, key: bool, ts: u64, h: &[u8; mp4::HEADER], data: &[u8]) -> io::Result<()> {
        if let Some(r) = &mut self.ring {
            let span = self.stats.replay_seconds.load(Relaxed) * 1_000_000;
            if span != r.span {
                r.span = span;
                r.trim(ts);
            }
        }
        if key {
            let save = self.stats.save.swap(false, Relaxed);
            if self
                .ring
                .as_ref()
                .and_then(|r| r.open.as_ref())
                .is_none_or(|p| save || ts.saturating_sub(p.start) >= 3_800_000)
            {
                let r = self.ring.as_mut().unwrap();
                r.close()?;
                r.trim(ts);
                if save {
                    self.save();
                }
                self.ring.as_mut().unwrap().open = Some(Piece::new(&self.dir, ts)?);
            }
        }
        if let Some(r) = &mut self.ring {
            if let Some(p) = &mut r.open {
                mp4::write(&mut p.out, h, data)?;
                let start = r.parts.front().map_or(p.start, |p| p.start);
                self.stats
                    .buffered
                    .store((self.latest - start).min(r.span) / 1_000_000, Relaxed);
                if self.latest.saturating_sub(p.start) > 8_000_000 {
                    self.stats.request_key.store(true, Relaxed);
                }
                if self.latest.saturating_sub(p.start) > 16_000_000 {
                    return Err(io::Error::other("No keyframes from video encoder."));
                }
            }
        }
        Ok(())
    }
    pub fn finish(mut self) -> io::Result<Option<String>> {
        if !self.stats.replay_failed.load(Relaxed) {
            if let Some(r) = &mut self.ring {
                if let Err(e) = r.close() {
                    self.disable_replay(e)?;
                } else {
                    r.trim(self.latest);
                    if self.stats.save.swap(false, Relaxed) {
                        self.save();
                    }
                }
            }
        }
        if self.base.is_some() {
            if let Some(full) = self.full.take() {
                let name = full.finish(&self.init)?;
                let _ = self.notes.try_send(format!("Saved {name}"));
                return Ok(Some(name));
            }
        }
        Ok(None)
    }
    pub fn run(mut self, rx: Receiver<Packet>) -> io::Result<Option<String>> {
        for p in rx {
            self.accept(p.kind, p.us, p.duration, &p.data)?;
        }
        self.finish()
    }
}

/// Re-index an older recording or a replay into a new sibling file. We never
/// open the source for writing or use a file name supplied by the movie.
pub fn repair(source: &Path) -> io::Result<String> {
    Ok(Repair::default().copy(source)?.name)
}

#[derive(Default)]
pub struct Repair {
    percent: AtomicU8,
    cancelled: AtomicBool,
}

pub struct Repaired {
    pub name: String,
    pub partial: bool,
}

impl Repair {
    pub fn percent(&self) -> u8 {
        self.percent.load(Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
    }

    fn check(&self) -> io::Result<()> {
        if self.cancelled.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }

    pub fn copy(&self, source: &Path) -> io::Result<Repaired> {
        use std::io::Seek;
        self.check()?;
        let file = File::open(source)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut input = BufReader::with_capacity(128 * 1024, file);
        let (q, codec, config) = mp4::original(&mut input)?;
        let dir = source.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let mut movie = Movie::new(dir, "Repaired", (q, codec))?;
        movie.begin(&config)?;
        let mut seq = 1u32;
        let mut header = [0; mp4::HEADER];
        // Freeze the input length. A writer may still have the file open.
        let total = metadata.len().saturating_sub(input.stream_position()?);
        let mut left = total;
        let mut partial = false;
        while left > 0 {
            self.check()?;
            self.percent.store(
                (((total - left) as u128 * 100) / total as u128) as u8,
                Relaxed,
            );
            // After a crash the final fragment may be incomplete, or a
            // final index may have been appended before the header swap.
            // Never scan for a plausible later sample after a bad header.
            let n = (header.len() as u64).min(left) as usize;
            input.read_exact(&mut header[..n])?;
            if seq > 1 && n >= 16 && &header[4..8] == b"moov" && &header[12..16] == b"mvhd" {
                break;
            }
            if n < header.len() {
                let prefix = b"\0\0\0\x64moof";
                if seq == 1 || !header[..n].starts_with(&prefix[..n.min(prefix.len())]) {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                partial = true;
                break;
            }
            left -= header.len() as u64;
            let size = mp4::original_sample(&header, seq)? as u64;
            if size > left {
                if seq == 1 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                partial = true;
                break;
            }
            movie.fragment(&header)?;
            let mut bytes = size as usize;
            while bytes != 0 {
                self.check()?;
                let buffer = input.fill_buf()?;
                if buffer.is_empty() {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                let n = bytes.min(buffer.len());
                movie.out.write_all(&buffer[..n])?;
                input.consume(n);
                bytes -= n;
            }
            left -= size;
            seq = seq.checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
        }
        self.check()?;
        if seq == 1 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let name = movie.finish(&config)?;
        self.percent.store(100, Relaxed);
        Ok(Repaired { name, partial })
    }
}
