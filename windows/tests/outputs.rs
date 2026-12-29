//! Exercise the session plans without credentials, a display or a GPU.
use capture_studio::{
    codec::Codec,
    live::{Live, Mode},
    media::Counters,
    outputs::{recommended_1440_kbps, Group, Profile, RecordingSet},
    performance::{Encoder, Performance},
    studio::{Studio, TIKTOK},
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
    saved["outputs"]
        .as_object_mut()
        .unwrap()
        .remove("record_codec");
    saved["outputs"]["streams"][0]
        .as_object_mut()
        .unwrap()
        .remove("codec");
    let mut doc = Studio::read(&saved.to_string(), || panic!());
    assert_eq!(doc.outputs.record_codec, Codec::H264);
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
    // The tightest tier only admits one video session. Starting either
    // consumer must never require a second encoder for a followed output.
    doc.tier = 0;
    doc.outputs.record_track = 3;
    for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
        doc.outputs.streams[0].codec = codec;
        for first in [Mode::Record, Mode::Stream, Mode::Buffer] {
            let start = first.plan(&doc).unwrap();
            assert_eq!(start.groups().len(), 1);
            assert_eq!(start.groups()[0].codec, codec);
            assert_eq!(start.outputs.local_codec(), codec);
            if first != Mode::Stream {
                assert!(start.outputs.active().next().is_none());
            }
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
                assert_eq!(live.groups.len(), 1);
                assert!(live.groups[0].same_encoder(&start.groups()[0]));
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
}

#[test]
fn attaching_a_file_keeps_the_video_scene_but_changing_stream_visibility_refreshes_it() {
    let mut doc = youtube();
    doc.outputs.streams[0].codec = Codec::Av1;
    doc.replay = 0;
    let stream = Mode::Stream.plan(&doc).unwrap().groups();
    let both = Mode::outputs(&doc, true, true).unwrap().groups();
    assert_ne!(stream, both);
    assert!(Group::same_video_outputs(&stream, &both));
    assert!(Group::same_video_outputs(&both, &stream));
    let local = Mode::Record.plan(&doc).unwrap().groups();
    assert!(!Group::same_video_outputs(&local, &both));
    doc.outputs.streams[0].codec = Codec::Hevc;
    let different = Mode::Stream.plan(&doc).unwrap().groups();
    assert!(!Group::same_video_outputs(&stream, &different));
    doc.outputs.follow = None;
    let extra = Mode::outputs(&doc, true, true).unwrap().groups();
    assert!(!Group::same_video_outputs(&different, &extra));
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
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].codec, codec);
        assert_eq!(groups[0].recording, Some(0));
        assert_eq!(groups[0].slots, [0]);
        // A custom recording with the same quality but a different codec
        // needs its own session. The previous custom preference survives.
        let mut custom = restored;
        custom.outputs.follow = None;
        custom.outputs.record = custom.outputs.streams[0].profile;
        let groups = Mode::outputs(&custom, true, true).unwrap().groups();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].quality, groups[1].quality);
        assert!(!groups[0].same_encoder(&groups[1]));
        assert_eq!(groups[0].codec, codec);
        assert_eq!(groups[1].codec, Codec::H264);
        assert_eq!(groups[1].recording, Some(0));
        assert!(groups[0].recording.is_none());
        assert_eq!(recommended_1440_kbps(2, codec), 18_000);
        custom.outputs.record_codec = codec;
        custom.replay = 1;
        let saved = Studio::read(&serde_json::to_string(&custom).unwrap(), || panic!());
        assert_eq!(saved.outputs.local_codec(), codec);
        assert_eq!(saved.groups().len(), 1);
        assert_eq!(Mode::Buffer.plan(&saved).unwrap().groups()[0].codec, codec);
        custom.outputs.record.kbps = 25_000;
        assert_eq!(custom.groups().len(), 2);
        custom.match_output_quality();
        assert_eq!(custom.outputs.record.kbps, 20_000);
        assert_eq!(custom.groups().len(), 1);
        assert_eq!(custom.groups()[0].codec, codec);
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
    stats.sent.store(40_000_000, Relaxed);
    stats.keyframes.store(10, Relaxed);
    stats.upload_budget.store(16_000_000, Relaxed);
    stats.requested_bps.store(14_000_000, Relaxed);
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
    assert!(report.contains("10 keyframes"));
    assert!(report.contains("16000 kbps average · 20000 kbps target · 14000 kbps requested"));
    assert!(report.contains("Video upload budget · 16000 kbps"));
    assert!(report.contains("1 late"));
    assert!(report.contains("Full recording off"));
}

