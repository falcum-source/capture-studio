use capture_studio::{
    draw::Canvas,
    editor::{Action, AudioEndpoint, Editor, Effect, Page},
    live::{Live, Mode},
    outputs::RECORDING,
    sound::{
        routing::{Application, Input, Mixes, ProcessTree, Routing, MAX_APPS, TRACKS},
        Mixer, Routes, Settings, SAMPLES,
    },
    studio::Studio,
};

#[test]
fn live_music_and_clean_archive_share_game_voice_and_clock() {
    let mut mixes = Mixes::new(&[0, 1, 4, 5]);
    let mut game = Mixer::default();
    let mut music = Mixer::default();
    let mut mic = Mixer::default();
    let mut s = Settings {
        mic: true,
        device: true,
        gains: [50, 25],
        ..Default::default()
    };
    let stereo = std::array::from_fn(|i| if i % 2 == 0 { 400 } else { -600 });
    assert_eq!(game.route_device(stereo, s, 0b11, &mut mixes), 300);
    music.route_device([2000; SAMPLES], s, 0b1, &mut mixes);
    mic.route_mic([4000; SAMPLES], s, 0b10011, &mut mixes, |voice| {
        assert_eq!(voice, &[1000; SAMPLES]);
    });
    mixes.add(0b11, &[75; SAMPLES], 100);
    let mut out = mixes.drain();
    for (track, pair) in [
        (0, [2275, 1775]),
        (1, [1275, 775]),
        (4, [1000, 1000]),
        (5, [0, 0]),
    ] {
        let (id, pcm) = out.next().unwrap();
        assert_eq!(id, track);
        assert!(pcm.as_chunks::<2>().0.iter().all(|p| *p == pair));
    }
    assert!(out.next().is_none());
    drop(out);
    s.mic = false;
    s.device = false;
    mic.route_mic([999; SAMPLES], s, 0xff, &mut mixes, |_| panic!());
    music.route_device([999; SAMPLES], s, 0xff, &mut mixes);
    assert!(mixes.drain().all(|(_, pcm)| pcm == [0; SAMPLES]));
    for sample in [32000, 32000, -32000] {
        mixes.add(0b11, &[sample; SAMPLES], 100);
    }
    mixes.add(0b10, &[2000; SAMPLES], 100);
    let mut out = mixes.drain();
    assert_eq!(out.next().unwrap().1, [32000; SAMPLES]);
    assert_eq!(out.next().unwrap().1, [i16::MAX; SAMPLES]);
}

#[test]
fn legacy_defaults_and_invalid_track_numbers() {
    let mut doc = Studio::read(
        r#"{"device":true,"mic":true,"outputs":{"streams":[{"site":1},{},{}]}}"#,
        || panic!(),
    );
    assert_eq!(doc.routing, Routing::default());
    assert_eq!(doc.active_audio_tracks().collect::<Vec<_>>(), [0]);
    assert_eq!(doc.outputs.streams[0].vod_track(), None);
    assert_eq!(Routes::from_studio(&doc, 123).pid, 123);
    doc.routing.apps_only = true;
    doc.routing.apps = vec![
        Application {
            path: "game.exe".into(),
            tracks: 255,
        },
        Application {
            path: "GAME.exe".into(),
            tracks: 0,
        },
        Application {
            path: "".into(),
            tracks: 255,
        },
    ];
    doc.outputs.streams[0].track = TRACKS;
    doc.outputs.streams[0].vod = Some(88);
    doc.outputs.record_track = 87;
    doc.normalise();
    assert_eq!(doc.routing.apps.len(), 1);
    assert_eq!(doc.routing.apps[0].tracks, 63);
    assert_eq!(doc.outputs.streams[0].vod, None);
    assert_eq!(doc.active_audio_tracks().collect::<Vec<_>>(), [0]);
    doc.routing.apps.clear();
    let routes = Routes::from_studio(&doc, 123);
    assert!(routes.routing.apps_only && routes.routing.apps.is_empty());
    assert!(!routes.selected_app);
}

#[test]
fn only_subscribed_tracks_are_encoded_and_vod_counts_against_upload() {
    let mut doc = Studio::default();
    doc.tier = 1;
    doc.outputs.example();
    doc.normalise();
    doc.full = false;
    doc.outputs.record_track = 5;
    let groups = doc.groups();
    let upload = doc.upload_kbps();
    doc.outputs.streams[0].track = 3;
    doc.outputs.streams[1].vod = Some(3);
    doc.outputs.streams[2].track = 4;
    doc.outputs.streams[0].vod = Some(1);
    doc.normalise();
    assert_eq!(doc.groups(), groups);
    assert_eq!(doc.outputs.streams[0].vod, None);
    assert_eq!(doc.upload_kbps(), upload + 160);
    assert_eq!(doc.active_audio_tracks().collect::<Vec<_>>(), [0, 3, 4]);
    doc.outputs.streams[2].paused = true;
    doc.replay = 1;
    assert_eq!(doc.active_audio_tracks().collect::<Vec<_>>(), [0, 3, 5]);
    for mode in [Mode::Record, Mode::Buffer] {
        let local = mode.plan(&doc).unwrap();
        assert_eq!(local.active_audio_tracks().collect::<Vec<_>>(), [5]);
        assert_eq!(local.upload_kbps(), 0);
    }
    doc.outputs.streams[1].vod = Some(0);
    doc.normalise();
    assert_eq!(doc.outputs.streams[1].vod, None);
}

