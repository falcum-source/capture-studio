use capture_studio::{
    draw::{rect, Canvas, Rect},
    editor::{Action, Editor, Effect, Page},
    live::{Live, Mode},
    panels::{Bounds, Command, Layout, Panel, WINDOWS_MENU},
    studio::{Scene, Source, Studio, Transition},
    transform::SourceId,
};
use Action::PanelCommand;
use Command::*;
use Panel::*;

fn target(ui: &Editor, window: Option<Panel>, action: Action) -> Rect {
    let area = ui
        .area_in(window, action)
        .unwrap_or_else(|| panic!("missing {action:?} in {window:?}"));
    assert_eq!(ui.hit_in(window, area.cx(), area.cy()), Some(action));
    area
}

#[test]
fn headers_and_windows_menu_work_at_compact_and_scaled_sizes_while_recording() {
    for (w, h, scale) in [(850, 520, 1.), (1380, 840, 1.5), (1920, 1080, 1.25)] {
        let mut ui = Editor::new(Studio::default());
        let mut c = Canvas::new(w, h, scale);
        for live in [false, true] {
            ui.live = live.then(|| Live::new(Mode::Record, &ui.doc));
            ui.render(&mut c);
            assert!(ui.area(Action::Chat).is_none());
            assert!(ui.area(Action::Events).is_none());
            for panel in Panel::ALL {
                let area = ui.panel_row.slots[panel as usize].unwrap();
                for command in [Drag(panel), Float(panel, Bounds::default()), Toggle(panel)] {
                    let r = target(&ui, None, PanelCommand(command));
                    assert!(area.contains(r.cx(), r.cy()));
                }
            }
            let picker = ui.panel_row.slots[Transitions as usize].unwrap();
            for mode in Transition::ALL {
                let r = target(&ui, None, Action::SetTransition(mode));
                assert!(picker.contains(r.cx(), r.cy()));
            }
            ui.action(Action::SetTransition(Transition::Move), "");
            let hide = PanelCommand(Toggle(Transitions));
            assert_eq!(ui.action(hide, ""), Effect::Persist);
            ui.render(&mut c);
            assert!(ui.area(Action::SetTransition(Transition::Move)).is_none());
            let menu = Action::Open(Page::Menu(WINDOWS_MENU));
            target(&ui, None, menu);
            assert_eq!(ui.action(menu, ""), Effect::Redraw);
            ui.render(&mut c);
            for panel in Panel::ALL {
                target(&ui, None, PanelCommand(Toggle(panel)));
            }
            target(&ui, None, PanelCommand(Reset));
            for (item, effect) in [
                (Action::Chat, Effect::Chat),
                (Action::Events, Effect::Events),
            ] {
                let r = target(&ui, None, item);
                let action = ui.hit(r.cx(), r.cy()).unwrap();
                assert_eq!(ui.action(action, ""), effect);
            }
            assert_eq!(ui.action(hide, ""), Effect::Persist);
            assert_eq!(ui.page, Page::Studio);
            ui.render(&mut c);
            target(&ui, None, Action::SetTransition(Transition::Move));
            assert_eq!(ui.doc.transition, Transition::Move);
            assert_eq!(ui.doc.active, 0);
        }
    }
}

#[test]
fn dropping_in_either_direction_preserves_order_through_closing_and_reopening() {
    let b = rect(0., 0., 1280., 800.);
    let mut layout = Layout::default();
    let row = layout.row(b);
    let first = row.slots[Scenes as usize].unwrap();
    let (to_first, edge) = row.drop_at(Controls, first.x + 1., first.cy()).unwrap();
    assert!(edge <= first.x);
    layout.apply(to_first);
    assert_eq!(layout.docked().next(), Some(Controls));
    layout.apply(Toggle(Mixer));
    let row = layout.row(b);
    assert!(row.drop_at(Scenes, 200., 100.).is_none());
    let (to_last, _) = row.drop_at(Scenes, 1279., row.area.cy()).unwrap();
    layout.apply(to_last);
    layout.apply(Toggle(Mixer));
    assert_eq!(
        layout.docked().collect::<Vec<_>>(),
        [Controls, Sources, Mixer, Transitions, Scenes]
    );
    for panel in Panel::ALL {
        layout.apply(Toggle(panel));
    }
    let row = layout.row(b);
    assert_eq!(row.top(), b.b() - 36.);
    layout.apply(Toggle(Transitions));
    layout.apply(Float(
        Transitions,
        Bounds {
            x: -880,
            y: 75,
            w: 400,
            h: 250,
        },
    ));
    let (restore, _) = row.drop_at(Transitions, 250., row.area.cy()).unwrap();
    layout.apply(restore);
    assert_eq!(layout.row(b).slots[Transitions as usize].unwrap().w, 1272.);
    layout.apply(Reset);
    assert_eq!(layout, Layout::default());
}

