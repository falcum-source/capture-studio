mod audience;
mod browser;
mod events;
mod feeds;
mod panels;
mod settings;
mod surface;
use crate::{
    capture::Capture,
    screen::{Plan, Target},
};
use capture_studio::audience::Tab;
use capture_studio::studio::Backdrop;
use capture_studio::{
    check::Report,
    draw::{Canvas, ACCENT},
    editor::{
        Action, Drag, Editor, Effect, Field, Page, Preview, PreviewConfig, SourceList,
        WindowVisibility,
    },
    live::Mode,
    obs::Pick,
    outputs::{Destination, SLOTS},
    pacing::EditorClock,
    panels::{Command as PanelCommand, Panel, COUNT},
    record::{Repair, Repaired},
    studio::{valid_server, Feed, Studio, VideoSource},
    transform::Handle,
    transition::{Snapshot, Switch, Transition},
    updates::{Command as Update, State as UpdateState},
};
use std::{cell::RefCell, fs, mem::size_of, path::PathBuf};
use windows::{
    core::{w, Result, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::*, Threading::*, WinRT::*},
        UI::{
            Controls::{Dialogs::*, EM_SETLIMITTEXT, EM_SETSEL, MARGINS},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::{
                Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NOTIFYICONDATAW, NOTIFY_ICON_MESSAGE,
            },
            WindowsAndMessaging::*,
        },
    },
};
fn path() -> std::io::Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(std::io::ErrorKind::NotFound)?)
        .join("Capture Studio");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("settings.txt"))
}

fn recording_path() -> std::io::Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("USERPROFILE").ok_or(std::io::ErrorKind::NotFound)?)
            .join("Videos")
            .join("Capture Studio"),
    )
}

fn recordings() -> std::io::Result<PathBuf> {
    let dir = recording_path()?;
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn write(doc: &Studio) -> std::io::Result<()> {
    let dest = path()?;
    let temp = dest.with_extension("tmp");
    fs::write(&temp, serde_json::to_vec(doc)?)?;
    fs::rename(temp, dest)
}

unsafe fn save_key(slot: usize, doc: &Destination, key: &str) -> Result<()> {
    let mut blob = doc.credential_blob(key);
    crate::secrets::write(&doc.credential(slot), &mut blob)
}

unsafe fn choose_image(h: HWND) -> Option<PathBuf> {
    choose_file(h, w!("PNG pictures\0*.png\0\0"), w!("Choose a picture"))
}
unsafe fn choose_file(
    h: HWND,
    filter: windows::core::PCWSTR,
    title: windows::core::PCWSTR,
) -> Option<PathBuf> {
    let mut file = [0u16; 4096];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: h,
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrFilter: filter,
        lpstrTitle: title,
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !GetOpenFileNameW(&mut dialog).as_bool() {
        return None;
    }
    let len = file.iter().position(|&n| n == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&file[..len])))
}

unsafe fn choose_movie(h: HWND) -> Option<PathBuf> {
    let mut name = [0u16; 4096];
    let dir = HSTRING::from(recordings().ok()?.as_os_str());
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: h,
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        lpstrFilter: w!("Capture Studio movies\0*.mp4\0\0"),
        lpstrTitle: w!("Choose a recording to fix · Saves a copy beside the original"),
        lpstrInitialDir: windows::core::PCWSTR(dir.as_ptr()),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !GetOpenFileNameW(&mut dialog).as_bool() {
        return None;
    }
    use std::os::windows::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_wide(
        &name[..name.iter().position(|v| *v == 0)?],
    )))
}

unsafe fn choose_obs(h: HWND, pick: Pick) -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("obs-studio")
        .join("basic");
    let (folder, title, filter) = match pick {
        Pick::Scenes => (
            appdata.join("scenes"),
            w!("Choose OBS scene collection"),
            w!("OBS scene collections\0*.json\0\0"),
        ),
        Pick::Profile => (
            appdata.join("profiles"),
            w!("Choose OBS profile"),
            w!("OBS video profiles\0*.ini\0\0"),
        ),
    };
    let initial = HSTRING::from(folder.as_os_str());
    let mut file = [0u16; 4096];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: h,
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrFilter: filter,
        lpstrTitle: title,
        lpstrInitialDir: windows::core::PCWSTR(initial.as_ptr()),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !GetOpenFileNameW(&mut dialog).as_bool() {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(
        &file[..file.iter().position(|v| *v == 0)?],
    )))
}

thread_local! {static WINDOW:RefCell<Option<Window>>=const{RefCell::new(None)};}
const CHAT_FILE: u32 = WM_APP + 17;
const SOURCE_SCROLL_TIMER: usize = 31;
const MODAL_FRAME_TIMER: usize = 32;
const BROWSER_PICK: u32 = WM_APP + 18;
const BROWSER_READY: u32 = WM_APP + 16;
const SOURCES_READY: u32 = WM_APP + 15;
const ALERT_FILE: u32 = WM_APP + 14;
const OWNER_PICK: u32 = WM_APP + 12;
const OWNER_READY: u32 = WM_APP + 13;
const FIX_READY: u32 = WM_APP + 10;
const FIX_PICK: u32 = WM_APP + 9;
const PAIRED: u32 = WM_APP + 8;
const UPDATE_READY: u32 = WM_APP + 7;
const PC_READY: u32 = WM_APP + 2;
const OBS_PICK: u32 = WM_APP + 6;
const FINISHED: u32 = WM_APP + 3;
const TRAY: u32 = WM_APP + 4;
const MODEL: u32 = WM_APP + 5;
const STATUS: usize = 22;

const REOPEN: usize = 24;
const UPDATE_TIMER: usize = 25;
const NAV_TIMER: usize = 26;
const BROWSER_TIMER: usize = 28;
const RESTORE_BROWSER_TIMER: usize = 33;
const PICK: u32 = WM_APP + 1;
const FIELDS: [Field; 17] = [
    Field::Name,
    Field::Server,
    Field::Key,
    Field::BrowserWidth,
    Field::BrowserHeight,
    Field::BrowserFps,
    Field::BrowserCss,
    Field::X,
    Field::Y,
    Field::Width,
    Field::Height,
    Field::CropLeft,
    Field::CropTop,
    Field::CropRight,
    Field::CropBottom,
    Field::Bitrate,
    Field::StreamDelay,
];

struct RepairJob {
    control: std::sync::Arc<Repair>,
    thread: std::thread::JoinHandle<std::io::Result<Repaired>>,
}

