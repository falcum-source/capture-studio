//! A browser source is a WebView2 composition visual, never a user's browser
//! window. Keep WebView2 on the UI apartment. Only the agile capture item
//! and audio process ID cross to the recorder.
pub(super) mod saved;
use crate::screen::Target;
use capture_studio::editor::{BrowserDraft, BrowserPage};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{IUnknown, Interface, Result, HSTRING, PWSTR},
    Foundation::Numerics::Vector2,
    Graphics::Capture::GraphicsCaptureItem,
    System::DispatcherQueue,
    Win32::{
        Foundation::*,
        System::WinRT::*,
        UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer},
    },
    UI::Composition::{Compositor, ContainerVisual},
};

const RUNTIME: &str = "Check that Microsoft Edge WebView2 Runtime is installed.";
const PAGE: &str = "Couldn’t load the page. Check the URL and connection.";

const FILE: &str = "Couldn’t open the local HTML file. Check its location and permissions.";

pub(super) struct Browser {
    running: Option<bool>,
    visible: bool,
    controller: ICoreWebView2Controller,
    root: ContainerVisual,
    pub(super) address: String,
    pub(super) options: BrowserDraft,
}

impl Browser {
    pub(super) fn protected_settings(&self) -> Option<String> {
        saved::save(&self.address, &self.options)
    }

    pub(super) unsafe fn refresh(&self) -> Result<()> {
        self.controller.CoreWebView2()?.Reload()
    }

    // Undo-only pages must always be silent. A shared source only becomes
    // visible once, even when two adjacent scenes both contain it.
    pub(super) fn sync(&mut self, in_document: bool, visible: bool) {
        let refresh = visible && !self.visible && self.options.refresh_visible;
        self.visible = visible;
        let running = in_document && (visible || !self.options.pause_hidden);
        unsafe {
            if Some(running) != self.running {
                self.running = Some(running);
                let _ = self.controller.SetIsVisible(running);
                if let Ok(web) = self
                    .controller
                    .CoreWebView2()
                    .and_then(|v| v.cast::<ICoreWebView2_8>())
                {
                    let _ = web.SetIsMuted(!running || self.options.mute);
                    if running {
                        let _ = web.Resume();
                    } else {
                        let _ = web.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(
                            |_, _| Ok(()),
                        )));
                    }
                }
            }
            if refresh {
                let _ = self.refresh();
            }
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        unsafe {
            let _ = self.controller.Close();
        }
    }
}

#[derive(Default)]
pub(super) struct Load {
    source: RefCell<Option<(Browser, Target)>>,
    done: Cell<Option<std::result::Result<(), &'static str>>>,
}

impl Load {
    fn finish(&self, h: HWND, result: std::result::Result<(), &'static str>) {
        if self.done.get().is_none() {
            self.done.set(Some(result));
            unsafe {
                let _ = PostMessageW(h, super::BROWSER_READY, WPARAM(0), LPARAM(0));
            }
        }
    }

    unsafe fn navigate(
        self: &Rc<Self>,
        h: HWND,
        composition: ICoreWebView2CompositionController,
        page: BrowserPage,
        address: String,
        options: BrowserDraft,
    ) -> Result<()> {
        let root = Compositor::new()?.CreateContainerVisual()?;
        root.SetSize(Vector2 {
            X: page.width as f32,
            Y: page.height as f32,
        })?;
        composition.SetRootVisualTarget(&root.cast::<IUnknown>()?)?;
        let controller = composition.cast::<ICoreWebView2Controller>()?;
        let browser = Browser {
            visible: true,
            running: None,
            controller,
            root,
            address,
            options,
        };
        // A source pixel must be a CSS pixel even on a 150% desktop.
        let visual = browser.controller.cast::<ICoreWebView2Controller3>()?;
        visual.SetShouldDetectMonitorScaleChanges(false)?;
        visual.SetRasterizationScale(1.)?;
        visual.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR::default())?;
        browser.controller.SetBounds(RECT {
            right: page.width,
            bottom: page.height,
            ..Default::default()
        })?;
        browser.controller.SetIsVisible(true)?;
        let web = browser.controller.CoreWebView2()?;
        // Keep a pending page silent until it replaces the previous source.
        web.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
        let settings = web.Settings()?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        let mut token = EventRegistrationToken::default();
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                let args = args.ok_or(E_POINTER)?;
                let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                args.PermissionKind(&mut kind)?;
                // Animated stingers and alerts have no click to start playback.
                args.SetState(if kind == COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY {
                    COREWEBVIEW2_PERMISSION_STATE_ALLOW
                } else {
                    COREWEBVIEW2_PERMISSION_STATE_DENY
                })
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                args.ok_or(E_POINTER)?.SetHandled(true)
            })),
            &mut token,
        )?;
        web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| {
                args.ok_or(E_POINTER)?.SetCancel(true)
            })),
            &mut token,
        )?;
        let location = HSTRING::from(page.url.as_str());
        let error = if page.url.scheme() == "file" {
            FILE
        } else {
            PAGE
        };
        let label = page.label();
        let fps = page.fps;
        if !browser.options.css.trim().is_empty() {
            let style = HSTRING::from(browser.options.style_script());
            web.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |sender, _| {
                    sender.ok_or(E_POINTER)?.ExecuteScript(
                        &style,
                        &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))),
                    )
                })),
                &mut token,
            )?;
        }
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let args = args.ok_or(E_POINTER)?;
                let mut raw = PWSTR::null();
                args.Uri(&mut raw)?;
                let uri = CoTaskMemPWSTR::from(raw);
                if !page.allows_navigation(&uri.to_string()) {
                    args.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let weak = Rc::downgrade(self);
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                if let Some(load) = weak.upgrade() {
                    let mut ok = FALSE;
                    let success =
                        args.is_some_and(|a| a.IsSuccess(&mut ok).is_ok() && ok.as_bool());
                    load.finish(h, if success { Ok(()) } else { Err(error) });
                }
                Ok(())
            })),
            &mut token,
        )?;
        let mut pid = 0;
        web.BrowserProcessId(&mut pid)?;
        let item = GraphicsCaptureItem::CreateFromVisual(&browser.root)?;
        let target = Target::browser(&label, pid, item, fps);
        self.source.replace(Some((browser, target)));
        if web.Navigate(&location).is_err() {
            self.finish(h, Err(error));
        }
        Ok(())
    }
}

