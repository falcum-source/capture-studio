use capture_studio::{
    draw::Canvas,
    editor::{
        browser_url, Action, BrowserAction, BrowserDraft, Editor, Effect, Field, Page, SourceList,
        VideoStatus, CSS_LIMIT,
    },
    studio::{Studio, VideoSource},
};

const FILE: &str = "file:///C:/Users/Test/Documents/Overlay%20Kit/banner.html?theme=light#live";

#[test]
fn local_html_reopens_by_default_but_web_pages_still_require_opt_in() {
    let mut ui = Editor::new(Studio::default());
    for (address, remember) in [
        (r"D:\Média\100% #1\scene.HTM", true),
        (FILE, true),
        ("https://example.org/overlay.html?token=private", false),
        ("http://localhost:9000/", false),
    ] {
        ui.action(Action::Browse(SourceList::Browser), "");
        assert_eq!(ui.action(Action::Apply, address), Effect::OpenBrowser);
        assert_eq!(ui.browser.remember, remember, "{address}");
        ui.action(Action::Close, "");
    }
}

#[test]
fn reopen_switch_tracks_the_address_and_respects_manual_choices() {
    let mut ui = Editor::new(Studio::default());
    ui.action(Action::Browse(SourceList::Browser), "");
    let path = r"C:\Overlays\live.html";
    ui.browser.local = true;
    ui.browser_address_changed(path);
    assert!(ui.browser.remember);
    let toggle = Action::Browser(BrowserAction::Remember);
    ui.action(toggle, "");
    ui.browser_address_changed(r"C:\Overlays\live.");
    ui.browser_address_changed(path);
    assert_eq!(ui.action(Action::Apply, path), Effect::OpenBrowser);
    assert!(!ui.browser.remember);
    let options = ui.browser.clone();
    ui.action(Action::Close, "");

    ui.open(Page::Browser);
    ui.edit_browser(path, options);
    ui.browser_address_changed(FILE);
    assert!(!ui.browser.remember);
    ui.action(toggle, "");
    ui.action(Action::Browser(BrowserAction::Local), "");
    let web = "https://example.org/live?token=private";
    ui.browser_address_changed(web);
    assert!(!ui.browser.remember);
    ui.action(toggle, "");
    assert_eq!(ui.action(Action::Apply, web), Effect::OpenBrowser);
    assert!(ui.browser.remember);
}

#[test]
fn obs_file_urls_work_in_the_url_box_and_local_mode() {
    let mut options = BrowserDraft::default();
    let page = options.validate(FILE).unwrap();
    assert_eq!((page.width, page.height, page.fps), (800, 600, None));
    assert_eq!(page.label(), "banner.html");
    assert_eq!(page.url.as_str(), FILE);
    assert!(page.allows_navigation(FILE));
    assert!(page
        .allows_navigation("file:///C:/Users/Test/Documents/Overlay%20Kit/banner.html#finished"));
    assert_eq!(
        page.url.join("images/frame.png").unwrap().as_str(),
        "file:///C:/Users/Test/Documents/Overlay%20Kit/images/frame.png"
    );
    assert!(!page.allows_navigation("file:///C:/Users/Test/other.html"));
    assert!(!page.allows_navigation("https://example.org/"));
    options.local = true;
    assert!(options.validate(FILE).is_ok());
    assert!(options.validate("https://example.org/").is_err());
    options.width = "1920".into();
    options.height = "1080".into();
    options.fps = "30".into();
    let page = options.validate(r"D:\Média\100% #1\scene.HTM").unwrap();
    assert_eq!((page.width, page.height, page.fps), (1920, 1080, Some(30)));
    assert_eq!(
        page.url.as_str(),
        "file:///D:/M%C3%A9dia/100%25%20%231/scene.HTM"
    );
    assert_eq!(page.label(), "scene.HTM");
    assert!(page.allows_navigation(page.url.as_str()));
    assert_eq!(
        browser_url(r"C:\Overlays\sub\..\title.html")
            .unwrap()
            .as_str(),
        "file:///C:/Overlays/title.html"
    );
    assert_eq!(
        browser_url("C:/Overlays/Title 1.html").unwrap().as_str(),
        "file:///C:/Overlays/Title%201.html"
    );
}