struct Window {
    feeds: feeds::Feeds,
    h: HWND,
    settings: Option<settings::Dialog>,
    panels: [Option<panels::Floating>; COUNT],
    panel_drag: Option<panels::Dragging>,
    sessions: std::collections::HashMap<usize, (Target, Option<browser::Browser>)>,
    preview_sources: Vec<(usize, VideoSource)>,
    targets: Vec<Target>,
    browser_load: Option<std::rc::Rc<browser::Load>>,
    browser_restore: browser::Restore,
    browser_queue: Option<windows::System::DispatcherQueueController>,
    source_picker: Option<std::sync::mpsc::Receiver<Vec<Target>>>,
    capture: Option<Capture>,
    frames: EditorClock,
    modal_timer: bool,
    preview: Option<crate::preview::Preview>,
    preview_request: Option<PreviewConfig>,
    retries: usize,
    monitor: capture_studio::performance::Monitor,
    downloading: bool,
    meter: Option<crate::audio::Meter>,
    meters_active: bool,
    previous_peaks: [u16; 2],
    previous_apps: [u16; capture_studio::sound::routing::MAX_APPS],
    patch_pixels: Vec<u8>,
    ui: Editor,
    guests: audience::Guests,
    canvas: Option<Canvas>,
    surface: Option<Backdrop>,
    backdrop: Backdrop,
    paint_session: Option<surface::PaintSession>,
    pending: [String; SLOTS],
    hotkeys: crate::hotkeys::Hotkeys,
    nudge_key: Option<VIRTUAL_KEY>,
    repair_worker: Option<RepairJob>,
    update_worker: Option<std::sync::mpsc::Receiver<UpdateState>>,
    pause_download: std::sync::Arc<std::sync::atomic::AtomicBool>,
    update_due: bool,
    probe: Option<std::sync::mpsc::Receiver<(Studio, Report, bool)>>,
    scale: f32,
    fields: [HWND; FIELDS.len()],
    font: HFONT,
    field_bounds: [Option<RECT>; FIELDS.len()],
}
impl Window {
    unsafe fn create_fields(h: HWND) -> Result<[HWND; FIELDS.len()]> {
        let mut fields = [HWND::default(); FIELDS.len()];
        for (i, field) in FIELDS.iter().enumerate() {
            let style = match field {
                Field::Key => ES_AUTOHSCROLL | ES_PASSWORD,
                Field::Bitrate | Field::StreamDelay => ES_NUMBER | ES_CENTER,
                Field::BrowserCss => ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN,
                _ => ES_AUTOHSCROLL,
            };
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WINDOW_STYLE(style as u32),
                0,
                0,
                1,
                1,
                h,
                HMENU((100 + i) as _),
                None,
                None,
            )?;
            SendMessageW(
                edit,
                EM_SETLIMITTEXT,
                // Keep one extra character so an overlong paste fails validation
                // instead of silently saving a truncated server or stream key.
                WPARAM(match field {
                    Field::Name => 80,
                    Field::Server => capture_studio::editor::URL_LIMIT + 1,
                    Field::Key => 1025,
                    Field::Bitrate => 9,
                    Field::StreamDelay => 4,
                    Field::BrowserWidth | Field::BrowserHeight => 5,
                    Field::BrowserFps => 3,
                    Field::BrowserCss => capture_studio::editor::CSS_LIMIT + 1,
                    _ => 24,
                }),
                LPARAM(0),
            );
            surface::install_edit(edit)?;
            fields[i] = edit;
        }
        Ok(fields)
    }
    unsafe fn new(h: HWND, doc: Studio) -> Result<Self> {
        let fields = Self::create_fields(h)?;
        Ok(Self {
            h,
            settings: None,
            feeds: Default::default(),
            panels: Default::default(),
            panel_drag: None,
            sessions: Default::default(),
            preview_sources: vec![],
            targets: vec![],
            browser_load: None,
            browser_restore: Default::default(),
            browser_queue: None,
            source_picker: None,
            capture: None,
            frames: EditorClock::default(),
            modal_timer: false,
            preview: None,
            preview_request: None,
            retries: 0,
            monitor: Default::default(),
            downloading: false,
            meter: None,
            meters_active: false,
            previous_peaks: [0; 2],
            previous_apps: Default::default(),
            patch_pixels: Vec::new(),
            pending: Default::default(),
            hotkeys: Default::default(),
            nudge_key: None,
            probe: None,
            update_worker: None,
            pause_download: Default::default(),
            update_due: false,
            repair_worker: None,
            ui: Editor::new(doc),
            guests: Default::default(),
            canvas: None,
            surface: None,
            backdrop: Backdrop::Opaque,
            paint_session: surface::PaintSession::start(),
            scale: 0.,
            fields,
            font: HFONT::default(),
            field_bounds: [None; FIELDS.len()],
        })
    }
    unsafe fn create(h: HWND) -> Result<Self> {
        let saved = path().and_then(fs::read_to_string).unwrap_or_default();
        let mut window = Self::new(h, Studio::read(&saved, || 0))?;
        window.ui.auto_updates = crate::upgrade::automatic();
        window.devices();
        if let Err(e) = window.hotkeys.sync(h, &window.ui.doc) {
            window.ui.notice(&e, true);
        }
        if saved.is_empty() {
            window.check_pc(true);
        }
        Ok(window)
    }
    unsafe fn tray(&self, action: NOTIFY_ICON_MESSAGE) {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.h,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY,
            hIcon: HICON(GetClassLongPtrW(self.h, GCLP_HICON) as _),
            ..Default::default()
        };
        let text = if self.ui.live.as_ref().is_some_and(|live| live.replay > 0) {
            "Capture Studio · Click to open · Right-click to save replay"
        } else {
            "Capture Studio · Click to open"
        };
        for (c, v) in data.szTip.iter_mut().zip(text.encode_utf16()) {
            *c = v;
        }
        let _ = Shell_NotifyIconW(action, &data);
    }
    unsafe fn model(&mut self) {
        if !self.ui.doc.strong || self.downloading {
            return;
        }
        let Ok(dest) = path().map(|p| p.with_file_name("noise.bin")) else {
            return;
        };
        let hwnd = self.h.0 as usize;
        self.downloading = true;
        if !dest.exists() {
            self.ui
                .notice("Downloading strong noise cancelling · 30 MB", false);
        }
        if std::thread::Builder::new()
            .name("model".into())
            .spawn(move || {
                let ok = crate::download::model(&dest).is_ok();
                let _ = PostMessageW(HWND(hwnd as _), MODEL, WPARAM(ok as usize), LPARAM(0));
            })
            .is_err()
        {
            self.model_ready(false);
        }
    }
    unsafe fn model_ready(&mut self, ok: bool) {
        self.downloading = false;
        if self.ui.doc.strong {
            if ok {
                if let Some(control) = self
                    .capture
                    .as_ref()
                    .map(|c| &c.state.control)
                    .or_else(|| self.meter.as_ref().map(|m| &m.control))
                {
                    control
                        .model_updated
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
                self.ui.notice("Strong noise cancelling is ready.", false);
            } else {
                self.ui.doc.strong = false;
                self.persist();
                self.ui.notice(
                    "Download failed. Turn strong noise cancelling on to retry.",
                    true,
                );
            }
            self.redraw();
        }
    }
    unsafe fn auto_update(&mut self, periodic: bool) {
        if !self.ui.auto_updates {
            return;
        }
        let busy = self.capture.is_some() || self.repair_worker.is_some();
        self.update_due |= periodic;
        if let Some(command) = self.ui.updates.automatic(self.update_due, busy) {
            self.update_due = false;
            self.update(command);
        }
    }
    unsafe fn update(&mut self, command: Update) {
        use UpdateState::*;
        if self.capture.is_some() || self.update_worker.is_some() {
            return;
        }
        if let (Update::Install, Ready(release)) = (command, &self.ui.updates) {
            if self.ui.page != Page::Updates {
                return;
            }
            if self.repair_worker.is_some() {
                self.ui
                    .notice("Finish or cancel the MP4 repair before restarting.", true);
                return;
            }
            if self.ui.checking || self.downloading {
                self.ui.notice(
                    "Finish the PC check or audio download before restarting.",
                    true,
                );
                return;
            }
            self.hotkeys.clear(self.h);
            match crate::upgrade::restart(release) {
                Ok(()) => {
                    self.ui.updates = Current;
                    let _ = PostMessageW(self.h, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                Err(msg) => {
                    self.ui.updates = Error(msg);
                    let _ = self.hotkeys.sync(self.h, &self.ui.doc);
                }
            }
            return;
        }
        let download = match (command, &self.ui.updates) {
            (Update::Check, Idle | Unpublished | Current | Error(_)) => None,
            (Update::Download, Available(release)) => Some(release.clone()),
            _ => return,
        };
        self.ui.updates = if download.is_some() {
            Downloading
        } else {
            Checking
        };
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let hwnd = self.h.0 as usize;
        self.update_worker = Some(rx);
        let pause = self.pause_download.clone();
        pause.store(false, std::sync::atomic::Ordering::Relaxed);
        let result = std::thread::Builder::new()
            .name("updates".into())
            .spawn(move || {
                let answer = match download {
                    Some(release) => crate::upgrade::download(release, &pause),
                    None => crate::upgrade::check(),
                };
                if tx.send(answer.unwrap_or_else(Error)).is_ok() {
                    let _ = PostMessageW(HWND(hwnd as _), UPDATE_READY, WPARAM(0), LPARAM(0));
                }
            });
        if result.is_err() {
            self.update_worker = None;
            self.ui.updates = Error("Couldn’t start an update check.");
        }
    }
    unsafe fn update_ready(&mut self) {
        if let Some(result) = self.update_worker.as_ref().and_then(|r| r.try_recv().ok()) {
            self.update_worker = None;
            self.ui.updates = result;
            self.auto_update(false);
            if self.ui.page == Page::Updates || matches!(self.ui.updates, UpdateState::Ready(_)) {
                self.redraw();
            }
        }
    }
    unsafe fn repair(&mut self, source: PathBuf) {
        if self.capture.is_some() || self.repair_worker.is_some() {
            return;
        }
        let control = std::sync::Arc::new(Repair::default());
        let job = control.clone();
        let hwnd = self.h.0 as usize;
        match std::thread::Builder::new()
            .name("MP4 timeline".into())
            .spawn(move || {
                let result = job.copy(&source);
                let _ = PostMessageW(HWND(hwnd as _), FIX_READY, WPARAM(0), LPARAM(0));
                result
            }) {
            Err(_) => self.ui.notice("Couldn’t start a repair. Try again.", true),
            Ok(thread) => {
                self.pause_download
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                self.repair_worker = Some(RepairJob { control, thread });
                self.ui.repairing = Some(0);
                self.ui
                    .notice("Creating a new MP4 beside the original…", false);
                self.timer(self.focused());
            }
        }
        self.redraw();
    }
    unsafe fn repaired(&mut self) {
        let Some(job) = self.repair_worker.take() else {
            return;
        };
        self.ui.repairing = None;
        self.timer(self.focused());
        use std::io::ErrorKind;
        match job
            .thread
            .join()
            .unwrap_or_else(|_| Err(ErrorKind::Other.into()))
        {
            Ok(result) if result.partial => self.ui.notice(
                &format!("Saved {}. Skipped the incomplete last sample.", result.name),
                false,
            ),
            Ok(result) => self.ui.notice(
                &format!("Saved {} beside the original.", result.name),
                false,
            ),
            Err(e) if e.kind() == ErrorKind::InvalidData => self
                .ui
                .notice("Choose an older Capture Studio MP4 with no timeline.", true),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => self.ui.notice(
                "No complete recording found. The original is unchanged.",
                true,
            ),
            Err(e) if e.kind() == ErrorKind::Interrupted => self
                .ui
                .notice("Cancelled. The original is unchanged.", false),
            Err(_) => self.ui.notice(
                "Couldn’t save a copy. Check disk space and folder access.",
                true,
            ),
        }
        self.auto_update(false);
        self.redraw();
    }
    unsafe fn end_simulation(&mut self) {
        self.ui.simulation = None;
        events::clear_samples();
        self.redraw();
    }
    unsafe fn set_output(&mut self, mode: Mode, enabled: bool) {
        if self.check_scene() {
            return;
        }
        let Some(capture) = self.capture.as_mut() else {
            return;
        };
        if mode == Mode::Record && enabled && recordings().is_err() {
            self.ui.notice("Can’t open the recording folder.", true);
            return;
        }
        match capture.set_output(&mut self.ui, mode, enabled) {
            Ok(()) => self.timer(self.focused()),
            Err(message) => self.ui.notice(&message, true),
        }
    }
    unsafe fn start(&mut self, mode: Mode) {
        if self.ui.simulation.is_some() {
            self.end_simulation();
        }
        if self.capture.is_some() {
            self.set_output(mode, true);
            return;
        }
        if self.ui.checking {
            self.ui.notice("Wait for the PC check to finish.", true);
            return;
        }
        // A stream without replay needs no access to Videos. Optional replay
        // reports its own disk errors and lets the network outputs continue.
        let directory = if matches!(mode, Mode::Camera(_)) {
            recording_path()
        } else if mode == Mode::Stream {
            recording_path().inspect(|dir| {
                if self.ui.doc.replay != 0 {
                    let _ = fs::create_dir_all(dir);
                }
            })
        } else {
            recordings()
        };
        let (Ok(dir), Ok(config)) = (directory, path()) else {
            self.ui.notice("Can’t open the recording folder.", true);
            return;
        };
        self.stop_meter();
        // Release exclusive readers, keeping the last composition during startup.
        if let Some(preview) = &mut self.preview {
            preview.release_inputs();
        }
        self.sync_visibility(true);
        match Capture::start(
            self.h.0 as usize,
            FINISHED,
            &self.ui,
            mode,
            self.plan(),
            dir,
            config.with_file_name("noise.bin"),
        ) {
            Ok((c, live)) => {
                self.monitor = Default::default();
                self.ui.performance = Default::default();
                if mode == Mode::Stream {
                    self.ui.audience.use_board(c.board());
                    self.view_audience();
                }
                self.pause_download
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                self.capture = Some(c);
                self.ui.live = Some(live);
                self.sync_audience();
                self.ui.open(Page::Studio);
                self.tray(NIM_ADD);
                self.timer(self.focused());
                if self.ui.doc.strong {
                    self.model();
                }
            }
            Err(e) => {
                self.close_preview();
                self.ui.notice(&e, true);
            }
        }
    }
    fn devices(&mut self) {
        self.ui.microphones = crate::audio::endpoints(true);
        self.ui.outputs = crate::audio::endpoints(false);
    }
    unsafe fn stop_meter(&mut self) {
        self.meter = None;
        self.ui.testing_audio = false;
        self.ui.peaks = [0, 0];
        self.previous_peaks = [0; 2];
        self.ui.app_peaks.fill(0);
        self.previous_apps.fill(0);
        self.meters_active = false;
    }
    // Like the picture preview, meters stay active when another app has focus.
    // They also work with the picture preview disabled.
    unsafe fn sync_mixer(&mut self) {
        let Some(settings) = self.ui.meter_settings() else {
            if self.ui.testing_audio {
                self.ui.notice("Enable this input before testing.", true);
            }
            if self.meter.is_some() || self.ui.testing_audio {
                self.stop_meter();
            }
            return;
        };
        let doc = self.ui.draft.as_ref().unwrap_or(&self.ui.doc);
        if let Some(meter) = &self.meter {
            settings.store(&meter.control.settings);
            meter.control.app_levels.store(&doc.routing);
            return;
        }
        self.meter = path()
            .and_then(|dest| {
                crate::audio::Meter::start(
                    capture_studio::sound::Routes::from_studio(doc, self.plan().audio_pid(doc)),
                    settings,
                    self.ui.testing_audio,
                    dest.with_file_name("noise.bin"),
                )
            })
            .ok();
        self.meters_active = self.meter.is_some();
        if !self.meters_active {
            self.stop_meter();
            self.ui.notice("Could not start the audio meters.", true);
        }
    }
    unsafe fn animate_designer(&mut self) {
        if GetUpdateRect(self.h, None, false).as_bool() {
            return;
        }
        let Some(c) = self.canvas.as_mut() else {
            return;
        };
        let area = self
            .ui
            .audience
            .chat_preview
            .borrow_mut()
            .refresh(c, &self.ui.doc.audience.chat_style);
        let Some(bounds) = area else {
            self.redraw();
            return;
        };
        surface::bgra(c, bounds);
        if self.ui.preview == Preview::Visible
            && self
                .preview
                .as_ref()
                .is_some_and(|p| p.chat_patch(c, bounds).is_err())
        {
            self.redraw();
            return;
        }
        if !surface::region(
            self.h,
            c,
            bounds,
            &mut self.patch_pixels,
            self.backdrop != Backdrop::Opaque,
        ) {
            self.redraw();
        }
    }

    unsafe fn meters(&mut self, missed: u64) {
        let control = if let Some(meter) = &mut self.meter {
            if let Some(ok) = meter.result() {
                if self.ui.testing_audio {
                    self.stop_meter();
                } else {
                    // Keep the failed handle until the mixer closes so a
                    // failed media startup cannot trigger a repaint loop.
                    self.meters_active = false;
                    self.ui.peaks = [0; 2];
                    self.ui.app_peaks.fill(0);
                }
                self.ui.notice(
                    if ok {
                        "Level test finished."
                    } else {
                        "Input unavailable. Check your device and permissions."
                    },
                    !ok,
                );
                self.redraw();
                return;
            }
            &meter.control
        } else if let Some(c) = &self.capture {
            &c.state.control
        } else {
            return;
        };
        let peaks = control.peaks.read_display(&mut self.previous_peaks);
        let apps = control.app_peaks.read_display(&mut self.previous_apps);
        let changed = self.ui.update_meters(peaks, missed);
        let apps_changed = self.ui.update_app_meters(apps, missed);
        if !(changed || apps_changed) {
            return;
        }
        if !matches!(
            self.ui.page,
            Page::Studio | Page::PreviewMenu(..) | Page::LiveAudio | Page::Audio
        ) {
            return;
        }
        let detached = self.panels[Panel::Mixer as usize].as_mut().filter(|f| {
            matches!(self.ui.page, Page::Studio | Page::PreviewMenu(..))
                && IsWindowVisible(f.h).as_bool()
        });
        let hwnd = detached
            .as_ref()
            .map_or_else(|| self.settings.as_ref().map_or(self.h, |s| s.h), |f| f.h);
        // Pending paints own layout changes and will use the latest peaks.
        if GetUpdateRect(hwnd, None, false).as_bool() {
            return;
        }
        let canvas = match (&mut self.settings, detached) {
            (Some(dialog), _) => dialog.canvas.as_mut(),
            (_, Some(f)) => f.canvas.as_mut(),
            _ => self.canvas.as_mut(),
        };
        let Some(c) = canvas else { return };
        let composed = hwnd == self.h && self.backdrop != Backdrop::Opaque;
        if !surface::meters(
            hwnd,
            c,
            self.ui.peaks.into_iter().chain(self.ui.app_peaks),
            &mut self.patch_pixels,
            composed,
        ) {
            self.redraw();
        }
    }
    // Keep the audience panel updating while the user types in another app.
    fn background_status(&self) -> bool {
        self.capture.is_some() || self.ui.audience.listening()
    }
    fn output_pending(&self) -> bool {
        self.capture.is_some()
            && self
                .ui
                .live
                .as_ref()
                .is_some_and(|l| !l.stopping && (!l.started || l.changing))
    }
    unsafe fn timer(&mut self, focused: bool) {
        let minimized = IsIconic(self.h).as_bool();
        if minimized || (!focused && self.ui.testing_audio) {
            self.stop_meter();
        } else if let Some(c) = &self.capture {
            // Discard any peaks accumulated while the window was minimized.
            if self.canvas.is_none() {
                c.state.control.peaks.read();
                c.state.control.app_peaks.read();
            }
            self.meters_active = true;
        }
        let foreground_status = (self.repair_worker.is_some() && self.ui.page == Page::Replay)
            || self.ui.page == Page::Performance;
        // Elapsed time and bitrate belong to the visible preview even after Alt+Tab.
        // A recording shortcut must finish switching even while minimized,
        // so the next keypress operates on the confirmed outputs.
        if self.output_pending() {
            SetTimer(self.h, STATUS, 100, None);
        } else if !minimized && (self.background_status() || (focused && foreground_status)) {
            SetTimer(self.h, STATUS, 1000, None);
        } else {
            let _ = KillTimer(self.h, STATUS);
        }
    }
    unsafe fn tick(&mut self) {
        self.check_scene();
        let pending = self.output_pending();
        if !pending
            && (IsIconic(self.h).as_bool() || (!self.background_status() && !self.focused()))
        {
            self.timer(false);
            return;
        }
        if let Some(job) = &self.repair_worker {
            let percent = job.control.percent();
            if self.ui.page == Page::Replay && self.ui.repairing != Some(percent) {
                self.ui.repairing = Some(percent);
                self.redraw();
            }
        }
        if self.ui.doc.panels.feeds_visible() && self.ui.simulation.is_none() {
            let revision = self.ui.audience.board.try_lock().ok().map(|mut b| {
                b.sample_viewers(std::time::Instant::now());
                b.revision
            });
            if let Some(rev) = revision.filter(|r| *r != self.ui.audience.feed_revision) {
                self.ui.audience.feed_revision = rev;
                self.redraw();
            }
        }
        if (self.ui.audience.listening()
            || self
                .ui
                .live
                .as_ref()
                .is_some_and(|l| l.active(Mode::Stream)))
            && self.view_audience()
            && matches!(self.ui.page, Page::Audience(_))
        {
            self.redraw();
        }
        if let (Some(c), Some(live)) = (&mut self.capture, &mut self.ui.live) {
            let streaming = live.active(Mode::Stream);
            let replay = live.replay != 0;
            c.update(live, &mut self.ui.performance);
            let replay_changed = replay != (live.replay != 0);
            let audience_changed = streaming != live.active(Mode::Stream);
            if audience_changed {
                self.ui.audience.use_board(c.board());
            }
            self.monitor.sample(&mut self.ui.performance);
            if let Some(note) = c.notes.try_iter().last() {
                self.ui.notice(&note, false);
            }
            if replay_changed {
                self.tray(NIM_MODIFY);
            }
            if audience_changed {
                self.sync_audience();
                self.view_audience();
            }
            if pending && !self.output_pending() {
                self.timer(self.focused());
            }
            self.redraw();
        } else if self.ui.page == Page::Performance {
            let previous = (self.ui.performance.cpu, self.ui.performance.memory_mb);
            self.monitor.sample(&mut self.ui.performance);
            if previous.0.map(|v| (v * 10.).round())
                != self.ui.performance.cpu.map(|v| (v * 10.).round())
                || previous.1 != self.ui.performance.memory_mb
            {
                self.redraw();
            }
        }
    }
    unsafe fn stop(&mut self) {
        if let Some(c) = &self.capture {
            c.stop();
        }
        if let Some(live) = &mut self.ui.live {
            live.stopping = true;
        }
    }
    unsafe fn finished(&mut self) {
        let Some(mut c) = self.capture.take() else {
            return;
        };
        self.close_preview();
        self.stop_meter();
        self.timer(false);
        self.tray(NIM_DELETE);
        let result = c.join();
        if let Some(live) = &mut self.ui.live {
            c.update(live, &mut self.ui.performance);
        }
        // Keep the encoder snapshot, but start a clean idle CPU interval.
        self.ui.performance.cpu = None;
        self.monitor = Default::default();
        let live = self.ui.live.take();
        // A remote disconnect can end capture while Settings owns input.
        // Leave the draft and its window together until Save or Cancel.
        if self.ui.draft.is_none() {
            self.ui.open(Page::Studio);
        }
        self.sync_audience();
        self.view_audience();
        match result {
            Err(mut e) => {
                if let Some(name) = c.saved() {
                    e.push_str(&format!(" · Saved {name}"));
                }
                self.ui.notice(&e, true);
            }
            Ok(()) => {
                if let Some(live) = live {
                    let (note, error) =
                        live.completion(c.saved().as_deref(), c.notes.try_iter().last());
                    self.ui.notice(&note, error);
                }
            }
        }
        self.auto_update(false);
        self.redraw();
    }
    unsafe fn replay(&mut self) {
        if self.ui.live.as_ref().is_none_or(|live| live.replay == 0) || self.capture.is_none() {
            self.ui.notice(
                "Start a capture with the replay buffer enabled first.",
                true,
            );
        } else if let Some(c) = &self.capture {
            match c.save() {
                Ok(()) => self.ui.notice("Saving replay…", false),
                Err(e) => self.ui.notice(e, true),
            }
        }
    }
    unsafe fn check_pc(&mut self, initial: bool) {
        let doc = self.ui.draft.as_ref().unwrap_or(&self.ui.doc).clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let hwnd = self.h.0 as usize;
        self.ui.checking = true;
        self.probe = Some(rx);
        let started = std::thread::Builder::new()
            .name("PC check".into())
            .spawn(move || {
                let report = crate::hardware::probe(&doc);
                if tx.send((doc, report, initial)).is_ok() {
                    let _ = PostMessageW(HWND(hwnd as _), PC_READY, WPARAM(0), LPARAM(0));
                }
            });
        if started.is_err() {
            self.ui.checking = false;
            self.probe = None;
            self.ui.report = Some(Report::unavailable("Could not start the PC check."));
        }
    }
    unsafe fn pc_ready(&mut self) {
        let Some((source, report, initial)) = self.probe.take().and_then(|r| r.try_recv().ok())
        else {
            return;
        };
        self.ui.checking = false;
        let doc = self.ui.draft.as_ref().unwrap_or(&self.ui.doc);
        if doc.outputs == source.outputs
            && doc.tier == source.tier
            && doc.replay == source.replay
            && doc.full == source.full
        {
            if initial && self.ui.draft.is_none() {
                if let Some(plan) = &report.suggestion {
                    self.ui.doc.tier = plan.tier;
                    self.ui.doc.clean = plan.tier != 0;
                    self.ui.doc.normalise();
                }
                self.persist();
            } else if self.ui.draft.is_some() {
                self.ui.report = Some(report);
            }
        } else if self.ui.page == Page::Hardware {
            self.ui
                .notice("Your outputs changed. Run the check again.", true);
        }
        self.redraw();
    }
    fn input_window(&self) -> HWND {
        self.settings.as_ref().map_or(self.h, |s| s.h)
    }
    unsafe fn redraw(&self) {
        if IsIconic(self.h).as_bool() {
            return;
        }
        let _ = InvalidateRect(self.input_window(), None, false);
        for f in self.panels.iter().flatten() {
            if IsWindowVisible(f.h).as_bool() {
                let _ = InvalidateRect(f.h, None, false);
            }
        }
        if self.settings.is_some() && self.ui.page == Page::Appearance {
            let _ = InvalidateRect(self.h, None, false);
        }
    }
    unsafe fn read(&self, id: Field) -> String {
        let mut data = [0u16; capture_studio::editor::CSS_LIMIT + 2];
        let len = GetWindowTextW(self.fields[id as usize], &mut data);
        String::from_utf16_lossy(&data[..len as usize])
    }
    unsafe fn set(&self, id: Field, val: &str) {
        let _ = SetWindowTextW(self.fields[id as usize], &HSTRING::from(val));
    }
    unsafe fn sync_fields(&mut self) {
        for (i, field) in FIELDS.iter().enumerate() {
            let control = self.fields[i];
            if let Some(area) = self.ui.area(Action::Field(*field)) {
                let px = |v: f32| (v * self.scale).round() as i32;
                let b = RECT {
                    left: px(area.x),
                    top: px(area.y),
                    right: px(area.r()),
                    bottom: px(area.b()),
                };
                if self.field_bounds[i] != Some(b) {
                    let _ = SetWindowPos(
                        control,
                        None,
                        b.left,
                        b.top,
                        b.right - b.left,
                        b.bottom - b.top,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    if matches!(field, Field::Name | Field::X) && self.field_bounds[i].is_none() {
                        let _ = SetFocus(control);
                        SendMessageW(control, EM_SETSEL, WPARAM(0), LPARAM(-1));
                    }
                    self.field_bounds[i] = Some(b);
                }
            } else if self.field_bounds[i].take().is_some() {
                let _ = ShowWindow(control, SW_HIDE);
            }
        }
    }
    unsafe fn sync_visibility(&mut self, force: bool) {
        if IsIconic(self.h).as_bool() {
            return;
        }
        // Display affinity applies to the whole window. Use the monitor with
        // the largest share of the window, including on mixed-DPI desktops.
        let hide = self.ui.doc.hide_on_primary && {
            let main = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            !main.is_invalid() && MonitorFromWindow(self.h, MONITOR_DEFAULTTONEAREST) == main
        };
        self.sync_panel_visibility(force);
        let previous = self.ui.visibility;
        self.ui
            .visibility
            .sync(hide, force, std::time::Instant::now(), |hide| {
                let flag = if hide {
                    WDA_EXCLUDEFROMCAPTURE
                } else {
                    WDA_NONE
                };
                SetWindowDisplayAffinity(self.h, flag).is_ok()
            });
        self.ui.audience.protected = self.ui.visibility == WindowVisibility::Hidden;
        if previous != self.ui.visibility {
            self.redraw();
        }
    }
    unsafe fn preview_config(&self) -> Option<PreviewConfig> {
        if IsIconic(self.h).as_bool() {
            return None;
        }
        self.ui.preview_config()
    }
    unsafe fn close_preview(&mut self) {
        let _ = KillTimer(self.h, REOPEN);
        self.preview = None;
        self.ui.live_tiles = None;
        self.preview_request = None;
        self.ui.preview = Preview::Paused;
        self.preview_sources.clear();
        self.ui.video_status.fill(Default::default());
        self.retries = 0;
    }
    unsafe fn failed_preview(&mut self) {
        // Keep the request so a repaint or menu change cannot bypass backoff.
        let attempts = self.retries;
        let _ = KillTimer(self.h, REOPEN);
        self.preview = None;
        self.ui.live_tiles = None;
        self.ui.preview = Preview::Failed;
        self.retries = attempts + 1;
        if let Some(&delay) = [400, 1200, 3000].get(attempts) {
            SetTimer(self.h, REOPEN, delay, None);
        }
    }
    unsafe fn retry_preview(&mut self) {
        let _ = KillTimer(self.h, REOPEN);
        if self.ui.preview == Preview::Failed && self.preview_config().is_some() {
            self.ui.preview = Preview::Paused;
            let _ = InvalidateRect(self.h, None, false);
        }
    }
    unsafe fn editor_frame(&mut self, nested: bool) {
        let now = std::time::Instant::now();
        let chat = events::animated_chat();
        let designer = self.ui.page == Page::Audience(Tab::ChatDesign)
            && !IsIconic(self.h).as_bool()
            && self.ui.audience.chat_preview.borrow().animated();
        let simulation =
            self.ui.simulation.is_some() && self.capture.is_none() && !IsIconic(self.h).as_bool();
        // Static artwork is already composited. Wake for inputs, transitions,
        // local chat and capture handoff, even when the editor lacks focus.
        let preview = self.ui.preview == Preview::Starting
            || self.preview.as_ref().is_some_and(|p| {
                self.capture.is_some() || self.ui.audience.chat_frame().is_some() || p.needs_poll()
            });
        let visual = preview || designer || simulation || chat.is_some();
        // Windows pumps messages inside moves, resizes, menus and common dialogs.
        // A window timer wakes that loop even when the pointer stops. Retire it
        // as soon as our high-resolution loop takes over, including on cancel.
        if nested && (visual || self.meters_active) {
            if !self.modal_timer {
                self.modal_timer =
                    SetTimer(self.h, MODAL_FRAME_TIMER, USER_TIMER_MINIMUM, None) != 0;
            }
        } else if std::mem::take(&mut self.modal_timer) {
            let _ = KillTimer(self.h, MODAL_FRAME_TIMER);
        }
        // Both loops and continuous drag messages share the same deadline.
        if let Some(missed) = self.frames.take(now, visual, self.meters_active) {
            // Submit the bars before polling potentially slow video sources.
            if self.meters_active {
                self.meters(missed);
            }
            if preview {
                self.preview_tick(missed);
            }
            if simulation && self.ui.simulation_tick(now) {
                self.redraw();
            }
            if designer {
                self.animate_designer();
            }
            if let Some(h) = chat {
                let _ = InvalidateRect(h, None, false);
            }
        }
    }
    unsafe fn preview_tick(&mut self, missed: u64) {
        if self.preview_config().is_none() {
            self.close_preview();
            return;
        }
        if let Some(capture) = &self.capture {
            if self.preview.as_ref().is_none_or(|p| !p.is_live()) {
                if capture.state.preview.device.get().is_some() {
                    let _ = InvalidateRect(self.h, None, false);
                }
                return;
            }
        }
        let focused = self.focused();
        let Some(preview) = &mut self.preview else {
            return;
        };
        let start = std::time::Instant::now();
        let result = preview.tick(&mut self.ui, focused, missed);
        self.ui.preview_stats.poll_time(start.elapsed());
        match result {
            Ok(false) => return,
            Ok(true) => {
                self.ui.preview = Preview::Visible;
            }
            Err(_) => self.failed_preview(),
        }
        let _ = InvalidateRect(self.h, None, false);
    }
    unsafe fn sync_preview(&mut self) {
        let request = self.preview_config();
        if self.preview_request != request {
            self.close_preview();
            self.preview_request = request;
        }
        let Some(PreviewConfig { fps, lines, cursor }) = request else {
            return;
        };
        let changed = !self
            .ui
            .doc
            .videos_for_layout(self.ui.capture_vertical())
            .eq(self.preview_sources.iter().map(|(i, v)| (*i, v)));
        let feed = self.capture.as_ref().map(|c| &c.state.preview);
        if feed.is_some_and(|f| f.device.get().is_none()) {
            if changed || self.preview.is_none() {
                self.preview = None;
                self.ui.preview = Preview::Starting;
            }
            return;
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.is_live() != feed.is_some())
        {
            self.preview = None;
            self.ui.preview = Preview::Paused;
        }
        if changed || self.preview.as_ref().is_some_and(|p| p.pending()) {
            self.preview_sources = self
                .ui
                .doc
                .videos_for_layout(self.ui.capture_vertical())
                .map(|(i, v)| (i, v.clone()))
                .collect();
        } else if self.preview.is_some() || self.ui.preview == Preview::Failed {
            return;
        }
        let plan = self.plan();
        if let Some(preview) = &mut self.preview {
            preview.sync(plan, &mut self.ui);
            return;
        }
        if let Ok(mut preview) =
            crate::preview::Preview::open(self.h, &plan, fps, cursor, lines, feed.cloned())
        {
            preview.sync(plan, &mut self.ui);
            self.ui.preview_stats = Default::default();
            self.ui.preview_stats.shared = feed.is_some();
            self.preview = Some(preview);
            self.ui.preview = Preview::Visible;
            return;
        }
        self.failed_preview();
    }
    unsafe fn sync_surface(&mut self) {
        // Keep the material installed across activation changes, including
        // while Settings owns input. Reinstall only on style or policy changes.
        let wanted = self.ui.appearance().backdrop();
        if self.surface != Some(wanted) {
            self.surface = Some(wanted);
            if self.paint_session.is_some() {
                self.backdrop = surface::configure(self.h, wanted);
            }
        }
    }
    unsafe fn paint(&mut self, hwnd: HWND, dc: HDC) {
        if let Some(panel) = self.panel_for(hwnd) {
            self.paint_panel(panel, dc);
            return;
        }
        let settings = hwnd != self.h;
        if settings && self.input_window() != hwnd {
            return;
        }
        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_err() || IsIconic(self.h).as_bool() {
            return;
        }
        let (w, h) = (client.right, client.bottom);
        if w < 1 || h < 1 {
            return;
        }
        self.sync_surface();
        // Scale layout and hit targets together on save. Do not shift the
        // controls under the mouse while the slider is being dragged.
        let scale = if settings {
            settings::scale(w, h, self.settings_scale(hwnd))
        } else {
            (GetDpiForWindow(self.h) as f32 / 96. * self.ui.doc.appearance.scale as f32 / 100.)
                .min(w as f32 / self.ui.doc.panels.min_width())
                .min(h as f32 / self.ui.doc.panels.min_height())
                .max(0.25)
        };
        if hwnd == self.input_window() && self.scale != scale {
            self.scale = scale;
            let font = CreateFontW(
                -(15. * scale).round() as i32,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Segoe UI"),
            );
            for control in self.fields {
                SendMessageW(control, WM_SETFONT, WPARAM(font.0 as _), LPARAM(1));
            }
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font);
            }
            self.font = font;
        }
        self.sync_mixer();
        if !settings {
            self.sync_visibility(false);
            self.sync_audience();
            self.sync_preview();
        }
        let canvas = if settings {
            &mut self.settings.as_mut().unwrap().canvas
        } else {
            &mut self.canvas
        };
        if canvas
            .as_ref()
            .is_none_or(|c| c.pixels.width() != w as u32 || c.pixels.height() != h as u32)
        {
            *canvas = Some(Canvas::new(w as u32, h as u32, scale));
        }
        let c = canvas.as_mut().unwrap();
        c.scale = scale;
        c.backdrop = self.backdrop;
        if settings {
            self.ui.render(c);
        } else {
            self.ui.render_workspace(c);
        }
        for pixel in c.pixels.data_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let mut failed = false;
        if let Some(preview) = self.preview.as_mut().filter(|_| !settings) {
            if self.ui.preview == Preview::Visible {
                failed = preview.layout(&self.ui, c).is_err();
            }
        }
        let composed = !settings && self.backdrop != Backdrop::Opaque;
        if !composed || !surface::present(dc, &client, c.pixels.data()) {
            if composed {
                // Retry opaque on the next paint without changing saved preferences.
                self.backdrop = surface::configure(self.h, Backdrop::Opaque);
                let _ = InvalidateRect(self.h, None, false);
            }
            surface::opaque(dc, &client, c.pixels.data());
        }
        if failed {
            self.failed_preview();
            let _ = InvalidateRect(self.h, None, false);
        } else if !settings && self.ui.preview == Preview::Visible {
            self.retries = 0;
        }
        if !settings {
            self.sync_panels();
        }
        if hwnd == self.input_window() {
            self.sync_fields();
        }
    }
    fn prune_sessions(&mut self) {
        self.sessions.retain(|key, (_, browser)| {
            let active = self.ui.doc.scenes.iter().any(|scene| {
                scene
                    .videos()
                    .any(|(_, v)| v.session.as_ref().is_some_and(|(id, _)| id == key))
            });
            let keep = active || self.ui.history_uses_session(*key);
            if let Some(view) = browser.as_mut().filter(|_| keep) {
                let visible = self
                    .ui
                    .doc
                    .videos_for_layout(self.ui.capture_vertical())
                    .any(|(_, v)| v.session.as_ref().is_some_and(|(id, _)| id == key));
                view.sync(active, visible);
            }
            keep
        });
    }
    unsafe fn check_scene(&mut self) -> bool {
        if self
            .capture
            .as_mut()
            .is_some_and(|c| c.poll_scene(&mut self.ui))
        {
            if let Some(preview) = &mut self.preview {
                preview.select(None);
            }
            self.preview_sources.clear();
            self.sync_settings();
            self.persist();
            self.redraw();
            return true;
        }
        false
    }

    unsafe fn persist(&mut self) {
        self.persist_scene(None, false);
    }

    unsafe fn persist_scene(&mut self, mut switch: Option<Switch>, refresh: bool) {
        // This is the common commit point for clicks, pointer/key release,
        // native source pickers, and undo/redo. Don't rebuild the video
        // layers for a chat style, audio, panel, or preview-only change.
        let changed = self
            .capture
            .as_ref()
            .is_some_and(|c| refresh || c.scene_changed(&self.ui))
            && !matches!(self.ui.drag, Some(Drag::Source { .. } | Drag::Blur { .. }));
        if changed {
            let plan = self.plan();
            let capture_switch = if self.preview.is_some() {
                switch.clone()
            } else {
                switch.take()
            };
            if let Some(capture) = &mut self.capture {
                if let Err(message) = capture.scene(&mut self.ui, plan, capture_switch) {
                    switch = None;
                    self.preview_sources.clear();
                    self.ui.notice(&message, true);
                }
            }
        }
        if changed || refresh {
            if let Some(preview) = &mut self.preview {
                preview.select(switch);
            }
        }
        self.prune_sessions();
        if let Some(c) = &self.capture {
            c.audio(&self.ui.doc);
            if let Ok(mut options) = c.state.display.lock() {
                *options = self.ui.doc.audience_for_layout(self.ui.capture_vertical());
            }
        }
        if write(&self.ui.doc).is_err() {
            self.ui.notice("Could not save your settings.", true);
        }
    }
    unsafe fn apply(&mut self) {
        let Some(doc) = self.ui.draft.as_ref() else {
            return;
        };
        if doc
            .outputs
            .streams
            .iter()
            .any(|d| d.needs_server() && (d.server.len() > 2048 || !valid_server(&d.server)))
        {
            self.ui.notice(
                "Enter the server with its app path, for example rtmps://example.com/live.",
                true,
            );
            return;
        }
        if let Err(e) = self.hotkeys.change(self.h, &self.ui.doc, doc) {
            self.ui.notice(&e, true);
            return;
        }
        for (i, d) in doc.outputs.streams.iter().enumerate() {
            if d.site == 0 {
                continue;
            }
            let key = self.pending[i].trim();
            if !key.is_empty() && capture_studio::rtmp::Endpoint::new(d.address(), key).is_err() {
                let _ = self.hotkeys.sync(self.h, &self.ui.doc);
                self.ui.notice(
                    "Paste only the stream key, without the server URL, spaces or line breaks.",
                    true,
                );
                return;
            }
            if !key.is_empty() && save_key(i, d, key).is_err() {
                let _ = self.hotkeys.sync(self.h, &self.ui.doc);
                self.ui
                    .notice("Windows could not save the stream key.", true);
                return;
            }
        }
        if write(doc).is_err() {
            let _ = self.hotkeys.sync(self.h, &self.ui.doc);
            self.ui.notice("Could not save settings.", true);
            return;
        }
        // Delete superseded credentials only after the new settings are durable.
        for (i, old) in self.ui.doc.outputs.streams.iter().enumerate() {
            if old.site != 0 && old.credential(i) != doc.outputs.streams[i].credential(i) {
                crate::secrets::remove(&old.credential(i));
            }
        }
        let old = std::mem::replace(&mut self.ui.doc, self.ui.draft.take().unwrap());
        self.ui.open(Page::Studio);
        self.ui.notice("Settings saved", false);
        if self.capture.is_some() {
            use capture_studio::sound::Routes;
            let doc = &self.ui.doc;
            let routes = Routes::inputs_changed(&old, doc)
                .then(|| Routes::from_studio(doc, self.plan().audio_pid(doc)));
            let refresh = old.cursor != doc.cursor || old.vertical != doc.vertical;
            let outputs_edited = old.outputs != doc.outputs
                || old.tier != doc.tier
                || self.pending.iter().any(|key| !key.is_empty());
            let c = self.capture.as_mut().unwrap();
            if let Some(routes) = routes {
                let mut slot = c
                    .state
                    .control
                    .routes
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                *slot = Some(routes);
                c.audio(doc);
            } else {
                c.audio(doc);
            }
            if let Ok(mut options) = c.state.display.lock() {
                *options = doc.audience_for_layout(self.ui.capture_vertical());
            }
            if outputs_edited {
                self.ui.notice(
                    "Saved. Open files and streams keep their current format and destination.",
                    false,
                );
            }
            if refresh {
                self.persist_scene(None, true);
            }
            if let Err(message) = self.capture.as_mut().unwrap().update_settings(&mut self.ui) {
                self.ui.notice(&message, true);
            }

            self.timer(self.focused());
        }
        if !old.strong && self.ui.doc.strong {
            self.model();
        }
    }
    fn resolve(&self, input: &VideoSource) -> Option<Target> {
        if let Some((id, _)) = &input.session {
            return self.sessions.get(id).map(|(target, _)| target.clone());
        }
        Target::restore(input)
    }

    fn plan(&self) -> Plan {
        let mut plan = Plan::default();
        for (index, input) in self.ui.doc.videos_for_layout(self.ui.capture_vertical()) {
            if let Some(target) = self.resolve(input) {
                plan.targets.push((index, target));
            } else {
                plan.missing.push(index);
            }
        }
        plan
    }

    fn editing(&self) -> Option<&VideoSource> {
        self.ui
            .doc
            .scene()
            .layers
            .get(self.ui.editing_video?)?
            .video()
    }

    fn set_choices(&mut self, choices: Vec<Target>) {
        self.ui.finding_sources = false;
        let selected = self.editing().and_then(|v| self.resolve(v));
        self.ui.current_target =
            selected.and_then(|current| choices.iter().position(|t| t.same_source(&current)));
        self.ui.targets = choices.iter().map(|t| t.name.clone()).collect();
        self.targets = choices;
    }
    unsafe fn select_target(&mut self, target: Target, browser: Option<browser::Browser>) {
        let id = (1..).find(|key| !self.sessions.contains_key(key)).unwrap();
        let Some(mut input) = target.description(id) else {
            self.ui
                .notice("Source unavailable. Refresh and try again.", true);
            return;
        };
        if let Some(view) = &browser {
            let Some(device) = view.protected_settings() else {
                self.ui.notice(
                    "Windows couldn’t save this source. Turn off Reopen on startup to try again.",
                    true,
                );
                return;
            };
            input.device = device;
        }
        let temporary = input.session.is_some();
        if self.ui.select_target(input) {
            if temporary {
                self.sessions.insert(id, (target, browser));
            }
            // Re-selecting a failed device must retry even when its ID is unchanged.
            if let Some(preview) = &mut self.preview {
                preview.retry_failed();
            }
            self.preview_sources.clear();
            self.persist_scene(None, true);
        }
    }
    unsafe fn browse(&mut self, list: SourceList) {
        self.ui.open(Page::Targets);
        self.ui.target_offset = 0;
        self.ui.source_list = list;
        if list == SourceList::Displays {
            self.set_choices(Target::choices(list));
            return;
        }
        self.set_choices(vec![]);
        self.ui.finding_sources = true;
        if self.source_picker.is_some() {
            return;
        }
        // The slow checks run once per browse, never on a page turn.
        // Transfer descriptors only. No COM objects cross apartment boundaries.
        let (send, recv) = std::sync::mpsc::channel();
        let hwnd = self.h.0 as isize;
        if std::thread::Builder::new()
            .name("source-picker".into())
            .spawn(move || {
                let choices = if RoInitialize(RO_INIT_MULTITHREADED).is_ok() {
                    let found = Target::choices(list);
                    RoUninitialize();
                    found
                } else {
                    vec![]
                };
                if send.send(choices).is_ok() {
                    let _ = PostMessageW(HWND(hwnd as _), SOURCES_READY, WPARAM(0), LPARAM(0));
                }
            })
            .is_ok()
        {
            self.source_picker = Some(recv);
        } else {
            self.ui.finding_sources = false;
        }
    }
    unsafe fn sources_ready(&mut self) {
        let Some(rx) = self.source_picker.as_ref() else {
            return;
        };
        let Ok(found) = rx.try_recv() else {
            return;
        };
        self.source_picker = None;
        if self.ui.page == Page::Targets
            && self.ui.source_list != SourceList::Displays
            && self.ui.finding_sources
        {
            self.set_choices(found);
            self.redraw();
        }
    }

    unsafe fn act(&mut self, a: Action) {
        self.close_composer(false);
        self.finish_nudge();
        if a == Action::RetryPreview {
            if let Some(preview) = &mut self.preview {
                preview.retry_failed();
                self.preview_sources.clear();
            } else {
                self.close_preview();
            }
        }
        if self.ui.testing_audio && a != Action::TestLevels {
            self.stop_meter();
        }
        if a == Action::AudioList(capture_studio::editor::AudioEndpoint::Apps) {
            self.ui.set_audio_apps(crate::audio::apps::choices());
        } else if matches!(a, Action::AudioList(_)) {
            self.devices();
        }
        if matches!(self.ui.page, Page::Menu(_)) && !matches!(a, Action::Open(Page::Menu(_))) {
            self.ui.open(Page::Studio);
        }
        let old_vertical = self.ui.preview_doc().vertical;
        let old_page = self.ui.page;
        let old_scene = self.ui.doc.active;
        let strong = self.ui.doc.strong;
        let old_slot = self.ui.slot();
        let old_site =
            old_slot.and_then(|i| self.ui.draft.as_ref().map(|d| d.outputs.streams[i].site));
        if let Some(i) = old_slot {
            if self.ui.area(Action::Field(Field::StreamDelay)).is_some()
                && !matches!(a, Action::Close | Action::StreamDelay(_) | Action::Field(_))
            {
                if let Err(message) = self.ui.set_stream_delay(&self.read(Field::StreamDelay)) {
                    self.ui.notice(message, true);
                    self.redraw();
                    return;
                }
            }
            if self.ui.area(Action::Field(Field::Bitrate)).is_some()
                && !matches!(
                    a,
                    Action::Close
                        | Action::Automatic
                        | Action::SuggestedBitrate
                        | Action::TwitchMotion
                        | Action::TwitchDetail
                        | Action::Field(_)
                )
            {
                if let Err(message) = self.ui.set_stream_bitrate(&self.read(Field::Bitrate)) {
                    self.ui.notice(message, true);
                    self.redraw();
                    return;
                }
            }
            if self.ui.area(Action::Field(Field::Key)).is_some() {
                self.pending[i] = self.read(Field::Key);
            }
            if self.ui.area(Action::Field(Field::Server)).is_some() {
                let server = self.read(Field::Server);
                if let Some(doc) = &mut self.ui.draft {
                    doc.outputs.streams[i].server = server.trim().to_owned();
                }
            }
        }
        if matches!(
            a,
            Action::Open(Page::Audience(_) | Page::Obs(_) | Page::Updates)
        ) && self.ui.draft.as_ref().is_some_and(|doc| {
            serde_json::to_string(doc).ok() != serde_json::to_string(&self.ui.doc).ok()
                || self.pending.iter().any(|key| !key.is_empty())
        }) {
            self.ui
                .notice("Save or cancel your changes before leaving settings.", true);
            self.redraw();
            return;
        }
        let input = if a == Action::Apply && self.ui.page == Page::EditTransform {
            Field::TRANSFORM.map(|field| self.read(field)).join("\n")
        } else if a == Action::Apply {
            if old_page == Page::Browser {
                self.ui.browser.width = self.read(Field::BrowserWidth);
                self.ui.browser.height = self.read(Field::BrowserHeight);
                self.ui.browser.fps = self.read(Field::BrowserFps);
                self.ui.browser.css = self.read(Field::BrowserCss);
            }
            self.read(Field::Name)
        } else {
            String::new()
        };
        let simulating = self.ui.simulation.is_some();
        // Preserve the outgoing artwork before select_scene replaces its image cache.
        let before = (matches!(a, Action::SelectScene(i) if i != old_scene)
            && self.ui.doc.transition != Transition::Cut
            && (self.capture.is_some() || self.preview.is_some()))
        .then(|| Snapshot::new(&self.ui));
        let effect = self.ui.action(a, &input);
        if simulating && self.ui.simulation.is_none() {
            self.end_simulation();
        }
        match effect {
            Effect::TestLevels => {
                if self.ui.testing_audio {
                    self.stop_meter();
                } else {
                    self.ui.testing_audio = true;
                }
            }
            Effect::Start(mode) => self.start(mode),
            Effect::StopOutput(mode) => self.set_output(mode, false),
            Effect::Stop => self.stop(),
            Effect::SaveReplay => self.replay(),
            Effect::Audience(cmd) => self.audience_action(cmd),
            Effect::Update(cmd) => self.update(cmd),
            Effect::Chat => self.show_feed(Panel::Chat),
            Effect::Events => self.show_feed(Panel::Events),
            Effect::FeedControl(panel, control) => self.control_feed(panel, control),
            Effect::SaveReport => {
                let name = format!(
                    "Capture-Studio-Performance-{}.txt",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                );
                let saved = recordings().and_then(|dest| {
                    self.monitor.sample(&mut self.ui.performance);
                    fs::write(dest.join(&name), self.ui.performance_report())
                });
                if saved.is_ok() {
                    self.ui
                        .notice("Report saved in Videos → Capture Studio", false);
                } else {
                    self.ui
                        .notice("Couldn’t save the report. Check the Videos folder.", true);
                }
            }
            Effect::PickObs(pick) => {
                let _ = PostMessageW(self.h, OBS_PICK, WPARAM(pick as usize), LPARAM(0));
            }
            Effect::Targets(list) => self.browse(list),
            Effect::PickBrowserFile => {
                let _ = PostMessageW(self.h, BROWSER_PICK, WPARAM(0), LPARAM(0));
            }
            Effect::OpenBrowser => self.open_browser(&input),
            Effect::OpenTikTokLiveCenter => {
                let result = windows::Win32::UI::Shell::ShellExecuteW(
                    self.h,
                    w!("open"),
                    w!("https://livecenter.tiktok.com/"),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
                if result.0 as usize <= 32 {
                    self.ui
                        .notice("Open livecenter.tiktok.com in your browser.", true);
                }
            }
            Effect::RefreshBrowser(id) => {
                if let Some((_, Some(browser))) = self.sessions.get(&id) {
                    if browser.refresh().is_err() {
                        self.ui.notice("Couldn’t refresh the browser source.", true);
                    }
                }
            }
            Effect::Target(i) => {
                if let Some(t) = self
                    .targets
                    .get(i)
                    .filter(|t| self.ui.source_list == t.kind() && t.available())
                    .cloned()
                {
                    self.select_target(t, None);
                } else {
                    self.ui
                        .notice("Source unavailable. Refresh and try again.", true);
                    self.redraw();
                    return;
                }
            }
            Effect::None => return,
            Effect::Persist => {
                if matches!(a, Action::PanelCommand(_)) {
                    self.sync_panels();
                    self.timer(self.focused());
                }
                if self.meter.is_some()
                    && (old_scene != self.ui.doc.active
                        || matches!(
                            a,
                            Action::Visible(_)
                                | Action::Move(..)
                                | Action::Undo
                                | Action::Redo
                                | Action::Reorder(..)
                        ))
                {
                    self.stop_meter();
                }
                let switch = before.map(|previous| Switch {
                    mode: self.ui.doc.transition,
                    scenes: [previous, Snapshot::new(&self.ui)],
                });
                self.persist_scene(
                    switch,
                    old_scene != self.ui.doc.active || matches!(a, Action::Visible(_)),
                );
                if !strong && self.ui.doc.strong {
                    self.model();
                }
            }
            Effect::ChoosePicture => {
                let _ = PostMessageW(self.h, PICK, WPARAM(0), LPARAM(0));
            }
            Effect::Repair => {
                if let Some(job) = &self.repair_worker {
                    job.control.cancel();
                    self.ui.notice("Cancelling…", false);
                } else {
                    let _ = PostMessageW(self.h, FIX_PICK, WPARAM(0), LPARAM(0));
                }
            }
            Effect::Recordings => {
                if recordings()
                    .and_then(|path| std::process::Command::new("explorer.exe").arg(path).spawn())
                    .is_err()
                {
                    self.ui
                        .notice("Could not open the recordings folder.", true);
                }
            }
            Effect::ApplySettings => self.apply(),
            Effect::CheckPc => self.check_pc(false),
            Effect::Redraw => {
                if a == Action::RetryPreview
                    && matches!(old_page, Page::LayerOptions(_))
                    && self.ui.can_edit_sources()
                {
                    self.persist_scene(None, true);
                }
            }
        }
        self.sync_settings();
        if self.ui.page != old_page {
            self.sync_panels();
        }
        if self.ui.preview_doc().vertical != old_vertical {
            let _ = InvalidateRect(self.h, None, false);
        }
        if old_page != self.ui.page
            && self.ui.draft.is_some()
            && self.ui.doc.tier > 0
            && self.focused()
            && SetTimer(self.h, NAV_TIMER, 24, None) != 0
        {
            self.ui.marker_started = Some(std::time::Instant::now());
        }
        if old_page == Page::Targets && self.ui.page != Page::Targets {
            self.targets.clear();
            self.source_picker = None;
        }
        if old_page == Page::Browser && self.ui.page != Page::Browser {
            let _ = KillTimer(self.h, BROWSER_TIMER);
            self.browser_load = None;
            self.set(Field::BrowserCss, "");
        }
        let new_slot = self.ui.slot();
        let new_site =
            new_slot.and_then(|i| self.ui.draft.as_ref().map(|d| d.outputs.streams[i].site));
        if a == Action::Delete && old_page == Page::RemoveScene {
            if let Err(e) = self.hotkeys.sync(self.h, &self.ui.doc) {
                self.ui.notice(&e, true);
            }
        }
        if let Action::RemoveOutput(i) = a {
            self.pending[i].clear();
        }
        if self.ui.draft.is_none() || a == Action::Example {
            self.pending = Default::default();
        }
        if new_slot.is_some() && !matches!(a, Action::Field(_)) {
            for field in [Field::Bitrate, Field::StreamDelay] {
                let value = self.ui.edit_value(field);
                if self.read(field) != value {
                    self.set(field, &value);
                }
            }
        }
        if old_site != new_site || old_slot != new_slot {
            if let Some(i) = new_slot.filter(|_| new_slot == old_slot) {
                self.pending[i].clear();
            }
            self.set(
                Field::Key,
                new_slot.map_or("", |i| self.pending[i].as_str()),
            );
            self.set(Field::Server, &self.ui.edit_value(Field::Server));
        }
        if self.ui.page == Page::Audience(Tab::Overlay)
            && (old_page != self.ui.page
                || matches!(
                    a,
                    Action::Audience(
                        capture_studio::audience::Command::Kind(_)
                            | capture_studio::audience::Command::Restore
                            | capture_studio::audience::Command::RemoveImage
                    )
                ))
        {
            self.reload_art();
            if matches!(
                a,
                Action::Audience(capture_studio::audience::Command::Kind(_))
            ) {
                self.set(Field::Name, &self.ui.edit_value(Field::Name));
            }
        }
        if old_page == Page::Audience(Tab::ChatDesign) && old_page != self.ui.page {
            self.ui.audience.chat_preview.take();
            self.set(Field::Server, &self.ui.edit_value(Field::Server));
        }
        if old_page != self.ui.page && self.ui.page == Page::EditTransform {
            for (field, value) in Field::TRANSFORM.into_iter().zip(self.ui.transform_values()) {
                self.set(field, &value);
            }
        }
        if old_page != self.ui.page
            && !(matches!(old_page, Page::PreviewMenu(..))
                && matches!(self.ui.page, Page::PreviewMenu(..) | Page::Studio))
        {
            if self.meter.is_some() {
                self.stop_meter();
            }
            self.ui.hits.clear();
            self.ui.pressed = None;
            if old_page == Page::Audience(Tab::Overlay) {
                self.ui.audience.artwork = None;
            }
            self.audience_page(old_page);
            if self.ui.page == Page::Audio {
                self.devices();
            }
            if self.repair_worker.is_some()
                || old_page == Page::Performance
                || self.ui.page == Page::Performance
            {
                self.timer(self.focused());
                if self.ui.page == Page::Performance {
                    self.monitor.sample(&mut self.ui.performance);
                }
            }
            let _ = SetFocus(self.input_window());
            let browser = self.ui.page == Page::Browser;
            SendMessageW(
                self.fields[Field::Name as usize],
                EM_SETLIMITTEXT,
                WPARAM(if browser {
                    capture_studio::editor::URL_LIMIT + 1
                } else {
                    80
                }),
                LPARAM(0),
            );
            if browser {
                let current = self
                    .editing()
                    .and_then(|v| v.session.as_ref())
                    .and_then(|(id, _)| self.sessions.get(id))
                    .and_then(|(_, b)| b.as_ref());
                let (address, options) = current
                    .map(|b| (b.address.clone(), b.options.clone()))
                    .or_else(|| self.editing().and_then(|v| browser::saved::read(&v.device)))
                    .unwrap_or_default();
                self.set(Field::Name, &address);
                self.ui.browser = options;
                for field in [
                    Field::BrowserWidth,
                    Field::BrowserHeight,
                    Field::BrowserFps,
                    Field::BrowserCss,
                ] {
                    self.set(field, &self.ui.edit_value(field));
                }
            } else {
                self.set(Field::Name, &self.ui.edit_value(Field::Name));
            }
        }
        if self.ui.page == Page::Audience(Tab::ChatDesign) {
            use capture_studio::audience::Command;
            if old_page != self.ui.page
                || matches!(
                    a,
                    Action::Audience(Command::ChatSection(_) | Command::ChatReset)
                )
            {
                let filters = self.ui.audience.chat_section == 6;
                SendMessageW(
                    self.fields[Field::Name as usize],
                    EM_SETLIMITTEXT,
                    WPARAM(if filters { 512 } else { 2048 }),
                    LPARAM(0),
                );
                let style = &self.ui.doc.audience.chat_style;
                self.set(Field::Name, if filters { &style.blocked } else { "" });
                self.set(Field::Server, if filters { &style.allowed } else { "" });
            }
        }
        self.redraw();
    }
    unsafe fn shortcut(&mut self, id: usize) {
        use capture_studio::{editor::Toggle, keys::*};
        let Some(binding) = self.hotkeys.binding(id) else {
            return;
        };
        if self.ui.listening.is_some() {
            if self.focused() {
                self.ui.assign(binding);
                self.redraw();
            }
            return;
        }
        if id == SHOW {
            let _ = ShowWindow(self.h, SW_RESTORE);
            let _ = SetForegroundWindow(self.h);
            return;
        }
        if !matches!(
            self.ui.page,
            Page::Studio
                | Page::LiveAudio
                | Page::Performance
                | Page::Audience(Tab::Chat | Tab::Alerts | Tab::Overlay | Tab::ChatDesign)
        ) {
            return;
        }
        if matches!(
            self.ui.drag,
            Some(Drag::Source { .. } | Drag::SourceRow { .. } | Drag::Blur { .. })
        ) {
            self.cancel_drag();
            let _ = ReleaseCapture();
        }
        if let Some(i) = self.ui.doc.target_scene(id) {
            self.act(Action::SelectScene(i));
            return;
        }
        match id {
            MIC => self.act(Action::Toggle(Toggle::Mic)),
            DEVICE => self.act(Action::Toggle(Toggle::Device)),
            REPLAY => self.replay(),
            RECORD
                if !self
                    .ui
                    .live
                    .as_ref()
                    .is_some_and(|l| l.changing || l.stopping) =>
            {
                self.act(self.ui.output_action(Mode::Record))
            }
            _ => return,
        }
        self.redraw();
    }
    // As with a pointer drag, save once on release or when input changes.
    unsafe fn finish_nudge(&mut self) {
        if self.nudge_key.take().is_some() {
            self.persist();
        }
    }
    unsafe fn key(&mut self, panel: Option<Panel>, key: VIRTUAL_KEY) -> bool {
        if self.nudge_key != Some(key) {
            self.finish_nudge();
        }
        if self.panel_drag.is_some() {
            if key == VK_ESCAPE {
                self.cancel_panel_drag();
            }
            return true;
        }
        if let Some(Drag::Blur { index, initial, .. }) = self.ui.drag {
            if key == VK_ESCAPE {
                self.ui.doc.scene_mut().layers[index].effects.blur = initial;
                self.ui.drag = None;
                self.ui.pressed = None;
                let _ = ReleaseCapture();
                self.redraw();
            }
            return true;
        }
        if matches!(self.ui.drag, Some(Drag::Panels(_))) {
            if key == VK_ESCAPE {
                if let Some(Drag::Panels(resize)) = self.ui.drag.take() {
                    self.ui.doc.panels = resize.original;
                }
                self.ui.pressed = None;
                let _ = ReleaseCapture();
                self.redraw();
            }
            return true;
        }
        if self.ui.listening.is_some() {
            if key == VK_ESCAPE {
                self.ui.listening = None;
                self.ui.notice("", false);
            } else if let Some(binding) = crate::hotkeys::pressed(key) {
                self.ui.assign(binding);
            }
            self.redraw();
            return true;
        }
        let focused = GetFocus();
        let in_edit = self.fields.contains(&focused);
        if !in_edit
            && self.ui.page == Page::Studio
            && self.ui.can_edit_sources()
            && GetKeyState(VK_LWIN.0 as i32) >= 0
            && GetKeyState(VK_RWIN.0 as i32) >= 0
        {
            if let Some(binding) = crate::hotkeys::pressed(key) {
                if let Some(action) = binding.canvas_action() {
                    self.act(action);
                    return true;
                }
                if let Some(step) = binding.arrow_step() {
                    if self.ui.nudge(step, self.nudge_key.is_some()) {
                        self.nudge_key = Some(key);
                        self.redraw();
                        return true;
                    }
                }
            }
        }
        match key {
            VK_ESCAPE if matches!(self.ui.drag, Some(Drag::SourceRow { .. })) => {
                self.cancel_drag();
                if GetCapture() == self.h || self.panel_for(GetCapture()).is_some() {
                    let _ = ReleaseCapture();
                }
            }
            VK_LEFT | VK_ESCAPE if matches!(self.ui.page, Page::PreviewMenu(menu) if menu.expanded) => {
                self.act(Action::TransformMenu)
            }
            VK_RIGHT if matches!(self.ui.page, Page::PreviewMenu(menu) if menu.source.is_some() && !menu.expanded) => {
                self.act(Action::TransformMenu)
            }
            VK_ESCAPE if self.ui.dropdown.is_some() => {
                self.ui.dismiss_dropdown();
                self.redraw();
            }
            VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT
                if !in_edit
                    && self.ui.dropdown_key(
                        matches!(key, VK_DOWN | VK_RIGHT),
                        matches!(key, VK_LEFT | VK_RIGHT),
                    ) =>
            {
                self.redraw();
            }
            VK_ESCAPE if self.ui.audio_list.is_some() => self.act(Action::AudioBack),
            VK_ESCAPE if self.ui.page != Page::Studio => self.act(Action::Close),
            VK_ESCAPE if self.ui.simulation.is_some() => self.act(Action::StopSimulation),
            VK_TAB => {
                if in_edit {
                    let i = self
                        .fields
                        .iter()
                        .position(|&hwnd| hwnd == focused)
                        .unwrap();
                    self.ui.focus = Some(Action::Field(FIELDS[i]));
                }
                self.ui
                    .next_focus_in(panel, GetKeyState(VK_SHIFT.0 as i32) < 0);
                if let Some(Action::Field(f)) = self.ui.focus {
                    let _ = SetFocus(self.fields[f as usize]);
                } else if panel.is_none() {
                    let _ = SetFocus(self.input_window());
                }
                self.redraw();
            }
            VK_RETURN if focused == self.fields[Field::BrowserCss as usize] => return false,
            VK_RETURN if in_edit && self.ui.area(Action::Apply).is_some() => {
                self.act(Action::Apply)
            }
            _ if in_edit => return false,
            VK_RETURN | VK_SPACE => {
                if let Some(action) = self
                    .ui
                    .focus
                    .filter(|a| self.ui.area_in(panel, *a).is_some())
                {
                    self.act(action);
                }
            }
            VK_PRIOR | VK_NEXT if self.ui.page == Page::Targets => {
                self.act(Action::MoreTargets(key == VK_NEXT))
            }
            VK_LEFT | VK_RIGHT => {
                let delta = if key == VK_LEFT { -5 } else { 5 };
                if let Some(action) = self.ui.blur_step(key == VK_RIGHT) {
                    self.act(action);
                } else if let (Some(Action::Style(kind)), Some(doc)) =
                    (self.ui.focus, self.ui.draft.as_mut())
                {
                    use capture_studio::editor::StyleSlider::*;
                    let (value, min, max) = match kind {
                        Transparency => (&mut doc.appearance.transparency, 0, 100),
                        Darkness => (&mut doc.appearance.darkness, 0, 100),
                        Text => (&mut doc.appearance.scale, 80, 140),
                    };
                    *value = value.saturating_add_signed(delta).clamp(min, max);
                    self.redraw();
                } else if let Some(action @ (Action::Gain(_) | Action::AppGain(_))) = self
                    .ui
                    .focus
                    .filter(|a| self.ui.area_in(panel, *a).is_some())
                {
                    if self.ui.testing_audio {
                        self.stop_meter();
                    }
                    let doc = self.ui.draft.as_mut().unwrap_or(&mut self.ui.doc);
                    let gain = match action {
                        Action::AppGain(i) => doc.routing.apps.get_mut(i).map(|app| &mut app.gain),
                        Action::Gain(i) => doc.gains.get_mut(i),
                        _ => None,
                    };
                    if let Some(gain) = gain {
                        *gain = gain.saturating_add_signed(delta).min(100);
                    }
                    if self.ui.draft.is_none() {
                        self.persist();
                    }
                    self.redraw();
                }
            }
            _ => return false,
        }
        true
    }
    unsafe fn finish_pointer_drag(&mut self) {
        // The scroll position belongs to the view, not to the saved scene.
        let scrolling = matches!(
            self.ui.drag,
            Some(Drag::Control {
                action: Action::SourceScrollbar,
                ..
            })
        );
        if self.ui.finish_drag() && self.ui.draft.is_none() && !scrolling {
            self.persist();
        }
    }

    unsafe fn cancel_drag(&mut self) {
        self.cancel_panel_drag();
        self.ui.pressed = None;
        if matches!(self.ui.drag, Some(Drag::SourceRow { .. })) {
            self.ui.drag = None;
            let _ = KillTimer(self.h, SOURCE_SCROLL_TIMER);
            self.redraw();
        } else if self.ui.drag.is_some() {
            self.finish_pointer_drag();
            self.redraw();
        }
    }

    unsafe fn mouse(&mut self, hwnd: HWND, msg: u32, l: LPARAM) {
        if self.panel_drag.is_some() {
            match msg {
                WM_MOUSEMOVE => self.drag_panel(false),
                WM_LBUTTONUP => self.drag_panel(true),
                _ => (),
            }
            return;
        }
        let panel = self.panel_for(hwnd);
        if panel.is_some() {
            if matches!(self.ui.page, Page::Menu(_) | Page::PreviewMenu(..))
                && msg == WM_LBUTTONDOWN
            {
                self.act(Action::Close);
            }
            if self.ui.page != Page::Studio {
                return;
            }
        } else if hwnd != self.input_window() {
            return;
        }
        let scale = self.panel_scale(panel);
        let x = (l.0 as i16) as f32 / scale;
        let y = ((l.0 >> 16) as i16) as f32 / scale;
        let hit = self.ui.hit_in(panel, x, y);
        match msg {
            WM_RBUTTONUP => {
                if let Some(
                    a @ Action::FeedControl(
                        _,
                        capture_studio::audience::controls::Control::Select(_),
                    ),
                ) = hit
                {
                    self.act(a);
                    return;
                }
                self.finish_nudge();
                if self.ui.preview_menu(x, y) {
                    self.redraw();
                } else if matches!(self.ui.page, Page::PreviewMenu(..)) {
                    self.act(Action::Close);
                }
            }
            WM_LBUTTONDOWN => {
                self.close_composer(false);
                self.finish_nudge();
                self.ui.focus = None;
                let _ = SetFocus(hwnd);
                if let Some(a) = hit {
                    if let Action::PanelCommand(PanelCommand::Drag(p)) = a {
                        self.ui.pressed = Some(a);
                        self.begin_panel_drag(hwnd, p);
                        return;
                    }
                    if self.ui.testing_audio && matches!(a, Action::Gain(_)) {
                        self.stop_meter();
                    }
                    if let Action::Select(id) = a {
                        if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                            self.ui
                                .shift_select(id, if panel.is_some() { -1. } else { x }, y);
                            self.redraw();
                            return;
                        }
                    }
                    self.ui.pressed = Some(a);
                    if self.ui.press_in(panel, a, x, y) {
                        self.ui.set_alt(GetKeyState(VK_MENU.0 as i32) < 0);
                        SetCapture(hwnd);
                        if matches!(self.ui.drag, Some(Drag::SourceRow { .. }))
                            && self.ui.doc.scene().layers.len() > self.ui.rows
                        {
                            SetTimer(self.h, SOURCE_SCROLL_TIMER, 220, None);
                        }
                        self.redraw();
                    } else {
                        self.act(a);
                    }
                } else if panel.is_none() && self.ui.page == Page::Studio {
                    self.ui.clear_selection();
                    self.redraw();
                }
            }
            WM_LBUTTONUP => {
                self.ui.pressed = None;
                if matches!(self.ui.drag, Some(Drag::SourceRow { .. })) {
                    let _ = KillTimer(self.h, SOURCE_SCROLL_TIMER);
                    if let Some(action) = self.ui.finish_source_drag(x, y) {
                        self.act(action);
                    }
                } else if self.ui.drag.is_some() {
                    self.ui.motion(x, y);
                    self.finish_pointer_drag();
                }
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                self.redraw();
            }
            WM_MOUSEMOVE => {
                if self.ui.drag.is_some() {
                    self.ui.set_alt(GetKeyState(VK_MENU.0 as i32) < 0);
                    self.ui.motion(x, y);
                    if self.ui.draft.is_none()
                        && matches!(
                            self.ui.drag,
                            Some(Drag::Control {
                                action: Action::Gain(_) | Action::AppGain(_),
                                ..
                            })
                        )
                    {
                        if let Some(c) = &self.capture {
                            c.audio(&self.ui.doc);
                        }
                    }
                    self.redraw();
                } else if self.ui.hover != hit {
                    self.ui.pressed = None;
                    self.ui.hover = hit;
                    // Hovering across a detached chart should not repaint
                    // the main editor, the mixer and every other window.
                    if panel == Some(Panel::Stats) {
                        let _ = InvalidateRect(hwnd, None, false);
                    } else {
                        self.redraw();
                    }
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        ..Default::default()
                    });
                }
            }
            _ => {}
        }
    }
}
fn with_window(f: impl FnOnce(&mut Window)) {
    // Some Windows calls synchronously re-enter the window procedure.
    WINDOW.with(|state| {
        if let Ok(mut slot) = state.try_borrow_mut() {
            if let Some(window) = slot.as_mut() {
                f(window);
            }
        }
    });
}

