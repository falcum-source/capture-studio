//! Exercise the session plans without credentials, a display or a GPU.
use capture_studio::{
    codec::Codec,
    live::{Live, Mode},
    media::Counters,
    outputs::{recommended_1440_kbps, Profile, RecordingSet},
    performance::{Encoder, Performance},
    studio::Studio,
};
use std::sync::atomic::Ordering::Relaxed;

fn youtube() -> Studio {
    let mut doc = Studio::default();
    doc.tier = 2;
    let d = &mut doc.outputs.streams[0];
    d.site = 2;
    d.profile = Profile {
        lines: 1440,
        fps: 60,
        kbps: 20_000,
        vertical: false,
        automatic: false,
    };
    doc.normalise();
    doc
}

#[test]
fn legacy_record_while_streaming_cannot_open_a_movie() {
    let mut saved = serde_json::to_value(youtube()).unwrap();
    saved["full"] = true.into();
    saved["outputs"]["streams"][0]
        .as_object_mut()
        .unwrap()
        .remove("codec");
    let mut doc = Studio::read(&saved.to_string(), || panic!());
    doc.outputs.files = RecordingSet::BothCanvases;
    for replay in [0, 1] {
        doc.replay = replay;
        let stream = Mode::Stream.plan(&doc).unwrap();
        assert!(!stream.full);
        assert_eq!(stream.groups().len(), 1);
        assert_eq!(stream.groups()[0].recording, (replay != 0).then_some(0));
        assert_eq!(stream.groups()[0].codec, Codec::H264);
        assert_eq!(stream.groups()[0].quality.bitrate, 20_000_000);
        assert_eq!(Live::new(Mode::Stream, &stream).file_count(), 0);
    }
    assert!(serde_json::to_value(doc).unwrap().get("full").is_none());
}

#[test]
fn change_in_either_order_shares_the_same_format_and_preserves_a_separate_buffer() {
    let mut doc = youtube();
    doc.replay = 2;
    for first in [Mode::Record, Mode::Stream, Mode::Buffer] {
        let start = first.plan(&doc).unwrap();
        let mut live = Live::new(first, &start);
        live.started = true;
        live.seconds = 17;
        live.buffered = 16;
        for mode in [Mode::Record, Mode::Stream] {
            if mode != first {
                live.reconfigure(&live.change(&doc, mode, true).unwrap());
            }
        }
        assert!(live.active(Mode::Stream) && live.active(Mode::Record));
        assert_eq!(live.groups.len(), 1);
        assert!(live.groups[0].same_encoder(&start.groups()[0]));
        assert_eq!(live.groups[0].slots, [0]);
        assert_eq!(live.file_count(), 1);
        assert!(live.change(&doc, Mode::Record, true).is_err());
        for mode in [Mode::Record, Mode::Stream] {
            live.reconfigure(&live.change(&doc, mode, false).unwrap());
            assert!(!live.active(mode));
            assert_eq!(live.groups[0].slots.is_empty(), mode == Mode::Stream);
            assert_eq!(live.file_count(), usize::from(mode == Mode::Stream));
            live.reconfigure(&live.change(&doc, mode, true).unwrap());
        }
        live.reconfigure(&live.change(&doc, Mode::Stream, false).unwrap());
        let last = live.change(&doc, Mode::Record, false);
        if first == Mode::Buffer {
            live.reconfigure(&last.unwrap());
            assert_eq!(live.mode, Mode::Buffer);
            assert_eq!(live.file_count(), 0);
            assert_eq!(live.outputs, 0);
        } else {
            assert!(last.is_err());
        }
        assert_eq!((live.seconds, live.buffered), (17, 16));
    }
}

#[test]
fn local_quality_and_stream_codec_are_independent() {
    let mut doc = youtube();
    doc.outputs.follow = None;
    doc.outputs.record = Profile::suggest(0, 2);
    let stream = Mode::Stream.plan(&doc).unwrap();
    assert_eq!(stream.groups().len(), 1);
    let both = Mode::outputs(&doc, true, true).unwrap().groups();
    assert_eq!(both.len(), 2);
    assert!(!both[0].same_encoder(&both[1]));
    assert_eq!(both[1].quality.bitrate, 32_000_000);
    assert_eq!(
        (
            both[1].quality.width,
            both[1].quality.height,
            both[1].quality.fps
        ),
        (2560, 1440, 60)
    );
    assert_eq!(recommended_1440_kbps(2, Codec::H264), 24_000);

    doc.outputs.follow = Some(0);
    for codec in [Codec::Av1, Codec::Hevc] {
        doc.outputs.streams[0].codec = codec;
        doc.normalise();
        let restored = Studio::read(&serde_json::to_string(&doc).unwrap(), || panic!());
        let groups = Mode::outputs(&restored, true, true).unwrap().groups();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].quality, groups[1].quality);
        assert!(!groups[0].same_encoder(&groups[1]));
        assert_eq!(groups[0].codec, codec);
        assert_eq!(groups[1].codec, Codec::H264);
        assert_eq!(groups[1].recording, Some(0));
        assert!(groups[0].recording.is_none());
        assert_eq!(recommended_1440_kbps(2, codec), 18_000);
    }
    doc.outputs.streams[1] = doc.outputs.streams[0].clone();
    doc.outputs.streams[1].site = 1;
    doc.normalise();
    doc.match_output_quality();
    assert_eq!(doc.outputs.streams[1].codec, Codec::H264);
    assert_eq!(doc.outputs.streams[0].profile.kbps, 20_000);
    let upload = doc.upload_kbps();
    assert_eq!(
        Mode::outputs(&doc, true, true).unwrap().upload_kbps(),
        upload
    );
}

