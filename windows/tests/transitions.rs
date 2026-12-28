use capture_studio::{
    draw::{rect, Canvas},
    editor::{Action, Editor, Effect, SourceList},
    keys::{NEXT, PREVIOUS},
    live::{Live, Mode},
    studio::{Placement, Scene, Source, Studio, Transition, VideoSource},
    transition::{Snapshot, Switch, Timeline},
};
use std::time::{Duration, Instant};

fn camera() -> VideoSource {
    VideoSource {
        kind: SourceList::Webcams,
        name: "Facecam".into(),
        device: "camera-1".into(),
        session: None,
    }
}

fn studio() -> Editor {
    let mut doc = Studio::default();
    doc.scene_mut().name = "Gameplay".into();
    doc.add_layer(Source::Video(camera()));
    doc.scene_mut().layers[0].positions[1].crop.left = 0.25;
    doc.add_layer(Source::Text("Score".into()));
    let mut cam = Scene::new("Full screen".into());
    cam.layers.push(camera().layer(0));
    doc.scenes.push(cam);
    doc.active = 1;
    Editor::new(doc)
}

fn switch(ui: &mut Editor, mode: Transition) -> Switch {
    let before = Snapshot::new(ui);
    let next = ui
        .doc
        .target_scene(if ui.doc.active == 0 { NEXT } else { PREVIOUS })
        .unwrap();
    assert_eq!(ui.action(Action::SelectScene(next), ""), Effect::Persist);
    let mut switch = Switch {
        mode,
        scenes: [before, Snapshot::new(ui)],
    };
    switch.match_sources(|i, j| (i, j) == (0, 1) || (i, j) == (1, 0));
    switch
}

#[test]
fn move_shares_one_camera_path_in_both_directions_on_both_canvases() {
    let mut ui = studio();
    let original = ui.doc.scenes[0].layers.clone();
    let forward = switch(&mut ui, Transition::Move);
    let reverse = switch(&mut ui, Transition::Move);
    let cam = &forward.scenes[0].planes[0];
    let inset = &forward.scenes[1].planes[1];
    let aspect = 16. / 9.;
    for (side, stage) in [rect(0., 0., 1920., 1080.), rect(7., 13., 720., 1280.)]
        .into_iter()
        .enumerate()
    {
        let start = Placement::FIT.video_frame(stage, aspect);
        let end = original[1].positions[side].video_frame(stage, aspect);
        assert_eq!(cam.frame(side, stage, aspect, 0.), start);
        assert_eq!(cam.frame(side, stage, aspect, 1.), end);
        let mid = cam.frame(side, stage, aspect, 0.5);
        assert!((mid.full.w - (start.full.w + end.full.w) / 2.).abs() < 0.001);
        assert!((mid.visible.x - (start.visible.x + end.visible.x) / 2.).abs() < 0.001);
        assert!((mid.visible.y - (start.visible.y + end.visible.y) / 2.).abs() < 0.001);
        assert!(mid.full.w < start.full.w && mid.full.w > end.full.w);
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let frame = cam.frame(side, stage, aspect, t);
            assert_eq!(frame, inset.frame(side, stage, aspect, t));
            let back = reverse.scenes[0].planes[1].frame(side, stage, aspect, 1. - t);
            assert!((frame.visible.w - back.visible.w).abs() < 0.001);
            let (_, dest) = frame.video_rects(stage, 1920, 1080);
            assert!(dest.iter().all(|v| v % 2 == 0));
            assert!(dest[2] > dest[0] && dest[3] > dest[1]);
        }
    }
    assert_eq!(original, ui.doc.scenes[0].layers);
}