#[test]
fn process_tree_collapses_helpers_and_avoids_overlapping_apps_and_self() {
    let mut tree = ProcessTree::default();
    for (pid, parent, app) in [
        (1, 0, Some(0)),
        (2, 1, None),
        (3, 2, Some(1)),
        (4, 3, Some(1)),
        (5, 0, Some(2)),
        (6, 5, None),
        (7, 0, Some(1)),
        (8, 0, Some(3)),
        (9, 8, None),
    ] {
        tree.insert(pid, parent, app);
    }
    // A selected launcher (1) would pick up 3. Our own launcher (8) would pick up 9.
    assert_eq!(tree.roots(9), [(1, 3), (2, 5), (1, 7)]);
}

fn click(ui: &mut Editor, c: &mut Canvas, action: Action) {
    ui.render(c);
    let r = ui
        .area(action)
        .unwrap_or_else(|| panic!("missing {action:?}"));
    assert!(r.x >= 0. && r.r() <= 756. && r.y >= 0. && r.b() <= 512.);
    assert_eq!(ui.hit(r.cx(), r.cy()), Some(action));
    assert_ne!(ui.action(action, ""), Effect::None);
}

#[test]
fn app_picker_track_grid_twitch_and_disk_survive_restart_and_cancel() {
    use Action::*;
    let mut doc = Studio::default();
    for d in &mut doc.outputs.streams {
        d.site = 1;
    }
    let mut ui = Editor::new(doc);
    let mut c = Canvas::new(756, 512, 1.);
    ui.open(Page::Audio);
    ui.set_audio_apps(
        (0..8)
            .map(|i| format!(r"C:\Program Files\App{i}.exe"))
            .collect(),
    );
    click(&mut ui, &mut c, AudioList(AudioEndpoint::Apps));
    assert_eq!(ui.action(AudioPick(7), ""), Effect::None);
    for i in 0..5 {
        click(&mut ui, &mut c, AudioPick(i));
    }
    for action in [
        AudioMore(true),
        AudioPick(7),
        AudioBack,
        AudioTab(2),
        InputTrack(Input::Microphone, 1),
        InputTrack(Input::App(0), 1),
        InputTrack(Input::App(5), 5),
        InputTrack(Input::Alerts, 5),
        AudioTab(3),
        VodTrack(0, Some(1)),
        OutputTrack(1, 2),
        VodTrack(1, Some(3)),
        OutputTrack(2, 5),
        VodTrack(2, Some(4)),
        OutputTrack(RECORDING, 1),
    ] {
        click(&mut ui, &mut c, action);
    }
    ui.render(&mut c);
    assert!(ui.area(VodTrack(0, Some(0))).is_none());
    assert!(ui.area(OutputTrack(0, 1)).is_none());
    ui.action(OutputTrack(0, 1), "");
    assert_eq!(ui.action(Apply, ""), Effect::ApplySettings);
    let saved = Studio::read(
        &serde_json::to_string(ui.draft.as_ref().unwrap()).unwrap(),
        || panic!(),
    );
    assert_eq!(saved.outputs.record_track, 1);
    assert_eq!(
        saved.outputs.streams.each_ref().map(|d| (d.track, d.vod)),
        [(0, Some(1)), (2, Some(3)), (5, Some(4))]
    );
    assert_eq!(saved.routing.apps.len(), MAX_APPS);
    assert!(saved.routing.apps_only);
    assert_eq!(saved.routing.apps[0].tracks, 3);
    assert_eq!(saved.routing.apps[1].tracks, 1);
    assert_eq!(saved.routing.apps[5].tracks, 33);
    assert_eq!(saved.routing.microphone, 3);
    assert_eq!(saved.routing.alerts, 33);
    ui.action(Close, "");
    assert_eq!(ui.doc.routing, Routing::default());

    let mut ui = Editor::new(saved);
    ui.open(Page::Audio);
    ui.set_audio_apps(vec![]);
    click(&mut ui, &mut c, AudioList(AudioEndpoint::Apps));
    assert!(ui.audio_apps[0].1.contains("Not running"));
    click(&mut ui, &mut c, AudioPick(0));
    assert_eq!(ui.draft.as_ref().unwrap().routing.apps.len(), 5);
    click(&mut ui, &mut c, AudioBack);
    click(&mut ui, &mut c, DesktopForWindow(true));
    assert!(!ui.draft.as_ref().unwrap().routing.apps_only);
    ui.action(Close, "");
    assert_eq!(ui.doc.routing.apps.len(), 6);
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    ui.open(Page::LiveAudio);
    for action in [
        AudioList(AudioEndpoint::Apps),
        AudioTab(2),
        InputTrack(Input::App(0), 1),
        OutputTrack(0, 2),
        VodTrack(0, None),
    ] {
        assert_eq!(ui.action(action, ""), Effect::None);
    }
}