// The editor, floating panels, Settings, Chat and Events share the same UI thread.
unsafe fn default_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if matches!(
        msg,
        WM_NCLBUTTONDOWN
            | WM_ENTERSIZEMOVE
            | WM_MOVING
            | WM_SIZING
            | WM_ENTERMENULOOP
            | WM_ENTERIDLE
    ) {
        // WM_TIMER has low priority. Also poll during uninterrupted mouse input.
        with_window(|window| window.editor_frame(true));
    }
    DefWindowProcW(h, msg, w, l)
}

unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND=>return LRESULT(1),
        WM_PAINT=>{
            let mut paint=PAINTSTRUCT::default();
            let dc=BeginPaint(h,&mut paint);
            with_window(|window| {
                let start = std::time::Instant::now();
                window.paint(h, dc);
                if window.preview.is_some() {
                    window.ui.preview_stats.paint_time(start.elapsed());
                }
            });
            let _=EndPaint(h,&paint);
        }
        WM_GETMINMAXINFO=>{
            let size=&mut *(l.0 as *mut MINMAXINFO);
            size.ptMinTrackSize=POINT{x:850,y:556};
        }
        WM_MOVE=>with_window(|window|window.sync_visibility(false)),
        WM_SETTINGCHANGE | WM_THEMECHANGED => with_window(|window|{
            window.surface=None;
            window.redraw();
        }),
        WM_POWERBROADCAST => {
            if matches!(w.0 as u32, PBT_APMPOWERSTATUSCHANGE | PBT_APMRESUMEAUTOMATIC) {
                with_window(|window| {
                    if window.surface == Some(Backdrop::Acrylic) {
                        window.surface = None;
                        window.redraw();
                    }
                });
            }
            return default_proc(h, msg, w, l);
        }
        WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED => with_window(|window|{
            window.close_preview();
            window.surface=None;
            window.sync_visibility(true);
            window.redraw();
        }),
        WM_SIZE=>{
            with_window(|window| {
                if w.0 == SIZE_MINIMIZED as usize {
                    window.close_preview();
                    window.canvas = None;
                    window.timer(false);
                } else {
                    // Restart on restore, without resetting STATUS on every resize.
                    if window.canvas.is_none() {
                        window.timer(GetForegroundWindow() == h);
                    }
                    window.redraw();
                }
            });
        }
        WM_DPICHANGED=>{
            let r=&*(l.0 as *const RECT);
            let _=SetWindowPos(h,None,r.left,r.top,r.right-r.left,r.bottom-r.top,SWP_NOZORDER|SWP_NOACTIVATE);
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC=>{
            return LRESULT(surface::edit_brush(HDC(w.0 as _)).0 as _)
        }
        WM_SETCURSOR if w.0 == h.0 as usize && l.0 as u16 == HTCLIENT as u16 => {
            // The editor always has a real Windows cursor, independent of
            // the setting that hides the captured copy in the video.
            let mut pt = POINT::default();
            let mut cursor = IDC_ARROW;
            if GetCursorPos(&mut pt).is_ok() && ScreenToClient(h, &mut pt).as_bool() {
                with_window(|window| {
                    let panel = window.panel_for(h);
                    let scale = window.panel_scale(panel);
                    let x = pt.x as f32 / scale;
                    let y = pt.y as f32 / scale;
                    cursor = match window.ui.hit_in(panel,x, y) {
                        Some(Action::Divider(capture_studio::panels::Divider::Column(_)))=>IDC_SIZEWE,
                        Some(Action::Divider(_))=>IDC_SIZENS,
                        Some(Action::PanelCommand(PanelCommand::Drag(_))) => IDC_SIZEALL,
                        Some(Action::Resize(Handle::TopLeft | Handle::BottomRight)) => IDC_SIZENWSE,
                        Some(Action::Resize(Handle::TopRight | Handle::BottomLeft)) => IDC_SIZENESW,
                        Some(Action::Resize(Handle::Left | Handle::Right)) => IDC_SIZEWE,
                        Some(Action::Resize(Handle::Top | Handle::Bottom)) => IDC_SIZENS,
                        Some(Action::Select(id)) if panel.is_none() && window.ui.stages.iter().any(|r| r.contains(x,y))
                            && window.ui.editable(id, window.ui.side).is_some() => IDC_SIZEALL,
                        Some(_) => IDC_HAND,
                        None => IDC_ARROW,
                    };
                });
            }
            if let Ok(icon) = LoadCursorW(None, cursor) {
                SetCursor(icon);
                return LRESULT(1);
            }
            return DefWindowProcW(h,msg,w,l);
        }
        feeds::COMPLETE=>with_window(|window|window.complete_chat()),
        WM_MOUSEWHEEL=>with_window(|window| {
            if window.ui.dropdown.is_some() {
                window.ui.scroll_dropdown(if (w.0 >> 16) as i16 > 0 { -3 } else { 3 });
                window.redraw();
            } else {
                window.panel_wheel(h,w,l);
            }
        }),
        WM_LBUTTONDOWN|WM_LBUTTONUP|WM_RBUTTONUP|WM_MOUSEMOVE=>with_window(|window|window.mouse(h,msg,l)),
        WM_CAPTURECHANGED=>with_window(|window|window.cancel_drag()),
        WM_KEYUP | WM_SYSKEYUP | WM_KILLFOCUS => {
            with_window(|window| {
                if msg == WM_KILLFOCUS || window.nudge_key == Some(VIRTUAL_KEY(w.0 as u16)) {
                    window.finish_nudge();
                }
                if msg == WM_KILLFOCUS && window.ui.dropdown.is_some() {
                    window.ui.dismiss_dropdown();
                    window.redraw();
                }
            });
            return DefWindowProcW(h,msg,w,l);
        }
        0x02a3 /* WM_MOUSELEAVE */=>with_window(|window| {
            if window.ui.hover.is_some() || window.ui.pressed.is_some() {
                window.ui.hover = None;
                window.ui.pressed = None;
                window.redraw();
            }
        }),
        WM_ACTIVATE => {
            let active = w.0 & 0xffff != WA_INACTIVE as usize;
            let mut repaint = true;
            with_window(|window| {
                // Alt+Tab alone changes no pixels on a settled opaque studio.
                // Menus, Acrylic, dialogs and reentrant calls still need paint.
                repaint = h != window.h || window.canvas.is_none()
                    || window.ui.page != Page::Studio || window.ui.dropdown.is_some()
                    || window.backdrop != Backdrop::Opaque;
                if !active {
                    window.ui.dismiss_dropdown();
                }
                if !active && matches!(window.ui.page, Page::PreviewMenu(..)) {
                    window.ui.action(Action::Close, "");
                }
                window.timer(active);
                if active {
                    window.tick();
                }
            });
            // Opening another studio window can re-enter while WINDOW is
            // borrowed. Queue a paint on the HWND that changed activation.
            if repaint && !IsIconic(h).as_bool() {
                let _ = InvalidateRect(h, None, false);
            }
        }
        WM_TIMER if w.0==MODAL_FRAME_TIMER=>with_window(|window|{
            // KillTimer does not remove a message that was already queued.
            if window.modal_timer {
                window.editor_frame(true);
            }
        }),
        WM_TIMER if w.0==SOURCE_SCROLL_TIMER=>with_window(|window|{
            if !matches!(window.ui.drag, Some(Drag::SourceRow { .. })) {
                let _=KillTimer(h,SOURCE_SCROLL_TIMER);
            } else if window.ui.scroll_source_drag() {
                window.redraw();
            }
        }),
        WM_TIMER if w.0==BROWSER_TIMER || w.0==RESTORE_BROWSER_TIMER=>with_window(|window|window.browser_timeout(w.0)),
        WM_TIMER if w.0==NAV_TIMER=>with_window(|window|{
            if window.ui.draft.is_none() || window.ui.marker_started.is_none_or(|t|t.elapsed().as_millis()>=120) {
                let _=KillTimer(h,NAV_TIMER);
                window.ui.marker_started=None;
            }
            window.redraw();
        }),
        WM_TIMER if w.0==UPDATE_TIMER=>with_window(|window|window.auto_update(true)),
        WM_TIMER if w.0==REOPEN=>with_window(|window|window.retry_preview()),
        WM_TIMER if w.0==STATUS=>with_window(|window|window.tick()),
        FINISHED=>with_window(|window|window.finished()),
        TRAY=>match l.0 as u32{
            WM_LBUTTONUP=>{let _=ShowWindow(h,SW_RESTORE);let _=SetForegroundWindow(h);}
            WM_RBUTTONUP=>with_window(|window|{window.replay();window.redraw();}),
            _=>{}
        },
        MODEL=>with_window(|window|window.model_ready(w.0!=0)),
        WM_HOTKEY=>with_window(|window|window.shortcut(w.0)),
        FIX_PICK=>{ let mut owner=h; with_window(|window|owner=window.input_window()); if let Some(path)=choose_movie(owner){with_window(|window|window.repair(path));} }
        FIX_READY=>with_window(|window|window.repaired()),
        crate::screen::BORDER_PERMISSION=>crate::screen::ask_permission(),
        CHAT_FILE=>audience::chat_dialog(h,w.0),
        ALERT_FILE=>audience::file_dialog(h,w.0,l.0 as usize),
        OWNER_PICK=>{if let Some(path)=choose_file(h,w!("Google OAuth Desktop JSON\0*.json\0\0"),w!("Choose your Google desktop OAuth client file")){with_window(|window|window.link_owner(w.0,path));}}
        OWNER_READY=>with_window(|window|window.linked()),
        PAIRED=>with_window(|window|window.paired()),
        SOURCES_READY=>with_window(|window|window.sources_ready()),
        BROWSER_PICK=>{
            if let Some(path)=choose_file(h,w!("HTML pages\0*.html;*.htm\0\0"),w!("Choose a local browser source")){
                with_window(|window|{
                    if window.ui.page == Page::Browser && !window.ui.finding_sources {
                        window.ui.browser.local = true;
                        window.set(Field::Name,&path.to_string_lossy());
                        window.ui.notice("",false);
                        window.redraw();
                    }
                });
            }
        }
        BROWSER_READY=>with_window(|window|window.browser_ready()),
        UPDATE_READY=>with_window(|window|window.update_ready()),
        PC_READY=>with_window(|window|window.pc_ready()),
        OBS_PICK=>{
            if let Some(&pick)=[Pick::Scenes,Pick::Profile].get(w.0){
                if let Some(path)=choose_obs(h,pick){
                    with_window(|window|{
                        if let Err(e)=window.ui.obs_file(pick,&path){window.ui.notice(&e,true);}
                        window.redraw();
                    });
                }
            }
        },
        PICK=>{
            // A file dialog runs its own message loop. Don't hold a RefCell borrow here.
            if let Some(path)=choose_image(h){
                with_window(|window|{
                    if window.ui.add_picture(path)==Effect::Persist{window.persist();}
                    window.redraw();
                });
            }
        }
        WM_DESTROY=>{with_window(|window|{
            window.finish_nudge();
            events::close();window.stop_meter();window.close_preview();window.stop();window.tray(NIM_DELETE);window.hotkeys.clear(h);
        });PostQuitMessage(0)},
        _=>return default_proc(h,msg,w,l),
    }
    LRESULT(0)
}