// One startup request at a time, independent of the interactive dialog.
#[derive(Default)]
pub(super) struct Restore {
    devices: std::collections::VecDeque<String>,
    pending: Option<(String, Rc<Load>)>,
}

impl super::Window {
    pub(super) unsafe fn restore_browsers(&mut self) {
        let doc = &self.ui.doc;
        let devices = &mut self.browser_restore.devices;
        for scene in std::iter::once(doc.scene()).chain(&doc.scenes) {
            for (_, v) in scene.videos() {
                if v.kind == super::SourceList::Browser
                    && !v.device.is_empty()
                    && !devices.contains(&v.device)
                {
                    devices.push_back(v.device.clone());
                }
            }
        }
        self.restore_next();
    }

    unsafe fn restore_next(&mut self) {
        while let Some(device) = self.browser_restore.devices.pop_front() {
            // The layer may have been removed while another page was opening.
            if !self.ui.doc.scenes.iter().any(|scene| {
                scene.videos().any(|(_, v)| {
                    v.kind == super::SourceList::Browser
                        && v.device == device
                        && v.session.is_none()
                })
            }) {
                continue;
            }
            let pending = saved::read(&device).and_then(|(address, options)| {
                let page = options.validate(&address).ok()?;
                self.start_browser(page, address, options).ok()
            });
            if let Some(load) = pending {
                self.browser_restore.pending = Some((device, load));
                SetTimer(self.h, super::RESTORE_BROWSER_TIMER, 30_000, None);
                break;
            }
            if self.ui.page == super::Page::Studio {
                self.ui.notice(
                    "Couldn’t reopen a browser. Use Change source to reconnect.",
                    true,
                );
            }
        }
    }

    unsafe fn restore_ready(&mut self) {
        let Some((device, load)) = &self.browser_restore.pending else {
            return;
        };
        let Some(result) = load.done.get() else {
            return;
        };
        let _ = KillTimer(self.h, super::RESTORE_BROWSER_TIMER);
        if let (Ok(()), Some((browser, target))) = (result, load.source.take()) {
            let id = (1..).find(|key| !self.sessions.contains_key(key)).unwrap();
            self.ui.reconnect_browser(device, (id, target.name.clone()));
            self.sessions.insert(id, (target, Some(browser)));
            self.prune_sessions();
            self.preview_sources.clear();
        } else if self.ui.page == super::Page::Studio {
            self.ui.notice(
                "Couldn’t reopen a browser. Use Change source to reconnect.",
                true,
            );
        }
        self.browser_restore.pending = None;
        self.restore_next();
        self.redraw();
    }

    pub(super) unsafe fn open_browser(&mut self, input: &str) {
        let result = self.ui.browser.validate(input).and_then(|page| {
            self.start_browser(page, input.trim().to_owned(), self.ui.browser.clone())
                .map_err(|_| RUNTIME)
        });
        match result {
            Ok(pending) => {
                self.browser_load = Some(pending);
                SetTimer(self.h, super::BROWSER_TIMER, 30_000, None);
            }
            Err(message) => {
                self.ui.finding_sources = false;
                self.ui.notice(message, true);
            }
        }
    }