#[test]
fn fade_keeps_both_layouts_fixed_and_blends_complete_scenes_on_the_clock() {
    let mut ui = studio();
    let fade = switch(&mut ui, Transition::Fade);
    let stage = rect(0., 0., 1280., 720.);
    for plane in fade.scenes.iter().flat_map(|s| &s.planes) {
        assert_eq!(
            plane.frame(0, stage, 1.5, 0.),
            plane.frame(0, stage, 1.5, 0.5)
        );
        assert_eq!(
            plane.frame(0, stage, 1.5, 0.),
            plane.frame(0, stage, 1.5, 1.)
        );
    }
    let mut timeline = Timeline::new(fade, None);
    let now = Instant::now();
    for (ms, expected) in [
        (0, 0.),
        (100, 53. / 512.),
        (200, 0.5),
        (400, 1.),
        (2000, 1.),
    ] {
        assert_eq!(
            timeline.sample(now + Duration::from_millis(ms), true),
            expected
        );
    }
    assert_eq!(Transition::Cut.progress(Duration::ZERO), 1.);
}

#[test]
fn fade_and_move_ease_symmetrically_without_overshooting() {
    for mode in [Transition::Fade, Transition::Move] {
        let at = |ms| mode.progress(Duration::from_millis(ms));
        let mut previous = at(0);
        assert_eq!(previous, 0.);
        for ms in 1..=400 {
            let progress = at(ms);
            assert!((previous..=1.).contains(&progress));
            assert!((progress + at(400 - ms) - 1.).abs() < 1e-6);
            previous = progress;
        }
        assert!(at(40) < 0.01 && at(360) > 0.99);
        assert_eq!(at(200), 0.5);
        assert_eq!(at(400), 1.);
    }
}

#[test]
fn cold_input_cannot_stall_switch_and_hidden_sources_are_excluded() {
    let mut ui = studio();
    ui.doc.scenes[0].layers[1].visible = false;
    let effect = switch(&mut ui, Transition::Move);
    assert_eq!(effect.scenes[1].planes.len(), 2);
    let plane = &effect.scenes[0].planes[0];
    let stage = rect(0., 0., 1280., 720.);
    assert_eq!(plane.frame(0, stage, 16. / 9., 0.5).full, stage);
    let mut timeline = Timeline::new(effect, None);
    let now = Instant::now();
    assert_eq!(timeline.sample(now, false), 0.);
    assert_eq!(timeline.sample(now + Duration::from_millis(300), false), 0.);
    assert_eq!(timeline.sample(now + Duration::from_millis(700), false), 1.);
}

#[test]
fn move_matches_text_and_each_duplicate_once_and_never_uses_row_numbers_as_identity() {
    let mut ui = studio();
    ui.doc.add_layer(Source::Text("Score".into()));
    ui.doc.scene_mut().layers[0].positions[0] = Placement {
        x: 0.1,
        y: 0.3,
        width: 0.5,
        ..Placement::FIT
    };
    ui.doc.scenes[0].layers.insert(0, camera().layer(2));
    let before = Snapshot::new(&ui);
    ui.action(Action::SelectScene(0), "");
    let mut mix = Switch {
        mode: Transition::Move,
        scenes: [before, Snapshot::new(&ui)],
    };
    mix.match_sources(|old, new| old == 1 && (new == 0 || new == 2));
    let stage = rect(0., 0., 1280., 720.);
    let at = |s: usize, p: usize, t| mix.scenes[s].planes[p].frame(0, stage, 16. / 9., t);
    assert_eq!(at(0, 1, 0.5), at(1, 0, 0.5));
    assert_ne!(at(1, 0, 0.), at(1, 0, 1.));
    assert_eq!(at(1, 2, 0.), at(1, 2, 1.));
    assert_eq!(at(0, 0, 0.5), at(1, 1, 0.5));
    assert_ne!(at(0, 0, 0.), at(0, 0, 1.));
    assert_eq!(at(1, 3, 0.), at(1, 3, 1.));
}