#[test]
fn floating_controls_share_the_session_and_keep_separate_hit_maps() {
    let mut ui = Editor::new(Studio::default());
    ui.doc.scenes.push(Scene::new("Gameplay".into()));
    let mut main = Canvas::new(1024, 700, 1.);
    let mut tool = Canvas::new(390, 300, 1.5);
    for panel in Panel::ALL {
        let b = Bounds {
            x: -1270 + panel as i32 * 170,
            y: 100,
            w: 400,
            h: 315,
        };
        ui.action(PanelCommand(Float(panel, b)), "");
    }
    for live in [false, true] {
        ui.live = live.then(|| Live::new(Mode::Record, &ui.doc));
        ui.render(&mut main);
        let stage = ui.stages;
        assert!(ui.panel_row.slots.iter().all(Option::is_none));
        for panel in Panel::ALL {
            ui.render_panel(panel, &mut tool);
            for command in [Drag(panel), Dock(panel), Toggle(panel)] {
                target(&ui, Some(panel), PanelCommand(command));
            }
        }
        assert!(ui.area_in(Some(Controls), Action::Chat).is_none());
        assert!(ui.area_in(Some(Controls), Action::Events).is_none());
        assert_eq!(ui.stages, stage);
        let mode = Action::SetTransition(if live {
            Transition::Move
        } else {
            Transition::Fade
        });
        assert!(ui.area(mode).is_none());
        target(&ui, Some(Transitions), mode);
        assert_eq!(ui.action(mode, ""), Effect::Persist);
        let index = usize::from(live);
        let choose = Action::SelectScene(index);
        target(&ui, Some(Scenes), choose);
        ui.action(choose, "");
        assert_eq!(ui.doc.active, index);
        target(
            &ui,
            Some(Controls),
            if live {
                Action::Stop
            } else {
                Action::Start(Mode::Record)
            },
        );
        let gain = Action::Gain(1);
        let r = target(&ui, Some(Mixer), gain);
        assert!(ui.press_in(Some(Mixer), gain, r.cx(), r.cy()));
        ui.motion(r.x + r.w * 0.25, r.cy());
        ui.finish_drag();
        assert_eq!(ui.doc.gains[1], 25);
        ui.render_panel(Mixer, &mut tool);
        assert!(tool.repaint_meter(0, 16000).is_some());
        assert!(main.repaint_meter(0, 16000).is_none());
    }
    let restored = Studio::read(&serde_json::to_string(&ui.doc).unwrap(), || panic!());
    assert_eq!(restored.panels, ui.doc.panels);
    assert_eq!(restored.transition, Transition::Move);
    assert_eq!(restored.active, 1);
    ui.action(PanelCommand(Dock(Transitions)), "");
    ui.render(&mut main);
    target(&ui, None, Action::SetTransition(Transition::Move));
    assert!(ui
        .area_in(Some(Transitions), Action::SetTransition(Transition::Move))
        .is_none());
}

#[test]
fn wheel_scrolls_only_the_source_rows_of_the_active_canvas() {
    let mut ui = Editor::new(Studio::default());
    ui.doc.vertical = true;
    for i in 0..8 {
        ui.doc.add_layer(Source::Text(format!("Layer {i}")));
    }
    ui.doc.scene_mut().layers[0].keep_side(0);
    ui.select_source(SourceId::Layer(0));
    let mut c = Canvas::new(1380, 840, 1.5);
    ui.render(&mut c);
    let eye = target(&ui, None, Action::Visible(0));
    let (x, y) = (eye.cx(), eye.cy());
    let scenes = ui.panel_row.slots[Scenes as usize].unwrap();
    assert!(!ui.scroll_sources(None, scenes.cx(), y, -120));
    assert!(!ui.scroll_sources(None, x, y, -60));
    assert_eq!(ui.source_offset, 0);
    assert!(ui.scroll_sources(None, x, y, -60));
    assert_eq!(ui.source_offset, 1);
    ui.render(&mut c);
    assert!(ui.area(Action::Visible(0)).is_none());
    assert_eq!(ui.hit(x, y), Some(Action::Visible(1)));
    assert_eq!(ui.selected, Some(SourceId::Layer(0)));
    assert!(ui.scroll_sources(None, x, y, -240));
    assert_eq!(ui.source_offset, 3);
    assert!(ui.scroll_sources(None, x, y, 1200));
    assert_eq!(ui.source_offset, 0);
    assert!(!ui.scroll_sources(None, x, y, 120));

    ui.action(Action::CanvasSide(1), "");
    ui.render(&mut c);
    assert!(ui.scroll_sources(None, x, y, -1200));
    assert_eq!(ui.source_offset, ui.doc.scene().order(1).len() - ui.rows);
    assert!(!ui.scroll_sources(None, x, y, -120));
    ui.open(Page::AddSource);
    assert!(!ui.scroll_sources(None, x, y, 120));
}