#[test]
fn web_redirects_cannot_gain_access_to_local_pages() {
    let web = BrowserDraft::default()
        .validate("https://example.org/overlay?secret=123")
        .unwrap();
    assert_eq!(web.label(), "example.org");
    assert!(web.allows_navigation("http://localhost:9000/"));
    assert!(web.allows_navigation("https://widgets.example.org/child"));
    assert!(!web.allows_navigation(FILE));
    assert!(!web.allows_navigation(r"C:\other.html"));
    for input in [
        "file://server/share/index.html",
        "file:////server/share/index.html",
        r"\\server\share\index.html",
        "file:///etc/private.html",
        r"C:relative.html",
        "file:///C:/app.exe",
        "file:///C:/app.exe?name=.html",
        "file:///C:/one%00two.html",
        "file:///C:/one%5Ctwo.html",
        "file:///C:/one%2ftwo.html",
        "file:///C:/x.txt:other.html",
        "file:///C:/folder/",
        "javascript:alert(1)",
        "data:text/html,test",
        "https://user:pass@example.org",
    ] {
        assert!(browser_url(input).is_none(), "{input}");
        assert!(!web.allows_navigation(input), "{input}");
    }
}

#[test]
fn browser_controls_fit_and_validating_and_cancelling_leave_the_scene_intact() {
    for (w, h, scale) in [(920, 560, 1.), (1380, 840, 1.5)] {
        let mut ui = Editor::new(Studio::default());
        let before = ui.doc.scene().layers.clone();
        let mut canvas = Canvas::new(w, h, scale);
        ui.open(Page::AddSource);
        ui.action(Action::Browse(SourceList::Browser), "");
        ui.render(&mut canvas);
        for action in [
            Action::Field(Field::Name),
            Action::Field(Field::BrowserWidth),
            Action::Field(Field::BrowserHeight),
            Action::Field(Field::BrowserFps),
            Action::Field(Field::BrowserCss),
            Action::Browser(BrowserAction::Browse),
            Action::Browser(BrowserAction::Local),
            Action::Browser(BrowserAction::Mute),
            Action::Browser(BrowserAction::PauseHidden),
            Action::Browser(BrowserAction::RefreshVisible),
            Action::Browser(BrowserAction::Remember),
            Action::Apply,
            Action::Close,
        ] {
            let r = ui.area(action).unwrap();
            assert!(r.x >= 0. && r.r() < w as f32 / scale && r.y >= 0. && r.b() < h as f32 / scale);
            assert_eq!(ui.hit(r.cx(), r.cy()), Some(action));
        }
        let browse = Action::Browser(BrowserAction::Browse);
        assert_eq!(ui.action(browse, ""), Effect::PickBrowserFile);
        for control in [
            BrowserAction::Local,
            BrowserAction::PauseHidden,
            BrowserAction::RefreshVisible,
            BrowserAction::Remember,
            BrowserAction::Mute,
        ] {
            assert_eq!(ui.action(Action::Browser(control), ""), Effect::Redraw);
        }
        assert!(
            ui.browser.local
                && ui.browser.pause_hidden
                && ui.browser.refresh_visible
                && ui.browser.remember
                && ui.browser.mute
        );
        assert_eq!(
            ui.action(Action::Apply, "https://example.org/"),
            Effect::Redraw
        );
        for bad in ["0", "4097", "", "-1", "3.5"] {
            ui.browser.width = bad.into();
            assert_eq!(ui.action(Action::Apply, FILE), Effect::Redraw);
            assert!(ui.error && !ui.finding_sources);
        }
        ui.browser.width = "800".into();
        for bad in ["0", "61", "-1", "24.5"] {
            ui.browser.fps = bad.into();
            assert_eq!(ui.action(Action::Apply, FILE), Effect::Redraw);
        }
        ui.browser.fps.clear();
        ui.browser.css = "x".repeat(CSS_LIMIT + 1);
        assert_eq!(ui.action(Action::Apply, FILE), Effect::Redraw);
        ui.browser.css = "body {color: red}".into();
        assert_eq!(ui.action(Action::Apply, FILE), Effect::OpenBrowser);
        ui.render(&mut canvas);
        assert!(ui.area(Action::Apply).is_none() && ui.area(browse).is_none());
        assert_eq!(ui.action(browse, ""), Effect::None);
        ui.action(Action::Close, "");
        assert_eq!(ui.doc.scene().layers, before);
        assert!(
            !ui.browser.local && !ui.browser.mute && !ui.browser.remember && !ui.finding_sources
        );
        assert!(!serde_json::to_string(&ui.doc)
            .unwrap()
            .contains("banner.html"));
    }
}

