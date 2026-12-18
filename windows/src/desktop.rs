mod audience;
mod events;
use crate::{capture::Capture, screen::Target};
use capture_studio::audience::Tab;
use capture_studio::{
    check::Report,
    draw::{Canvas, Icon, ACCENT},
    editor::{Action, Editor, Effect, Field, Page, Preview, SourceList, WindowVisibility},
    live::Mode,
    obs::Pick,
    outputs::{Destination, SLOTS},
    record::{Repair, Repaired},
    studio::{valid_server, Studio},
    updates::{Command as Update, State as UpdateState},
};
use std::{cell::RefCell, fs, mem::size_of, path::PathBuf};
use windows::{
    core::{w, Result, HSTRING, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::*, Threading::*, WinRT::*},
        UI::{
            Controls::{Dialogs::*, EM_SETLIMITTEXT, EM_SETSEL, MARGINS},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::{
                Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NOTIFYICONDATAW,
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

fn recordings() -> std::io::Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("USERPROFILE").ok_or(std::io::ErrorKind::NotFound)?)
        .join("Videos")
        .join("Capture Studio");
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
    // Bind custom credentials to their exact endpoint to avoid sending an old key to a new host.
    let mut blob = if doc.site == 3 {
        format!("{}\n{}", doc.server, key).into_bytes()
    } else {
        key.as_bytes().to_vec()
    };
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
const WINDOWS_READY: u32 = WM_APP + 15;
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
const LEVEL_TIMER: usize = 27;
const PICK: u32 = WM_APP + 1;
const FIELDS: [Field; 3] = [Field::Name, Field::Server, Field::Key];

struct RepairJob {
    control: std::sync::Arc<Repair>,
    thread: std::thread::JoinHandle<std::io::Result<Repaired>>,
}

struct Window {
    h: HWND,
    target: Target,
    targets: Vec<Target>,
    window_list: Option<std::sync::mpsc::Receiver<Vec<Target>>>,
    capture: Option<Capture>,
    preview: Option<crate::preview::Preview>,
    retries: usize,
    monitor: capture_studio::performance::Monitor,
    downloading: bool,
    level_test: Option<crate::audio::MeterTest>,
    ui: Editor,
    guests: audience::Guests,
    canvas: Option<Canvas>,
    surface: Option<(bool, bool)>,
    glass_supported: bool,
    pending: [String; SLOTS],
    hotkeys: crate::hotkeys::Hotkeys,
    repair_worker: Option<RepairJob>,
    update_worker: Option<std::sync::mpsc::Receiver<UpdateState>>,
    pause_download: std::sync::Arc<std::sync::atomic::AtomicBool>,
    update_due: bool,
    probe: Option<std::sync::mpsc::Receiver<(Studio, Report, bool)>>,
    scale: f32,
    fields: [HWND; 3],
    font: HFONT,
    field_bounds: [Option<RECT>; 3],
}
impl Window {
    unsafe fn create(h: HWND) -> Result<Self> {
        let saved = path().and_then(fs::read_to_string).unwrap_or_default();
        let doc = Studio::read(&saved, || 0);
        let mut fields = [HWND::default(); 3];
        for (i, field) in FIELDS.iter().enumerate() {
            let style = ES_AUTOHSCROLL | if *field == Field::Key { ES_PASSWORD } else { 0 };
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
                WPARAM(if *field == Field::Name { 80 } else { 512 }),
                LPARAM(0),
            );
            fields[i] = edit;
        }
        let mut window = Self {
            h,
            target: Target::default(),
            targets: vec![],
            window_list: None,
            capture: None,
            preview: None,
            retries: 0,
            monitor: Default::default(),
            downloading: false,
            level_test: None,
            pending: Default::default(),
            hotkeys: Default::default(),
            probe: None,
            update_worker: None,
            pause_download: Default::default(),
            update_due: false,
            repair_worker: None,
            ui: Editor::new(doc),
            guests: Default::default(),
            canvas: None,
            surface: None,
            glass_supported: false,
            scale: 0.,
            fields,
            font: HFONT::default(),
            field_bounds: [None; 3],
        };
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
    unsafe fn tray(&self, on: bool) {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.h,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY,
            hIcon: HICON(GetClassLongPtrW(self.h, GCLP_HICON) as _),
            ..Default::default()
        };
        let text = if self.ui.doc.replay > 0 {
            "Capture Studio · Click to open · Right-click to save replay"
        } else {
            "Capture Studio · Click to open"
        };
        for (c, v) in data.szTip.iter_mut().zip(text.encode_utf16()) {
            *c = v;
        }
        let _ = Shell_NotifyIconW(if on { NIM_ADD } else { NIM_DELETE }, &data);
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
                if let Some(c) = &self.capture {
                    c.state
                        .control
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
                self.timer(GetForegroundWindow() == self.h);
            }
        }
        self.redraw();
    }
    unsafe fn repaired(&mut self) {
        let Some(job) = self.repair_worker.take() else {
            return;
        };
        self.ui.repairing = None;
        self.timer(GetForegroundWindow() == self.h);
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
    unsafe fn start(&mut self, mode: Mode) {
        if self.capture.is_some() {
            return;
        }
        if self.ui.checking {
            self.ui.notice("Wait for the PC check to finish.", true);
            return;
        }
        let (Ok(dir), Ok(config)) = (recordings(), path()) else {
            self.ui.notice("Can’t open the recording folder.", true);
            return;
        };
        self.close_preview();
        self.sync_visibility(true);
        match Capture::start(
            self.h.0 as usize,
            FINISHED,
            &self.ui,
            mode,
            self.target.clone(),
            dir,
            config.with_file_name("noise.bin"),
        ) {
            Ok((c, live)) => {
                self.monitor = Default::default();
                self.ui.performance = Default::default();
                if mode == Mode::Stream {
                    self.ui.audience.board = c.state.board.clone();
                    self.ui.audience.offset = 0;
                    self.view_audience();
                }
                self.pause_download
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                self.capture = Some(c);
                self.ui.live = Some(live);
                self.ui.open(Page::Studio);
                self.tray(true);
                self.timer(GetForegroundWindow() == self.h);
                if self.ui.doc.strong {
                    self.model();
                }
            }
            Err(e) => {
                self.ui.notice(&e, true);
            }
        }
    }
    fn devices(&mut self) {
        self.ui.microphones = crate::audio::endpoints(true);
        self.ui.outputs = crate::audio::endpoints(false);
    }
    unsafe fn stop_test(&mut self) {
        self.level_test = None;
        self.ui.testing_audio = false;
        self.ui.peaks = [0, 0];
        let _ = KillTimer(self.h, LEVEL_TIMER);
    }
    unsafe fn test_levels(&mut self) {
        if self.level_test.is_some() {
            self.stop_test();
            return;
        }
        let Some(doc) = self.ui.draft.as_ref() else {
            return;
        };
        let index = self.ui.audio_tab;
        if ![doc.device, doc.mic][index] {
            self.ui.notice("Enable this input before testing.", true);
            return;
        }
        let Ok(dest) = path() else {
            return;
        };
        self.level_test = crate::audio::MeterTest::start(
            capture_studio::sound::Routes::from_studio(doc, self.target.pid),
            capture_studio::sound::Settings::from_studio(doc),
            index,
            dest.with_file_name("noise.bin"),
        )
        .ok();
        if self.level_test.is_some() && SetTimer(self.h, LEVEL_TIMER, 125, None) != 0 {
            self.ui.testing_audio = true;
        } else {
            self.stop_test();
            self.ui.notice("Could not start the level test.", true);
        }
    }
    unsafe fn meters(&mut self) {
        let peaks = if let Some(test) = &mut self.level_test {
            if let Some(ok) = test.result() {
                self.stop_test();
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
            test.control.peaks.read()
        } else if let Some(c) = &self.capture {
            c.state.control.peaks.read()
        } else {
            return;
        };
        if peaks != self.ui.peaks {
            self.ui.peaks = peaks;
            if matches!(self.ui.page, Page::Studio | Page::LiveAudio | Page::Audio) {
                self.redraw();
            }
        }
    }
    unsafe fn timer(&mut self, on: bool) {
        if self.capture.is_some() && on && !IsIconic(self.h).as_bool() {
            SetTimer(
                self.h,
                LEVEL_TIMER,
                if self.ui.doc.tier == 0 { 500 } else { 200 },
                None,
            );
        } else if !on || self.level_test.is_none() {
            self.stop_test();
        }
        if (self.capture.is_some()
            || self.ui.audience.testing
            || (self.repair_worker.is_some() && self.ui.page == Page::Replay)
            || (self.ui.page == Page::Performance && self.ui.performance.encoder.is_empty()))
            && on
            && !IsIconic(self.h).as_bool()
        {
            SetTimer(self.h, STATUS, 1000, None);
        } else {
            let _ = KillTimer(self.h, STATUS);
        }
    }
    unsafe fn tick(&mut self) {
        if GetForegroundWindow() != self.h || IsIconic(self.h).as_bool() {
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
        if (self.ui.audience.testing
            || self
                .ui
                .live
                .as_ref()
                .is_some_and(|l| l.mode == Mode::Stream))
            && self.view_audience()
        {
            self.redraw();
        }
        if let (Some(c), Some(live)) = (&mut self.capture, &mut self.ui.live) {
            c.update(live, &mut self.ui.performance);
            self.monitor.sample(&mut self.ui.performance);
            if let Some(note) = c.notes.try_iter().last() {
                self.ui.notice(&note, false);
            }
            self.redraw();
        } else if self.ui.page == Page::Performance && self.ui.performance.encoder.is_empty() {
            let previous = self.ui.performance.clone();
            self.monitor.sample(&mut self.ui.performance);
            if previous.cpu.map(|v| (v * 10.).round())
                != self.ui.performance.cpu.map(|v| (v * 10.).round())
                || previous.memory_mb != self.ui.performance.memory_mb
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
        self.timer(false);
        self.tray(false);
        let result = c.join();
        if let Some(live) = &mut self.ui.live {
            c.update(live, &mut self.ui.performance);
            self.monitor.sample(&mut self.ui.performance);
        }
        let live = self.ui.live.take();
        self.ui.open(Page::Studio);
        self.view_audience();
        match result {
            Err(mut e) => {
                if let Some(name) = c.state.saved.get() {
                    e.push_str(&format!(" · Saved {name}"));
                }
                self.ui.notice(&e, true);
            }
            Ok(()) => {
                if let Some(live) = live {
                    let (note, error) = live.completion(
                        c.state.saved.get().map(String::as_str),
                        c.notes.try_iter().last(),
                    );
                    self.ui.notice(&note, error);
                }
            }
        }
        self.auto_update(false);
        self.redraw();
    }
    unsafe fn replay(&mut self) {
        if self.ui.doc.replay == 0 || self.capture.is_none() {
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
    unsafe fn redraw(&self) {
        if !IsIconic(self.h).as_bool() {
            let _ = InvalidateRect(self.h, None, false);
        }
    }
    unsafe fn read(&self, id: Field) -> String {
        let mut data = [0u16; 513];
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
                    if *field == Field::Name && self.field_bounds[i].is_none() {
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
    unsafe fn preview_allowed(&self) -> bool {
        self.ui.doc.preview
            && self.ui.page == Page::Studio
            && self.capture.is_none()
            && self.ui.live.is_none()
            && !IsIconic(self.h).as_bool()
    }
    unsafe fn close_preview(&mut self) {
        let _ = KillTimer(self.h, REOPEN);
        self.preview = None;
        self.ui.preview = Preview::Paused;
        self.retries = 0;
    }
    unsafe fn failed_preview(&mut self) {
        let attempts = self.retries;
        self.close_preview();
        self.ui.preview = Preview::Failed;
        self.retries = attempts + 1;
        if let Some(&delay) = [400, 1200, 3000].get(attempts) {
            SetTimer(self.h, REOPEN, delay, None);
        }
    }
    unsafe fn retry_preview(&mut self) {
        let _ = KillTimer(self.h, REOPEN);
        if self.ui.preview == Preview::Failed && self.preview_allowed() {
            self.ui.preview = Preview::Paused;
            self.redraw();
        }
    }
    unsafe fn preview_tick(&mut self, missed: u64) {
        if !self.preview_allowed() {
            self.close_preview();
            return;
        }
        let Some(preview) = &mut self.preview else {
            return;
        };
        match preview.tick(
            &mut self.ui.preview_stats,
            GetForegroundWindow() == self.h,
            missed,
        ) {
            Ok(false) => return,
            Ok(true) => self.ui.preview = Preview::Visible,
            Err(_) => self.failed_preview(),
        }
        self.redraw();
    }
    unsafe fn sync_preview(&mut self) {
        if !self.preview_allowed() {
            self.close_preview();
            return;
        }
        if self.preview.is_some() || self.ui.preview == Preview::Failed {
            return;
        }
        let fps = self.ui.doc.editor_fps();
        if let Ok(preview) = crate::preview::Preview::open(
            self.h,
            &self.target,
            fps,
            self.ui.doc.cursor,
            self.ui.doc.preview_lines,
        ) {
            self.ui.preview_stats = Default::default();
            self.ui.preview_stats.target = fps;
            self.preview = Some(preview);
            self.ui.preview = Preview::Starting;
            return;
        }
        self.failed_preview();
    }
    // Keep the normal HWND and DirectComposition preview. Windows supplies
    // the blur. We only change the surface on toggles or composition changes.
    unsafe fn sync_surface(&mut self) {
        let style = self.ui.appearance();
        let wanted = (style.rounded, style.glass > 0);
        if self.surface == Some(wanted) {
            return;
        }
        self.surface = Some(wanted);
        let corner = if wanted.0 {
            DWMWCP_ROUND
        } else {
            DWMWCP_DONOTROUND
        };
        let _ = DwmSetWindowAttribute(
            self.h,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::addr_of!(corner).cast(),
            4,
        );
        let backdrop = if wanted.1 {
            DWMSBT_TRANSIENTWINDOW
        } else {
            DWMSBT_NONE
        };
        let supported = DwmSetWindowAttribute(
            self.h,
            DWMWA_SYSTEMBACKDROP_TYPE,
            std::ptr::addr_of!(backdrop).cast(),
            4,
        )
        .is_ok();
        let margins = MARGINS {
            cxLeftWidth: if supported && wanted.1 { -1 } else { 0 },
            ..Default::default()
        };
        self.glass_supported = DwmExtendFrameIntoClientArea(self.h, &margins).is_ok() && supported;
    }
    unsafe fn paint(&mut self, dc: HDC) {
        let mut client = RECT::default();
        if GetClientRect(self.h, &mut client).is_err() || IsIconic(self.h).as_bool() {
            return;
        }
        let (w, h) = (client.right, client.bottom);
        if w < 1 || h < 1 {
            return;
        }
        self.sync_surface();
        // Scale layout and hit targets together on save. Do not shift the
        // controls under the mouse while the slider is being dragged.
        let scale = (GetDpiForWindow(self.h) as f32 / 96. * self.ui.doc.appearance.scale as f32
            / 100.)
            .min(w as f32 / 920.)
            .min(h as f32 / 560.)
            .max(0.25);
        if self.scale != scale {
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
        self.sync_visibility(false);
        self.sync_preview();
        // Keep a single reusable window bitmap. Its pixels are unrelated to capture.
        if self
            .canvas
            .as_ref()
            .is_none_or(|c| c.pixels.width() != w as u32 || c.pixels.height() != h as u32)
        {
            self.canvas = Some(Canvas::new(w as u32, h as u32, scale));
        }
        let c = self.canvas.as_mut().unwrap();
        c.scale = scale;
        c.glass_supported = self.glass_supported;
        self.ui.render(c);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        for pixel in c.pixels.data_mut().chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let mut failed = false;
        if let Some(preview) = &mut self.preview {
            if self.ui.preview == Preview::Visible {
                failed = preview.layout(&self.ui, c).is_err();
                if self.ui.doc.scene().layers.iter().any(|l| l.visible) {
                    for r in self.ui.stages {
                        c.erase(r);
                    }
                }
            }
        }
        SetDIBitsToDevice(
            dc,
            0,
            0,
            w as _,
            h as _,
            0,
            0,
            0,
            h as _,
            c.pixels.data().as_ptr().cast(),
            &bmi,
            DIB_RGB_COLORS,
        );
        if failed {
            self.failed_preview();
            self.redraw();
        } else if self.ui.preview == Preview::Visible {
            self.retries = 0;
        }
        self.sync_fields();
    }
    unsafe fn persist(&mut self) {
        if let Some(c) = &self.capture {
            c.audio(&self.ui.doc);
            if let Ok(mut options) = c.state.display.lock() {
                *options = self.ui.doc.audience.clone();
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
            .active()
            .any(|(_, d)| d.site == 3 && !valid_server(&d.server))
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
                    "Check the stream key. Remove any spaces or line breaks.",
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
        let was_strong = self.ui.doc.strong;
        self.ui.doc = self.ui.draft.take().unwrap();
        self.ui.open(Page::Studio);
        self.ui.notice("Settings saved", false);
        if !was_strong && self.ui.doc.strong {
            self.model();
        }
    }
    fn set_choices(&mut self, choices: Vec<Target>) {
        self.ui.finding_windows = false;
        self.ui.current_target = choices.iter().position(|t| t.same_source(&self.target));
        self.ui.targets = choices.iter().map(|t| t.name.clone()).collect();
        self.targets = choices;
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
        self.ui.finding_windows = true;
        if self.window_list.is_some() {
            return;
        }
        // The slow WinRT checks run once per browse, never on a page turn.
        // Transfer descriptors only. No COM objects cross apartment boundaries.
        let (send, recv) = std::sync::mpsc::channel();
        let hwnd = self.h.0 as isize;
        if std::thread::Builder::new()
            .name("window-picker".into())
            .spawn(move || {
                let choices = if RoInitialize(RO_INIT_MULTITHREADED).is_ok() {
                    let found = Target::choices(SourceList::Windows);
                    RoUninitialize();
                    found
                } else {
                    vec![]
                };
                if send.send(choices).is_ok() {
                    let _ = PostMessageW(HWND(hwnd as _), WINDOWS_READY, WPARAM(0), LPARAM(0));
                }
            })
            .is_ok()
        {
            self.window_list = Some(recv);
        } else {
            self.ui.finding_windows = false;
        }
    }
    unsafe fn windows_ready(&mut self) {
        let Some(rx) = self.window_list.as_ref() else {
            return;
        };
        let Ok(found) = rx.try_recv() else {
            return;
        };
        self.window_list = None;
        if self.ui.page == Page::Targets
            && self.ui.source_list == SourceList::Windows
            && self.ui.finding_windows
        {
            self.set_choices(found);
            self.redraw();
        }
    }

    unsafe fn act(&mut self, a: Action) {
        if a == Action::RetryPreview {
            self.close_preview();
        }
        if self.level_test.is_some() && a != Action::TestLevels {
            self.stop_test();
        }
        if matches!(a, Action::AudioList(_)) {
            self.devices();
        }
        if matches!(self.ui.page, Page::Menu(_)) && !matches!(a, Action::Open(Page::Menu(_))) {
            self.ui.open(Page::Studio);
        }
        let old_page = self.ui.page;
        let old_scene = self.ui.doc.active;
        let strong = self.ui.doc.strong;
        let old_slot = self.ui.slot();
        let old_site =
            old_slot.and_then(|i| self.ui.draft.as_ref().map(|d| d.outputs.streams[i].site));
        if let Some(i) = old_slot {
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
        let input = if a == Action::Apply {
            self.read(Field::Name)
        } else {
            String::new()
        };
        match self.ui.action(a, &input) {
            Effect::TestLevels => self.test_levels(),
            Effect::Start(mode) => self.start(mode),
            Effect::Stop => self.stop(),
            Effect::SaveReplay => self.replay(),
            Effect::Audience(cmd) => self.audience_action(cmd),
            Effect::Update(cmd) => self.update(cmd),
            Effect::Events => events::show(),
            Effect::SaveReport => {
                let name = format!(
                    "Capture-Studio-Performance-{}.txt",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                );
                let saved = recordings().and_then(|dest| {
                    fs::write(
                        dest.join(&name),
                        self.ui.performance.report() + &self.ui.preview_stats.report(),
                    )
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
            Effect::Target(i) => {
                if let Some(t) = self
                    .targets
                    .get(i)
                    .filter(|t| self.ui.source_list.accepts(t.pid) && t.available())
                    .cloned()
                {
                    self.close_preview();
                    self.ui.target_kind = self.ui.source_list;
                    self.target = t.clone();
                    self.ui.target = t.name.clone();
                    self.ui.selected = None;
                } else {
                    self.ui
                        .notice("Source unavailable. Refresh and try again.", true);
                    self.redraw();
                    return;
                }
                self.ui.open(Page::Studio);
            }
            Effect::None => return,
            Effect::Persist => {
                if old_scene != self.ui.doc.active {
                    if let Some(c) = &self.capture {
                        if let Err(msg) = c.scene(&self.ui) {
                            self.ui.action(Action::SelectScene(old_scene), "");
                            self.ui.notice(&msg, true);
                        }
                    }
                }
                self.persist();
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
            Effect::Redraw => {}
        }
        if old_page != self.ui.page
            && self.ui.draft.is_some()
            && self.ui.doc.tier > 0
            && GetForegroundWindow() == self.h
            && SetTimer(self.h, NAV_TIMER, 24, None) != 0
        {
            self.ui.marker_started = Some(std::time::Instant::now());
        }
        if old_page == Page::Targets && self.ui.page != Page::Targets {
            self.targets.clear();
            self.window_list = None;
        }
        let new_slot = self.ui.slot();
        let new_site =
            new_slot.and_then(|i| self.ui.draft.as_ref().map(|d| d.outputs.streams[i].site));
        if a == Action::Delete && old_page == Page::RemoveScene {
            if let Err(e) = self.hotkeys.sync(self.h, &self.ui.doc) {
                self.ui.notice(&e, true);
            }
        }
        if self.ui.draft.is_none() || a == Action::Example {
            self.pending = Default::default();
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
        if old_page != self.ui.page {
            self.close_preview();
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
                self.timer(GetForegroundWindow() == self.h);
                if self.ui.page == Page::Performance && self.ui.performance.encoder.is_empty() {
                    self.monitor.sample(&mut self.ui.performance);
                }
            }
            let _ = SetFocus(self.h);
            self.set(Field::Name, &self.ui.edit_value(Field::Name));
        }
        self.redraw();
    }
    unsafe fn shortcut(&mut self, id: usize) {
        use capture_studio::{editor::Toggle, keys::*};
        let Some(binding) = self.hotkeys.binding(id) else {
            return;
        };
        if self.ui.listening.is_some() {
            if GetForegroundWindow() == self.h {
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
                | Page::Audience(Tab::Chat | Tab::Alerts | Tab::Overlay)
        ) {
            return;
        }
        if let Some(i) = self.ui.doc.target_scene(id) {
            self.act(Action::SelectScene(i));
            return;
        }
        match id {
            MIC => self.act(Action::Toggle(Toggle::Mic)),
            DEVICE => self.act(Action::Toggle(Toggle::Device)),
            REPLAY => self.replay(),
            RECORD => match self.capture.as_ref().map(|c| c.mode) {
                Some(Mode::Record) => self.stop(),
                Some(_) => self.ui.notice(
                    "Finish the current capture before starting a separate recording.",
                    true,
                ),
                None => self.start(Mode::Record),
            },
            _ => return,
        }
        self.redraw();
    }
    unsafe fn key(&mut self, key: VIRTUAL_KEY) -> bool {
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
        match key {
            VK_ESCAPE if self.ui.audio_list.is_some() => self.act(Action::AudioBack),
            VK_ESCAPE if self.ui.page != Page::Studio => self.act(Action::Close),
            VK_TAB => {
                if in_edit {
                    let i = self
                        .fields
                        .iter()
                        .position(|&hwnd| hwnd == focused)
                        .unwrap();
                    self.ui.focus = Some(Action::Field(FIELDS[i]));
                }
                self.ui.next_focus(GetKeyState(VK_SHIFT.0 as i32) < 0);
                if let Some(Action::Field(f)) = self.ui.focus {
                    let _ = SetFocus(self.fields[f as usize]);
                } else {
                    let _ = SetFocus(self.h);
                }
                self.redraw();
            }
            VK_RETURN if in_edit && self.ui.area(Action::Apply).is_some() => {
                self.act(Action::Apply)
            }
            _ if in_edit => return false,
            VK_RETURN | VK_SPACE => {
                if let Some(action) = self.ui.focus.filter(|a| self.ui.area(*a).is_some()) {
                    self.act(action);
                }
            }
            VK_PRIOR | VK_NEXT if self.ui.page == Page::Targets => {
                self.act(Action::MoreTargets(key == VK_NEXT))
            }
            VK_LEFT | VK_RIGHT => {
                let delta = if key == VK_LEFT { -5 } else { 5 };
                if let (Some(Action::Style(kind)), Some(doc)) =
                    (self.ui.focus, self.ui.draft.as_mut())
                {
                    use capture_studio::editor::StyleSlider::*;
                    let (value, min, max) = match kind {
                        Glass => (&mut doc.appearance.glass, 0, 100),
                        Darkness => (&mut doc.appearance.darkness, 0, 100),
                        Text => (&mut doc.appearance.scale, 80, 140),
                    };
                    *value = value.saturating_add_signed(delta).clamp(min, max);
                    self.redraw();
                } else if let Some(Action::Gain(i)) =
                    self.ui.focus.filter(|a| self.ui.area(*a).is_some())
                {
                    if self.level_test.is_some() {
                        self.stop_test();
                    }
                    let doc = self.ui.draft.as_mut().unwrap_or(&mut self.ui.doc);
                    doc.gains[i] = doc.gains[i].saturating_add_signed(delta).min(100);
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
    unsafe fn mouse(&mut self, msg: u32, l: LPARAM) {
        let x = (l.0 as i16) as f32 / self.scale;
        let y = ((l.0 >> 16) as i16) as f32 / self.scale;
        let hit = self.ui.hit(x, y);
        match msg {
            WM_LBUTTONDOWN => {
                self.ui.focus = None;
                if self.ui.page == Page::Studio {
                    for i in 0..=self.ui.doc.vertical as usize {
                        if self.ui.stages[i].inset(-5.).contains(x, y) {
                            self.ui.side = i;
                            break;
                        }
                    }
                }
                let _ = SetFocus(self.h);
                if let Some(a) = hit {
                    if self.level_test.is_some() && matches!(a, Action::Gain(_)) {
                        self.stop_test();
                    }
                    self.ui.pressed = Some(a);
                    if self.ui.press(a, x, y) {
                        SetCapture(self.h);
                        self.redraw();
                    } else {
                        self.act(a);
                    }
                } else if self.ui.page == Page::Studio {
                    self.ui.selected = None;
                    self.redraw();
                }
            }
            WM_LBUTTONUP => {
                self.ui.pressed = None;
                if self.ui.drag.is_some() {
                    self.ui.motion(x, y);
                    self.ui.drag = None;
                    let _ = ReleaseCapture();
                    if self.ui.draft.is_none() {
                        self.persist();
                    }
                }
                self.redraw();
            }
            WM_MOUSEMOVE => {
                if self.ui.drag.is_some() {
                    self.ui.motion(x, y);
                    self.redraw();
                } else if self.ui.hover != hit {
                    self.ui.pressed = None;
                    self.ui.hover = hit;
                    self.redraw();
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.h,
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

unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND=>return LRESULT(1),
        WM_PAINT=>{
            let mut paint=PAINTSTRUCT::default();
            let dc=BeginPaint(h,&mut paint);
            with_window(|window|window.paint(dc));
            let _=EndPaint(h,&paint);
        }
        WM_GETMINMAXINFO=>{
            let size=&mut *(l.0 as *mut MINMAXINFO);
            size.ptMinTrackSize=POINT{x:850,y:556};
        }
        WM_MOVE=>with_window(|window|window.sync_visibility(false)),
        WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED => with_window(|window|{
            window.close_preview();
            window.surface=None;
            window.sync_visibility(true);
            window.redraw();
        }),
        WM_SIZE=>{
            with_window(|window|if w.0==SIZE_MINIMIZED as usize{window.close_preview();window.canvas=None;window.timer(false);}else{window.timer(GetForegroundWindow()==h);window.redraw();});
        }
        WM_DPICHANGED=>{
            let r=&*(l.0 as *const RECT);
            let _=SetWindowPos(h,None,r.left,r.top,r.right-r.left,r.bottom-r.top,SWP_NOZORDER|SWP_NOACTIVATE);
        }
        WM_CTLCOLOREDIT=>{
            let dc=HDC(w.0 as _);
            SetTextColor(dc,COLORREF(0x00f3eeee));SetBkColor(dc,COLORREF(0x001b1614));
            SetDCBrushColor(dc,COLORREF(0x001b1614));
            return LRESULT(GetStockObject(DC_BRUSH).0 as _)
        }
        WM_SETCURSOR if w.0 == h.0 as usize && l.0 as u16 == HTCLIENT as u16 => {
            // The editor always has a real Windows cursor, independent of
            // the setting that hides the captured copy in the video.
            let mut pt = POINT::default();
            let mut hand = false;
            if GetCursorPos(&mut pt).is_ok() && ScreenToClient(h, &mut pt).as_bool() {
                with_window(|window| hand = window.ui.hit(pt.x as f32 / window.scale, pt.y as f32 / window.scale).is_some());
            }
            if let Ok(icon) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(icon);
                return LRESULT(1);
            }
            return DefWindowProcW(h,msg,w,l);
        }
        WM_LBUTTONDOWN|WM_LBUTTONUP|WM_MOUSEMOVE=>with_window(|window|window.mouse(msg,l)),
        WM_CAPTURECHANGED=>with_window(|window|{window.ui.pressed=None;if window.ui.drag.take().is_some() && window.ui.draft.is_none(){window.persist();}}),
        0x02a3 /* WM_MOUSELEAVE */=>with_window(|window|{window.ui.hover=None;window.ui.pressed=None;window.redraw();}),
        WM_ACTIVATE=>with_window(|window|{
            let active=w.0&0xffff!=WA_INACTIVE as usize;
            window.timer(active);
            if active{window.tick();window.redraw();}
        }),
        WM_TIMER if w.0==LEVEL_TIMER=>with_window(|window|window.meters()),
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
        FIX_PICK=>{ if let Some(path)=choose_movie(h){with_window(|window|window.repair(path));} }
        FIX_READY=>with_window(|window|window.repaired()),
        crate::screen::BORDER_PERMISSION=>crate::screen::ask_permission(),
        ALERT_FILE=>audience::file_dialog(h,w.0,l.0 as usize),
        OWNER_PICK=>{if let Some(path)=choose_file(h,w!("Google OAuth Desktop JSON\0*.json\0\0"),w!("Choose your Google desktop OAuth client file")){with_window(|window|window.link_owner(w.0,path));}}
        OWNER_READY=>with_window(|window|window.linked()),
        PAIRED=>with_window(|window|window.paired()),
        WINDOWS_READY=>with_window(|window|window.windows_ready()),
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
            events::close();window.close_preview();window.stop();window.tray(false);window.hotkeys.clear(h);
        });PostQuitMessage(0)},
        _=>return DefWindowProcW(h,msg,w,l),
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
        let mut logo = Canvas::new(64, 64, 1.);
        logo.icon(Icon::Logo, 32., 32., 62., ACCENT);
        let icon = CreateIconFromResourceEx(
            &logo.pixels.encode_png().unwrap(),
            true,
            0x30000,
            32,
            32,
            LR_DEFAULTCOLOR,
        )
        .unwrap_or_default();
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
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0),
        ] {
            let _ = DwmSetWindowAttribute(h, attr, (&value as *const i32).cast(), 4);
        }
        crate::screen::owner(h);
        let window = Window::create(h)?;
        WINDOW.with(|slot| *slot.borrow_mut() = Some(window));
        let _ = ShowWindow(h, SW_SHOW);
        with_window(|window| {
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
            with_window(|window| {
                let now = std::time::Instant::now();
                if let Some(missed) = window.preview.as_mut().and_then(|p| p.clock.take(now)) {
                    window.preview_tick(missed);
                }
            });
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let mut wait = None;
                with_window(|window| {
                    wait = window
                        .preview
                        .as_ref()
                        .map(|p| p.clock.wait(std::time::Instant::now()))
                });
                timer.wait(wait);
                continue;
            }
            if msg.message == WM_QUIT {
                break;
            }
            if (msg.hwnd == h || IsChild(h, msg.hwnd).as_bool())
                && (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN)
            {
                let mut handled = false;
                with_window(|window| handled = window.key(VIRTUAL_KEY(msg.wParam.0 as u16)));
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
        let _ = DestroyIcon(icon);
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
