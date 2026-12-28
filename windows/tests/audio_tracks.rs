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
            tracks: 255,
            ..Application::new("game.exe".into())
        },
        Application {
            tracks: 0,
            ..Application::new("GAME.exe".into())
        },
        Application {
            tracks: 255,
            ..Application::new("".into())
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
    assert_eq!(ui.audio_tab, capture_studio::editor::APP_MIXER);
    click(&mut ui, &mut c, AudioTab(0));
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

#[test]
fn capture_faders_scale_only_assigned_apps_and_keep_monitor_and_alerts_separate() {
    use capture_studio::sound::{routing::AppLevels, AppPeaks, Pcm, Peaks};
    let mut doc = Studio::read(
        r#"{"device":true,"mic":true,"routing":{"apps_only":true,"apps":[{"path":"game.exe","tracks":3},{"path":"music.exe","tracks":1}]}}"#,
        || panic!(),
    );
    let levels = AppLevels::default();
    levels.store(&doc.routing);
    assert_eq!(levels.load(), [100, 100, 0, 0, 0, 0]);
    doc.gains = [75, 50];
    doc.routing.apps[0].gain = 33;
    doc.routing.apps[1].gain = 60;
    let s = Settings::from_studio(&doc);
    let mut mixes = Mixes::new(&[0, 1, 2]);
    let mut mixer = Mixer::default();
    let apps = AppPeaks::default();
    let master = Peaks::default();
    for mute in [false, true, false] {
        doc.routing.apps[1].muted = mute;
        levels.store(&doc.routing);
        let trim = levels.load();
        let mut queue = Pcm::default();
        for (i, wave) in [10000, 20000].into_iter().enumerate() {
            let block = [wave; SAMPLES];
            let peak = mixer.route_app(block, s, doc.routing.apps[i].tracks, &mut mixes, trim[i]);
            apps.add_channel(i, peak);
            queue.push(&block);
            assert_eq!(
                mixer.meter_source(0, &mut queue, s, &master, trim[i]),
                Some(peak)
            );
        }
        let music = if mute { 0 } else { 9000 };
        assert_eq!(apps.read(), [2475, music, 0, 0, 0, 0]);
        assert_eq!(master.read(), [music.max(2475), 0]);
        mixer.route_mic([400; SAMPLES], s, 3, &mut mixes, |voice| {
            assert_eq!(*voice, [200; SAMPLES])
        });
        mixes.add(7, &[75; SAMPLES], 100);
        let tracks = mixes.drain().collect::<Vec<_>>();
        assert_eq!(tracks[0].1, [2750 + music as i16; SAMPLES]);
        assert_eq!(tracks[1].1, [2750; SAMPLES]);
        assert_eq!(tracks[2].1, [75; SAMPLES]);
    }
    // Keep headroom until the complete sum, even for four roots per app.
    for _ in 0..MAX_APPS * 4 {
        mixer.route_app([i16::MIN; SAMPLES], s, 1, &mut mixes, 100);
    }
    assert_eq!(mixes.drain().next().unwrap().1, [i16::MIN; SAMPLES]);
}

#[test]
fn app_rows_edit_draft_then_work_live_without_changing_routing() {
    use capture_studio::editor::APP_MIXER;
    let mut ui = Editor::new(Studio::default());
    ui.doc.device = true;
    ui.doc.mic = true;
    let mut c = Canvas::new(756, 512, 1.);
    ui.open(Page::Audio);
    click(&mut ui, &mut c, Action::AudioTab(APP_MIXER));
    assert!(ui.meter_settings().is_none());
    ui.set_audio_apps((0..MAX_APPS).map(|i| format!("track{i}.exe")).collect());
    click(&mut ui, &mut c, Action::AudioList(AudioEndpoint::Apps));
    for i in 0..MAX_APPS {
        click(&mut ui, &mut c, Action::AudioPick(i));
    }
    click(&mut ui, &mut c, Action::AudioBack);
    assert!(!ui.meter_settings().unwrap().mic);
    for i in 0..MAX_APPS {
        ui.render(&mut c);
        let slider = ui.area(Action::AppGain(i)).unwrap();
        assert!(ui.press(
            Action::AppGain(i),
            slider.x + slider.w * (i + 1) as f32 / 10.,
            slider.cy()
        ));
        ui.finish_drag();
        assert_eq!(
            ui.draft.as_ref().unwrap().routing.apps[i].gain,
            (i as u8 + 1) * 10
        );
        assert!(c.repaint_meter(2 + i, 18000).is_some());
        click(&mut ui, &mut c, Action::AppMute(i));
    }
    assert!(ui.doc.routing.apps.is_empty());
    let saved = Studio::read(
        &serde_json::to_string(ui.draft.as_ref().unwrap()).unwrap(),
        || panic!(),
    );
    assert!(saved.routing.apps.iter().all(|a| a.muted && a.tracks == 1));
    let mut ui = Editor::new(saved);
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    ui.action(Action::Mixer(APP_MIXER), "");
    ui.render(&mut c);
    assert_eq!(ui.page, Page::LiveAudio);
    assert!(ui.draft.is_none() && ui.meter_settings().is_none());
    assert!(ui.area(Action::AudioList(AudioEndpoint::Apps)).is_none());
    assert_eq!(ui.action(Action::AppMute(5), ""), Effect::Persist);
    assert_eq!(ui.doc.routing.apps[5].level(), 60);
    let gain = ui.area(Action::AppGain(5)).unwrap();
    assert!(ui.press(Action::AppGain(5), gain.cx(), gain.cy()));
    ui.finish_drag();
    assert_eq!(ui.doc.routing.apps[5].level(), 50);
    assert!(ui.doc.routing.apps[0].muted);
    assert_eq!(ui.doc.gains, [100, 100]);
    assert_eq!(ui.action(Action::AppMute(MAX_APPS), ""), Effect::None);
    ui.action(Action::AudioTab(1), "");
    ui.render(&mut c);
    assert!(c.repaint_meter(7, 12000).is_none());
}

#[test]
fn live_audio_edits_preserve_the_selected_app_and_only_reopen_changed_inputs() {
    let mut doc = Studio::default();
    doc.desktop_for_window = false;
    let original = Routes::from_studio(&doc, 123);
    doc.routing.microphone = 2;
    let mut mix = Routes::from_studio(&doc, 456);
    assert!(!mix.needs_new_readers(&original));
    assert_eq!(mix.pid, 123);
    doc.microphone = "new mic".into();
    let mut mic = Routes::from_studio(&doc, 0);
    assert!(mic.needs_new_readers(&original));
    assert!(mic.selected_app);
    assert_eq!(mic.pid, 123);
    doc.desktop_for_window = true;
    let mut desktop = Routes::from_studio(&doc, 456);
    assert!(desktop.needs_new_readers(&mic));
    assert!(!desktop.selected_app);
    assert_eq!(desktop.pid, 0);
}

#[test]
fn rerouting_a_running_subscription_keeps_the_video_and_other_consumers() {
    use capture_studio::media::{Counters, Fanout, Kind};
    use std::sync::{atomic::Ordering::Relaxed, Arc};
    let mut queue = Fanout::new(4_000_000);
    let movie = Arc::<Counters>::default();
    let network = Arc::<Counters>::default();
    movie.live.store(true, Relaxed);
    network.live.store(true, Relaxed);
    let disk = queue.add(movie.clone());
    let stream = queue.add_routed(network, 0, None);
    assert_eq!(queue.send(Kind::Key, 0, 33333, &[1]), 2);
    assert_eq!(queue.audio(0, 0, &[2]), 2);
    queue.route(&movie, 1, None);
    assert_eq!(queue.audio(0, 21333, &[3]), 1);
    assert_eq!(queue.audio(1, 21333, &[4]), 1);
    assert_eq!(queue.send(Kind::Video, 33333, 33333, &[5]), 2);
    assert_eq!(
        disk.try_iter().map(|p| p.us).collect::<Vec<_>>(),
        [0, 0, 21333, 33333]
    );
    assert_eq!(stream.try_iter().count(), 4);
}