#[test]
fn refresh_targets_only_the_selected_session_without_replacing_the_layer() {
    let mut ui = Editor::new(Studio::default());
    ui.select_target(VideoSource {
        kind: SourceList::Browser,
        name: String::new(),
        device: String::new(),
        session: Some((7, "Browser · banner.html".into())),
    });
    let before = ui.doc.scene().layers.clone();
    ui.video_status[0] = VideoStatus::Failed(-1);
    ui.open(Page::LayerOptions(0));
    ui.render(&mut Canvas::new(920, 560, 1.));
    for action in [
        Action::RefreshBrowser(0),
        Action::Open(Page::RemoveLayer(0)),
        Action::RetryPreview,
    ] {
        let r = ui.area(action).unwrap();
        assert_eq!(ui.hit(r.cx(), r.cy()), Some(action));
    }
    assert_eq!(ui.action(Action::RefreshBrowser(1), ""), Effect::None);
    assert_eq!(
        ui.action(Action::RefreshBrowser(0), ""),
        Effect::RefreshBrowser(7)
    );
    assert_eq!(ui.page, Page::Studio);
    assert_eq!(ui.doc.scene().layers, before);
    let menu = capture_studio::editor::ContextMenu {
        x: 120,
        y: 120,
        source: Some(0),
        preview: true,
        expanded: false,
    };
    assert!(menu
        .rows(&ui)
        .iter()
        .any(|(_, action, enabled)| *action == Action::RefreshBrowser(0) && *enabled));
    ui.open(Page::PreviewMenu(menu));
    assert_eq!(
        ui.action(Action::RefreshBrowser(0), ""),
        Effect::RefreshBrowser(7)
    );
}

#[test]
fn startup_reconnect_follows_saved_sources_through_edits_and_undo() {
    let mut ui = Editor::new(Studio::default());
    let saved = VideoSource {
        kind: SourceList::Browser,
        name: String::new(),
        device: "browser-v1:opaque".into(),
        session: None,
    };
    ui.select_target(saved.clone());
    ui.action(Action::Duplicate, "");
    assert_eq!(ui.doc.scenes.len(), 2);
    ui.action(Action::ChangeSource(0), "");
    let replacement = VideoSource {
        device: String::new(),
        session: Some((8, "New page".into())),
        ..saved.clone()
    };
    ui.select_target(replacement.clone());
    let session = (7, "Browser · banner.html".into());
    ui.reconnect_browser(&saved.device, session.clone());
    assert_eq!(ui.doc.scene().layers[0].video(), Some(&replacement));
    assert!(ui.doc.scenes.iter().any(|s| s
        .videos()
        .any(|(_, v)| v.session.as_ref() == Some(&session))));
    assert_eq!(ui.action(Action::Undo, ""), Effect::Persist);
    assert_eq!(
        ui.doc.scene().layers[0].video().unwrap().session.as_ref(),
        Some(&session)
    );
    let json = serde_json::to_string(&ui.doc).unwrap();
    assert!(json.contains("browser-v1:opaque") && !json.contains("banner.html"));
}
