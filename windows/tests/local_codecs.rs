//! External encoders are only test fixtures. Exercise the same compressed
//! packets through the live parser, movie writer, replay export and repair.
use capture_studio::{
    codec::{Bitstream, Codec},
    media::{Counters, Kind},
    record::{repair, Recorder},
    studio::Quality,
};
use crossbeam_channel::bounded;
use std::{
    fs,
    path::Path,
    process::Command,
    sync::{atomic::Ordering::Relaxed, Arc},
};

const FPS: usize = 60;
const FRAME_BYTES: usize = 128 * 72 * 3 / 2;

fn run(cmd: &mut Command) -> Vec<u8> {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

// Let the demuxer locate actual packet boundaries in both the elementary
// stream and the MP4. A byte pattern in compressed AV1 is not a delimiter.
fn packets(path: &Path, stream: &str) -> Vec<Vec<u8>> {
    let bytes = fs::read(path).unwrap();
    let json = run(Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            stream,
            "-show_entries",
            "packet=pos,size",
            "-of",
            "json",
        ])
        .arg(path));
    let report: serde_json::Value = serde_json::from_slice(&json).unwrap();
    report["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|packet| {
            let number = |name: &str| packet[name].as_str().unwrap().parse::<usize>().unwrap();
            let start = number("pos");
            bytes[start..start + number("size")].to_vec()
        })
        .collect()
}

fn decode(path: &Path, seek: bool) -> Vec<u8> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-xerror", "-threads", "1"]);
    if seek {
        cmd.args(["-ss", "2.5"]);
    }
    cmd.arg("-i").arg(path).args(["-map", "0:v:0"]);
    if seek {
        cmd.args(["-frames:v", "1"]);
    }
    cmd.args([
        "-threads",
        "1",
        "-fps_mode",
        "passthrough",
        "-pix_fmt",
        "yuv420p",
        "-f",
        "rawvideo",
        "-",
    ]);
    if !seek && path.extension().unwrap() == "mp4" {
        cmd.args(["-map", "0:a:0", "-f", "null", "-"]);
    }
    run(&mut cmd)
}

fn verify(path: &Path, codec: Codec, video: &[Vec<u8>], audio: &[Vec<u8>], pixels: &[u8]) {
    let json = run(Command::new("ffprobe")
        .args(["-v", "error", "-show_streams", "-of", "json"])
        .arg(path));
    let info: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let (v, a) = (&info["streams"][0], &info["streams"][1]);
    let (name, tag) = if codec == Codec::Hevc {
        ("hevc", "hvc1")
    } else {
        ("av1", "av01")
    };
    assert_eq!(v["codec_name"], name);
    assert_eq!(v["codec_tag_string"], tag);
    assert_eq!(v["width"], 128);
    assert_eq!(v["height"], 72);
    assert_eq!(a["codec_name"], "aac");
    assert_eq!(a["sample_rate"], "48000");
    assert_eq!(a["channels"], 2);
    for stream in [v, a] {
        let seconds = stream["duration"].as_str().unwrap().parse::<f64>().unwrap();
        assert!((seconds - video.len() as f64 / FPS as f64).abs() < 0.03);
    }
    assert!(packets(path, "v:0") == video, "altered video in {path:?}");
    assert!(packets(path, "a:0") == audio, "altered AAC in {path:?}");
    assert!(
        decode(path, false) == pixels,
        "decoded frames differ in {path:?}"
    );
    // A seek between keyframes must land on the correct inter frame.
    let at = (2 * FPS + FPS / 2) * FRAME_BYTES;
    assert!(
        decode(path, true) == pixels[at..at + FRAME_BYTES],
        "bad seek in {path:?}"
    );
}

