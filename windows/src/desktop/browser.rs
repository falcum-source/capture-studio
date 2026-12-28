//! A browser source is a WebView2 composition visual, never a user's browser
//! window. Keep WebView2 on the UI apartment. Only the agile capture item
//! and audio process ID cross to the recorder.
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
                args.ok_or(E_POINTER)?
                    .SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)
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

impl super::Window {
    pub(super) unsafe fn open_browser(&mut self, input: &str) {
        let result = self.ui.browser.validate(input).and_then(|page| {
            self.start_browser(page, input.trim().to_owned())
                .map_err(|_| RUNTIME)
        });
        if let Err(message) = result {
            self.ui.finding_sources = false;
            self.ui.notice(message, true);
        }
    }

    unsafe fn start_browser(&mut self, page: BrowserPage, address: String) -> Result<()> {
        let options = self.ui.browser.clone();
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
        self.browser_load = Some(pending);
        SetTimer(self.h, super::BROWSER_TIMER, 30_000, None);
        Ok(())
    }

    pub(super) unsafe fn browser_timeout(&mut self) {
        let _ = KillTimer(self.h, super::BROWSER_TIMER);
        if let Some(load) = &self.browser_load {
            load.finish(self.h, Err(PAGE));
        }
    }

    pub(super) unsafe fn browser_ready(&mut self) {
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
                self.set(super::Field::Name, "");
                self.set(super::Field::BrowserCss, "");
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(self.h);
            }
            (Err(message), _) => self.ui.notice(message, true),
            _ => self.ui.notice(PAGE, true),
        }
        self.redraw();
    }
}