#[test]
fn performance_prioritises_heat_then_upload_then_encoder_stalls() {
    let mut p = Performance {
        hot: true,
        ..Default::default()
    };
    let mut group = youtube().groups().remove(0);
    let stats = Counters::default();
    stats.encoder_busy.store(8, Relaxed);
    stats.upload_budget.store(16_000_000, Relaxed);
    p.encoders
        .push(Encoder::measure(&group, &stats, Default::default()));
    assert!(p.guidance().contains("Heat"));
    p.hot = false;
    assert!(p.guidance().contains("Upload slowed"));
    group.slots.clear();
    p.encoders[0] = Encoder::measure(&group, &stats, Default::default());
    assert!(p.guidance().contains("falling behind"));
    assert!(!p.report().contains("upload budget"));
    p.encoders[0].busy = 0;
    p.encoders[0].requested_kbps = 14_000;
    assert!(p.guidance().contains("burst"));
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
fn twitch_motion_preserves_routing_and_saves_exact_dimensions() {
    use capture_studio::editor::{Action, Editor, Field, Page};
    for (tier, width, height, fps, kbps) in [
        (0, 1280, 720, 30, 4000),
        (1, 1280, 720, 60, 6000),
        (2, 1664, 936, 60, 6000),
    ] {
        let mut doc = Studio::read("", || tier);
        let d = &mut doc.outputs.streams[1];
        d.site = 1;
        d.vod = Some(2);
        d.delay_seconds = 10;
        d.key_id = Some(42);
        d.profile.vertical = true;
        doc.normalise();
        let mut ui = Editor::new(doc);
        ui.open(Page::Profile(1));
        ui.set_stream_bitrate("1750").unwrap();
        ui.action(Action::TwitchMotion, "");
        assert_eq!(ui.edit_value(Field::Bitrate), kbps.to_string());
        let mut expected = ui.doc.outputs.clone();
        expected.streams[1].profile = Profile::twitch_motion(tier, true);
        assert_eq!(ui.preview_doc().outputs, expected);
        let restored = Studio::read(
            &serde_json::to_string(ui.preview_doc()).unwrap(),
            || panic!(),
        );
        assert_eq!(restored.outputs, expected);
        let groups = Mode::outputs(&restored, true, true).unwrap().groups();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].codec, Codec::H264);
        assert_eq!(groups[0].recording, Some(0));
        let q = groups[0].quality;
        assert_eq!(
            (q.width, q.height, q.fps, q.bitrate),
            (height, width, fps, kbps * 1000)
        );
        ui.action(Action::Close, "");
        assert!(ui.doc.outputs.streams[1].profile.automatic);
    }
}

#[test]
fn twitch_text_preserves_the_destination_and_shares_with_following_files() {
    use capture_studio::editor::{Action, Editor, Page};
    for (tier, lines) in [(0, 720), (1, 1080), (2, 1080)] {
        let mut doc = Studio::read("", || tier);
        let d = &mut doc.outputs.streams[1];
        d.site = 1;
        d.vod = Some(2);
        d.delay_seconds = 30;
        d.key_id = Some(12);
        d.profile.vertical = true;
        doc.normalise();
        let mut ui = Editor::new(doc);
        ui.open(Page::Profile(1));
        ui.action(Action::TwitchDetail, "");
        let mut expected = ui.doc.outputs.clone();
        expected.streams[1].profile = Profile {
            lines,
            fps: 30,
            kbps: 6000,
            vertical: true,
            automatic: false,
        };
        assert_eq!(ui.preview_doc().outputs, expected);
        let restored = Studio::read(
            &serde_json::to_string(ui.preview_doc()).unwrap(),
            || panic!(),
        );
        assert_eq!(restored.outputs, expected);
        let groups = Mode::outputs(&restored, true, true).unwrap().groups();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].quality.width, lines);
        assert_eq!(groups[0].recording, Some(0));
    }
}

