use capture_studio::{
    audience::{chat, Command, Tab},
    draw::Canvas,
    editor::{
        Action::{self, Audience, Choose, ShowChoices},
        Dropdown::{self, *},
        Editor, Effect, Page,
    },
    live::{Live, Mode},
    studio::{Studio, MAX_SCENES},
};

fn open(ui: &mut Editor, canvas: &mut Canvas, field: Dropdown, expected: &[usize]) {
    ui.render(canvas);
    let button = ShowChoices(field);
    let area = ui
        .area(button)
        .unwrap_or_else(|| panic!("Missing {field:?}"));
    for x in [area.x + 2., area.cx(), area.r() - 2.] {
        assert_eq!(ui.hit(x, area.cy()), Some(button));
    }
    let current = field.selected(ui);
    assert_eq!(ui.action(button, ""), Effect::Redraw);
    ui.render(canvas);
    assert_eq!(ui.focus, Some(Choose(field, current)));
    let mut values = Vec::new();
    for hit in &ui.hits {
        let Choose(f, value) = hit.action else {
            continue;
        };
        assert_eq!(f, field);
        let r = hit.area;
        assert!(r.b() <= area.y || r.y >= area.b());
        assert!(r.x >= 0. && r.r() <= canvas.bounds().w && r.y >= 0. && r.b() <= canvas.bounds().h);
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(hit.action));
        for other in &ui.hits {
            if matches!(other.action, Action::Field(_)) {
                assert!(r.b() <= other.area.y || r.y >= other.area.b());
            }
        }
        values.push(value);
    }
    assert_eq!(values, expected, "{field:?}");
}

#[test]
fn chat_dropdowns_offer_every_preset_in_the_small_window_and_save_while_live() {
    let mut ui = Editor::new(Studio::default());
    ui.live = Some(Live::new(Mode::Stream, &ui.doc));
    ui.open(Page::Audience(Tab::ChatDesign));
    let mut canvas = Canvas::new(920, 560, 1.);
    for (section, field, min, max, step, pick) in [
        (0, Size, 0, 2, 1, 0),
        (0, Font, 0, 2, 1, 2),
        (0, Weight, 0, 4, 1, 0),
        (0, Stroke, 0, 2, 1, 2),
        (0, Shadow, 0, 3, 1, 3),
        (0, Indicator, 0, 2, 1, 2),
        (1, Scale, 10, 150, 10, 150),
        (1, EmoteScale, 50, 300, 25, 300),
        (1, Spacing, 0, 5, 1, 5),
        (1, Messages, 1, chat::MAX_MESSAGES, 1, 1),
        (1, Opacity, 0, 100, 10, 100),
        (4, Lifetime, 0, 6, 1, 6),
        (6, Platform, 0, 2, 1, 2),
    ] {
        ui.action(Audience(Command::ChatSection(section)), "");
        let values: Vec<_> = (min..=max).step_by(step).collect();
        open(&mut ui, &mut canvas, field, &values);
        assert_eq!(ui.action(Choose(field, pick), ""), Effect::Persist);
        assert!(ui.dropdown.is_none());
        assert_eq!(ui.focus, Some(ShowChoices(field)));
    }
    let saved = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
    assert_eq!(
        saved.audience.chat_style,
        chat::ChatStyle {
            size: 0,
            font: 2,
            weight: 0,
            stroke: 2,
            shadow: 3,
            indicator: 2,
            scale: 150,
            emote_scale: 300,
            spacing: 5,
            messages: 1,
            opacity: 100,
            lifetime: 6,
            platform: 2,
            ..Default::default()
        }
    );
}