fn exercise(codec: Codec, file: &str, encoder: &[&str]) {
    let dir = std::env::temp_dir().join(format!(
        "capture-{}-{}-{}",
        file,
        std::process::id(),
        getrandom::u64().unwrap()
    ));
    fs::create_dir(&dir).unwrap();
    let raw = dir.join(file);
    let sound = dir.join("sound.aac");
    let generate = |path: &Path, source: &str, options: &[&str]| {
        run(Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", source, "-threads", "1"])
            .args(options)
            .arg(path));
    };
    generate(&raw, "testsrc2=size=128x72:rate=60:duration=9", encoder);
    generate(
        &sound,
        "sine=sample_rate=48000:duration=9",
        &["-ac", "2", "-c:a", "aac", "-b:a", "96k", "-f", "adts"],
    );
    let audio: Vec<_> = packets(&sound, "a:0")
        .into_iter()
        .map(|packet| {
            assert_eq!(packet[1] & 1, 1); // ADTS without CRC
            packet[7..].to_vec()
        })
        .collect();
    let q = Quality {
        width: 128,
        height: 72,
        fps: FPS as u32,
        bitrate: 1_000_000,
        audio: 96_000,
    };
    let stats = Arc::<Counters>::default();
    let (notes, messages) = bounded(4);
    let mut movie =
        Recorder::open_codec(dir.clone(), true, 4, q, codec, stats.clone(), notes.clone()).unwrap();
    let unfinished = dir.join("interrupted");
    let mut interrupted =
        Recorder::open_codec(unfinished.clone(), true, 0, q, codec, Arc::default(), notes).unwrap();
    let mut emit = |kind, time, duration, bytes: &[u8]| {
        for writer in [&mut movie, &mut interrupted] {
            writer
                .accept(kind, 9_000_000_000 + time, duration, bytes)
                .unwrap();
        }
    };
    let mut parser = Bitstream::new(codec);
    let mut video = Vec::new();
    let mut sample = 0;
    let pts = |i: usize| i as u64 * 1_000_000 / FPS as u64;
    let audio_pts = |i: usize| i as u64 * 1024 * 1_000_000 / 48_000;
    for (i, packet) in packets(&raw, "v:0").iter().enumerate() {
        assert!(parser.parse(packet), "invalid packet {i}");
        let (bytes, key) = parser.sample();
        assert_eq!(key, i % FPS == 0);
        if i == 8 * FPS {
            stats.save.store(true, Relaxed);
        }
        if key {
            emit(Kind::Config, pts(i), 0, parser.config());
        }
        let end = pts(i + 1);
        emit(
            if key { Kind::Key } else { Kind::Video },
            pts(i),
            (end - pts(i)) as u32,
            bytes,
        );
        video.push(bytes.to_vec());
        while audio_pts(sample) < end {
            emit(Kind::Audio, audio_pts(sample), 21_333, &audio[sample]);
            sample += 1;
        }
    }
    assert_eq!(video.len(), 9 * FPS);
    let path = dir.join(movie.finish().unwrap().unwrap());
    let replay = messages
        .try_iter()
        .find(|msg| msg.starts_with("Saved Replay-"))
        .unwrap();
    let replay = dir.join(replay.strip_prefix("Saved ").unwrap());
    // Dropping a writer without finish leaves the real fragmented file.
    drop(interrupted);
    let source = fs::read_dir(&unfinished)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let repaired = unfinished.join(repair(&source).unwrap());
    let pixels = decode(&raw, false);
    assert_eq!(pixels.len(), video.len() * FRAME_BYTES);
    for full in [&path, &repaired] {
        verify(full, codec, &video, &audio[..sample], &pixels);
    }
    // The exported ring drops the first four seconds and ends on the key
    // at 8 s. AAC starts on the first complete packet after the cut.
    let audio_index = |s: usize| (s * 48_000).div_ceil(1024);
    verify(
        &replay,
        codec,
        &video[4 * FPS..8 * FPS],
        &audio[audio_index(4)..audio_index(8)],
        &pixels[4 * FPS * FRAME_BYTES..8 * FPS * FRAME_BYTES],
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires ffmpeg with libx265 and ffprobe"]
fn hevc_recording_replay_and_repair() {
    exercise(
        Codec::Hevc,
        "test.hevc",
        &[
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-x265-params",
            "frame-threads=1:pools=none:bframes=0:keyint=60:scenecut=0:open-gop=0:log-level=error",
            "-f",
            "hevc",
        ],
    );
}

#[test]
#[ignore = "requires ffmpeg with libaom-av1 and ffprobe"]
fn av1_recording_replay_and_repair() {
    exercise(
        Codec::Av1,
        "test.obu",
        &[
            "-c:v",
            "libaom-av1",
            "-usage",
            "realtime",
            "-cpu-used",
            "8",
            "-lag-in-frames",
            "0",
            "-g",
            "60",
            "-f",
            "obu",
        ],
    );
}
