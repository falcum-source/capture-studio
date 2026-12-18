//! Use the same packets for the full MP4 and two replays. The optional
//! end-to-end test needs ffmpeg with libx264 and ffprobe on the local PATH.
use capture_studio::{
    media::{Avc, Counters, Kind},
    mp4,
    record::{repair, Recorder, Repair},
    studio::Quality,
};
use crossbeam_channel::bounded;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::Ordering::Relaxed, Arc},
};

fn quality() -> Quality {
    Quality {
        width: 320,
        height: 180,
        fps: 30,
        bitrate: 1_000_000,
        audio: 96000,
    }
}
fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "capture-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn empty_capture_and_no_overwrite() {
    let dir = scratch("empty");
    let (notes, _) = bounded(8);
    let r = Recorder::open(
        dir.clone(),
        true,
        15,
        quality(),
        Arc::default(),
        notes.clone(),
    )
    .unwrap();
    let r2 = Recorder::open(dir.clone(), true, 0, quality(), Arc::default(), notes).unwrap();
    // Windows keeps hidden index files beside each movie until the
    // handles close. Only the two distinct MP4s are user recordings.
    let movies = dir
        .read_dir()
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "mp4"))
        .count();
    assert_eq!(movies, 2);
    r.finish().unwrap();
    r2.finish().unwrap();
    assert_eq!(dir.read_dir().unwrap().count(), 0);
    fs::remove_dir(dir).unwrap();
}