#[test]
fn scene_selector_is_clickable_while_idle_or_live_and_remembers_the_mode() {
    let mut ui = studio();
    assert_eq!(ui.doc.transition, Transition::Cut);
    for _ in 0..8 {
        ui.doc.scenes.push(Scene::new("Extra".into()));
    }
    let mut c = Canvas::new(850, 520, 1.);
    for live in [false, true] {
        ui.live = live.then(|| Live::new(Mode::Record, &ui.doc));
        for mode in Transition::ALL {
            ui.render(&mut c);
            let action = Action::SetTransition(mode);
            let r = ui.area(action).unwrap();
            assert_eq!(ui.hit(r.cx(), r.cy()), Some(action));
            assert_eq!(ui.action(action, ""), Effect::Persist);
            assert_eq!(ui.doc.transition, mode);
            assert_eq!(ui.doc.active, 1);
            let saved = serde_json::to_string(&ui.doc).unwrap();
            assert_eq!(Studio::read(&saved, || panic!()).transition, mode);
        }
    }
    ui.action(Action::SelectScene(9), "");
    ui.render(&mut c);
    let last = ui.area(Action::SelectScene(9)).unwrap();
    // The effect picker has its own panel, leaving every scene row available.
    assert!(last.r() <= ui.area(Action::SetTransition(Transition::Fade)).unwrap().x);
    assert_eq!(ui.hit(last.cx(), last.cy()), Some(Action::SelectScene(9)));
    let mut saved = serde_json::to_value(&ui.doc).unwrap();
    saved.as_object_mut().unwrap().remove("transition");
    for data in [saved.clone(), {
        saved["transition"] = "Future".into();
        saved
    }] {
        let restored = Studio::read(&data.to_string(), || panic!());
        assert_eq!(restored.transition, Transition::Cut);
        assert_eq!(restored.active, 9);
    }
}

#[test]
fn rapid_reverse_starts_at_the_current_frame() {
    let mut ui = studio();
    let mut first = Timeline::new(switch(&mut ui, Transition::Move), None);
    let start = Instant::now();
    first.sample(start, true);
    let t = first.sample(start + Duration::from_millis(100), true);
    let mut back = Timeline::new(switch(&mut ui, Transition::Move), Some(&first));
    let now = Instant::now();
    assert!((back.sample(now, true) - (1. - t)).abs() < 0.005);
    assert_eq!(back.sample(now + Duration::from_millis(100), true), 1.);
}

#[test]
fn live_overlay_placeholders_never_become_recorded_art() {
    use capture_studio::studio::Feed;
    let mut ui = studio();
    ui.doc.scene_mut().add_feed(Feed::Chat, 6);
    ui.doc.scenes[0].add_feed(Feed::Chat, 2);
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    let mut effect = switch(&mut ui, Transition::Move);
    let [old, new] = &effect.scenes;
    let stage = rect(0., 0., 1920., 1080.);
    let chat = |s: &Snapshot| s.planes[0].frame(0, stage, Feed::Chat.aspect(), 0.5);
    assert_eq!(chat(old), chat(new));
    effect.prepare_capture();
    for scene in &effect.scenes {
        assert!(scene.planes[0].art.is_none());
    }
    assert!(effect.scenes[1].planes[1].art.is_some());
}

#[test]
fn different_orientations_fade_without_swapping_crops_while_other_canvas_moves() {
    use capture_studio::transform::Orientation;
    let mut ui = studio();
    ui.doc.scene_mut().layers[0].positions[0] = Placement {
        orientation: Orientation::CLOCKWISE,
        width: 0.3,
        height: 0.8,
        ..Placement::FIT
    };
    let mixed = switch(&mut ui, Transition::Move);
    let from = &mixed.scenes[0].planes[0];
    let to = &mixed.scenes[1].planes[1];
    let canvas = rect(0., 0., 1280., 720.);
    assert_eq!(from.orientation(0), Orientation::CLOCKWISE);
    assert_eq!(to.orientation(0), Orientation::IDENTITY);
    assert_eq!(from.frame(0, canvas, 1., 0.), from.frame(0, canvas, 1., 1.));
    assert_eq!(to.frame(0, canvas, 1., 0.), to.frame(0, canvas, 1., 1.));
    let portrait = rect(0., 0., 720., 1280.);
    assert_ne!(
        from.frame(1, portrait, 1., 0.),
        from.frame(1, portrait, 1., 1.)
    );
    assert_eq!(
        from.frame(1, portrait, 1., 0.5),
        to.frame(1, portrait, 1., 0.5)
    );
}