    unsafe fn start_browser(
        &mut self,
        page: BrowserPage,
        address: String,
        options: BrowserDraft,
    ) -> Result<Rc<Load>> {
        if self.browser_queue.is_none() && DispatcherQueue::GetForCurrentThread().is_err() {
            self.browser_queue = Some(CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_STA,
            })?);
        }
        let folder = super::path().map_err(|_| E_FAIL)?.with_file_name("Browser");
        let h = self.h;
        let pending = Rc::new(Load::default());
        let weak = Rc::downgrade(&pending);
        // A cancelled or superseded request cannot replace the current source.
        let handler =
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |status, env| {
                let Some(load) = weak.upgrade() else {
                    return Ok(());
                };
                let create = || -> Result<()> {
                    status?;
                    let env = env.ok_or(E_FAIL)?.cast::<ICoreWebView2Environment3>()?;
                    let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(
                        Box::new(move |status, view| {
                            let Some(load) = weak.upgrade() else {
                                return Ok(());
                            };
                            if status
                                .and_then(|_| {
                                    load.navigate(h, view.ok_or(E_FAIL)?, page, address, options)
                                })
                                .is_err()
                            {
                                load.finish(h, Err(RUNTIME));
                            }
                            Ok(())
                        }),
                    );
                    env.CreateCoreWebView2CompositionController(h, &handler)
                };
                if create().is_err() {
                    load.finish(h, Err(RUNTIME));
                }
                Ok(())
            }));
        CreateCoreWebView2EnvironmentWithOptions(
            None,
            &HSTRING::from(folder.as_os_str()),
            None,
            &handler,
        )?;
        Ok(pending)
    }

    pub(super) unsafe fn browser_timeout(&mut self, timer: usize) {
        let _ = KillTimer(self.h, timer);
        let pending = if timer == super::RESTORE_BROWSER_TIMER {
            self.browser_restore.pending.as_ref().map(|(_, load)| load)
        } else {
            self.browser_load.as_ref()
        };
        if let Some(load) = pending {
            load.finish(self.h, Err(PAGE));
        }
    }

    pub(super) unsafe fn browser_ready(&mut self) {
        self.restore_ready();
        let Some(load) = &self.browser_load else {
            return;
        };
        let Some(result) = load.done.get() else {
            return;
        };
        let source = load.source.take();
        self.browser_load = None;
        let _ = KillTimer(self.h, super::BROWSER_TIMER);
        if self.ui.page != super::Page::Browser {
            return;
        }
        self.ui.finding_sources = false;
        match (result, source) {
            (Ok(()), Some((browser, target))) => {
                self.select_target(target, Some(browser));
                if self.ui.page == super::Page::Studio {
                    self.set(super::Field::Name, "");
                    self.set(super::Field::BrowserCss, "");
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(self.h);
                }
            }
            (Err(message), _) => self.ui.notice(message, true),
            _ => self.ui.notice(PAGE, true),
        }
        self.redraw();
    }
}

#[cfg(test)]
#[test]
fn webview2_opens_a_file_url_with_relative_assets_and_css() -> Result<()> {
    use std::time::{Duration, Instant};
    use windows::{
        core::w, Graphics::Capture::GraphicsCaptureSession, Win32::UI::WindowsAndMessaging::*,
    };

    unsafe fn wait(until: impl Fn() -> bool) {
        let start = Instant::now();
        let mut msg = MSG::default();
        while !until() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "WebView2 timed out"
            );
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let mut version = PWSTR::null();
        let runtime = GetAvailableCoreWebView2BrowserVersionString(None, &mut version).is_ok();
        drop(CoTaskMemPWSTR::from(version));
        if !runtime || !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            println!("Skipped local overlay runtime check: WebView2 or Windows Graphics Capture unavailable");
            RoUninitialize();
            return Ok(());
        }
        let h = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            800,
            600,
            None,
            None,
            None,
            None,
        )?;
        {
            let mut window = super::Window::new(h, capture_studio::studio::Studio::default())?;
            let fixture =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/browser overlay.html");
            let address = url::Url::from_file_path(fixture).unwrap().to_string();
            let options = BrowserDraft {
                width: "956".into(),
                height: "410".into(),
                ..Default::default()
            };
            let load =
                window.start_browser(options.validate(&address).unwrap(), address, options)?;
            wait(|| load.done.get().is_some());
            assert_eq!(load.done.get(), Some(Ok(())));
            let (browser, _) = load.source.take().unwrap();
            let web = browser.controller.CoreWebView2()?;
            let result = Rc::new(RefCell::new(None));
            let out = result.clone();
            web.ExecuteScript(
                w!("[location.protocol, innerWidth, innerHeight, getComputedStyle(document.querySelector('div')).width, getComputedStyle(document.body).overflow]"),
                &ExecuteScriptCompletedHandler::create(Box::new(move |status, value| {
                    out.replace(Some(value));
                    status
                })),
            )?;
            wait(|| result.borrow().is_some());
            let actual: serde_json::Value = serde_json::from_str(&result.take().unwrap()).unwrap();
            assert_eq!(
                actual,
                serde_json::json!(["file:", 956, 410, "137px", "hidden"])
            );
            println!(
                "WebView2 verified local file, custom viewport, relative CSS and injected styles"
            );
        }
        DestroyWindow(h)?;
        RoUninitialize();
        Ok(())
    }
}