#[test]
fn replay_only_reports_a_stalled_encoder() {
    let dir = scratch("stalled");
    let (notes, _) = bounded(1);
    let stats = Arc::<Counters>::default();
    let mut r = Recorder::open(dir.clone(), false, 15, quality(), stats.clone(), notes).unwrap();
    r.accept(Kind::Config, 0, 0, &[1, 2, 3]).unwrap();
    r.accept(Kind::Key, 0, 33333, &[1]).unwrap();
    r.accept(Kind::Video, 9_000_000, 33333, &[2]).unwrap();
    assert!(stats.request_key.load(Relaxed));
    stats.save.store(true, Relaxed);
    assert!(r.accept(Kind::Audio, 17_000_000, 21333, &[3]).is_err());
    assert!(stats.replay_failed.load(Relaxed));
    assert!(!stats.save.load(Relaxed));
    assert_eq!(stats.buffered.load(Relaxed), 0);
    drop(r);
    fs::remove_dir(dir).unwrap();
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn recording_survives_replay_failure_and_remains_seekable() {
    let dir = scratch("replay-failure");
    let (notes, rx) = bounded(8);
    let stats = Arc::<Counters>::default();
    let mut r = Recorder::open(dir.clone(), true, 15, quality(), stats.clone(), notes).unwrap();
    generate(22, |i, mut kind, us, duration, data| {
        // Simulate a driver that ignores requests for clean points until 18 s.
        if kind == Kind::Key && (1..540).contains(&i) {
            kind = Kind::Video;
        }
        if i == 450 && kind == Kind::Video {
            stats.save.store(true, Relaxed);
        }
        r.accept(kind, us, duration, data).unwrap();
    });
    r.finish().unwrap();
    assert!(stats.replay_failed.load(Relaxed));
    assert_eq!(stats.buffered.load(Relaxed), 0);
    assert!(!stats.save.load(Relaxed));
    assert!(rx.recv().unwrap().starts_with("Replay unavailable"));
    let recording = dir.join(rx.recv().unwrap().strip_prefix("Saved ").unwrap());
    timeline(&fs::read(&recording).unwrap(), 22.);
    probe(&recording, 22.);
    can_seek(&recording, 16.4);
    can_seek(&recording, 21.9);
    assert_eq!(dir.read_dir().unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn flush_pending_clip_on_stop() {
    let dir = scratch("stop");
    let (notes, rx) = bounded(8);
    let stats = Arc::<Counters>::default();
    let mut r = Recorder::open(dir.clone(), false, 15, quality(), stats.clone(), notes).unwrap();
    r.accept(Kind::Config, 0, 0, &[1, 2, 3]).unwrap();
    for i in 0..50 {
        r.accept(
            if i % 4 == 0 { Kind::Key } else { Kind::Video },
            10_000_000_000 + i * 1_000_000,
            1_000_000,
            &[1, 2, 3],
        )
        .unwrap();
    }
    assert_eq!(stats.buffered.load(Relaxed), 15);
    stats.save.store(true, Relaxed);
    r.finish().unwrap();
    let file = rx.recv().unwrap();
    let bytes = fs::read(dir.join(file.strip_prefix("Saved ").unwrap())).unwrap();
    timeline(&bytes, 18.);
    let moof = bytes.windows(4).position(|w| w == b"moof").unwrap() - 4;
    assert_eq!(&bytes[moof + 60..moof + 68], &[0; 8]);
    assert_eq!(bytes.windows(4).filter(|w| *w == b"moof").count(), 18);
    assert_eq!(dir.read_dir().unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

fn fixture(options: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .args(options)
        .arg("-")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}
// A decoder can infer the duration from fragments even if Explorer and
// Media Player cannot. Also read the actual top-level boxes and seek tables.
fn timeline(bytes: &[u8], expected: f64) {
    assert_eq!(&bytes[4..8], b"ftyp");
    assert_eq!(&bytes[32..40], b"\0\0\0\x01mdat");
    let offset = 32 + u64::from_be_bytes(bytes[40..48].try_into().unwrap()) as usize;
    let moov = &bytes[offset..];
    let word = |i: usize| u32::from_be_bytes(moov[i..i + 4].try_into().unwrap()) as usize;
    assert_eq!(word(0), moov.len());
    assert_eq!(&moov[4..8], b"moov");
    assert_eq!(&moov[12..16], b"mvhd");
    assert!((word(32) as f64 / word(28) as f64 - expected).abs() < 0.05);
    for marker in [b"stts", b"stsc", b"stco", b"stss", b"stsz"] {
        let n = moov.windows(4).position(|v| v == marker).unwrap();
        assert!(word(n + if marker == b"stsz" { 12 } else { 8 }) > 0);
    }
    assert!(!moov.windows(4).any(|v| v == b"mvex"));
}

fn can_seek(path: &Path, time: f64) {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-ss", &time.to_string(), "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-frames:v", "1", "-f", "rawvideo", "-"])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout.len(), 320 * 180 * 3 / 2);
}
// Compare actual decoded markers on the playback timeline, not just track
// lengths. The raw AAC fixture includes one 1024-sample priming packet.
fn check_sync(path: &Path, seconds: usize) {
    let decode = |options: &[&str]| {
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-xerror", "-i"])
            .arg(path)
            .args(options)
            .args(["-threads", "1", "-"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    let video = decode(&[
        "-an",
        "-vf",
        "fps=30:start_time=0,crop=2:2:8:8,format=gray",
        "-f",
        "rawvideo",
    ]);
    let audio = decode(&[
        "-vn",
        "-af",
        "aresample=48000:async=1:first_pts=0",
        "-ac",
        "1",
        "-f",
        "s16le",
    ]);
    let mut offsets = Vec::new();
    for i in 0..seconds {
        let flash = video
            .chunks_exact(4)
            .skip(i * 30)
            .take(30)
            .position(|frame| frame[0] > 180)
            .expect("missing flash");
        let beep = audio
            .chunks_exact(2)
            .skip(i * 48_000)
            .take(48_000)
            .position(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 900)
            .expect("missing beep");
        assert_eq!(flash, 15);
        offsets.push(beep as f64 / 48.0 - flash as f64 * 1000.0 / 30.);
    }
    let min = offsets.iter().copied().reduce(f64::min).unwrap();
    let max = offsets.iter().copied().reduce(f64::max).unwrap();
    eprintln!(
        "{}: {seconds} markers, sound minus picture {min:.2} to {max:.2} ms",
        path.display()
    );
    assert!(
        min >= -33.34 && max <= 33.34,
        "more than one frame apart: {offsets:?}"
    );
    assert!(max - min < 3.0, "marker drift: {offsets:?}");
}

fn probe(path: &Path, expected: f64) {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-of", "json", "-show_streams"])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let streams: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let v = &streams["streams"][0];
    let a = &streams["streams"][1];
    assert_eq!(v["codec_name"], "h264");
    assert_eq!(a["codec_name"], "aac");
    assert_eq!(a["channels"], 2);
    assert_eq!(v["width"], 320);
    assert_eq!(v["height"], 180);
    let duration = |s: &serde_json::Value| s["duration"].as_str().unwrap().parse::<f64>().unwrap();
    eprintln!(
        "{} video {:.3}, audio {:.3}",
        path.display(),
        duration(v),
        duration(a)
    );
    assert!((duration(v) - duration(a)).abs() < 0.05);
    assert!((duration(v) - expected).abs() < 0.05);
    let check = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    assert!(
        check.status.success() && check.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
}
#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn decode_full_and_replays() {
    let dir = scratch("decode");
    let (notes, rx) = bounded(8);
    let stats = Arc::<Counters>::default();
    let mut r = Recorder::open(dir.clone(), true, 15, quality(), stats.clone(), notes).unwrap();
    let mut clips = vec![];
    generate(26, |i, kind, us, duration, data| {
        let save = kind == Kind::Key && (i == 600 || i == 720);
        if save {
            stats.save.store(true, Relaxed);
        }
        r.accept(kind, us, duration, data).unwrap();
        if save {
            let msg = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
            clips.push(dir.join(msg.strip_prefix("Saved ").unwrap()));
        }
    });
    r.finish().unwrap();
    let msg = rx.recv().unwrap();
    let recording = dir.join(msg.strip_prefix("Saved ").unwrap());
    timeline(&fs::read(&recording).unwrap(), 26.);
    probe(&recording, 26.);
    check_sync(&recording, 26);
    can_seek(&recording, 13.3);
    can_seek(&recording, 25.9);
    assert!(repair(&recording).is_err());
    assert_eq!(clips.len(), 2);
    for clip in clips {
        timeline(&fs::read(&clip).unwrap(), 16.);
        probe(&clip, 16.);
        check_sync(&clip, 16);
        can_seek(&clip, 14.7);
    }
    assert_eq!(dir.read_dir().unwrap().count(), 3);
    fs::remove_dir_all(dir).unwrap();
}

fn generate(seconds: usize, mut emit: impl FnMut(usize, Kind, u64, u32, &[u8])) {
    let video = fixture(&[
        "testsrc2=s=320x180:r=30,drawbox=0:0:24:24:black:fill,drawbox=0:0:24:24:white:fill:enable='between(mod(n,30),15,17)'",
        "-t",
        &seconds.to_string(),
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-x264-params",
        "keyint=60:scenecut=0:aud=1:bframes=0",
        "-pix_fmt",
        "yuv420p",
        "-f",
        "h264",
    ]);
    let audio = fixture(&[
        "aevalsrc='if(between(mod(n,48000),24000,28799),0.2*sin(2*PI*880*t),0)':s=48000",
        "-t",
        &seconds.to_string(),
        "-ac",
        "2",
        "-c:a",
        "aac",
        "-b:a",
        "96k",
        "-f",
        "adts",
    ]);
    let mut avc = Avc::default();
    let mut frames = video
        .windows(5)
        .enumerate()
        .filter(|(_, b)| *b == [0, 0, 0, 1, 9])
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    frames.push(video.len());
    assert_eq!(frames.len(), seconds * 30 + 1);
    let mut offset = 0;
    let mut sample = 0;
    let clock = 9_000_000_000u64;
    let mut audio_us = clock;
    for (i, pair) in frames.windows(2).enumerate() {
        let us = clock + (i as u64 * 1_000_000 / 30);
        assert!(avc.parse(&video[pair[0]..pair[1]]));
        if avc.key {
            emit(i, Kind::Config, us, 0, &avc.config);
        }
        emit(
            i,
            if avc.key { Kind::Key } else { Kind::Video },
            us,
            33333,
            &avc.sample,
        );
        while offset + 7 < audio.len() && audio_us < us + 33333 {
            let adts = &audio[offset..];
            let size = (((adts[3] & 3) as usize) << 11)
                | ((adts[4] as usize) << 3)
                | ((adts[5] as usize) >> 5);
            emit(i, Kind::Audio, audio_us, 21333, &adts[7..size]);
            sample += 1024u64;
            audio_us = clock + sample * 1_000_000 / 48000;
            offset += size;
        }
    }
}

#[test]
#[ignore = "writer-only benchmark, requires ffmpeg and about 200 MB free"]
fn profile_full_with_replay() {
    use std::time::Instant;
    // Prepare two seconds of real 1080p60 AVC before the measurement.
    // Repeat the closed GOP with increasing timestamps and an AAC silence
    // packet. This measures file work only, not a graphics driver or x264.
    let q = Quality {
        width: 1920,
        height: 1080,
        fps: 60,
        bitrate: 16_000_000,
        audio: 96_000,
    };
    let video = fixture(&[
        "testsrc2=s=1920x1080:r=60",
        "-t",
        "2",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-b:v",
        "16M",
        "-maxrate",
        "16M",
        "-bufsize",
        "16M",
        "-x264-params",
        "keyint=120:scenecut=0:aud=1:bframes=0:nal-hrd=cbr",
        "-pix_fmt",
        "yuv420p",
        "-f",
        "h264",
    ]);
    let mut avc = Avc::default();
    let mut indexes: Vec<_> = video
        .windows(5)
        .enumerate()
        .filter_map(|(i, b)| (b == [0, 0, 0, 1, 9]).then_some(i))
        .collect();
    indexes.push(video.len());
    let frames: Vec<_> = indexes
        .windows(2)
        .map(|w| {
            assert!(avc.parse(&video[w[0]..w[1]]));
            (avc.key, avc.sample.clone())
        })
        .collect();
    assert_eq!(frames.len(), 120);
    assert!(frames[0].0);
    let dir = scratch("profile");
    let (notes, rx) = bounded(4);
    let stats = Arc::<Counters>::default();
    let mut recorder = Recorder::open(dir.clone(), true, 15, q, stats.clone(), notes).unwrap();
    let start = Instant::now();
    let mut audio = 0u64;
    for frame in 0..3600u64 {
        let (key, bytes) = &frames[frame as usize % 120];
        let us = frame * 1_000_000 / 60;
        if *key {
            recorder.accept(Kind::Config, us, 0, &avc.config).unwrap();
        }
        recorder
            .accept(
                if *key { Kind::Key } else { Kind::Video },
                us,
                16_667,
                bytes,
            )
            .unwrap();
        while audio * 1_000_000 / 48_000 < (frame + 1) * 1_000_000 / 60 {
            recorder
                .accept(
                    Kind::Audio,
                    audio * 1_000_000 / 48_000,
                    21_333,
                    b"\x21\x10\x04\x60\x8c\x1c",
                )
                .unwrap();
            audio += 1024;
        }
    }
    let ingest = start.elapsed();
    assert_eq!(stats.buffered.load(Relaxed), 15);
    stats.save.store(true, Relaxed);
    let movie = recorder.finish().unwrap().unwrap();
    let total = start.elapsed();
    let clip = rx
        .try_iter()
        .find(|name| name.starts_with("Saved Replay-"))
        .unwrap();
    let recording_bytes = dir.join(movie).metadata().unwrap().len();
    let replay_bytes = dir
        .join(clip.strip_prefix("Saved ").unwrap())
        .metadata()
        .unwrap()
        .len();
    eprintln!("60 s writer: {recording_bytes} bytes, replay {replay_bytes} bytes, ingest {ingest:?}, finish + export {:?}, total {total:?}", total - ingest);
    assert!(recording_bytes > 100_000_000 && replay_bytes > 25_000_000);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires local FFmpeg RTMP listeners"]
fn publish_to_two_loopback_servers() {
    use capture_studio::{media::Pipe, rtmp::Endpoint};
    use std::{
        net::TcpListener,
        process::Stdio,
        sync::atomic::AtomicBool,
        thread,
        time::{Duration, Instant},
    };
    let dir = scratch("rtmp");
    let mut sinks = vec![];
    let mut servers = vec![];
    for i in 0..2 {
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let server = format!("rtmp://{addr}/live");
        let path = dir.join(format!("received-{i}.mp4"));
        let log = fs::File::create(dir.join(format!("server-{i}.log"))).unwrap();
        let child = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "debug",
                "-listen",
                "1",
                "-timeout",
                "10",
                "-i",
                &format!("{server}/test-{i}"),
                "-map",
                "0:v:0",
                "-map",
                "0:a:0",
                "-c",
                "copy",
            ])
            .arg(&path)
            .stderr(Stdio::from(log))
            .spawn()
            .unwrap();
        servers.push((child, path));
        let target = Endpoint::new(&server, &format!("test-{i}")).unwrap();
        let (pipe, rx) = Pipe::new(quality().bitrate);
        let stats = pipe.stats.clone();
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            target.publish(quality(), &rx, &stats, &AtomicBool::new(false))
        });
        sinks.push((pipe, handle));
    }
    let start = Instant::now();
    for (p, h) in &sinks {
        while !h.is_finished()
            && !p.stats.live.load(Relaxed)
            && start.elapsed() < Duration::from_secs(8)
        {
            thread::sleep(Duration::from_millis(10));
        }
    }
    if sinks.iter().any(|(p, _)| !p.stats.live.load(Relaxed)) {
        for (c, _) in &mut servers {
            let _ = c.kill();
            let _ = c.wait();
        }
        for (p, h) in sinks {
            drop(p);
            eprintln!("publish {:?}", h.join());
        }
        panic!("RTMP setup failed in {}", dir.display());
    }
    generate(4, |_, kind, us, duration, data| {
        for (pipe, _) in &mut sinks {
            assert!(pipe.send(kind, us, duration, data));
        }
        thread::sleep(Duration::from_millis(2));
    });
    for (p, h) in sinks {
        let counters = p.stats.clone();
        drop(p);
        h.join().unwrap().unwrap();
        assert_eq!(counters.dropped.load(Relaxed), 0);
    }
    for (mut child, path) in servers {
        assert!(child.wait().unwrap().success(), "See {}", dir.display());
        probe(&path, 4.);
        check_sync(&path, 4);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn repair_original_without_replacing_it() {
    let dir = scratch("repair");
    let source = dir.join("Recording-older.mp4");
    let mut original = Vec::new();
    let mut seq = 0;
    generate(8, |_, kind, time, duration, bytes| {
        if kind == Kind::Config {
            if original.is_empty() {
                original = mp4::init(quality(), bytes);
            }
            return;
        }
        seq += 1;
        let h = mp4::header(
            seq,
            time - 9_000_000_000,
            duration,
            bytes.len() as u32,
            kind != Kind::Audio,
            kind == Kind::Key,
        );
        mp4::write(&mut original, &h, bytes).unwrap();
    });
    fs::write(&source, &original).unwrap();
    let new = dir.join(repair(&source).unwrap());
    assert_eq!(fs::read(&source).unwrap(), original);
    let repaired = fs::read(&new).unwrap();
    timeline(&repaired, 8.);
    assert_eq!(&repaired[48..original.len()], &original[48..]);
    probe(&new, 8.);
    can_seek(&new, 6.1);
    fs::write(&source, &original[..original.len() - 1]).unwrap();
    let result = Repair::default().copy(&source).unwrap();
    assert!(result.partial);
    let partial = dir.join(result.name);
    probe(&partial, 8.);
    can_seek(&partial, 7.8);
    assert_eq!(fs::read(&source).unwrap(), &original[..original.len() - 1]);
    assert_eq!(dir.read_dir().unwrap().count(), 3);
    fs::remove_dir_all(dir).unwrap();
}

/// A 26-hour timeline crosses both the video (about 13 h) and audio
/// (about 25 h) 32-bit clocks. Simulate long holds without waiting or
/// writing gigabytes of samples. The microphone comes in 220 ms late.
#[test]
fn long_session_with_late_audio() {
    let dir = scratch("long");
    let (notes, rx) = bounded(1);
    let mut recorder =
        Recorder::open(dir.clone(), true, 0, quality(), Arc::default(), notes).unwrap();
    let hour = 3_600_000_000;
    recorder.accept(Kind::Config, 0, 0, &[1, 2, 3]).unwrap();
    for h in [0, 10, 20, 26] {
        recorder
            .accept(Kind::Key, h * hour, 33_333, &[1, 2, 3])
            .unwrap();
        recorder
            .accept(Kind::Audio, h * hour + 220_000, 21_333, &[4, 5])
            .unwrap();
    }
    recorder.finish().unwrap();
    let bytes = fs::read(dir.join(rx.recv().unwrap().strip_prefix("Saved ").unwrap())).unwrap();
    timeline(&bytes, 26. * 3600. + 0.241333);
    let offset = 32 + u64::from_be_bytes(bytes[40..48].try_into().unwrap()) as usize;
    let moov = &bytes[offset..];
    let track_headers: Vec<_> = moov
        .windows(4)
        .enumerate()
        .filter_map(|(i, v)| (v == b"mdhd").then_some(i))
        .collect();
    assert_eq!(track_headers.len(), 2);
    for (i, frequency, duration) in [
        (track_headers[0], 90_000u32, 26 * 3600 * 90_000u64 + 21_720),
        (track_headers[1], 48_000u32, 26 * 3600 * 48_000u64 + 1_024),
    ] {
        assert_eq!(moov[i + 4], 1);
        assert_eq!(&moov[i + 24..i + 28], &frequency.to_be_bytes());
        assert_eq!(&moov[i + 28..i + 36], &duration.to_be_bytes());
    }
    let edit = moov.windows(4).position(|v| v == b"elst").unwrap();
    assert_eq!(&moov[edit + 12..edit + 16], &220u32.to_be_bytes());
    assert_eq!(&moov[edit + 16..edit + 20], &(-1i32).to_be_bytes());
    fs::remove_dir_all(dir).unwrap();
}

/// Put real H.264 and AAC samples beyond the 32-bit file offset limit in
/// a sparse test movie. Only the test fixture occupies space on disk.
#[cfg(unix)]
#[test]
#[ignore = "requires a sparse filesystem, ffmpeg and ffprobe"]
fn seek_past_four_gibibytes() {
    use std::io::{Read, Seek, SeekFrom};
    let dir = scratch("wide");
    let path = dir.join("sparse.mp4");
    let mut file = fs::File::options()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let table = |name| {
        fs::File::options()
            .create_new(true)
            .read(true)
            .write(true)
            .open(dir.join(name))
            .unwrap()
    };
    let mut index = mp4::Index::new(table("video"), table("audio"));
    let start = 1u64 << 32;
    file.seek(SeekFrom::Start(start)).unwrap();
    index.begin(start as usize);
    let mut avcc = Vec::new();
    let mut seq = 0;
    generate(4, |_, kind, time, duration, bytes| {
        if kind == Kind::Config {
            if avcc.is_empty() {
                avcc.extend_from_slice(bytes);
            }
            return;
        }
        seq += 1;
        let h = mp4::header(
            seq,
            time - 9_000_000_000,
            duration,
            bytes.len() as u32,
            kind != Kind::Audio,
            kind == Kind::Key,
        );
        index.add(&h).unwrap();
        mp4::write(&mut file, &h, bytes).unwrap();
    });
    let pos = file.stream_position().unwrap();
    index.finish(&mut file, quality(), &avcc).unwrap();
    file.seek(SeekFrom::Start(pos)).unwrap();
    let mut tail = vec![];
    file.read_to_end(&mut tail).unwrap();
    assert_eq!(tail.windows(4).filter(|v| *v == b"co64").count(), 2);
    assert!(!tail.windows(4).any(|v| v == b"stco"));
    drop(file);
    probe(&path, 4.);
    can_seek(&path, 3.8);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recover_only_whole_samples_after_interrupted_writes() {
    let dir = scratch("unfinished");
    let source = dir.join("Recording-partial.mp4");
    let mut original = mp4::init(quality(), &[1, 2, 3, 4, 5, 6, 7]);
    let first = original.len();
    let packet = [1u8, 2, 3];
    let key = mp4::header(1, 0, 33_333, 3, true, true);
    mp4::write(&mut original, &key, &packet).unwrap();
    let second = original.len();
    let frame = mp4::header(2, 33_333, 33_333, 3, true, false);
    mp4::write(&mut original, &frame, &packet).unwrap();
    for cut in [first, first + 16, second - 1] {
        fs::write(&source, &original[..cut]).unwrap();
        assert_eq!(
            repair(&source).unwrap_err().kind(),
            std::io::ErrorKind::UnexpectedEof
        );
        assert_eq!(dir.read_dir().unwrap().count(), 1);
    }
    for cut in [
        second + 1,
        second + 19,
        second + mp4::HEADER,
        original.len() - 1,
    ] {
        fs::write(&source, &original[..cut]).unwrap();
        let job = Repair::default();
        let result = job.copy(&source).unwrap();
        assert!(result.partial);
        assert_eq!(job.percent(), 100);
        let path = dir.join(result.name);
        let output = fs::read(&path).unwrap();
        assert_eq!(&output[48..second], &original[48..second]);
        assert_eq!(&output[second + 4..second + 8], b"moov");
        timeline(&output, 0.033333);
        fs::remove_file(path).unwrap();
    }
    original.extend_from_slice(b"\0\0\0\x80moov\0\0\0\x6cmvhd\0\0");
    fs::write(&source, &original).unwrap();
    let result = Repair::default().copy(&source).unwrap();
    assert!(!result.partial);
    timeline(&fs::read(dir.join(result.name)).unwrap(), 0.066666);
    let cancel = Repair::default();
    cancel.cancel();
    assert!(matches!(cancel.copy(&source), Err(e) if e.kind()==std::io::ErrorKind::Interrupted));
    original[second + 23] = 9; // Broken sequence number, no resync or guessed offsets.
    fs::write(&source, &original).unwrap();
    assert_eq!(
        repair(&source).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(dir.read_dir().unwrap().count(), 2);
    fs::remove_dir_all(dir).unwrap();
}
