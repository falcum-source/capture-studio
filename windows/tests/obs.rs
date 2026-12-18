use capture_studio::{
    obs::{self, Collection, FileRef},
    studio::{Source, Studio},
};
use serde_json::json;
use std::{fs, path::Path};
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("studio-obs-{name}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    dir
}
#[test]
fn import_scene_graph_and_preserve_original() {
    let dir = scratch("import");
    let file = dir.join("collection.json");
    tiny_skia::Pixmap::new(192, 108)
        .unwrap()
        .save_png(dir.join("logo.png"))
        .unwrap();
    let data = json!({
        "name":"My layouts","current_program_scene":"Gameplay","resolution":{"x":1920,"y":1080},
        "scene_order":[{"name":"Camera"},{"name":"Gameplay"}],
        "sources":[
            {"id":"scene","name":"Gameplay","settings":{"items":[
                {"name":"Captured app","visible":true},
                {"name":"Group","align":5,"pos":{"x":192,"y":108},"scale":{"x":2,"y":2},"visible":false},
                {"name":"Logo","group_item_backup":true},
                {"name":"Old caption","source_uuid":"title","visible":true,"locked":true,
                "pos":{"x":192,"y":540},"align":5}
            ]}},
            {"id":"scene","name":"Camera","settings":{"items":[{"name":"Browser"}]}},
            {"name":"Caption","uuid":"title","id":"text_gdiplus","versioned_id":"text_gdiplus_v3","settings":{"text":"Hello studio","font":{"size":32}}},
            {"name":"Logo","id":"image_source","settings":{"file":"logo.png"}},
            {"name":"Captured app","id":"game_capture","filters":[{"id":"my-filter","settings":{"url":"private-data"}}]},
            {"name":"Browser","id":"browser_source","settings":{"url":"https://example.com/private-data"}}
        ],
        "groups":[{"id":"group","name":"Group","settings":{"cx":192,"cy":108,
            "items":[{"name":"Logo","pos":{"x":0,"y":0},"align":5,"visible":true}]}}]
    });
    let bytes = serde_json::to_vec(&data).unwrap();
    fs::write(&file, &bytes).unwrap();
    let c = Collection::read(&file).unwrap();
    assert_eq!(c.active, 1);
    assert_eq!(c.scenes[0].name, "Camera");
    assert_eq!(c.filters, 1);
    assert_eq!(c.skipped, 2);
    assert_eq!(c.scenes[1].layers.len(), 2);
    let mut doc = Studio::default();
    doc.scenes[0].name = "Camera".into();
    let active = c.active;
    obs::append(&mut doc, c.clone().import(false), active).unwrap();
    assert_eq!(doc.scenes[1].name, "Camera (2)");
    assert!(doc.scene().obs.is_none());
    let title = &doc.scene().layers[0];
    assert!(
        title.visible
            && title.locked
            && matches!(&title.source,Source::Text(t) if t=="Hello studio")
    );
    let logo = &doc.scene().layers[1];
    let pos = logo.positions[0];
    assert!(!logo.visible);
    assert!(
        (pos.width - 0.2).abs() < 0.0001
            && (pos.x - 0.1).abs() < 0.0001
            && (pos.y - 0.1).abs() < 0.0001
    );
    assert!(c.file.checked_bytes().is_ok());
    obs::append(&mut doc, c.import(true), active).unwrap();
    assert!(doc.scene().layers.is_empty());
    assert_eq!(doc.scene().obs.as_ref().unwrap().label(), "Gameplay");
    let saved = serde_json::to_string(&doc).unwrap();
    assert!(!saved.contains("private-data"));
    assert_eq!(fs::read(&file).unwrap(), bytes);
    let trusted = FileRef::from_bytes(&file, &bytes);
    fs::write(&file, b"changed").unwrap();
    assert!(trusted.checked_bytes().is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recursive_scene_and_network_picture_are_bounded() {
    let data = json!({"sources":[{"name":"Loop","id":"scene","settings":{"items":[{"name":"Loop"},{"name":"Net"}]}},
        {"name":"Net","id":"image_source","settings":{"file":"\\\\server\\picture.png"}}]});
    let c = Collection::parse(Path::new("loop.json"), &serde_json::to_vec(&data).unwrap()).unwrap();
    assert!(c.scenes[0].layers.is_empty() && c.skipped > 0);
    assert!(Collection::parse(Path::new("bad.json"), b"{}").is_err());
}

#[test]
fn plugin_requires_an_x64_library_and_a_stable_digest() {
    let dir = scratch("dll");
    let path = dir.join("example.dll");
    let mut header = vec![0u8; 144];
    header[..2].copy_from_slice(b"MZ");
    header[60] = 64;
    header[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    header[88..90].copy_from_slice(&[0x0b, 2]);
    fs::write(&path, &header).unwrap();
    assert!(FileRef::library(&path).is_err());
    header[87] = 0x20;
    fs::write(&path, &header).unwrap();
    // A DLL header alone does not establish that it is an OBS plugin.
    assert!(FileRef::library(&path).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "uses the official OBS Windows zip in OBS_TEST_ROOT"]
fn inspect_real_plugins_without_running_them() {
    let root = std::path::PathBuf::from(std::env::var_os("OBS_TEST_ROOT").unwrap());
    for name in [
        "bin/64bit/obs.dll",
        "core/obs-text/obs-text.dll",
        "core/obs-filters/obs-filters.dll",
        "core/image-source/image-source.dll",
    ] {
        let dll = FileRef::library(&root.join(name)).unwrap();
        dll.verify().unwrap();
        let mut changed = dll;
        changed.sha256.clear();
        assert!(changed.verify().is_err());
    }
    assert!(FileRef::library(&root.join("bin/64bit/libobs-d3d11.dll")).is_err());
}

#[test]
fn editor_allows_review_before_it_appends_a_scene_or_changes_a_profile() {
    use capture_studio::{
        draw::Canvas,
        editor::{Action, Editor, Effect, Page},
        obs::{Command, Pick, Tab},
    };
    let dir = scratch("review");
    let path = dir.join("collection.json");
    fs::write(
        &path,
        serde_json::to_vec(
            &json!({"sources":[{"name":"Gameplay","id":"scene","settings":{"items":[]}}]}),
        )
        .unwrap(),
    )
    .unwrap();
    let mut ui = Editor::new(Studio::default());
    let mut canvas = Canvas::new(850, 520, 1.);
    ui.render(&mut canvas);
    ui.open(Page::View);
    ui.render(&mut canvas);
    assert!(ui.area(Action::Open(Page::Obs(Tab::Home))).is_some());
    ui.obs_file(Pick::Scenes, &path).unwrap();
    ui.render(&mut canvas);
    assert_eq!(ui.doc.scenes.len(), 1);
    assert!(ui.area(Action::Obs(Command::Import)).is_some());
    ui.action(Action::Close, "");
    assert!(ui.obs.collection.is_none());
    ui.obs_file(Pick::Scenes, &path).unwrap();
    assert_eq!(ui.action(Action::Obs(Command::Import), ""), Effect::Persist);
    assert!(ui.doc.scene().obs.is_none());
    assert_eq!(ui.doc.scene().name, "Gameplay");
    let path = dir.join("basic.ini");
    fs::write(
        &path,
        "[Video]\nBaseCX=1080\nBaseCY=1920\nFPSCommon=60\n[SimpleOutput]\nVBitrate=8500",
    )
    .unwrap();
    ui.obs_file(Pick::Profile, &path).unwrap();
    ui.render(&mut canvas);
    assert!(ui.area(Action::Obs(Command::ApplyProfile)).is_some());
    assert!(!ui.doc.vertical);
    ui.action(Action::Obs(Command::ApplyProfile), "");
    assert!(ui.doc.vertical);
    assert_eq!(ui.doc.outputs.local().kbps, 8500);
    fs::remove_dir_all(dir).unwrap();
}
