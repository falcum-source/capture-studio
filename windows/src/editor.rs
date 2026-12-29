mod browser;
pub use browser::*;
mod dropdown;
pub use dropdown::{ChoiceList, Dropdown};
mod history;
pub use history::Snapshot as SceneSnapshot;
mod selection;
mod sources;
mod transforms;
use crate::{
    draw::*,
    live::Mode,
    panels::{self, Panel},
    sound::routing::{app_name, Application, Input, MAX_APPS, TRACKS},
    studio::*,
    transform::{Frame, Handle, SourceDrag, SourceId},
};
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;
pub use transforms::{ContextMenu, TransformCommand};

pub const APP_MIXER: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Studio,
    Menu(usize),
    PreviewMenu(ContextMenu),
    EditTransform,
    Targets,
    Browser,
    Obs(crate::obs::Tab),
    LiveAudio,
    Performance,
    Updates,
    Audience(crate::audience::Tab),
    Output,
    Profile(usize),
    Hardware,
    Keys,
    SceneKeys(usize),
    Audio,
    View,
    Appearance,
    Replay,
    AddSource,
    HorizontalSources(usize),
    SourceEffects(usize),
    SceneOptions,
    AddScene,
    Rename,
    AddText,
    EditText(usize),
    RemoveScene,
    RemoveLayer(usize),
    LayerOptions(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SourceList {
    Displays,
    Windows,
    Devices,
    Webcams,
    Browser,
}
pub const TARGET_PAGE_SIZE: usize = 6;
impl SourceList {
    pub fn label(self) -> &'static str {
        match self {
            Self::Displays => "Display capture",
            Self::Windows => "Window capture",
            Self::Devices => "Device capture",
            Self::Webcams => "Webcam",
            Self::Browser => "Browser",
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Self::Displays => Icon::Display,
            Self::Windows => Icon::Window,
            Self::Devices => Icon::CaptureCard,
            Self::Webcams => Icon::Camera,
            Self::Browser => Icon::Browser,
        }
    }
    pub fn video_device(self) -> bool {
        matches!(self, Self::Devices | Self::Webcams)
    }
    pub fn app_audio(self) -> bool {
        matches!(self, Self::Windows | Self::Browser)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Server,
    Key,
    BrowserWidth,
    BrowserHeight,
    BrowserFps,
    BrowserCss,
    X,
    Y,
    Width,
    Height,
    CropLeft,
    CropTop,
    CropRight,
    CropBottom,
    Bitrate,
    StreamDelay,
}
impl Field {
    pub const TRANSFORM: [Self; 8] = [
        Self::X,
        Self::Y,
        Self::Width,
        Self::Height,
        Self::CropLeft,
        Self::CropTop,
        Self::CropRight,
        Self::CropBottom,
    ];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Device,
    Mic,
    Clean,
    Game,
    Strong,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioEndpoint {
    Apps,
    Desktop,
    Microphone,
    Listen,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleSlider {
    Transparency,
    Darkness,
    Text,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    FeedControl(Panel, crate::audience::controls::Control),
    Undo,
    Redo,
    Group,
    Ungroup,
    Accent(usize),
    Typeface(usize),
    Rounded,
    Frosted(bool),
    Style(StyleSlider),
    ResetAppearance,
    Obs(crate::obs::Command),
    Start(Mode),
    StopOutput(Mode),
    Stop,
    SaveReplay,
    SaveReport,
    Update(crate::updates::Command),
    Audience(crate::audience::Command),
    ChangeSource(usize),
    Browser(BrowserAction),
    RefreshBrowser(usize),
    Browse(SourceList),
    Target(usize),
    MoreTargets(bool),
    Open(Page),
    Close,
    Apply,
    SelectScene(usize),
    SetTransition(Transition),
    PanelCommand(panels::Command),
    Divider(panels::Divider),
    Select(SourceId),
    Resize(Handle),
    ResetCapture,
    TransformMenu,
    Transform(TransformCommand),
    Toggle(Toggle),
    Layout(bool),
    TogglePreview,
    PreviewSize(u32),
    Mixer(usize),
    AudioTab(usize),
    InputTrack(Input, usize),
    OutputTrack(usize, usize),
    VodTrack(usize, Option<usize>),
    ShowChoices(Dropdown),
    Choose(Dropdown, usize),
    DismissChoices,
    ChoiceScrollbar,
    AudioList(AudioEndpoint),
    AudioPick(usize),
    AudioMore(bool),
    AudioBack,
    DesktopForWindow(bool),
    Suppression(usize),
    TestLevels,
    Chat,
    Events,
    HideOnPrimary,
    RetryPreview,
    ToggleCursor,
    Gain(usize),
    AppGain(usize),
    AppMute(usize),
    StreamCanvas(bool),
    AddOutput,
    OpenTikTokLiveCenter,
    TikTokHelp,
    ToggleOutput(usize),
    ConfirmRemoval(Option<usize>),
    RemoveOutput(usize),
    Site(usize),
    Codec(crate::codec::Codec),
    Orientation(bool),
    Resolution(u32),
    Fps(u32),
    Bitrate(i32),
    StreamDelay(u32),
    SuggestedBitrate,
    TwitchMotion,
    TwitchDetail,
    Automatic,
    Follow(Option<usize>),
    RecordingSet(crate::outputs::RecordingSet),
    Example,
    MatchQuality,
    CheckPc,
    Recommend,
    Listen(usize),
    Clear(usize),
    EnableKeys,
    SceneIcon(usize),
    Tier(usize),
    Replay(usize),
    Visible(usize),
    Lock(usize),
    Move(usize, bool),
    Reorder(usize, usize),
    Picture,
    AddFeed(Feed),
    Simulate,
    Sample(Feed),
    StopSimulation,
    CanvasSide(usize),
    AddOnCanvas(usize),
    LinkHorizontal(usize),
    DuplicateSource(usize),
    MakeIndependent(usize),
    SetEffects(usize, Effects),
    Blur(usize),
    Duplicate,
    Delete,
    Scroll(bool, i32),
    SourceScrollbar,
    Recordings,
    Repair,
    Field(Field),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    FeedControl(Panel, crate::audience::controls::Control),
    PickObs(crate::obs::Pick),
    Start(Mode),
    StopOutput(Mode),
    Stop,
    SaveReplay,
    SaveReport,
    Update(crate::updates::Command),
    Audience(crate::audience::Command),
    Targets(SourceList),
    Target(usize),
    OpenBrowser,
    OpenTikTokLiveCenter,
    PickBrowserFile,
    RefreshBrowser(usize),
    None,
    Redraw,
    Persist,
    ChoosePicture,
    Recordings,
    Repair,
    ApplySettings,
    TestLevels,
    Chat,
    Events,
    CheckPc,
}
#[derive(Clone, Copy)]
pub struct Hit {
    pub area: Rect,
    pub action: Action,
}
pub(crate) const LIST_ROW: f32 = 28.;

pub enum Drag {
    Blur {
        index: usize,
        initial: u8,
        track: Rect,
    },
    Panels(Box<panels::Resize>),
    SourceRow {
        from: usize,
        start_y: f32,
        pointer: Option<(f32, f32)>,
    },
    Control {
        action: Action,
        from: Rect,
    },
    Source {
        items: Vec<(SourceDrag, Placement)>,
        clicked: Option<SourceId>,
        bounds: Rect,
        x: f32,
        y: f32,
        alt: bool,
    },
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Preview {
    #[default]
    Paused,
    Starting,
    Visible,
    Failed,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum VideoStatus {
    #[default]
    Opening,
    Ready(f32),
    Failed(i32),
}

/// Only changes to the saved capture options require reopening the source.
/// Canvas geometry, menus and settings drafts are presentation state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PreviewConfig {
    pub fps: u32,
    pub lines: u32,
    pub cursor: bool,
}

// Windows may refuse either change. A failure says nothing about whether
// the studio is currently excluded, so never advertise it as protected.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum WindowVisibility {
    #[default]
    Visible,
    Hidden,
    Failed {
        hide: bool,
        retry_at: std::time::Instant,
    },
}
impl WindowVisibility {
    pub fn sync(
        &mut self,
        hide: bool,
        force: bool,
        now: std::time::Instant,
        request: impl FnOnce(bool) -> bool,
    ) {
        match *self {
            Self::Visible if !hide => return,
            Self::Hidden if hide && !force => return,
            Self::Failed {
                hide: previous,
                retry_at,
            } if hide == previous && !force && now < retry_at => return,
            _ => {}
        }
        *self = if !request(hide) {
            Self::Failed {
                hide,
                retry_at: now + std::time::Duration::from_secs(1),
            }
        } else if hide {
            Self::Hidden
        } else {
            Self::Visible
        };
    }

    pub fn warning(self) -> Option<&'static str> {
        match self {
            Self::Failed { hide: true, .. } => {
                Some("Windows couldn’t hide the studio. It may show in captures.")
            }
            Self::Failed { hide: false, .. } => Some("Windows couldn’t restore studio visibility."),
            _ => None,
        }
    }
}
pub struct Editor {
    history: history::History,
    copied_transform: Option<Placement>,
    pub preview_stats: crate::pacing::Stats,
    pub preview: Preview,
    pub visibility: WindowVisibility,
    pub obs: crate::obs::Workspace,
    pub audience: crate::audience::Desk,
    pub simulation: Option<crate::audience::Simulation>,
    pub live_tiles: Option<std::sync::Arc<crate::audience::Tiles>>,
    pub updates: crate::updates::State,
    pub auto_updates: bool,
    pub microphones: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
    pub audio_tab: usize,
    pub audio_apps: Vec<(String, String)>,
    pub dropdown: Option<ChoiceList>,
    pub audio_list: Option<AudioEndpoint>,
    pub audio_offset: usize,
    pub peaks: [u16; 2],
    pub app_peaks: [u16; MAX_APPS],
    pub testing_audio: bool,
    pub performance: crate::performance::Performance,
    pub live: Option<crate::live::Live>,
    pub pressed: Option<Action>,
    pub marker_started: Option<std::time::Instant>,
    pub editing_video: Option<usize>,
    pub browser: BrowserDraft,
    pub video_status: [VideoStatus; MAX_LAYERS],
    pub targets: Vec<String>,
    pub finding_sources: bool,
    pub source_list: SourceList,
    pub current_target: Option<usize>,
    pub target_offset: usize,
    pub doc: Studio,
    pub page: Page,
    pub selected: Option<SourceId>,
    others: u16,
    pub scene_offset: usize,
    pub source_offset: usize,
    source_wheel_delta: i32,
    pub(crate) source_rows: Rect,
    pub rows: usize,
    pub(crate) scene_rows: usize,
    pub panel_row: panels::Row,
    pub dock_hint: Option<Rect>,
    pub(crate) panel_hits: [Vec<Hit>; panels::COUNT],
    pub hits: Vec<Hit>,
    pub hover: Option<Action>,
    pub focus: Option<Action>,
    pub preview_area: Rect,
    pub stages: [Rect; 2],
    pub(crate) popup: Option<Rect>,
    pub side: usize,
    pub layer_frames: [Vec<Frame>; 2],
    pub drag: Option<Drag>,
    pub message: String,
    pub error: bool,
    pub draft: Option<Studio>,
    pub stream_vertical: bool,
    pub(crate) tiktok_help: bool,
    pub removing_output: Option<usize>,
    pub checking: bool,
    pub repairing: Option<u8>,
    pub listening: Option<usize>,
    pub report: Option<crate::check::Report>,
    images: Vec<(PathBuf, Option<Pixmap>)>,
}
pub fn picture(path: &Path) -> Option<Pixmap> {
    use std::io::Read;
    // Inspect IHDR before allocating pixels. Restrict decoded overlays as well as file size.
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    file.take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 8 * 1024 * 1024 || bytes.len() < 24 {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    if w == 0 || h == 0 || w > 4096 || h > 4096 || w * h > 4_194_304 {
        return None;
    }
    Pixmap::decode_png(&bytes).ok()
}
impl Editor {
    /// Output switches replace the encoder groups that scene updates target.
    /// Keep their layout stable until the video thread confirms the change.
    pub fn can_edit_sources(&self) -> bool {
        self.live
            .as_ref()
            .is_none_or(|live| live.started && !live.changing && !live.stopping)
    }

    pub fn simulcast(&self) -> bool {
        self.live.as_ref().map_or_else(
            || crate::audience::simulcast(&self.doc),
            |l| l.overlays.simulcast,
        )
    }

    /// Use the connected destinations even after editing next-start settings.
    pub fn youtube_chat(&self) -> bool {
        if let Some(live) = &self.live {
            return live.overlays.youtube_chat(&live.groups, self.doc.scene());
        }
        let groups = self.doc.groups();
        crate::audience::OverlayRouting::new(&self.doc, &groups)
            .youtube_chat(&groups, self.doc.scene())
    }

    /// Keep a portrait output's readers alive even after the saved settings
    /// switch the workspace back to a single canvas.
    pub fn capture_vertical(&self) -> bool {
        self.doc.vertical
            || self.live.as_ref().is_some_and(|live| {
                live.camera == Some(crate::live::CameraLayout::Vertical)
                    || live
                        .groups
                        .iter()
                        .any(|g| g.quality.width < g.quality.height)
            })
    }

    fn live_source_action(&self, action: Action) -> bool {
        use Action::*;
        self.can_edit_sources()
            && match action {
                Open(
                    Page::AddScene
                    | Page::SceneOptions
                    | Page::Rename
                    | Page::RemoveScene
                    | Page::AddSource
                    | Page::HorizontalSources(_)
                    | Page::AddText
                    | Page::LayerOptions(_)
                    | Page::SourceEffects(_)
                    | Page::RemoveLayer(_)
                    | Page::EditText(_),
                ) => true,
                Apply => matches!(
                    self.page,
                    Page::AddScene
                        | Page::Rename
                        | Page::AddText
                        | Page::EditText(_)
                        | Page::EditTransform
                        | Page::Browser
                ),
                Delete => matches!(self.page, Page::RemoveLayer(_) | Page::RemoveScene),
                Duplicate | Picture | AddFeed(_) | Browse(_) | Target(_) | MoreTargets(_)
                | ChangeSource(_) | Browser(_) | RefreshBrowser(_) | AddOnCanvas(_) | Select(_)
                | Lock(_) | LinkHorizontal(_) | MakeIndependent(_) | DuplicateSource(_)
                | SetEffects(..) | Move(..) | Reorder(..) | Group | Ungroup | Undo | Redo
                | ResetCapture | Transform(_) => true,
                _ => false,
            }
    }

    fn live_settings_action(&self, action: Action) -> bool {
        use Action::*;
        // Only a settings draft can change output profiles. Update installs,
        // maintenance and simulations stay idle-only.
        match action {
            Open(
                Page::View
                | Page::Appearance
                | Page::Output
                | Page::Profile(_)
                | Page::Hardware
                | Page::Audio
                | Page::Replay
                | Page::Keys
                | Page::SceneKeys(_)
                | Page::Menu(_),
            ) => self.can_edit_sources(),
            Open(_) | Update(_) | CheckPc | TestLevels | Repair | Obs(_) | Simulate | Sample(_) => {
                false
            }
            _ => self.draft.is_some(),
        }
    }

    pub fn preview_config(&self) -> Option<PreviewConfig> {
        self.doc.preview.then_some(PreviewConfig {
            fps: crate::pacing::EDITOR_FPS,
            lines: self.doc.preview_lines,
            cursor: self.doc.cursor,
        })
    }

    pub fn new(doc: Studio) -> Self {
        let mut ui = Self {
            history: Default::default(),
            copied_transform: None,
            obs: Default::default(),
            preview_stats: Default::default(),
            preview: Preview::Paused,
            visibility: WindowVisibility::Visible,
            live: None,
            performance: Default::default(),
            updates: Default::default(),
            auto_updates: true,
            microphones: Vec::new(),
            outputs: Vec::new(),
            audio_tab: 0,
            audio_apps: vec![],
            dropdown: None,
            audio_list: None,
            audio_offset: 0,
            peaks: [0, 0],
            app_peaks: [0; MAX_APPS],
            testing_audio: false,
            audience: Default::default(),
            simulation: None,
            live_tiles: None,
            pressed: None,
            marker_started: None,
            editing_video: None,
            browser: BrowserDraft::default(),
            video_status: [VideoStatus::Opening; MAX_LAYERS],
            targets: vec![],
            finding_sources: false,
            source_list: SourceList::Displays,
            current_target: None,
            target_offset: 0,
            scene_offset: doc.active,
            doc,
            page: Page::Studio,
            selected: None,
            others: 0,
            source_offset: 0,
            source_wheel_delta: 0,
            source_rows: Rect::default(),
            rows: 4,
            scene_rows: 4,
            panel_row: Default::default(),
            dock_hint: None,
            panel_hits: Default::default(),
            hits: Vec::with_capacity(64),
            hover: None,
            focus: None,
            preview_area: Rect::default(),
            stages: [Rect::default(); 2],
            popup: None,
            side: 0,
            layer_frames: Default::default(),
            drag: None,
            message: String::new(),
            error: false,
            draft: None,
            stream_vertical: false,
            tiktok_help: false,
            removing_output: None,
            checking: false,
            repairing: None,
            listening: None,
            report: None,
            images: vec![],
        };
        ui.load_images();
        ui
    }
    /// Show attacks on the first frame. Limit drops between audible peaks
    /// to 6 dB per tick, without replaying missed frames. Silence
    /// and noise below the bar's −60 dB floor always clear immediately.
    pub fn update_meters(&mut self, peaks: [u16; 2], missed: u64) -> bool {
        Self::update_bank(&mut self.peaks, peaks, missed)
    }

    pub fn update_app_meters(&mut self, peaks: [u16; MAX_APPS], missed: u64) -> bool {
        Self::update_bank(&mut self.app_peaks, peaks, missed)
    }

    fn update_bank<const N: usize>(current: &mut [u16; N], peaks: [u16; N], missed: u64) -> bool {
        let next = std::array::from_fn(|i| {
            match peaks[i] {
                0..=32 => 0,
                // Ten halvings put even a full-scale peak below the floor.
                peak if missed >= 9 => peak,
                peak => peak.max(current[i] >> (1 + missed)),
            }
        });
        let changed = next != *current;
        *current = next;
        changed
    }

    /// Studio, the app mixer and explicit input tests can meter before
    /// capture. Live meters always read the existing session's peaks.
    pub fn meter_settings(&self) -> Option<crate::sound::Settings> {
        use crate::sound::Settings;
        if self.live.is_some() {
            return None;
        }
        let settings = match self.page {
            Page::Studio | Page::PreviewMenu(..)
                if self.doc.panels.position(Panel::Mixer) != panels::Position::Hidden =>
            {
                Settings::from_studio(&self.doc)
            }
            Page::Audio if self.audio_tab == APP_MIXER && self.audio_list.is_none() => {
                let doc = self.draft.as_ref()?;
                if !doc.routing.apps_only || doc.routing.apps.is_empty() {
                    return None;
                }
                let mut s = Settings::from_studio(doc);
                s.mic = false;
                s
            }
            Page::Audio if self.testing_audio => {
                let mut s = Settings::from_studio(self.draft.as_ref()?);
                s.device &= self.audio_tab == 0;
                s.mic &= self.audio_tab == 1;
                s
            }
            _ => return None,
        };
        (settings.device || settings.mic).then_some(settings)
    }

    pub fn set_audio_apps(&mut self, mut paths: Vec<String>) {
        let saved = &self.draft.as_ref().unwrap_or(&self.doc).routing.apps;
        self.audio_apps.clear();
        // Keep unavailable choices removable. Never replace a missing app
        // with another program with the same file name.
        for app in saved {
            let present = paths.iter().position(|p| p.eq_ignore_ascii_case(&app.path));
            let mut label = app_name(&app.path).to_owned();
            if let Some(i) = present {
                paths.remove(i);
            } else {
                label.push_str("  ·  Not running");
            }
            self.audio_apps.push((app.path.clone(), label));
        }
        self.audio_apps.extend(paths.into_iter().map(|p| {
            let name = app_name(&p).to_owned();
            (p, name)
        }));
    }

    pub fn endpoints(&self, kind: AudioEndpoint) -> &[(String, String)] {
        if kind == AudioEndpoint::Apps {
            &self.audio_apps
        } else if kind == AudioEndpoint::Microphone {
            &self.microphones
        } else {
            &self.outputs
        }
    }
    pub fn endpoint_id(doc: &Studio, kind: AudioEndpoint) -> Option<&str> {
        match kind {
            AudioEndpoint::Apps => None,
            AudioEndpoint::Desktop => Some(&doc.desktop_output),
            AudioEndpoint::Microphone => Some(&doc.microphone),
            AudioEndpoint::Listen => doc.listen_output.as_deref(),
        }
    }
    pub fn endpoint_label(&self, doc: &Studio, kind: AudioEndpoint) -> &str {
        let Some(id) = Self::endpoint_id(doc, kind) else {
            return "Off";
        };
        if id.is_empty() {
            return "Windows default";
        }
        self.endpoints(kind)
            .iter()
            .find(|(key, _)| key == id)
            .map_or("Device unavailable", |(_, label)| label)
    }
    pub fn microphone_label(&self, doc: &Studio) -> &str {
        self.endpoint_label(doc, AudioEndpoint::Microphone)
    }
    pub fn load_images(&mut self) {
        self.images.clear();
        // Keep only this scene in memory. Refuse unreasonable combined image budgets.
        let mut used = 0;
        for layer in &self.doc.scene().layers {
            if let Source::Picture(path) = &layer.source {
                if self.images.iter().any(|(p, _)| p == path) {
                    continue;
                }
                let img =
                    picture(path).filter(|image| image.data().len() + used <= 32 * 1024 * 1024);
                if let Some(img) = &img {
                    used += img.data().len();
                }
                self.images.push((path.clone(), img));
            }
        }
    }
    pub fn image(&self, path: &Path) -> Option<&Pixmap> {
        self.images
            .iter()
            .find(|(p, _)| p == path)
            .and_then(|(_, v)| v.as_ref())
    }
    fn hits_in(&self, panel: Option<Panel>) -> &[Hit] {
        panel.map_or(&self.hits, |p| &self.panel_hits[p as usize])
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<Action> {
        self.hit_in(None, x, y)
    }
    pub fn hit_in(&self, panel: Option<Panel>, x: f32, y: f32) -> Option<Action> {
        let hit = self
            .hits_in(panel)
            .iter()
            .rev()
            .find(|h| h.area.contains(x, y))
            .map(|h| {
                use crate::audience::controls::Control::Inspect;
                // One hit region, independent of the number of readings.
                if let Action::FeedControl(Panel::Stats, Inspect(_)) = h.action {
                    let fraction = (x - h.area.x) / h.area.w;
                    Action::FeedControl(
                        Panel::Stats,
                        Inspect((fraction * u16::MAX as f32).round() as u16),
                    )
                } else {
                    h.action
                }
            });
        // Consume outside clicks before they reach a colour picker or Reset.
        if panel.is_none()
            && self.dropdown.is_some()
            && !matches!(
                hit,
                Some(Action::ShowChoices(_) | Action::Choose(..) | Action::ChoiceScrollbar)
            )
        {
            return Some(Action::DismissChoices);
        }
        hit
    }
    pub fn area(&self, action: Action) -> Option<Rect> {
        self.area_in(None, action)
    }
    pub fn area_in(&self, panel: Option<Panel>, action: Action) -> Option<Rect> {
        self.hits_in(panel)
            .iter()
            .find(|h| h.action == action)
            .map(|h| h.area)
    }
    pub fn next_focus(&mut self, back: bool) {
        self.next_focus_in(None, back)
    }
    pub fn next_focus_in(&mut self, panel: Option<Panel>, back: bool) {
        self.dismiss_dropdown();
        // The same source can have a row, two canvases and several outline
        // segments. Visit each action only once and skip pointer-only handles.
        let hits = self.hits_in(panel);
        let mut actions = Vec::with_capacity(hits.len());
        for hit in hits {
            if !matches!(
                hit.action,
                Action::Resize(_)
                    | Action::Divider(_)
                    | Action::FeedControl(
                        Panel::Stats,
                        crate::audience::controls::Control::Inspect(_)
                    )
                    | Action::PanelCommand(panels::Command::Drag(_))
                    | Action::Choose(..)
                    | Action::DismissChoices
                    | Action::ChoiceScrollbar
                    | Action::SourceScrollbar
            ) && !actions.contains(&hit.action)
            {
                actions.push(hit.action);
            }
        }
        let n = actions.len();
        if n == 0 {
            return;
        }
        let i = actions.iter().position(|&a| Some(a) == self.focus);
        let next = if back {
            (i.unwrap_or(0) + n - 1) % n
        } else {
            i.map_or(0, |i| (i + 1) % n)
        };
        self.focus = Some(actions[next]);
    }
    pub fn notice(&mut self, text: &str, error: bool) {
        self.message = text.to_owned();
        self.error = error;
    }
    pub fn preview_doc(&self) -> &Studio {
        self.draft.as_ref().unwrap_or(&self.doc)
    }
    pub fn appearance(&self) -> Appearance {
        self.preview_doc().appearance
    }
    pub fn target_page(&self) -> std::ops::Range<usize> {
        self.target_offset..(self.target_offset + TARGET_PAGE_SIZE).min(self.targets.len())
    }
    pub fn select_target(&mut self, input: VideoSource) -> bool {
        if self.draft.is_some() || !self.can_edit_sources() {
            return false;
        }
        let before = self.snapshot();
        let scene = self.doc.scene_mut();
        let index = if let Some(i) = self.editing_video {
            let Some(layer) = scene.layers.get_mut(i) else {
                return false;
            };
            if !layer.on(self.side)
                || layer.row(self.side).locked
                || layer.video().is_none_or(|v| v.kind != input.kind)
            {
                return false;
            }
            layer.source = Source::Video(input);
            i
        } else {
            if scene.videos().count() >= MAX_VIDEOS {
                return false;
            }
            self.doc
                .insert_layer(Source::Video(input), Scope::only(self.side));
            0
        };
        self.record_edit(before);
        self.select_source(SourceId::Video(index));
        self.open(Page::Studio);
        true
    }
    pub fn open(&mut self, page: Page) {
        self.tiktok_help = false;
        if self.page == Page::Browser && page != Page::Browser {
            self.browser = BrowserDraft::default();
        }
        if !matches!(page, Page::Targets | Page::Browser) {
            self.editing_video = None;
        }
        self.removing_output = None;
        if !matches!(page, Page::Studio | Page::Menu(_) | Page::LayerOptions(_)) {
            self.simulation = None;
        }
        if page != Page::Targets {
            self.finding_sources = false;
            self.targets.clear();
            self.target_offset = 0;
            self.current_target = None;
        }
        self.audio_list = None;
        self.audio_apps.clear();
        if page == Page::LiveAudio && self.audio_tab != APP_MIXER {
            self.audio_tab = self.audio_tab.min(1);
        }
        self.dropdown = None;
        self.page = page;
        if let Page::Audience(tab) = page {
            self.audience.offset = 0;
            self.audience.view(tab == crate::audience::Tab::Alerts);
        }
        if page != Page::Obs(crate::obs::Tab::Scenes) {
            self.obs.collection = None;
        }
        if page != Page::Obs(crate::obs::Tab::Profile) {
            self.obs.profile = None;
        }
        self.listening = None;
        self.focus = None;
        self.hover = None;
        self.finish_drag();
        self.notice("", false);
        if matches!(
            page,
            Page::Output
                | Page::Audio
                | Page::View
                | Page::Appearance
                | Page::Replay
                | Page::Profile(_)
                | Page::Hardware
                | Page::Keys
                | Page::SceneKeys(_)
        ) {
            // The editor's selected canvas is the default for new outputs.
            // Browsing existing channels does not change that selection.
            if self.draft.is_none() {
                self.stream_vertical = self.doc.vertical && self.side == 1;
            }
            self.draft.get_or_insert_with(|| self.doc.clone());
        } else {
            self.draft = None;
            self.report = None;
        }
    }
    pub fn assign(&mut self, key: crate::keys::Binding) {
        if let (Some(i), Some(doc)) = (self.listening, self.draft.as_mut()) {
            match doc.bind(i, Some(key)) {
                Ok(()) => {
                    self.listening = None;
                    self.notice("", false);
                }
                Err(e) => self.notice(&e, true),
            }
        }
    }
    pub fn slot(&self) -> Option<usize> {
        if let Page::Profile(i @ 0..=2) = self.page {
            Some(i)
        } else {
            None
        }
    }
    pub fn multistream(&self) -> bool {
        self.page == Page::Output || self.slot().is_some()
    }

    /// Commit the native edit control to the draft before navigating or
    /// adjusting quality. Merely visiting the page keeps automatic presets.
    pub fn set_stream_bitrate(&mut self, input: &str) -> Result<(), &'static str> {
        let Some(slot) = self.slot() else {
            return Ok(());
        };
        let Some(doc) = self.draft.as_mut() else {
            return Ok(());
        };
        let d = &mut doc.outputs.streams[slot];
        let (limit, message) = if crate::outputs::limited_profile(d.site) {
            (6000, "Enter 500 to 6,000 kbps.")
        } else {
            (50000, "Enter 500 to 50,000 kbps.")
        };
        let value = input
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (500..=limit).contains(n))
            .ok_or(message)?;
        if d.profile.kbps != value {
            d.profile.kbps = value;
            d.profile.automatic = false;
        }
        Ok(())
    }
    pub fn set_stream_delay(&mut self, input: &str) -> Result<(), &'static str> {
        let (Some(slot), Some(doc)) = (self.slot(), self.draft.as_mut()) else {
            return Ok(());
        };
        let value = input.trim();
        doc.outputs.streams[slot].delay_seconds = value
            .parse::<u32>()
            .ok()
            .filter(|&n| {
                n <= crate::outputs::MAX_DELAY_SECONDS && value.bytes().all(|c| c.is_ascii_digit())
            })
            .ok_or("Enter a delay from 0 to 600 seconds. Use 0 for off.")?;
        Ok(())
    }
    pub fn edit_value(&self, field: Field) -> String {
        match field {
            Field::Server if self.page == Page::Audience(crate::audience::Tab::Accounts) => {
                self.doc
                    .audience
                    .streamerbot
                    .clone()
                    .unwrap_or_default()
                    .endpoint
            }
            Field::Server if self.page == Page::Audience(crate::audience::Tab::Direct) => {
                self.doc.audience.videos.join(" ")
            }
            Field::Server => self
                .slot()
                .map(|i| {
                    self.draft.as_ref().unwrap_or(&self.doc).outputs.streams[i]
                        .server
                        .clone()
                })
                .unwrap_or_default(),
            Field::Key => String::new(),
            Field::StreamDelay => self
                .slot()
                .map(|i| {
                    self.preview_doc().outputs.streams[i]
                        .delay_seconds
                        .to_string()
                })
                .unwrap_or_default(),
            Field::Bitrate => self
                .slot()
                .map(|i| {
                    self.preview_doc().outputs.streams[i]
                        .profile
                        .kbps
                        .to_string()
                })
                .unwrap_or_default(),
            Field::BrowserWidth => self.browser.width.clone(),
            Field::BrowserHeight => self.browser.height.clone(),
            Field::BrowserFps => self.browser.fps.clone(),
            Field::BrowserCss => self.browser.css.clone(),
            Field::Name => match self.page {
                Page::Audience(crate::audience::Tab::Accounts) => self
                    .doc
                    .audience
                    .streamerbot
                    .clone()
                    .unwrap_or_default()
                    .port
                    .to_string(),
                Page::Audience(crate::audience::Tab::TikTok) => self
                    .doc
                    .audience
                    .tiktok
                    .username()
                    .map(|name| format!("@{name}"))
                    .unwrap_or_default(),
                Page::Audience(crate::audience::Tab::Direct) => {
                    option_env!("CAPTURE_TWITCH_CLIENT_ID")
                        .unwrap_or_default()
                        .into()
                }
                Page::Audience(crate::audience::Tab::Overlay) => {
                    self.doc.audience.rules[self.audience.kind].title.clone()
                }
                Page::Rename => self.doc.scene().name.clone(),
                Page::EditText(i) => self.doc.scene().layers[i].name().to_owned(),
                Page::AddScene => Self::next_name(&self.doc),
                _ => String::new(),
            },
            _ => String::new(),
        }
    }
    fn next_name(doc: &Studio) -> String {
        (1..=MAX_SCENES + 1)
            .map(|i| format!("Scene {i}"))
            .find(|name| !doc.scenes.iter().any(|s| &s.name == name))
            .unwrap()
    }
    pub fn reset_scene(&mut self) {
        self.select_scene(self.doc.active);
    }
    fn select_scene(&mut self, i: usize) {
        self.finish_drag();
        self.simulation = None;
        self.doc.active = i;
        self.clear_selection();
        self.source_offset = 0;
        self.scene_offset = self
            .scene_offset
            .min(i)
            .max((i + 1).saturating_sub(self.scene_rows));
        self.load_images();
    }
    pub fn add_picture(&mut self, path: PathBuf) -> Effect {
        if !self.can_edit_sources() || !self.doc.scene().overlay_room() {
            return Effect::None;
        }
        if picture(&path).is_none() {
            self.notice("Choose a PNG under 8 MB and 4 megapixels.", true);
            return Effect::Redraw;
        }
        // An already missing file on the other canvas must not block a new
        // image. Still reject a file that would evict any loaded picture.
        let loaded: Vec<_> = self
            .images
            .iter()
            .filter(|(_, image)| image.is_some())
            .map(|(path, _)| path.clone())
            .collect();
        let before = self.snapshot();
        self.doc
            .insert_layer(Source::Picture(path.clone()), Scope::only(self.side));
        self.load_images();
        if self.image(&path).is_none() || loaded.iter().any(|p| self.image(p).is_none()) {
            self.doc.scene_mut().layers.remove(0);
            self.load_images();
            self.notice("Check missing pictures or use smaller images.", true);
            return Effect::Redraw;
        }
        self.record_edit(before);
        self.source_offset = 0;
        self.select_source(SourceId::Layer(0));
        self.open(Page::Studio);
        Effect::Persist
    }
    /// Keep buttons and global recording shortcuts on the same path. A
    /// separately started replay buffer outlives both optional outputs.
    pub fn output_action(&self, mode: Mode) -> Action {
        let Some(live) = self.live.as_ref().filter(|l| l.active(mode)) else {
            return Action::Start(mode);
        };
        if [Mode::Record, Mode::Stream, Mode::Buffer]
            .into_iter()
            .any(|other| other != mode && live.active(other))
            || (live.camera.is_some() && !matches!(mode, Mode::Camera(_)))
        {
            Action::StopOutput(mode)
        } else {
            Action::Stop
        }
    }

    fn apply_action(&mut self, action: Action, input: &str) -> Effect {
        use Action::*;
        if let Page::PreviewMenu(menu) = &mut self.page {
            if action == TransformMenu && menu.source.is_some() {
                menu.expanded = !menu.expanded;
                self.hover = None;
                self.focus = Some(TransformMenu);
                self.hits.clear();
                return Effect::Redraw;
            }
            self.page = Page::Studio;
            self.focus = None;
            self.hover = None;
            self.hits.clear();
            if action == Close {
                return Effect::Redraw;
            }
        }
        if let Start(Mode::Camera(layout)) = action {
            if self.live.as_ref().is_some_and(|l| l.camera.is_some()) {
                return Effect::None;
            }
            if let Err(message) = layout.check(&self.doc) {
                self.notice(message, true);
                return Effect::Redraw;
            }
        }
        let visibility = matches!(action, Visible(i) if i < self.doc.scene().layers.len());
        if let Some(live) = &self.live {
            if (live.changing || live.stopping)
                && matches!(
                    action,
                    Start(_) | StopOutput(_) | SelectScene(_) | Visible(_)
                )
            {
                return Effect::None;
            }
            if let Start(mode) | StopOutput(mode) = action {
                if mode == Mode::Buffer
                    || self.output_action(mode) != action
                    || (action == Start(Mode::Stream) && self.doc.outputs.active().next().is_none())
                {
                    return Effect::None;
                }
            }
        } else if matches!(action, StopOutput(_)) {
            return Effect::None;
        }
        if self.live.is_some()
            && !visibility
            && !self.live_source_action(action)
            && !self.live_settings_action(action)
            && !matches!(
                action,
                Start(_)
                    | StopOutput(_)
                    | Stop
                    | SaveReplay
                    | TogglePreview
                    | CanvasSide(_)
                    | RetryPreview
                    | Events
                    | Chat
                    | Mixer(_)
                    | AppMute(_)
                    | AudioTab(_)
                    | Suppression(_)
                    | SelectScene(_)
                    | SetTransition(_)
                    | PanelCommand(_)
                    | FeedControl(..)
                    | Open(Page::Menu(panels::WINDOWS_MENU))
                    | Open(
                        Page::LiveAudio
                            | Page::Performance
                            | Page::Audience(
                                crate::audience::Tab::Chat
                                    | crate::audience::Tab::Alerts
                                    | crate::audience::Tab::Overlay
                                    | crate::audience::Tab::ChatDesign
                            )
                    )
                    | Audience(_)
                    | ShowChoices(_)
                    | Choose(..)
                    | DismissChoices
                    | ChoiceScrollbar
                    | SaveReport
                    | Close
                    | Toggle(_)
                    | Scroll(_, _)
                    | Recordings
            )
        {
            return Effect::None;
        }
        let draft = self.draft.is_some();
        if matches!(action, Tier(_) | CheckPc | Recommend)
            && (!draft || self.page != Page::Hardware)
        {
            return Effect::None;
        }
        if !matches!(action, Scroll(..)) {
            self.notice("", false);
        }
        if matches!(
            action,
            Action::Tier(_)
                | Action::OutputTrack(..)
                | Action::VodTrack(..)
                | Action::ToggleOutput(_)
                | Action::RemoveOutput(_)
                | Action::Site(_)
                | Action::Codec(_)
                | Action::Follow(_)
                | Action::RecordingSet(_)
                | Action::Layout(_)
                | Action::Example
                | Action::MatchQuality
                | Action::Automatic
                | Action::Bitrate(_)
                | Action::SuggestedBitrate
                | Action::TwitchMotion
                | Action::TwitchDetail
                | Action::Resolution(_)
                | Action::Fps(_)
                | Action::Orientation(_)
                | Action::Replay(_)
        ) {
            self.report = None;
        }
        let scene_rows = self.scene_rows;
        let doc = self.draft.as_mut().unwrap_or(&mut self.doc);
        match action {
            CanvasSide(side) | AddOnCanvas(side) => {
                if draft
                    || side > usize::from(doc.vertical)
                    || self.page != Page::Studio
                    || self.drag.is_some()
                {
                    return Effect::None;
                }
                self.choose_canvas(side);
                if matches!(action, AddOnCanvas(_)) {
                    self.open(Page::AddSource);
                }
                return Effect::Redraw;
            }
            LinkHorizontal(i) => return self.link_source(i),
            DuplicateSource(i) | MakeIndependent(i) => {
                return self.duplicate_source(i, matches!(action, MakeIndependent(_)))
            }
            SetEffects(i, effects) => {
                let Some(layer) = doc
                    .scene_mut()
                    .layers
                    .get_mut(i)
                    .filter(|l| l.on(self.side) && !l.row(self.side).locked)
                else {
                    return Effect::None;
                };
                if draft || self.page != Page::SourceEffects(i) {
                    return Effect::None;
                }
                layer.effects = effects.bounded();
            }
            TransformMenu => return Effect::None,
            Transform(cmd) => return self.transform(cmd),
            Undo | Redo => return self.restore_edit(action == Redo),
            Group | Ungroup => return self.group_sources(action == Group),
            Obs(cmd) => {
                return self.obs_command(cmd).unwrap_or_else(|e| {
                    self.notice(&e, true);
                    Effect::Redraw
                })
            }
            Start(mode) => {
                self.simulation = None;
                return Effect::Start(mode);
            }
            Simulate => return self.simulate(std::time::Instant::now()),
            Sample(feed) => return self.sample(feed, std::time::Instant::now()),
            StopSimulation => {
                self.simulation = None;
                self.open(Page::Studio);
                return Effect::Redraw;
            }
            StopOutput(mode) => return Effect::StopOutput(mode),
            Stop => return Effect::Stop,
            SaveReplay => return Effect::SaveReplay,
            SaveReport => return Effect::SaveReport,
            Update(cmd) => return Effect::Update(cmd),
            ShowChoices(field) => {
                self.show_choices(field);
                return Effect::Redraw;
            }
            Choose(field, value) => return self.choose(field, value),
            DismissChoices => {
                self.dismiss_dropdown();
                return Effect::Redraw;
            }
            ChoiceScrollbar | SourceScrollbar => return Effect::None,
            Audience(cmd) => return self.audience_command(cmd),
            FeedControl(panel, control) => {
                self.feed_control(panel, control);
                return Effect::FeedControl(panel, control);
            }
            Chat => return Effect::Chat,
            Events => return Effect::Events,
            Accent(i) if draft && i < ACCENTS.len() => doc.appearance.accent = i,
            Typeface(i) if draft && i <= 2 => doc.appearance.font = i,
            Rounded if draft => doc.appearance.rounded_controls = !doc.appearance.rounded_controls,
            Frosted(value) if draft => doc.appearance.frosted = value,
            ResetAppearance if draft => doc.appearance = Appearance::default(),
            Accent(_) | Typeface(_) | Rounded | Frosted(_) | ResetAppearance | Style(_) => {
                return Effect::None
            }
            PreviewSize(v) => doc.preview_lines = v,
            Mixer(i) => {
                self.audio_tab = if i == APP_MIXER { i } else { i.min(1) };
                self.open(if self.live.is_some() {
                    Page::LiveAudio
                } else {
                    Page::Audio
                });
                return Effect::Redraw;
            }
            AudioTab(i) => {
                if i != APP_MIXER && (i > 3 || (self.page == Page::LiveAudio && i > 1)) {
                    return Effect::None;
                }
                self.audio_tab = i;
                self.audio_list = None;
                return Effect::Redraw;
            }
            AppMute(i) => {
                if !doc.routing.apps_only
                    || self.audio_tab != APP_MIXER
                    || !matches!(self.page, Page::Audio | Page::LiveAudio)
                {
                    return Effect::None;
                }
                let Some(app) = doc.routing.apps.get_mut(i) else {
                    return Effect::None;
                };
                app.muted = !app.muted;
            }
            InputTrack(source, track) if draft && self.page == Page::Audio => {
                doc.routing.toggle(source, track);
            }
            OutputTrack(slot, track) if draft && self.page == Page::Audio && track < TRACKS => {
                if slot == crate::outputs::RECORDING {
                    doc.outputs.record_track = track;
                } else if let Some(d) = doc.outputs.streams.get_mut(slot).filter(|d| d.site != 0) {
                    if d.vod_track() != Some(track) {
                        d.track = track;
                    }
                }
            }
            VodTrack(slot, track) if draft && self.page == Page::Audio => {
                if let Some(d) = doc.outputs.streams.get_mut(slot).filter(|d| d.site == 1) {
                    if track.is_none_or(|t| t < TRACKS && t != d.track) {
                        d.vod = track;
                    }
                }
            }
            InputTrack(..) | OutputTrack(..) | VodTrack(..) => return Effect::None,
            AudioList(kind) if self.page == Page::Audio => {
                if kind == AudioEndpoint::Apps {
                    doc.routing.apps_only = true;
                }
                self.audio_list = Some(kind);
                self.audio_offset = 0;
                self.focus = None;
                return Effect::Redraw;
            }
            AudioBack => {
                if self.audio_list == Some(AudioEndpoint::Apps) && !doc.routing.apps.is_empty() {
                    self.audio_tab = APP_MIXER;
                }
                self.audio_list = None;
                self.focus = None;
                return Effect::Redraw;
            }
            AudioMore(forward) => {
                let Some(kind) = self.audio_list else {
                    return Effect::None;
                };
                if forward && self.audio_offset + 6 < self.endpoints(kind).len() {
                    self.audio_offset += 6;
                } else if !forward {
                    self.audio_offset = self.audio_offset.saturating_sub(6);
                }
                self.focus = None;
                return Effect::Redraw;
            }
            AudioPick(i) if draft => {
                let Some(kind) = self.audio_list else {
                    return Effect::None;
                };
                if kind == AudioEndpoint::Apps {
                    let Some((path, _)) = self.audio_apps.get(i) else {
                        return Effect::None;
                    };
                    if !(self.audio_offset..self.audio_offset + 6).contains(&i) {
                        return Effect::None;
                    }
                    let apps = &mut doc.routing.apps;
                    if let Some(pos) = apps.iter().position(|a| a.path == *path) {
                        apps.remove(pos);
                    } else if apps.len() < MAX_APPS {
                        apps.push(Application::new(path.clone()));
                    }
                    return Effect::Redraw;
                }
                let id = match i {
                    0 => String::new(),
                    1 if kind == AudioEndpoint::Listen => {
                        doc.listen_output = None;
                        self.audio_list = None;
                        return Effect::Redraw;
                    }
                    _ => {
                        let Some(index) = i.checked_sub(2) else {
                            return Effect::None;
                        };
                        if !(self.audio_offset..self.audio_offset + 6).contains(&index) {
                            return Effect::None;
                        }
                        let list = if kind == AudioEndpoint::Microphone {
                            &self.microphones
                        } else {
                            &self.outputs
                        };
                        let Some((id, _)) = list.get(index) else {
                            return Effect::None;
                        };
                        id.clone()
                    }
                };
                match kind {
                    AudioEndpoint::Apps => return Effect::None,
                    AudioEndpoint::Desktop => doc.desktop_output = id,
                    AudioEndpoint::Microphone => doc.microphone = id,
                    AudioEndpoint::Listen => doc.listen_output = Some(id),
                }
                self.audio_list = None;
                self.focus = None;
            }
            DesktopForWindow(on) if draft => {
                doc.routing.apps_only = false;
                doc.desktop_for_window = on;
            }
            Suppression(mode) if mode < 2 || (mode == 2 && doc.tier > 0) => {
                doc.clean = mode != 0;
                doc.strong = mode == 2;
            }
            TestLevels if self.page == Page::Audio => return Effect::TestLevels,
            TestLevels | Suppression(_) | DesktopForWindow(_) | AudioList(_) | AudioPick(_) => {
                return Effect::None
            }
            Browser(command) => {
                if self.page != Page::Browser || self.finding_sources {
                    return Effect::None;
                }
                let b = &mut self.browser;
                match command {
                    BrowserAction::Local => b.local = !b.local,
                    BrowserAction::Browse => return Effect::PickBrowserFile,
                    BrowserAction::Mute => b.mute = !b.mute,
                    BrowserAction::PauseHidden => b.pause_hidden = !b.pause_hidden,
                    BrowserAction::RefreshVisible => b.refresh_visible = !b.refresh_visible,
                    BrowserAction::Remember => b.remember = !b.remember,
                }
                return Effect::Redraw;
            }
            RefreshBrowser(i) => {
                if self.page != Page::LayerOptions(i) && self.page != Page::Studio {
                    return Effect::None;
                }
                let Some((id, _)) = doc
                    .scene()
                    .layers
                    .get(i)
                    .and_then(Layer::video)
                    .filter(|v| v.kind == SourceList::Browser)
                    .and_then(|v| v.session.as_ref())
                else {
                    return Effect::None;
                };
                let effect = Effect::RefreshBrowser(*id);
                self.open(Page::Studio);
                return effect;
            }
            ChangeSource(_) | Browse(_) if draft => return Effect::None,
            ChangeSource(_) | Browse(_) => {
                let list = if let Browse(list) = action {
                    if self.page != Page::Targets {
                        if doc.scene().videos().count() >= MAX_VIDEOS {
                            return Effect::None;
                        }
                        self.editing_video = None;
                    }
                    list
                } else if let ChangeSource(i) = action {
                    let Some(layer) = doc
                        .scene()
                        .layers
                        .get(i)
                        .filter(|l| l.on(self.side) && !l.row(self.side).locked)
                    else {
                        return Effect::None;
                    };
                    let Some(input) = layer.video() else {
                        return Effect::None;
                    };
                    self.editing_video = Some(i);
                    input.kind
                } else {
                    unreachable!()
                };
                if list == SourceList::Browser {
                    self.open(Page::Browser);
                    return Effect::Redraw;
                }
                return Effect::Targets(list);
            }
            Target(i) => {
                return if self.page == Page::Targets && self.target_page().contains(&i) {
                    Effect::Target(i)
                } else {
                    Effect::None
                };
            }
            MoreTargets(forward) => {
                if forward && self.target_page().end < self.targets.len() {
                    self.target_offset += TARGET_PAGE_SIZE;
                } else if !forward {
                    self.target_offset = self.target_offset.saturating_sub(TARGET_PAGE_SIZE);
                }
                self.focus = None;
                self.hover = None;
                return Effect::Redraw;
            }
            Open(page) => {
                self.open(page);
                return Effect::Redraw;
            }
            Close => {
                self.open(Page::Studio);
                return Effect::Redraw;
            }
            Apply => {
                if draft {
                    return Effect::ApplySettings;
                }
                if self.page == Page::EditTransform {
                    return self.apply_transform(input);
                }
                if self.page == Page::Browser {
                    if self.finding_sources {
                        return Effect::None;
                    }
                    if let Err(message) = self.browser.validate(input) {
                        self.notice(message, true);
                        return Effect::Redraw;
                    }
                    self.finding_sources = true;
                    return Effect::OpenBrowser;
                }
                let name = input.trim();
                if name.is_empty() {
                    self.notice("Enter a name or some text.", true);
                    return Effect::Redraw;
                }
                match self.page {
                    Page::AddScene | Page::Rename => {
                        if doc.scenes.iter().enumerate().any(|(i, s)| {
                            s.name.eq_ignore_ascii_case(name)
                                && (self.page == Page::AddScene || i != doc.active)
                        }) {
                            self.notice("That scene name is taken.", true);
                            return Effect::Redraw;
                        }
                        if self.page == Page::Rename {
                            doc.scene_mut().name = name.into();
                        } else if doc.scenes.len() < MAX_SCENES {
                            doc.scenes.push(Scene::new(name.into()));
                            let i = doc.scenes.len() - 1;
                            self.select_scene(i);
                        }
                    }
                    Page::AddText => {
                        if !doc.scene().overlay_room() {
                            return Effect::None;
                        }
                        doc.insert_layer(Source::Text(name.to_string()), Scope::only(self.side));
                        self.select_source(SourceId::Layer(0));
                        self.source_offset = 0;
                    }
                    Page::EditText(i) => {
                        let Some(layer) = doc.scene_mut().layers.get_mut(i).filter(|l| {
                            l.on(self.side)
                                && !l.row(self.side).locked
                                && matches!(l.source, Source::Text(_))
                        }) else {
                            return Effect::None;
                        };
                        layer.source = Source::Text(name.to_owned());
                    }
                    _ => return Effect::None,
                }
                self.open(Page::Studio);
                return Effect::Persist;
            }
            SetTransition(mode) => doc.transition = mode,
            Divider(_) | PanelCommand(panels::Command::Drag(_)) => return Effect::None,
            PanelCommand(command) => {
                if draft || !matches!(self.page, Page::Studio | Page::Menu(panels::WINDOWS_MENU)) {
                    return Effect::None;
                }
                doc.panels.apply(command);
                self.open(Page::Studio);
                self.hits.clear();
                for hits in &mut self.panel_hits {
                    hits.clear();
                }
                return Effect::Persist;
            }
            SelectScene(i) => {
                self.select_scene(i);
                return Effect::Persist;
            }
            Select(id) => {
                self.select_source(id);
                return Effect::Redraw;
            }
            ResetCapture => {
                let Some(SourceId::Video(i)) = self.selected else {
                    return Effect::None;
                };
                let Some(layer) =
                    doc.scene_mut().layers.get_mut(i).filter(|l| {
                        l.on(self.side) && !l.row(self.side).locked && l.video().is_some()
                    })
                else {
                    return Effect::None;
                };
                layer.positions[self.side] = Placement::FIT;
            }
            RetryPreview => {
                if matches!(self.page, Page::LayerOptions(_)) {
                    self.open(Page::Studio);
                } else {
                    self.preview = Preview::Paused;
                }
                return Effect::Redraw;
            }
            HideOnPrimary => doc.hide_on_primary = !doc.hide_on_primary,
            ToggleCursor => doc.cursor = !doc.cursor,
            TogglePreview => {
                if draft || self.page != Page::Studio {
                    return Effect::None;
                }
                self.simulation = None;
                self.preview = Preview::Paused;
                doc.preview = !doc.preview;
                self.hits.clear();
                self.hover = None;
                self.focus = None;
                return Effect::Persist;
            }
            Layout(vertical) => {
                if !vertical {
                    doc.outputs.wide_only();
                    self.stream_vertical = false;
                    if self.side != 0 {
                        self.side = 0;
                        self.selected = None;
                        self.others = 0;
                        self.source_offset = 0;
                    }
                }
                doc.vertical = vertical;
            }
            StreamCanvas(vertical) if self.page == Page::Output && draft => {
                self.stream_vertical = vertical;
                self.removing_output = None;
                return Effect::Redraw;
            }
            AddOutput if self.page == Page::Output && draft => {
                let Some(i) = doc.outputs.free_slot() else {
                    return Effect::None;
                };
                let d = &mut doc.outputs.streams[i];
                *d = Default::default();
                d.profile.vertical = self.stream_vertical;
                self.open(Page::Profile(i));
                return Effect::Redraw;
            }
            ToggleOutput(i) if self.page == Page::Output && draft => {
                let Some(d) = doc.outputs.streams.get_mut(i).filter(|d| d.site != 0) else {
                    return Effect::None;
                };
                d.paused = !d.paused;
            }
            ConfirmRemoval(i) if self.page == Page::Output && draft => {
                self.removing_output = i;
                return Effect::Redraw;
            }
            RemoveOutput(i)
                if self.page == Page::Output && draft && self.removing_output == Some(i) =>
            {
                let Some(d) = doc.outputs.streams.get_mut(i).filter(|d| d.site != 0) else {
                    return Effect::None;
                };
                *d = Default::default();
                self.removing_output = None;
            }
            StreamCanvas(_) | AddOutput | ToggleOutput(_) | ConfirmRemoval(_) | RemoveOutput(_) => {
                return Effect::None
            }
            OpenTikTokLiveCenter | TikTokHelp => {
                if !draft
                    || self.live.is_some()
                    || !matches!(self.page, Page::Profile(i @ 0..=2) if doc.outputs.streams[i].site == TIKTOK)
                {
                    return Effect::None;
                }
                if action == OpenTikTokLiveCenter {
                    return Effect::OpenTikTokLiveCenter;
                }
                self.tiktok_help = !self.tiktok_help;
                return Effect::Redraw;
            }
            Site(i) => {
                if let Page::Profile(slot @ 0..=2) = self.page {
                    let d = &mut doc.outputs.streams[slot];
                    if i != d.site && i < SITES.len() {
                        let Ok(id) = getrandom::u64() else {
                            self.notice("Could not create an output. Try again.", true);
                            return Effect::Redraw;
                        };
                        d.key_id = Some(id);
                        // Keep the lightweight video profile when following
                        // the relay setup instructions into Custom RTMP.
                        if self.tiktok_help && i == 3 {
                            d.profile.automatic = false;
                        }
                        self.tiktok_help = false;
                        d.server.clear();
                        d.site = i;
                    }
                }
            }
            Codec(codec)
                if draft
                    && self.page == Page::Profile(crate::outputs::RECORDING)
                    && doc.outputs.followed().is_none() =>
            {
                // Choosing a local codec before adding any destinations is
                // also a custom profile, even with no other changes.
                doc.outputs.follow = None;
                doc.outputs.record_codec = codec;
            }
            Codec(codec) => {
                let Page::Profile(slot) = self.page else {
                    return Effect::None;
                };
                let Some(output) = doc
                    .outputs
                    .streams
                    .get_mut(slot)
                    .filter(|d| draft && d.site == 2)
                else {
                    return Effect::None;
                };
                output.codec = codec;
            }
            StreamDelay(seconds) => {
                let Page::Profile(i @ 0..=2) = self.page else {
                    return Effect::None;
                };
                if !draft
                    || doc.outputs.streams[i].site == 0
                    || seconds > crate::outputs::MAX_DELAY_SECONDS
                {
                    return Effect::None;
                }
                doc.outputs.streams[i].delay_seconds = seconds;
            }
            TwitchMotion | TwitchDetail => {
                let Page::Profile(i @ 0..=2) = self.page else {
                    return Effect::None;
                };
                let d = &mut doc.outputs.streams[i];
                if !draft || d.site != 1 {
                    return Effect::None;
                }
                let preset = if action == TwitchMotion {
                    crate::outputs::Profile::twitch_motion
                } else {
                    crate::outputs::Profile::twitch_detail
                };
                d.profile = preset(doc.tier, d.profile.vertical);
            }
            Orientation(_) | Resolution(_) | Fps(_) | Bitrate(_) | SuggestedBitrate | Automatic => {
                if let Page::Profile(i) = self.page {
                    let (site, codec) = doc
                        .outputs
                        .streams
                        .get(i)
                        .map_or((0, doc.outputs.local_codec()), |d| {
                            (d.site, d.video_codec())
                        });
                    if action == SuggestedBitrate && site != 2 && i != crate::outputs::RECORDING {
                        return Effect::None;
                    }
                    let p = doc.outputs.edit(i);
                    // A resolution change may outgrow a 720p or 1080p preset.
                    // Keep custom budgets unless the user asks for the new rate.
                    let suggest =
                        action == SuggestedBitrate || (action == Resolution(1440) && p.automatic);
                    if !matches!(action, Orientation(_)) {
                        p.automatic = action == Automatic;
                    }
                    match action {
                        Orientation(v) => p.vertical = v,
                        Resolution(lines) => p.lines = lines,
                        Fps(fps) => p.fps = fps,
                        Bitrate(delta) => p.kbps = p.kbps.saturating_add_signed(delta),
                        _ => {}
                    }
                    if suggest {
                        if site == 2 {
                            p.kbps = p.youtube_kbps(codec);
                        } else if site == 0 && p.lines == 1440 {
                            p.kbps = crate::outputs::recommended_1440_kbps(site, codec);
                        }
                    }
                }
            }
            Follow(i) => doc.outputs.follow = i,
            RecordingSet(files) => doc.outputs.files = files,
            Example if draft && doc.outputs.streams.iter().all(|d| d.site == 0) => {
                // A sample must never inherit an old broadcast's saved keys.
                let Ok(id) = getrandom::u64() else {
                    self.notice("Could not create the example. Try again.", true);
                    return Effect::Redraw;
                };
                doc.outputs.example();
                for d in &mut doc.outputs.streams {
                    d.key_id = Some(id);
                }
            }
            Example => return Effect::None,
            MatchQuality if draft => doc.match_output_quality(),
            MatchQuality => return Effect::None,
            Listen(i) => {
                self.listening = if self.listening == Some(i) {
                    None
                } else {
                    Some(i)
                };
                return Effect::Redraw;
            }
            Clear(i) => {
                let _ = doc.bind(i, None);
                self.listening = None;
            }
            EnableKeys => {
                doc.shortcuts.enabled = !doc.shortcuts.enabled;
                self.listening = None;
            }
            SceneIcon(icon) => {
                if let Page::SceneKeys(i) = self.page {
                    doc.scenes[i].icon = icon;
                }
            }
            CheckPc => {
                if !self.checking {
                    self.report = None;
                    self.checking = true;
                    return Effect::CheckPc;
                }
                return Effect::Redraw;
            }
            Recommend => {
                if let Some(plan) = self.report.as_ref().and_then(|r| r.suggestion.as_ref()) {
                    doc.tier = plan.tier;
                    // Retain servers edited since this check. No credential touches the worker.
                    for (dst, src) in doc.outputs.streams.iter_mut().zip(&plan.outputs.streams) {
                        dst.profile = src.profile;
                        dst.codec = src.codec;
                    }
                    doc.outputs.follow = plan.outputs.follow;
                    doc.outputs.record = plan.outputs.record;
                    doc.outputs.record_codec = plan.outputs.record_codec;
                    doc.normalise();
                    self.report = None;
                    self.notice("Suggestions applied to draft. Save to keep them.", false);
                    return Effect::Redraw;
                }
            }
            Tier(i) => {
                if doc.tier != i {
                    doc.tier = i;
                    doc.clean = i != 0;
                }
            }
            Replay(i) => doc.replay = i,
            Toggle(t) => {
                use crate::editor::Toggle::*;
                let flag = match t {
                    Device => &mut doc.device,
                    Mic => &mut doc.mic,
                    Game => &mut doc.game,
                    Strong => &mut doc.strong,
                    Clean => &mut doc.clean,
                };
                *flag = !*flag;
            }
            Duplicate => {
                if doc.scenes.len() >= MAX_SCENES {
                    return Effect::None;
                }
                let mut copy = doc.scene().clone();
                copy.name = Self::next_name(doc);
                copy.shortcut = None;
                doc.scenes.push(copy);
                let i = doc.scenes.len() - 1;
                self.select_scene(i);
                self.open(Page::Studio);
                return Effect::Persist;
            }
            Delete => {
                match self.page {
                    Page::RemoveScene if doc.scenes.len() > 1 => {
                        self.history.remove_scene(doc.active);
                        doc.scenes.remove(doc.active);
                        let i = doc.active.min(doc.scenes.len() - 1);
                        self.select_scene(i);
                    }
                    Page::RemoveLayer(i) => {
                        let Some(layer) = doc
                            .scene_mut()
                            .layers
                            .get_mut(i)
                            .filter(|l| l.on(self.side) && !l.row(self.side).locked)
                        else {
                            return Effect::None;
                        };
                        if layer.linked() {
                            layer.keep_side(1 - self.side);
                        } else {
                            doc.scene_mut().layers.remove(i);
                            self.video_status[i..].rotate_left(1);
                        }
                        doc.scene_mut().prune_groups();
                        self.clear_selection();
                        self.load_images();
                    }
                    _ => return Effect::None,
                }
                self.open(Page::Studio);
                return Effect::Persist;
            }
            Visible(i) | Lock(i) => {
                let Some(item) = doc
                    .scene_mut()
                    .layers
                    .get_mut(i)
                    .filter(|l| l.on(self.side))
                else {
                    return Effect::None;
                };
                let mut row = item.row(self.side);
                if matches!(action, Visible(_)) {
                    if matches!(item.source, Source::Audience(_)) {
                        self.simulation = None;
                    }
                    row.visible = !row.visible;
                } else {
                    row.locked = !row.locked;
                }
                item.set_row(self.side, row);
            }
            Move(i, up) => {
                let Some(to) = doc.scene().neighbour(i, up, self.side) else {
                    return Effect::None;
                };
                return self.move_source(i, to);
            }
            Reorder(from, to) => return self.move_source(from, to),
            AddFeed(feed) => {
                let anchor = if feed == Feed::Chat { 6 } else { 1 };
                if self.page != Page::AddSource
                    || !doc.scene().overlay_room()
                    || doc.scene().has_feed_on(feed, self.side)
                {
                    return Effect::None;
                }
                let mut layer = feed.layer(anchor);
                layer.keep_side(self.side);
                doc.scene_mut().layers.insert(0, layer);
                self.source_offset = 0;
                self.select_source(SourceId::Layer(0));
                self.open(Page::Studio);
                if !self.doc.audience.configured() {
                    self.notice("Open Chat → Accounts to connect your channels.", false);
                }
                return Effect::Persist;
            }
            Picture => return Effect::ChoosePicture,
            Scroll(scenes, delta) => {
                let rows = if scenes { scene_rows } else { self.rows };
                let offset = if scenes {
                    &mut self.scene_offset
                } else {
                    &mut self.source_offset
                };
                let n = if scenes {
                    doc.scenes.len()
                } else {
                    doc.scene().order(self.side).len()
                };
                *offset = offset
                    .saturating_add_signed(delta as isize)
                    .min(n.saturating_sub(rows));
                return Effect::Redraw;
            }
            Recordings => return Effect::Recordings,
            Repair => return Effect::Repair,
            Gain(_) | AppGain(_) | Blur(_) | Resize(_) | Field(_) => return Effect::None,
        }
        doc.normalise();
        if draft {
            Effect::Redraw
        } else {
            Effect::Persist
        }
    }
    fn move_source(&mut self, from: usize, to: usize) -> Effect {
        let scene = self.doc.scene_mut();
        if self.draft.is_some()
            || from == to
            || scene.layers.get(to).is_none_or(|l| !l.on(self.side))
            || scene
                .layers
                .get(from)
                .is_none_or(|l| !l.on(self.side) || l.row(self.side).locked)
        {
            return Effect::None;
        }
        // Freeze the other stack before changing the underlying storage order.
        fn move_item<T>(items: &mut [T], from: usize, to: usize) {
            if from < to {
                items[from..=to].rotate_left(1);
            } else {
                items[to..=from].rotate_right(1);
            }
        }
        let order = scene.order(1);
        if self.side == 1 {
            let mut rows: Vec<_> = order.collect();
            let a = rows.iter().position(|&i| i == from).unwrap();
            let b = rows.iter().position(|&i| i == to).unwrap();
            move_item(&mut rows, a, b);
            scene.set_vertical_order(rows.into_iter());
            let id = scene.layers[from].id(from);
            self.select_source(id);
            self.open(Page::Studio);
            return Effect::Persist;
        }
        if scene.layers[from].linked() {
            scene.set_vertical_order(order);
        }
        let layers = &mut scene.layers;
        move_item(layers, from, to);
        move_item(&mut self.video_status, from, to);
        for frames in &mut self.layer_frames {
            if frames.len() == layers.len() {
                move_item(frames, from, to);
            }
        }
        let id = layers[to].id(to);
        self.select_source(id);
        self.open(Page::Studio);
        Effect::Persist
    }

    pub fn editable(&self, id: SourceId, side: usize) -> Option<(Frame, Option<Placement>)> {
        let scene = self.doc.scene();
        match id {
            SourceId::Video(i) | SourceId::Layer(i) => {
                let layer = scene.layers.get(i)?;
                if !layer.shown(side) || layer.row(side).locked {
                    return None;
                }
                Some((
                    *self.layer_frames[side].get(i)?,
                    Some(layer.positions[side]),
                ))
            }
        }
    }

    pub fn press(&mut self, a: Action, x: f32, y: f32) -> bool {
        self.press_in(None, a, x, y)
    }
    pub fn press_in(&mut self, panel: Option<Panel>, a: Action, x: f32, y: f32) -> bool {
        if let Action::Divider(divider) = a {
            if panel.is_some() || self.page != Page::Studio {
                return false;
            }
            let Some(resize) =
                panels::Resize::begin(&self.doc.panels, self.panel_row, divider, x, y)
            else {
                return false;
            };
            self.drag = Some(Drag::Panels(Box::new(resize)));
            return true;
        }
        if let Action::Blur(index) = a {
            let (Some(track), Some(initial)) = (self.area_in(panel, a), self.editable_blur(index))
            else {
                return false;
            };
            self.focus = Some(a);
            self.drag = Some(Drag::Blur {
                index,
                initial,
                track,
            });
            self.motion(x, y);
            return true;
        }
        if matches!(
            a,
            Action::Gain(_)
                | Action::AppGain(_)
                | Action::Style(_)
                | Action::ChoiceScrollbar
                | Action::SourceScrollbar
        ) {
            let Some(mut from) = self.area_in(panel, a) else {
                return false;
            };
            // Preserve the grab point on a thumb. Track clicks centre it on the pointer.
            let grab = |top: f32, height: f32| {
                if (0. ..=height).contains(&(y - top)) {
                    y - top
                } else {
                    height / 2.
                }
            };
            if a == Action::SourceScrollbar {
                if self.page != Page::Studio || self.drag.is_some() || !from.contains(x, y) {
                    return false;
                }
                let Some(thumb) = self.source_thumb(from, self.doc.scene().order(self.side).len())
                else {
                    return false;
                };
                from.y += grab(thumb.y, thumb.h);
                from.h -= thumb.h;
                self.source_wheel_delta = 0;
            } else if a == Action::ChoiceScrollbar {
                let Some(menu) = &self.dropdown else {
                    return false;
                };
                let unit = from.h / menu.values.len() as f32;
                from.y += grab(
                    from.y + unit * menu.first as f32,
                    unit * menu.visible() as f32,
                );
            }
            self.drag = Some(Drag::Control { action: a, from });
            self.motion(x, y);
            return true;
        }
        if self.page != Page::Studio || !self.can_edit_sources() {
            return false;
        }
        if let Action::Select(id) = a {
            if self.in_source_list(panel, x, y) && self.hit_in(panel, x, y) == Some(a) {
                let from = id.index();
                let layers = &self.doc.scene().layers;
                if self.doc.scene().order(self.side).len() < 2
                    || layers
                        .get(from)
                        .is_none_or(|l| !l.on(self.side) || l.row(self.side).locked)
                {
                    return false;
                }
                self.notice("", false);
                self.select_source(id);
                self.drag = Some(Drag::SourceRow {
                    from,
                    start_y: y,
                    pointer: None,
                });
                return true;
            }
        }
        if panel.is_some() || !self.doc.preview {
            return false;
        }
        let handle = match a {
            Action::Select(id) => {
                // Choose the canvas before reading its source bounds.
                let Some(side) = self.stages.iter().position(|r| r.contains(x, y)) else {
                    return false; // A Sources row selects without dragging.
                };
                self.choose_canvas(side);
                if !self.is_selected(id.index()) {
                    self.select_source(id);
                }
                let Some((frame, _)) = self.editable(id, side) else {
                    return false;
                };
                if !frame.visible.inset(-9.).contains(x, y) {
                    return false;
                }
                None
            }
            Action::Resize(h) => Some(h),
            _ => return false,
        };
        let side = self.side;
        let stage = self.stages[side];
        let Some(bounds) = self.selection_bounds(side) else {
            return false;
        };
        if stage.w <= 0. || stage.h <= 0. || !bounds.inset(-9.).contains(x, y) {
            return false;
        }
        let items = self
            .doc
            .scene()
            .layers
            .iter()
            .enumerate()
            .filter(|(i, _)| self.is_selected(*i))
            .filter_map(|(i, layer)| {
                let id = layer.id(i);
                let (frame, _) = self.editable(id, side)?;
                let original = layer.positions[side];
                Some((
                    SourceDrag {
                        id,
                        side,
                        stage,
                        frame,
                        crop: original.crop,
                        handle,
                    },
                    original,
                ))
            })
            .collect();
        self.drag = Some(Drag::Source {
            items,
            clicked: if let Action::Select(id) = a {
                Some(id)
            } else {
                None
            },
            bounds,
            x,
            y,
            alt: false,
        });
        true
    }

    pub fn set_alt(&mut self, down: bool) {
        if let Some(Drag::Source { alt, .. }) = &mut self.drag {
            *alt = down;
        }
    }

    pub fn motion(&mut self, x: f32, y: f32) {
        match &mut self.drag {
            Some(Drag::Blur { index, track, .. }) => {
                let fraction = ((x - track.x) / track.w).clamp(0., 1.);
                self.doc.scene_mut().layers[*index].effects.blur = (fraction * 100.).round() as u8;
            }
            Some(Drag::Panels(resize)) => resize.update(&mut self.doc.panels, x, y),
            Some(Drag::SourceRow {
                start_y, pointer, ..
            }) => {
                if pointer.is_some() || (y - *start_y).abs() >= 4. {
                    *pointer = Some((x, y));
                }
            }
            Some(Drag::Control {
                action: Action::SourceScrollbar,
                from,
            }) => {
                let max = self
                    .doc
                    .scene()
                    .order(self.side)
                    .len()
                    .saturating_sub(self.rows);
                let fraction = ((y - from.y) / from.h).clamp(0., 1.);
                self.source_offset = (fraction * max as f32).round() as usize;
            }
            Some(Drag::Control {
                action: Action::ChoiceScrollbar,
                from,
            }) => {
                if let Some(menu) = &self.dropdown {
                    let first = ((y - from.y) / from.h * menu.values.len() as f32).round() as i32;
                    self.scroll_dropdown(first - menu.first as i32);
                }
            }
            Some(Drag::Control {
                action: Action::Style(slider),
                from,
            }) => {
                let Some(doc) = self.draft.as_mut() else {
                    return;
                };
                let ratio = ((x - from.x) / from.w).clamp(0., 1.);
                let value = (ratio * 100.).round() as u8;
                match slider {
                    StyleSlider::Text => doc.appearance.scale = 80 + (ratio * 60.).round() as u8,
                    StyleSlider::Darkness => doc.appearance.darkness = value,
                    StyleSlider::Transparency => doc.appearance.transparency = value,
                }
            }
            Some(Drag::Control {
                action: Action::AppGain(i),
                from,
            }) => {
                let doc = self.draft.as_mut().unwrap_or(&mut self.doc);
                if let Some(app) = doc.routing.apps.get_mut(*i) {
                    app.gain = (((x - from.x) / from.w).clamp(0., 1.) * 100.).round() as u8;
                }
            }
            Some(Drag::Control {
                action: Action::Gain(i),
                from,
            }) => {
                self.draft.as_mut().unwrap_or(&mut self.doc).gains[*i] =
                    (((x - from.x) / from.w).clamp(0., 1.) * 100.).round() as u8;
            }
            Some(Drag::Source {
                items,
                bounds,
                x: start_x,
                y: start_y,
                alt,
                ..
            }) => {
                crate::transform::transform_selection(
                    items,
                    *bounds,
                    &mut self.doc.scene_mut().layers,
                    x - *start_x,
                    y - *start_y,
                    *alt,
                );
            }
            _ => {}
        }
    }
    fn row_drag(&self) -> Option<(usize, f32)> {
        let Drag::SourceRow {
            from,
            pointer: Some((x, y)),
            ..
        } = self.drag.as_ref()?
        else {
            return None;
        };
        self.source_rows.contains(*x, *y).then_some((*from, *y))
    }

    /// The line and the committed move use the same gap between rows.
    pub(crate) fn source_drop(&self) -> Option<(Action, f32)> {
        let (from, y) = self.row_drag()?;
        let mut indices = self.doc.scene().order(self.side);
        let from_row = indices.clone().position(|i| i == from)?;
        let top = self.source_rows.y;
        let row = ((y - top) / LIST_ROW).floor() as usize;
        let index = self.source_offset + row;
        let centre = top + (row as f32 + 0.5) * LIST_ROW;
        let below = y > centre || (y == centre && index > from_row);
        // The small space below the last complete row is part of its drop zone.
        let end = (self.source_offset + self.rows).min(indices.len());
        let gap = (index + usize::from(below)).min(end);
        // Taking the dragged row out shifts every gap below it up by one.
        let to = indices.nth(gap - usize::from(gap > from_row))?;
        let line = top + gap.checked_sub(self.source_offset)? as f32 * LIST_ROW;
        (to != from).then_some((Action::Reorder(from, to), line))
    }

    pub fn finish_source_drag(&mut self, x: f32, y: f32) -> Option<Action> {
        if !matches!(self.drag, Some(Drag::SourceRow { .. })) {
            return None;
        }
        self.motion(x, y);
        let target = self.source_drop();
        self.drag = None;
        target.map(|(action, _)| action)
    }

    /// Accumulate high-resolution wheel input until it adds up to a row.
    pub fn scroll_sources(&mut self, panel: Option<Panel>, x: f32, y: f32, delta: i16) -> bool {
        const UNITS_PER_NOTCH: i32 = 120;
        if self.page != Page::Studio
            || self.drag.is_some()
            || self.dropdown.is_some()
            || !(self.in_source_list(panel, x, y)
                || self
                    .area_in(panel, Action::SourceScrollbar)
                    .is_some_and(|r| r.contains(x, y)))
        {
            self.source_wheel_delta = 0;
            return false;
        }
        self.source_wheel_delta += i32::from(delta);
        let rows = -self.source_wheel_delta / UNITS_PER_NOTCH;
        self.source_wheel_delta %= UNITS_PER_NOTCH;
        if rows == 0 {
            return false;
        }
        let before = self.source_offset;
        self.action(Action::Scroll(false, rows), "");
        if self.source_offset == before {
            return false;
        }
        self.hover = None;
        true
    }

    pub fn scroll_source_drag(&mut self) -> bool {
        let Some((_, y)) = self.row_drag() else {
            return false;
        };
        let max = self
            .doc
            .scene()
            .order(self.side)
            .len()
            .saturating_sub(self.rows);
        let bottom = self.source_rows.y + self.rows as f32 * LIST_ROW;
        if y < self.source_rows.y + 10. && self.source_offset > 0 {
            self.source_offset -= 1;
        } else if y > bottom - 10. && self.source_offset < max {
            self.source_offset += 1;
        } else {
            return false;
        }
        true
    }

    fn layer_aspect(&self, i: usize, c: &Canvas) -> f32 {
        match &self.doc.scene().layers[i].source {
            Source::Video(_) => match self.video_status[i] {
                VideoStatus::Ready(aspect) => aspect,
                _ => 16. / 9.,
            },
            Source::Audience(feed) => feed.aspect(),
            source => self.art_metrics(c, source).2,
        }
    }

    /// Uses the same fit and draw path for the editor and the alpha texture uploaded once to the GPU.
    pub fn draw_layer(&self, c: &mut Canvas, stage: Rect, i: usize, side: usize) -> Frame {
        let layer = &self.doc.scene().layers[i];
        let pos = layer.positions[side];
        if !layer.shown(side) {
            return Frame::default();
        }
        if layer.effects.opacity == 0 {
            let aspect = self.layer_aspect(i, c);
            return if layer.video().is_some() {
                pos.video_frame(stage, aspect)
            } else {
                pos.frame(stage, aspect, false)
            };
        }
        if layer.video().is_some() || layer.effects == Effects::default() {
            return self.draw_at(c, stage, i, pos);
        }
        let frame = self.art_frame(c, stage, i, side);
        if let Some((x, y, tile)) = self.art_tile(c, stage, i, side, frame) {
            let dest = rect(
                x as f32 / c.scale,
                y as f32 / c.scale,
                tile.width() as f32 / c.scale,
                tile.height() as f32 / c.scale,
            );
            c.image(&tile, dest);
        }
        frame
    }

    /// Keep moving feeds in their own composition surfaces. Everything
    /// underneath them or a translucent camera must retain its stack order.
    pub fn preview_underlays(&self, side: usize) -> u16 {
        if self.preview != Preview::Visible {
            return 0;
        }
        let scene = self.doc.scene();
        let mut behind = false;
        let chat = self.audience.chat_frame().is_some();
        let mut separate = 0;
        for i in scene.order(side) {
            let layer = &scene.layers[i];
            if !layer.shown(side) || layer.effects.opacity == 0 {
                continue;
            }
            if layer.video().is_some() {
                behind |= layer.effects.opacity < 100;
            } else {
                if let Source::Audience(feed) = layer.source {
                    behind |= self.live.is_some() || (chat && feed == Feed::Chat);
                }
                if behind {
                    separate |= 1 << i;
                }
            }
        }
        separate
    }

    pub(crate) fn art_frame(&self, c: &Canvas, stage: Rect, i: usize, side: usize) -> Frame {
        self.doc.scene().layers[i].positions[side].frame(stage, self.layer_aspect(i, c), false)
    }

    /// Filter just this artwork's visible pixels before compositing. No video
    /// frames or pixels belonging to another layer enter this path.
    pub fn art_tile(
        &self,
        c: &Canvas,
        stage: Rect,
        i: usize,
        side: usize,
        frame: Frame,
    ) -> Option<(u32, u32, Pixmap)> {
        let layer = &self.doc.scene().layers[i];
        let [x, y, r, b] = c.bounds_px(frame.clip(stage));
        if x >= r || y >= b || layer.video().is_some() {
            return None;
        }
        let mut tile = Canvas::new(r - x, b - y, c.scale);
        self.paint_art_tile(&mut tile, stage, i, side, [x, y]);
        Some((x, y, tile.pixels))
    }

    /// Repaint a retained preview surface in place, including the transparent
    /// pixels left behind when a message or alert disappears.
    pub fn paint_art_tile(
        &self,
        tile: &mut Canvas,
        stage: Rect,
        i: usize,
        side: usize,
        [x, y]: [u32; 2],
    ) {
        let layer = &self.doc.scene().layers[i];
        let dx = x as f32 / tile.scale;
        let dy = y as f32 / tile.scale;
        tile.pixels.data_mut().fill(0);
        self.draw_at(
            tile,
            rect(stage.x - dx, stage.y - dy, stage.w, stage.h),
            i,
            layer.positions[side],
        );
        if layer.effects != Effects::default() {
            layer.effects.apply(&mut tile.pixels);
        }
    }

    fn art_metrics<'a>(
        &'a self,
        c: &Canvas,
        source: &'a Source,
    ) -> (Option<&'a Pixmap>, &'a str, f32) {
        let image = match source {
            Source::Picture(path) => self.image(path),
            _ => None,
        };
        let text = match source {
            Source::Text(t) => t.as_str(),
            _ => "Missing picture",
        };
        let aspect = image.map_or_else(
            || c.measure(text, 36., true) / 48. + 0.5,
            |p| p.width() as f32 / p.height() as f32,
        );
        (image, text, aspect)
    }

    /// Rasterise a source once per scene change, sharing it between output sizes.
    pub(crate) fn transition_art(&self, i: usize) -> (Pixmap, f32) {
        let placement = Placement {
            width: 1.,
            ..Placement::FIT
        };
        let layer = &self.doc.scene().layers[i];
        let aspect = self.layer_aspect(i, &Canvas::new(1, 1, 1.));
        let width = layer.positions.iter().map(|p| p.width).fold(0.0, f32::max);
        // Divide a four-megapixel budget among visible overlays. The regular
        // flattened scene takes over again at the end of the animation.
        let count = self
            .doc
            .scene()
            .layers
            .iter()
            .filter(|l| (l.shown(0) || l.shown(1)) && l.video().is_none())
            .count()
            .max(1);
        let max_width = (4_000_000. * aspect / count as f32).sqrt();
        let w = (1920. * width).min(1080. * aspect).min(max_width).max(2.);
        let h = (w / aspect).clamp(2., 1080.);
        let mut canvas = Canvas::new(w.ceil() as u32, h.ceil() as u32, 1.);
        self.draw_at(&mut canvas, rect(0., 0., w, h), i, placement);
        if layer.effects != Effects::default() {
            layer.effects.apply(&mut canvas.pixels);
        }
        (canvas.pixels, aspect)
    }

    fn draw_at(&self, c: &mut Canvas, stage: Rect, i: usize, pos: Placement) -> Frame {
        // Studio typography and accent preferences must not alter a scene.
        let style = std::mem::take(&mut c.style);
        let layer = &self.doc.scene().layers[i];
        if let Source::Video(input) = &layer.source {
            let status = self.video_status[i];
            let frame = pos.video_frame(stage, self.layer_aspect(i, c));
            let area = frame.clip(stage);
            if self.preview == Preview::Visible {
                match status {
                    // Opaque video covers any artwork below it. The live
                    // surface itself is supplied by DirectComposition.
                    VideoStatus::Ready(_) => c.erase(area),
                    other => {
                        // Keep other inputs visible while this one starts or retries.
                        let h = area.h.min(32.);
                        let label = rect(area.x, area.cy() - h / 2., area.w, h);
                        c.tint(label, 0x101212, 218);
                        let message = match other {
                            VideoStatus::Failed(_) if self.live.is_some() => "Source unavailable",
                            VideoStatus::Failed(code)
                                if input.kind.video_device() && code == 0x80070005u32 as i32 =>
                            {
                                "Camera access denied"
                            }
                            VideoStatus::Failed(_) if input.kind.video_device() => {
                                "Camera unavailable · See ⋯"
                            }
                            VideoStatus::Failed(_) => "Choose source again",
                            _ => "Opening…",
                        };
                        c.centre(label, message, 13., true, MUTED);
                    }
                }
            }
            c.style = style;
            return frame;
        }
        if let Source::Audience(feed) = layer.source {
            let frame = pos.frame(stage, feed.aspect(), false);
            let area = frame.visible;
            let tiles = if let Some(sim) = &self.simulation {
                Some(&sim.tiles)
            } else if feed == Feed::Chat {
                self.audience.chat_tiles().or(self.live_tiles.as_deref())
            } else {
                self.live_tiles.as_deref()
            };
            if self.live.is_some() || tiles.is_some() {
                if let Some(tile) = tiles.and_then(|t| t.get(feed)) {
                    let content = tile.content_frame(frame, feed, pos.orientation);
                    c.oriented_image(&tile.bitmap, content.full, content.visible, pos.orientation);
                }
                c.style = style;
                return frame;
            }
            if feed == Feed::Alerts {
                c.oriented_image(
                    crate::audience::glass::placeholder(),
                    frame.full,
                    area,
                    pos.orientation,
                );
                c.style = style;
                return frame;
            }
            let size = (area.h * 0.52).min(18.).min(area.w / 4.);
            c.icon(Icon::Chat, area.x + size, area.cy(), size, ACCENT);
            c.fit_text(
                rect(area.x + 2. * size, area.y, area.w - 2. * size, area.h),
                feed.label(),
                size.min(15.),
                true,
                WHITE,
            );
            c.style = style;
            return frame;
        }
        let (image, text, aspect) = self.art_metrics(c, &layer.source);
        let Frame { full, visible } = pos.frame(stage, aspect, false);
        if let Some(image) = image {
            c.oriented_image(image, full, visible, pos.orientation);
        } else {
            let colour = if matches!(layer.source, Source::Text(_)) {
                WHITE
            } else {
                RED
            };
            if pos.height == 0.
                && pos.orientation == crate::transform::Orientation::IDENTITY
                && full.h <= stage.h
            {
                c.fill(visible, 0x101212);
                c.layer_text(full, visible, text, colour);
            } else {
                // Rasterise at the text's own aspect before rotating or stretching.
                // Bound allocation independently of the size of the cropped area.
                let h = (if pos.orientation.swaps_axes() {
                    full.w
                } else {
                    full.h
                } * c.scale)
                    .clamp(48., 1024.)
                    .min(4096. / aspect);
                let mut tile = Canvas::new((h * aspect).ceil() as u32, h.ceil() as u32, 1.);
                tile.clear(0x101212);
                tile.layer_text(tile.bounds(), tile.bounds(), text, colour);
                c.oriented_image(&tile.pixels, full, visible, pos.orientation);
            }
        }
        c.style = style;
        Frame { full, visible }
    }
    pub fn overlay(&self, vertical: bool) -> Result<Option<Pixmap>, &'static str> {
        let q = self.doc.quality();
        let (short, long) = (q.width.min(q.height), q.width.max(q.height));
        if vertical {
            self.overlay_at(short, long)
        } else {
            self.overlay_at(long, short)
        }
    }
    pub fn overlay_at(&self, width: u32, height: u32) -> Result<Option<Pixmap>, &'static str> {
        Ok(match self.artwork(width, height, false)?.pop() {
            Some(Artwork::Static(image)) => Some(image),
            _ => None,
        })
    }

    /// Back to front. Flatten adjacent static layers, leaving slots for the
    /// small live textures. Editor labels never enter recordings or streams.
    pub fn artwork(
        &self,
        width: u32,
        height: u32,
        streaming: bool,
    ) -> Result<Vec<Artwork>, &'static str> {
        let side = (width < height) as usize;
        let mut result = Vec::new();
        let mut canvas: Option<Canvas> = None;
        for i in self.doc.scene().order(side).rev() {
            let layer = &self.doc.scene().layers[i];
            if !layer.shown(side) || layer.effects.opacity == 0 {
                continue;
            }
            if matches!(&layer.source, Source::Picture(path) if self.image(path).is_none()) {
                return Err("A scene picture is missing. Remove it or restore the file.");
            }
            if layer.video().is_some() {
                if let Some(c) = canvas.take() {
                    result.push(Artwork::Static(c.pixels));
                }
                result.push(Artwork::Video(i, layer.positions[side], layer.effects));
            } else if let Source::Audience(feed) = layer.source {
                if streaming {
                    if let Some(c) = canvas.take() {
                        result.push(Artwork::Static(c.pixels));
                    }
                    result.push(Artwork::Live(feed, layer.positions[side], layer.effects));
                }
            } else {
                let c = canvas.get_or_insert_with(|| Canvas::new(width, height, 1.));
                self.draw_layer(c, c.bounds(), i, side);
            }
        }
        if let Some(c) = canvas {
            result.push(Artwork::Static(c.pixels));
        }
        Ok(result)
    }
}

pub enum Artwork {
    Video(usize, Placement, Effects),
    Static(Pixmap),
    Live(Feed, Placement, Effects),
}