#[test]
fn youtube_suggestions_are_explicit_and_follow_codec_resolution_and_cadence() {
    use capture_studio::editor::{Action, Editor, Page};
    let mut ui = Editor::new(youtube());
    ui.open(Page::Profile(0));
    for (lines, fps, avc, efficient) in [
        (720, 30, 4000, 3000),
        (720, 60, 6000, 5000),
        (936, 30, 8000, 6000),
        (936, 60, 10_000, 8000),
        (1080, 30, 10_000, 8000),
        (1080, 60, 12_000, 10_000),
        (1440, 30, 15_000, 12_000),
        (1440, 60, 24_000, 18_000),
    ] {
        for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
            ui.set_stream_bitrate("4321").unwrap();
            ui.action(Action::Codec(codec), "");
            ui.action(Action::Resolution(lines), "");
            ui.action(Action::Fps(fps), "");
            let mut expected = ui.preview_doc().outputs.clone();
            assert_eq!(expected.streams[0].profile.kbps, 4321);
            expected.streams[0].profile.kbps = if codec == Codec::H264 { avc } else { efficient };
            ui.action(Action::SuggestedBitrate, "");
            assert_eq!(ui.preview_doc().outputs, expected);
        }
    }
    ui.action(Action::Close, "");
    assert_eq!(ui.doc.outputs, youtube().outputs);
}

#[test]
fn twitch_automatic_and_manual_profiles_stay_independent() {
    let mut doc = Studio::read("", || 2);
    doc.outputs.streams[0].site = 1;
    doc.outputs.streams[1].site = 2;
    doc.normalise();
    let q = doc.quality();
    assert_eq!(
        (q.width, q.height, q.fps, q.bitrate),
        (1664, 936, 60, 6_000_000)
    );
    assert_eq!(doc.outputs.streams[1].profile.kbps, 12_000);
    doc.match_output_quality();
    doc.normalise();
    assert_eq!(doc.groups().len(), 1);
    assert_eq!(doc.outputs.streams[1].profile.lines, 936);
    let p = &mut doc.outputs.streams[0].profile;
    p.automatic = false;
    p.lines = 1080;
    p.kbps = 4800;
    let saved = Studio::read(&serde_json::to_string(&doc).unwrap(), || panic!());
    assert_eq!(saved.outputs, doc.outputs);
    assert_eq!(saved.groups().len(), 2);
}

#[test]
fn upgrading_a_shared_twitch_encoder_does_not_open_an_extra_session() {
    let mut doc = Studio::read("", || 2);
    doc.outputs.streams[0].site = 1;
    let old = Profile {
        lines: 1080,
        fps: 60,
        kbps: 6000,
        vertical: false,
        automatic: true,
    };
    doc.outputs.streams[0].profile = old;
    let upgrade = |doc: &Studio| Studio::read(&serde_json::to_string(doc).unwrap(), || panic!());
    assert_eq!(upgrade(&doc).quality().height, 936);
    doc.outputs.streams[1].site = 2;
    doc.outputs.streams[1].profile = Profile {
        automatic: false,
        ..old
    };
    let shared = upgrade(&doc);
    assert_eq!(shared.groups().len(), 1);
    assert_eq!(shared.quality().height, 1080);
    doc.outputs.streams[1].codec = Codec::Hevc;
    assert_eq!(upgrade(&doc).quality().height, 936);
    doc.outputs.streams[1].paused = true;
    doc.outputs.follow = None;
    doc.outputs.record = Profile {
        automatic: false,
        ..old
    };
    assert_eq!(
        Mode::outputs(&upgrade(&doc), true, true)
            .unwrap()
            .groups()
            .len(),
        1
    );
    doc.outputs.record.vertical = true;
    assert_eq!(upgrade(&doc).quality().height, 936);
}