#[test]
fn custom_fonts_and_imported_percentages_stay_selected_until_replaced() {
    let mut ui = Editor::new(Studio::default());
    ui.open(Page::Audience(Tab::ChatDesign));
    let mut canvas = Canvas::new(1380, 840, 1.5);
    let style = &mut ui.doc.audience.chat_style;
    style.custom_font = Some("Example.ttf".into());
    style.font = 3;
    style.scale = 77;
    open(&mut ui, &mut canvas, Font, &[0, 1, 2, 3]);
    assert_eq!(ui.action(Choose(Font, 3), ""), Effect::Redraw);
    ui.action(Audience(Command::ChatSection(1)), "");
    open(
        &mut ui,
        &mut canvas,
        Scale,
        &[
            10, 20, 30, 40, 50, 60, 70, 77, 80, 90, 100, 110, 120, 130, 140, 150,
        ],
    );
    assert!(ui.dropdown_key(true, true));
    assert_eq!(ui.focus, Some(Choose(Scale, 150)));
    assert_eq!(ui.doc.audience.chat_style.scale, 77);
    ui.dismiss_dropdown();
    assert_eq!(ui.action(Choose(Scale, 150), ""), Effect::Redraw);
    assert_eq!(ui.doc.audience.chat_style.scale, 77);
    assert_eq!(ui.doc.audience.chat_style.font, 3);
}

#[test]
fn alert_dropdowns_keep_shared_defaults_and_event_overrides_separate() {
    let mut ui = Editor::new(Studio::default());
    ui.open(Page::Audience(Tab::Overlay));
    let mut canvas = Canvas::new(920, 560, 1.);
    for (kind, duration, volume) in [(0, 15, 100), (3, 2, 0)] {
        ui.action(Audience(Command::Kind(kind)), "");
        ui.action(Audience(Command::Advanced(false)), "");
        open(
            &mut ui,
            &mut canvas,
            Duration,
            &(2..=15).collect::<Vec<_>>(),
        );
        assert_eq!(ui.action(Choose(Duration, duration), ""), Effect::Persist);
        ui.action(Audience(Command::Advanced(true)), "");
        open(
            &mut ui,
            &mut canvas,
            Volume,
            &(0..=100).step_by(10).collect::<Vec<_>>(),
        );
        assert_eq!(ui.action(Choose(Volume, volume), ""), Effect::Persist);
    }
    let saved = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!()).audience;
    assert_eq!(saved.resolve(1).seconds, 15);
    assert_eq!(saved.design(1).volume, 100);
    assert_eq!(saved.resolve(3).seconds, 2);
    assert_eq!(saved.design(3).volume, 0);
    ui.action(Audience(Command::Restore), "");
    assert_eq!(ui.doc.audience.resolve(3).seconds, 15);
    assert_eq!(ui.doc.audience.design(3).volume, 100);
}

#[test]
fn scene_dropdown_scrolls_to_all_shortcuts_without_switching_the_live_scene() {
    let mut ui = Editor::new(Studio::default());
    let mut canvas = Canvas::new(756, 512, 1.);
    for i in 1..MAX_SCENES {
        let mut scene = ui.doc.scene().clone();
        scene.name = format!("Scene {i}");
        ui.doc.scenes.push(scene);
    }
    ui.open(Page::SceneKeys(0));
    ui.action(Action::SceneIcon(2), "");
    open(&mut ui, &mut canvas, Scene, &(0..10).collect::<Vec<_>>());
    ui.scroll_dropdown(3);
    ui.render(&mut canvas);
    assert!(ui.area(Choose(Scene, 12)).is_some());
    let track = ui.area(Action::ChoiceScrollbar).unwrap();
    let grab = track.y + 25.;
    assert_eq!(ui.hit(track.cx(), grab), Some(Action::ChoiceScrollbar));
    assert!(ui.press(Action::ChoiceScrollbar, track.cx(), grab));
    ui.motion(track.cx(), track.b());
    ui.finish_drag();
    ui.render(&mut canvas);
    let last = MAX_SCENES - 1;
    let option = ui.area(Choose(Scene, last)).unwrap();
    assert_eq!(ui.hit(option.cx(), option.cy()), Some(Choose(Scene, last)));
    assert_eq!(ui.action(Choose(Scene, last), ""), Effect::Redraw);
    assert_eq!(ui.page, Page::SceneKeys(last));
    assert_eq!(ui.preview_doc().scenes[0].icon, 2);
    assert_eq!(ui.doc.active, 0);
    open(
        &mut ui,
        &mut canvas,
        Scene,
        &(MAX_SCENES - 10..MAX_SCENES).collect::<Vec<_>>(),
    );
    for _ in 0..last {
        assert!(ui.dropdown_key(false, false));
    }
    ui.render(&mut canvas);
    assert_eq!(ui.focus, Some(Choose(Scene, 0)));
    assert!(ui.area(Choose(Scene, 0)).is_some());
}