pub fn run() -> Result<()> {
    unsafe {
        SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS)?;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("app.capturestudio");
        // winresource's set_icon uses resource 1. LoadIconW returns a shared handle.
        let icon = LoadIconW(instance, PCWSTR(1 as _))?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let mut work = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
        let scale = GetDpiForSystem() as f32 / 96.;
        let width = (work.right - work.left - 32).min((1280. * scale) as i32);
        let height = (work.bottom - work.top - 32).min((826. * scale) as i32);
        let h = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Capture Studio"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (work.left + work.right - width) / 2,
            (work.top + work.bottom - height) / 2,
            width,
            height,
            None,
            None,
            instance,
            None,
        )?;
        for (attr, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1i32),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0),
        ] {
            let _ = DwmSetWindowAttribute(h, attr, (&value as *const i32).cast(), 4);
        }
        crate::screen::owner(h);
        let window = Window::create(h)?;
        WINDOW.with(|slot| *slot.borrow_mut() = Some(window));
        let _ = ShowWindow(h, SW_SHOW);
        with_window(|window| {
            window.restore_browsers();
            if window.ui.auto_updates {
                SetTimer(h, UPDATE_TIMER, 30 * 60 * 1000, None);
                window.auto_update(true);
            }
        });
        let mut msg = MSG::default();
        let timer = FrameTimer::new();
        loop {
            // Check the deadline even under continuous mouse input. Never
            // hold WINDOW across PeekMessage or the wait (both can re-enter).
            with_window(|window| window.editor_frame(false));
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let mut delay = None;
                with_window(|window| delay = window.frames.wait(std::time::Instant::now()));
                timer.wait(delay);
                continue;
            }
            if msg.message == WM_QUIT {
                break;
            }
            if msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN {
                let mut handled = false;
                with_window(|window| {
                    if let Some(taken) =
                        window.compose_key(msg.hwnd, VIRTUAL_KEY(msg.wParam.0 as u16))
                    {
                        handled = taken;
                        return;
                    }
                    let target = window.input_window();
                    let panel = window.panel_for(msg.hwnd);
                    if msg.hwnd == target || IsChild(target, msg.hwnd).as_bool() || panel.is_some()
                    {
                        handled = window.key(panel, VIRTUAL_KEY(msg.wParam.0 as u16));
                    }
                });
                if handled {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(mut window) = WINDOW.with(|slot| slot.take()) {
            // End capture and finish writing the movie before touching the EXE.
            drop(window.capture.take());
            if let Some(job) = window.repair_worker.take() {
                job.control.cancel();
                let _ = job.thread.join();
            }
            if window.ui.auto_updates {
                if let UpdateState::Ready(release) = &window.ui.updates {
                    if let Err(message) = crate::upgrade::install_on_exit(release) {
                        MessageBoxW(
                            None,
                            &HSTRING::from(message),
                            w!("Capture Studio update"),
                            MB_ICONWARNING,
                        );
                    }
                }
            }
            let _ = DeleteObject(window.font);
        }
        RoUninitialize();
        Ok(())
    }
}