#[test]
fn tiktok_defaults_keep_the_canvas_and_allow_one_encoder_for_other_outputs() {
    use capture_studio::check::{check, Hardware};
    for (tier, kbps) in [(0, 2500), (1, 3000), (2, 3000)] {
        let mut doc = Studio::read("", || tier);
        doc.outputs.streams[0].site = TIKTOK;
        doc.outputs.streams[0].profile.vertical = true;
        doc.normalise();
        let p = doc.outputs.streams[0].profile;
        assert_eq!((p.lines, p.fps, p.kbps), (720, 30, kbps));
        assert!(p.vertical && p.automatic && doc.vertical);
        assert_eq!(doc.outputs.summary(), "TikTok LIVE");
        assert_eq!(Mode::outputs(&doc, true, true).unwrap().groups().len(), 1);
    }
    let mut doc = youtube();
    doc.outputs.streams[1].site = TIKTOK;
    doc.outputs.streams[2].site = 1;
    doc.normalise();
    let gpu = Hardware {
        ram_mb: 16384,
        cores: 8,
        vram_mb: 8192,
        encoder: "Hardware".into(),
        ..Default::default()
    };
    let candidate = check(gpu, &doc, |groups| groups.len() == 1)
        .suggestion
        .unwrap();
    assert_eq!(candidate.tier, 2);
    doc.outputs = candidate.outputs;
    doc.normalise();
    assert_eq!(doc.groups().len(), 1);
    assert_eq!(doc.groups()[0].slots, [0, 1, 2]);
    assert_eq!(doc.quality().fps, 30);
    assert_eq!(doc.quality().bitrate, 3_000_000);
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
        for site in [2, 3, TIKTOK, 1] {
            ui.open(Page::Profile(0));
            ui.action(Action::Site(site), "");
            ui.render(&mut canvas);
            for action in [
                Action::Open(Page::Output),
                Action::Site(1),
                Action::Site(2),
                Action::Site(3),
                Action::Site(TIKTOK),
                Action::Field(Field::Key),
                Action::Field(Field::Bitrate),
                Action::Field(Field::StreamDelay),
                Action::StreamDelay(0),
                Action::StreamDelay(10),
                Action::StreamDelay(30),
                Action::StreamDelay(60),
                Action::Orientation(false),
                Action::Orientation(true),
                Action::Resolution(720),
                Action::Resolution(936),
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
            assert_eq!(
                ui.area(Action::Field(Field::Server)).is_some(),
                matches!(site, 3 | TIKTOK)
            );
            assert_eq!(
                ui.area(Action::OpenTikTokLiveCenter).is_some(),
                site == TIKTOK
            );
            assert_eq!(
                ui.area(Action::Resolution(1440)).is_some(),
                !matches!(site, 1 | TIKTOK)
            );
            assert_eq!(ui.area(Action::TwitchMotion).is_some(), site == 1);
            assert_eq!(ui.area(Action::TwitchDetail).is_some(), site == 1);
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

#[test]
fn multi_file_recording_keeps_the_codec_per_format_and_replay_uses_file_zero() {
    let mut doc = youtube();
    doc.outputs.streams[0].codec = Codec::Av1;
    doc.outputs.streams[1] = doc.outputs.streams[0].clone();
    doc.outputs.streams[1].codec = Codec::Hevc;
    doc.outputs.streams[2] = doc.outputs.streams[0].clone();
    doc.outputs.files = RecordingSet::EachFormat;
    doc.outputs.follow = Some(1);
    doc.replay = 2;
    doc.normalise();
    let both = Mode::outputs(&doc, true, true).unwrap().groups();
    assert_eq!(both.len(), 2);
    assert_eq!(both[0].slots, [0, 2]);
    assert_eq!(both[0].recording, Some(1));
    assert_eq!(both[1].recording, Some(0));
    let local = Mode::Record.plan(&doc).unwrap();
    let groups = local.groups();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].codec, Codec::Hevc);
    assert_eq!(groups[1].codec, Codec::Av1);
    assert!(groups.iter().all(|g| g.slots.is_empty()));
    let ring = Mode::Buffer.plan(&doc).unwrap().groups();
    assert_eq!(ring, groups[..1]);
    doc.outputs.files = RecordingSet::BothCanvases;
    let dual = Mode::Record.plan(&doc).unwrap().groups();
    assert_eq!(dual.len(), 2);
    assert!(dual.iter().all(|g| g.codec == Codec::Hevc));
    doc.outputs.streams[2].profile.vertical = true;
    let dual = Mode::Record.plan(&doc).unwrap().groups();
    assert_eq!(dual[1].codec, Codec::Av1);
    assert!(dual[1].quality.height > dual[1].quality.width);
}

#[test]
fn pc_check_matches_a_custom_recording_only_to_the_right_codec() {
    use capture_studio::check::{check, Hardware};
    let mut doc = youtube();
    doc.outputs.streams[0].codec = Codec::Av1;
    doc.outputs.follow = None;
    doc.outputs.record_codec = Codec::Av1;
    doc.outputs.record = Profile::suggest(0, 2);
    doc.normalise();
    let gpu = Hardware {
        ram_mb: 16384,
        cores: 8,
        vram_mb: 8192,
        encoder: "Hardware".into(),
        ..Default::default()
    };
    let supports = |groups: &[capture_studio::outputs::Group]| {
        groups.len() == 1 && groups[0].codec == Codec::Av1
    };
    let report = check(gpu.clone(), &doc, supports);
    assert!(!report.current_passed);
    let suggested = report.suggestion.unwrap();
    assert_eq!(suggested.sessions, 1);
    assert_eq!(suggested.outputs.followed(), Some(0));
    assert_eq!(suggested.outputs.local_codec(), Codec::Av1);
    doc.outputs.record_codec = Codec::Hevc;
    assert!(check(gpu, &doc, supports).suggestion.is_none());
}

#[test]
fn delay_is_saved_per_destination_and_never_changes_the_encoder_or_local_files() {
    use capture_studio::editor::{Action, Editor, Field, Page};
    let mut doc = youtube();
    doc.outputs.streams[1] = doc.outputs.streams[0].clone();
    let mut legacy = serde_json::to_value(&doc).unwrap();
    legacy["outputs"]["streams"][0]
        .as_object_mut()
        .unwrap()
        .remove("delay_seconds");
    let mut ui = Editor::new(Studio::read(&legacy.to_string(), || panic!()));
    ui.open(Page::Profile(0));
    assert_eq!(ui.edit_value(Field::StreamDelay), "0");
    ui.action(Action::StreamDelay(30), "");
    for value in ["", "-1", "3.5", "601", "1:30", "99999999999"] {
        assert!(ui.set_stream_delay(value).is_err());
        assert_eq!(ui.edit_value(Field::StreamDelay), "30");
    }
    ui.set_stream_delay("47").unwrap();
    ui.action(Action::Open(Page::Output), "");
    ui.action(Action::Open(Page::Profile(1)), "");
    assert_eq!(ui.edit_value(Field::StreamDelay), "0");
    ui.set_stream_delay("600").unwrap();
    let saved = Studio::read(
        &serde_json::to_string(ui.preview_doc()).unwrap(),
        || panic!(),
    );
    assert_eq!(
        saved.outputs.streams.each_ref().map(|d| d.delay_seconds),
        [47, 600, 0]
    );
    assert_eq!(saved.groups(), doc.groups());
    assert_eq!(
        saved.outputs.recording_formats(),
        doc.outputs.recording_formats()
    );
    assert_eq!(
        Mode::Record.plan(&saved).unwrap().outputs.active().count(),
        0
    );
    ui.action(Action::StreamDelay(0), "");
    assert_eq!(ui.edit_value(Field::StreamDelay), "0");
    ui.action(Action::Close, "");
    assert_eq!(ui.doc.outputs.streams[0].delay_seconds, 0);
}

#[test]
fn buffered_destinations_are_not_counted_as_live_until_connected() {
    let mut doc = youtube();
    doc.outputs.streams[1] = doc.outputs.streams[0].clone();
    let mut live = Live::new(Mode::Stream, &doc);
    live.started = true;
    let mut report = Performance::default();
    for target in &mut report.targets[..2] {
        target.active = true;
        target.delay_left = 30;
        target.kbps = 9000;
    }
    live.update_outputs(&report);
    assert_eq!(
        (live.label(), live.connected, live.kbps),
        ("Buffering delay", 0, 0)
    );
    report.targets[0].delay_left = 0;
    report.targets[0].connected = true;
    live.update_outputs(&report);
    assert_eq!(
        (live.label(), live.connected, live.kbps, live.delay_left),
        ("Live", 1, 9000, 30)
    );
    report.targets[1].delay_left = 0;
    report.targets[1].connected = true;
    live.update_outputs(&report);
    assert_eq!((live.connected, live.kbps, live.delay_left), (2, 18000, 0));
}

#[test]
fn saving_settings_never_retargets_or_reformats_an_open_output() {
    let mut doc = youtube();
    doc.replay = 2;
    let start = Mode::Stream.plan(&doc).unwrap();
    let mut live = Live::new(Mode::Stream, &start);
    live.started = true;
    live.reconfigure(&live.change(&doc, Mode::Record, true).unwrap());
    let groups = live.groups.clone();
    doc.outputs.streams[0].site = 1;
    doc.outputs.streams[0].delay_seconds = 30;
    doc.outputs.streams[0].track = 3;
    doc.outputs.streams[0].profile.lines = 720;
    doc.outputs.record_track = 1;
    doc.tier = 0;
    doc.replay = 1;
    let edit = live.settings(&doc).unwrap();
    assert!(live.subscriptions_changed(&edit));
    assert_eq!(edit.groups(), groups);
    assert_eq!(edit.outputs.streams, start.outputs.streams);
    assert_eq!(edit.outputs.record_track, 1);
    live.reconfigure(&edit);
    assert_eq!(live.replay, 1);
    let local = live.change(&doc, Mode::Stream, false).unwrap();
    assert_eq!(local.outputs.active().count(), 0);
    assert_eq!(local.outputs.local(), start.outputs.local());
    assert_eq!(local.groups()[0].quality, groups[0].quality);
    live.reconfigure(&local);
    let both = live.change(&doc, Mode::Stream, true).unwrap();
    assert_eq!(both.outputs.streams, doc.outputs.streams);
    assert_eq!(both.outputs.local(), start.outputs.local());
    assert_eq!(both.groups().len(), 2);
}

#[test]
fn changing_replay_and_audio_does_not_start_a_saved_destination() {
    let mut doc = youtube();
    let mut live = Live::new(Mode::Record, &Mode::Record.plan(&doc).unwrap());
    live.started = true;
    let q = live.groups[0].quality;
    for replay in [1, 3, 0] {
        doc.replay = replay;
        doc.outputs.record_track = 2;
        let next = live.settings(&doc).unwrap();
        assert_eq!(next.outputs.active().count(), 0);
        assert_eq!(next.audio_track_mask(), 4);
        live.reconfigure(&next);
        assert_eq!(live.replay, replay);
        assert!(live.full);
        assert_eq!(live.groups[0].quality, q);
    }
    doc.replay = 2;
    let mut buffer = Live::new(Mode::Buffer, &Mode::Buffer.plan(&doc).unwrap());
    doc.replay = 0;
    assert_eq!(buffer.settings(&doc).unwrap().replay, 2);
    buffer.started = true;
    doc.outputs.files = RecordingSet::BothCanvases;
    let both = buffer.change(&doc, Mode::Record, true).unwrap();
    assert_eq!(both.groups().len(), 2);
    buffer.reconfigure(&both);
    buffer.reconfigure(&buffer.settings(&doc).unwrap());
    assert_eq!(buffer.replay, 0);
    assert!(!buffer.active(Mode::Buffer));
    assert!(buffer.full);
}