#[test]
fn source_scrollbar_tracks_the_active_list_without_selecting_or_reordering() {
    let mut ui = Editor::new(Studio::default());
    ui.doc.vertical = true;
    for i in 0..8 {
        ui.doc.add_layer(Source::Text(format!("Layer {i}")));
        ui.doc.scene_mut().layers[0].keep_side(0);
    }
    ui.select_source(SourceId::Layer(0));
    let original = ui.doc.scene().layers.clone();
    let mut c = Canvas::new(1380, 840, 1.5);
    ui.render(&mut c);
    let action = Action::SourceScrollbar;
    let track = target(&ui, None, action);
    let brightness = |canvas: &Canvas, y: f32| {
        let x = (track.cx() * canvas.scale) as u32;
        canvas
            .pixels
            .pixel(x, (y * canvas.scale) as u32)
            .unwrap()
            .red()
    };
    assert!(brightness(&c, track.y + 8.) > brightness(&c, track.b() - 8.));
    let options = target(&ui, None, Action::Open(Page::LayerOptions(0)));
    assert!(options.r() <= track.x);
    assert!(ui.source_context(None, track.cx(), options.cy()).is_none());
    let max = original.len() - ui.rows;
    let grab = track.y + 3.;
    assert!(ui.press(action, track.cx(), grab));
    assert_eq!(ui.source_offset, 0);
    ui.motion(track.r() + 40., track.b() + 10.);
    assert_eq!(ui.source_offset, max);
    ui.render(&mut c);
    assert!(brightness(&c, track.y + 8.) < brightness(&c, track.b() - 8.));
    assert!(ui.area(Action::Visible(0)).is_none());
    target(&ui, None, Action::Visible(original.len() - 1));
    ui.motion(track.cx(), grab);
    assert_eq!(ui.source_offset, 0);
    ui.finish_drag();

    assert!(ui.press(action, track.cx(), track.cy()));
    ui.finish_drag();
    assert_eq!(ui.source_offset, max.div_ceil(2));
    assert!(ui.scroll_sources(None, track.cx(), track.cy(), -120));
    assert_eq!(ui.source_offset, max.div_ceil(2) + 1);
    assert_eq!(ui.selected, Some(SourceId::Layer(0)));
    assert_eq!(ui.doc.scene().layers, original);
    ui.action(Action::CanvasSide(1), "");
    ui.render(&mut c);
    assert!(ui.area(action).is_none());
    assert_eq!(ui.source_offset, 0);
}

#[test]
fn floating_scrollbar_disappears_when_all_sources_fit() {
    let mut ui = Editor::new(Studio::default());
    for i in 0..8 {
        ui.doc.add_layer(Source::Text(format!("Layer {i}")));
    }
    ui.action(PanelCommand(Float(Sources, Bounds::default())), "");
    ui.live = Some(Live::new(Mode::Record, &ui.doc));
    let mut list = Canvas::new(333, 200, 1.);
    ui.render_panel(Sources, &mut list);
    let action = Action::SourceScrollbar;
    let track = target(&ui, Some(Sources), action);
    assert!(!ui.press(action, track.cx(), track.cy()));
    assert!(ui.press_in(Some(Sources), action, track.cx(), track.b() - 1.));
    ui.finish_drag();
    assert_eq!(ui.source_offset, ui.doc.scene().layers.len() - ui.rows);
    ui.render_panel(Sources, &mut Canvas::new(333, 400, 1.));
    assert!(ui.area_in(Some(Sources), action).is_none());
    assert_eq!(ui.source_offset, 0);
}