// Synchronization timer scoped to the UI thread, no system timer resolution
// change, worker thread, or frame messages queued behind input.
struct FrameTimer(Option<HANDLE>);
impl FrameTimer {
    unsafe fn new() -> Self {
        Self(
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
            .ok(),
        )
    }
    unsafe fn wait(&self, delay: Option<std::time::Duration>) {
        let Some(delay) = delay else {
            MsgWaitForMultipleObjectsEx(None, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            return;
        };
        if delay.is_zero() {
            return;
        }
        if let Some(h) = self.0 {
            let due = -(delay.as_nanos().div_ceil(100) as i64);
            if SetWaitableTimer(h, &due, 0, None, None, false).is_ok()
                && MsgWaitForMultipleObjectsEx(
                    Some(&[h]),
                    INFINITE,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                ) != WAIT_FAILED
            {
                return;
            }
        }
        MsgWaitForMultipleObjectsEx(
            None,
            delay.as_micros().div_ceil(1000).max(1) as u32,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        );
    }
}
impl Drop for FrameTimer {
    fn drop(&mut self) {
        if let Some(timer) = self.0 {
            unsafe {
                let _ = CloseHandle(timer);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn held_window_drag_pumps_preview_without_the_outer_loop() -> Result<()> {
    use std::time::{Duration, Instant};
    unsafe {
        // A message-only window needs no monitor, GPU, camera or saved settings.
        let h = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            None,
            None,
        )?;
        let mut window = Window::new(h, Studio::default())?;
        window.ui.preview = Preview::Starting;
        window.editor_frame(false);
        WINDOW.with(|slot| slot.replace(Some(window)));
        procedure(h, WM_ENTERSIZEMOVE, WPARAM(0), LPARAM(0));
        with_window(|window| {
            assert!(window.modal_timer);
            // Only preview_tick can observe this change and close the preview.
            window.ui.doc.preview = false;
        });
        // Model Windows holding the mouse still. Dispatch only the real timer
        // messages, with no mouse moves or calls from the main frame loop.
        let start = Instant::now();
        let mut msg = MSG::default();
        let mut paused = false;
        while !paused && start.elapsed() < Duration::from_secs(2) {
            if PeekMessageW(&mut msg, h, WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
                procedure(h, msg.message, msg.wParam, msg.lParam);
                with_window(|window| paused = window.ui.preview == Preview::Paused);
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        assert!(paused);
        // Returning to the normal loop disarms the timer even on a cancelled drag.
        with_window(|window| {
            window.ui.doc.preview = true;
            window.ui.preview = Preview::Starting;
            window.editor_frame(false);
            assert!(!window.modal_timer);
            assert!(window.frames.wait(Instant::now()).is_some());
        });
        procedure(h, WM_TIMER, WPARAM(MODAL_FRAME_TIMER), LPARAM(0));
        let window = WINDOW.with(|slot| slot.take()).unwrap();
        assert!(!window.modal_timer);
        DestroyWindow(h)
    }
}

#[cfg(test)]
#[test]
fn preview_waits_with_a_moving_synthetic_pointer() {
    use capture_studio::pacing::Clock;
    use std::time::{Duration, Instant};
    let timer = unsafe { FrameTimer::new() };
    for fps in [15, 30, 60] {
        let start = Instant::now();
        let mut clock = Clock::new(start, fps);
        let mut last = start;
        let mut max = Duration::ZERO;
        let mut skipped = 0;
        let mut polls = 0;
        // Model independent 1 kHz motion events. Measure time to the next
        // poll only, excluding GPU copy, composition and display scanout.
        let mut next_event = Duration::from_millis(1);
        let mut waits = Vec::new();
        while start.elapsed() < Duration::from_secs(2) {
            let now = Instant::now();
            if let Some(missed) = clock.take(now) {
                while next_event <= now - start {
                    waits.push((now - start) - next_event);
                    next_event += Duration::from_millis(1);
                }
                max = max.max(now - last);
                last = now;
                skipped += missed;
                let x = (now - start).as_millis() as i32 % 900;
                assert!(capture_studio::cursor::window_position(
                    [x, 100],
                    [0, 0],
                    [0, 0, 1000, 800],
                    [1000, 800]
                )
                .is_some());
                polls += 1;
            }
            unsafe {
                timer.wait(Some(clock.wait(Instant::now())));
            }
        }
        waits.sort_unstable();
        let p95 = waits.get(waits.len() * 95 / 100);
        println!("Preview timer {fps} fps, high resolution {}, {:.2} Hz, {skipped} skipped, max sample gap {max:?}, synthetic event-to-poll p95 {p95:?}",timer.0.is_some(), polls as f64/start.elapsed().as_secs_f64());
        assert!(polls > 0 && polls <= fps * 2 + 1);
    }
}