#[test]
fn rejected_second_format_keeps_existing_plan_intact() {
    let mut doc = youtube();
    doc.tier = 0;
    doc.outputs.follow = None;
    doc.normalise();
    let mut live = Live::new(Mode::Stream, &Mode::Stream.plan(&doc).unwrap());
    live.started = true;
    assert!(live.change(&doc, Mode::Record, true).is_err());
    assert_eq!(live.file_count(), 0);
    assert!(live.active(Mode::Stream));
}

#[test]
fn performance_distinguishes_encoded_rate_from_repeats_and_skips() {
    let mut doc = youtube();
    doc.outputs.streams[0].codec = Codec::Hevc;
    let group = &doc.groups()[0];
    let stats = Counters::default();
    stats.frames.store(1199, Relaxed);
    stats.repeated.store(3, Relaxed);
    stats.encoder_late.store(1, Relaxed);
    let report = Performance {
        encoders: vec![Encoder::measure(
            group,
            &stats,
            std::time::Duration::from_secs(20),
        )],
        ..Performance::default()
    }
    .report();
    assert!(report.contains("HEVC 2560×1440 · 59.95 fps average / 60 target"));
    assert!(report.contains("3 repeated inputs"));
    assert!(report.contains("1 late"));
    assert!(report.contains("Full recording off"));
}

#[test]
fn typed_rate_validates_the_destination_and_only_updates_the_draft() {
    use capture_studio::editor::{Action, Editor, Field, Page};
    let mut ui = Editor::new(youtube());
    ui.open(Page::Profile(0));
    ui.action(Action::Automatic, "");
    ui.set_stream_bitrate(&ui.edit_value(Field::Bitrate))
        .unwrap();
    assert!(ui.preview_doc().outputs.streams[0].profile.automatic);
    for value in ["", "x", "499", "50001", "99999999999999"] {
        assert!(ui.set_stream_bitrate(value).is_err());
    }
    ui.set_stream_bitrate("23456").unwrap();
    assert!(!ui.preview_doc().outputs.streams[0].profile.automatic);
    ui.action(Action::Bitrate(1000), "");
    assert_eq!(ui.edit_value(Field::Bitrate), "24456");
    ui.action(Action::Site(1), "");
    assert_eq!(ui.edit_value(Field::Bitrate), "6000");
    assert!(ui.set_stream_bitrate("6001").is_err());
    ui.set_stream_bitrate("500").unwrap();
    ui.action(Action::Open(Page::Output), "");
    assert_eq!(ui.preview_doc().outputs.streams[0].profile.kbps, 500);
    ui.action(Action::Close, "");
    assert_eq!(ui.doc.outputs.streams[0].profile.kbps, 20_000);
}

#[test]
fn destination_form_scales_without_obscuring_video_or_credentials() {
    use capture_studio::{
        draw::Canvas,
        editor::{Action, Editor, Field, Page},
    };
    let mut ui = Editor::new(youtube());
    for (width, height, scale) in [
        (756, 512, 1.),
        (960, 648, 1.),
        (1440, 972, 1.5),
        (1200, 768, 1.5),
        (960, 512, 1.),
    ] {
        let mut canvas = Canvas::new(width, height, scale);
        for site in [2, 3, 1] {
            ui.open(Page::Profile(0));
            ui.action(Action::Site(site), "");
            ui.render(&mut canvas);
            for action in [
                Action::Open(Page::Output),
                Action::Site(1),
                Action::Site(2),
                Action::Site(3),
                Action::Field(Field::Key),
                Action::Field(Field::Bitrate),
                Action::Orientation(false),
                Action::Orientation(true),
                Action::Resolution(720),
                Action::Resolution(1080),
                Action::Fps(60),
                Action::Fps(30),
                Action::Bitrate(-1000),
                Action::Bitrate(1000),
                Action::Automatic,
                Action::Apply,
            ] {
                assert!(ui.area(action).is_some(), "{action:?}");
            }
            assert_eq!(ui.area(Action::Codec(Codec::Av1)).is_some(), site == 2);
            assert_eq!(ui.area(Action::Codec(Codec::Hevc)).is_some(), site == 2);
            assert_eq!(ui.area(Action::Field(Field::Server)).is_some(), site == 3);
            assert_eq!(ui.area(Action::Resolution(1440)).is_some(), site != 1);
            let bounds = canvas.bounds();
            for hit in &ui.hits {
                let r = hit.area;
                assert!(r.x >= 0. && r.y >= 0. && r.r() <= bounds.r() && r.b() <= bounds.b());
                assert_eq!(ui.hit(r.cx(), r.cy()), Some(hit.action));
            }
        }
    }
}

#[test]
fn live_toggles_preserve_unique_record_stream_and_twitch_archive_tracks() {
    let mut doc = youtube();
    doc.outputs.example();
    doc.outputs.streams[0].track = 3;
    doc.outputs.streams[1].track = 0;
    doc.outputs.streams[1].vod = Some(2);
    doc.outputs.streams[2].paused = true;
    doc.outputs.record_track = 5;
    doc.replay = 0;
    doc.normalise();
    let local = Mode::Record.plan(&doc).unwrap();
    let mut live = Live::new(Mode::Record, &local);
    live.started = true;
    assert_eq!(local.audio_track_mask(), 0b100000);
    let both = live.change(&doc, Mode::Stream, true).unwrap();
    assert_eq!(both.audio_track_mask(), 0b101101);
    live.reconfigure(&both);
    let upload = live.change(&doc, Mode::Record, false).unwrap();
    assert_eq!(upload.audio_track_mask(), 0b001101);
    doc.replay = 1;
    let with_replay = Mode::Stream.plan(&doc).unwrap();
    assert_eq!(with_replay.audio_track_mask(), 0b101101);
    assert_eq!(with_replay.groups().len(), upload.groups().len());
}