#[test]
fn detached_source_rows_keep_their_own_scroll_and_drag_coordinates() {
    let mut ui = Editor::new(Studio::default());
    for i in 0..8 {
        ui.doc.add_layer(Source::Text(format!("Layer {i}")));
    }
    ui.action(PanelCommand(Float(Sources, Bounds::default())), "");
    let mut c = Canvas::new(920, 560, 1.);
    ui.render(&mut c);
    let mut list = Canvas::new(300, 247, 1.);
    ui.render_panel(Sources, &mut list);
    let rows = ui.rows;
    assert!(rows > 5);
    ui.render(&mut c);
    assert_eq!(rows, ui.rows);
    let scroll = Action::Scroll(false, 1);
    target(&ui, Some(Sources), scroll);
    let eye = target(&ui, Some(Sources), Action::Visible(0));
    let (x, y) = (eye.cx(), eye.cy());
    ui.action(scroll, "");
    assert_eq!(ui.source_offset, 1);
    assert!(!ui.scroll_sources(None, x, y, 120));
    assert!(!ui.scroll_sources(Some(Mixer), x, y, 120));
    assert!(ui.scroll_sources(Some(Sources), x, y, 120));
    assert_eq!(ui.source_offset, 0);
    assert!(ui.scroll_sources(Some(Sources), x, y, -120));
    assert_eq!(ui.source_offset, 1);
    ui.render_panel(Sources, &mut list);
    let item = Action::Select(SourceId::Layer(1));
    let row = target(&ui, Some(Sources), item);
    let next = target(&ui, Some(Sources), Action::Select(SourceId::Layer(2)));
    assert!(ui.press_in(Some(Sources), item, row.cx(), row.cy()));
    assert!(!ui.scroll_sources(Some(Sources), x, y, 120));
    ui.motion(next.cx(), next.b() - 1.);
    assert_eq!(
        ui.finish_source_drag(next.cx(), next.b() - 1.),
        Some(Action::Reorder(1, 2))
    );
}

#[test]
fn legacy_settings_and_duplicate_slot_order_do_not_lose_panels() {
    let mut doc = serde_json::to_value(Studio::default()).unwrap();
    doc["active"] = 0.into();
    doc["scenes"][0]["name"] = "Facecam".into();
    doc["panels"]["order"][0] = "Controls".into();
    let mut unknown = doc.clone();
    unknown["panels"]["order"][0] = "FuturePanel".into();
    for data in [doc.clone(), unknown, {
        doc.as_object_mut().unwrap().remove("panels");
        doc
    }] {
        let restored = Studio::read(&data.to_string(), || panic!());
        assert_eq!(restored.scene().name, "Facecam");
        assert_eq!(restored.panels.docked().collect::<Vec<_>>(), Panel::ALL);
    }
}

#[test]
fn existing_dual_canvas_settings_expose_transitions_with_or_without_auto_updates() {
    // Match older settings with a chat overlay, two scenes and no saved dock state.
    let mut previous = Studio::default();
    previous.vertical = true;
    previous
        .scene_mut()
        .add_feed(capture_studio::studio::Feed::Chat, 6);
    previous.scenes.push(Scene::new("cam".into()));
    let mut json = serde_json::to_value(previous).unwrap();
    let fields = json.as_object_mut().unwrap();
    fields.remove("panels");
    fields.remove("transition");
    let mut canvas = Canvas::new(1260, 788, 1.);
    for automatic in [false, true] {
        let doc = Studio::read(&json.to_string(), || panic!());
        let mut ui = Editor::new(doc);
        ui.auto_updates = automatic;
        ui.render(&mut canvas);
        assert!(ui.stages.iter().all(|r| r.h > 0. && r.w > 0.));
        assert_eq!(ui.doc.scenes.len(), 2);
        let menu = Action::Open(Page::Menu(WINDOWS_MENU));
        let button = target(&ui, None, menu);
        let simulate = target(&ui, None, Action::Simulate);
        assert!(button.r() <= simulate.x);
        let choose = Action::SetTransition(Transition::Move);
        target(&ui, None, choose);
        assert_eq!(ui.action(choose, ""), Effect::Persist);
        let close = PanelCommand(Toggle(Transitions));
        target(&ui, None, close);
        ui.action(close, "");
        ui.render(&mut canvas);
        assert!(ui.area(choose).is_none());
        ui.action(menu, "");
        ui.render(&mut canvas);
        target(&ui, None, close);
        ui.action(close, "");
        ui.render(&mut canvas);
        target(&ui, None, choose);
        assert_eq!(ui.doc.transition, Transition::Move);
        assert_eq!(ui.doc.scenes[1].name, "cam");
    }
}
