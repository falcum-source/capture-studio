//! Windows playback regression check. Generate a real recording, replay and
//! repaired MP4 without a screen, encoder driver, network or external tools.
use capture_studio::{
    media::{Avc, Counters, Kind},
    mp4,
    record::{repair, Recorder},
    studio::Quality,
};
use std::{
    fs,
    path::PathBuf,
    sync::{atomic::Ordering, Arc},
};

struct Movies {
    root: PathBuf,
    files: Vec<PathBuf>,
}
impl Drop for Movies {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn movies() -> Movies {
    // A black 64 x 64 intra frame (SPS, PPS, IDR) and one stereo silence
    // packet generated with FFmpeg's color and anullsrc test filters.
    let black = b"\0\0\0\x01\x67\x42\xc0\x0a\xdc\x42\x6c\x04\x40\x00\x00\x03\x00\x40\x00\x00\x0f\x03\xc4\x89\xe0\
        \0\0\0\x01\x68\xce\x0f\xc8\
        \0\0\0\x01\x65\x88\x84\x3a\x26\x28\x00\x09\x02\xc9\xc9\xc9\xd7\x5d\x75\xd7\x5d\x75\xd7\x5d\x75\xe0";
    let silent = b"\x21\x10\x04\x60\x8c\x1c";
    let q = Quality {
        width: 64,
        height: 64,
        fps: 30,
        bitrate: 250_000,
        audio: 96_000,
    };
    let mut avc = Avc::default();
    assert!(avc.parse(black) && avc.key);
    let mut original = mp4::init(q, &avc.config);
    let root = std::env::temp_dir().join(format!("studio-player-{}", getrandom::u64().unwrap()));
    fs::create_dir(&root).unwrap();
    let mut movies = Movies {
        root,
        files: Vec::new(),
    };
    let (notes, rx) = crossbeam_channel::bounded(4);
    let stats = Arc::<Counters>::default();
    let mut r = Recorder::open(movies.root.clone(), true, 15, q, stats.clone(), notes).unwrap();
    r.accept(Kind::Config, 0, 0, &avc.config).unwrap();
    let mut seq = 0;
    let mut emit = |video, us, duration, bytes: &[u8]| {
        seq += 1;
        r.accept(
            if video { Kind::Key } else { Kind::Audio },
            us,
            duration,
            bytes,
        )
        .unwrap();
        let h = mp4::header(seq, us, duration, bytes.len() as u32, video, video);
        mp4::write(&mut original, &h, bytes).unwrap();
    };
    let mut a = 0u64;
    for frame in 0..240u64 {
        emit(true, frame * 1_000_000 / 30, 33_333, &avc.sample);
        while a * 30 < (frame + 1) * 48_000 {
            emit(false, a * 1_000_000 / 48_000, 21_333, silent);
            a += 1_024;
        }
    }
    stats.save.store(true, Ordering::Relaxed);
    r.finish().unwrap();
    for message in rx.try_iter() {
        movies
            .files
            .push(movies.root.join(message.strip_prefix("Saved ").unwrap()));
    }
    assert_eq!(movies.files.len(), 2);
    let old = movies.root.join("Old recording.mp4");
    fs::write(&old, &original).unwrap();
    movies.files.push(movies.root.join(repair(&old).unwrap()));
    movies
}

#[cfg(windows)]
#[test]
#[ignore = "requires the Windows Media Foundation MPEG-4 reader"]
fn windows_media_foundation_reports_duration_and_seeks() {
    use windows::{
        core::{GUID, HSTRING, PROPVARIANT},
        Win32::{Media::MediaFoundation::*, System::WinRT::*},
    };
    let movies = movies();
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).unwrap();
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        let source = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        for path in &movies.files {
            let reader =
                MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).unwrap();
            let duration = reader
                .GetPresentationAttribute(source, &MF_PD_DURATION)
                .unwrap();
            let length = u64::try_from(&duration).unwrap();
            eprintln!("{}: {length} ticks", path.display());
            assert!(length.abs_diff(80_000_000) < 500_000);
            let capabilities = reader
                .GetPresentationAttribute(source, &MF_SOURCE_READER_MEDIASOURCE_CHARACTERISTICS)
                .unwrap();
            assert_ne!(
                u32::try_from(&capabilities).unwrap() & MFMEDIASOURCE_CAN_SEEK.0 as u32,
                0
            );
            // Some readers expose decoded audio and video as their native
            // types. The timeline must work with either reader contract.
            for (stream, expected) in [(video, MFMediaType_Video), (audio, MFMediaType_Audio)] {
                let t = reader.GetNativeMediaType(stream, 0).unwrap();
                assert_eq!(t.GetGUID(&MF_MT_MAJOR_TYPE).unwrap(), expected);
            }
            reader.SetStreamSelection(audio, false).unwrap();
            for point in [40_000_000i64, 77_000_000, 10_000_000] {
                reader
                    .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(point))
                    .unwrap();
                let mut times = Vec::new();
                for _ in 0..8 {
                    let mut flags = 0;
                    let mut time = 0;
                    let mut sample = None;
                    reader
                        .ReadSample(
                            video,
                            0,
                            None,
                            Some(&mut flags),
                            Some(&mut time),
                            Some(&mut sample),
                        )
                        .unwrap();
                    assert_eq!(
                        flags
                            & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32,
                        0
                    );
                    if let Some(sample) = sample {
                        assert!(sample.GetTotalLength().unwrap() > 0);
                        times.push(time);
                        if times.len() == 2 {
                            break;
                        }
                    }
                }
                eprintln!("Seek {point}: {times:?}");
                assert_eq!(times.len(), 2);
                assert!(
                    times[0].abs_diff(point) < 1_000_000,
                    "seek to {point} returned {times:?}"
                );
                assert!(times[1] > times[0]);
            }
        }
        MFShutdown().unwrap();
        RoUninitialize();
    }
}

#[cfg(not(windows))]
#[test]
#[ignore = "requires ffmpeg"]
fn verify_windows_playback_fixture() {
    let movies = movies();
    for path in &movies.files {
        let output = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-xerror", "-i"])
            .arg(path)
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
