//! Widget tokens and local paths must never become saved layer names.
//! Only the desktop host can protect and restore remembered pages.
use super::Editor;
use percent_encoding::percent_decode_str;
use url::Url;

pub const URL_LIMIT: usize = 2048;
pub const CSS_LIMIT: usize = 8192;
pub const DEFAULT_CSS: &str =
    "body { background-color: transparent; margin: 0; overflow: hidden; }";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BrowserAction {
    Local,
    Browse,
    Mute,
    PauseHidden,
    RefreshVisible,
    Remember,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct BrowserDraft {
    pub local: bool,
    pub width: String,
    pub height: String,
    pub fps: String,
    pub css: String,
    pub mute: bool,
    pub pause_hidden: bool,
    pub refresh_visible: bool,
    pub remember: bool,
}

impl Default for BrowserDraft {
    fn default() -> Self {
        Self {
            local: false,
            width: "800".into(),
            height: "600".into(),
            fps: String::new(),
            css: DEFAULT_CSS.into(),
            mute: false,
            pause_hidden: false,
            refresh_visible: false,
            remember: false,
        }
    }
}

pub struct BrowserPage {
    pub url: Url,
    pub width: i32,
    pub height: i32,
    pub fps: Option<u32>,
}

impl Editor {
    pub fn edit_browser(&mut self, address: &str, options: BrowserDraft) {
        self.browser_file = browser_url(address).is_some_and(|url| url.scheme() == "file");
        self.browser = options;
    }

    pub fn browser_address_changed(&mut self, address: &str) {
        if let Some(url) = browser_url(address) {
            self.browser_kind_changed(&url);
        }
    }

    // Apply the default only when switching between local files and web pages.
    // Incomplete edits and Apply must not undo the user's choice.
    pub(super) fn browser_kind_changed(&mut self, url: &Url) {
        let file = url.scheme() == "file";
        if self.browser_file != file {
            self.browser_file = file;
            self.browser.remember = file;
        }
    }
}

impl BrowserDraft {
    pub fn validate(&self, address: &str) -> Result<BrowserPage, &'static str> {
        let url = browser_url(address)
            .filter(|url| !self.local || url.scheme() == "file")
            .ok_or(if self.local {
                "Choose a local .html or .htm file on this PC."
            } else {
                "Enter an HTTP(S) URL without credentials or a local HTML file."
            })?;
        let dimension = |s: &str| {
            s.trim()
                .parse::<i32>()
                .ok()
                .filter(|n| (1..=4096).contains(n))
                .ok_or("Width and height must each be 1–4096 pixels.")
        };
        let fps = match self.fps.trim() {
            "" => None,
            s => Some(
                s.parse::<u32>()
                    .ok()
                    .filter(|n| (1..=60).contains(n))
                    .ok_or("Enter 1–60 FPS or leave FPS blank for automatic.")?,
            ),
        };
        if self.css.encode_utf16().count() > CSS_LIMIT {
            return Err("Custom CSS is limited to 8192 characters.");
        }
        Ok(BrowserPage {
            url,
            width: dimension(&self.width)?,
            height: dimension(&self.height)?,
            fps,
        })
    }

    /// The CSS is data, never script or HTML. Apply it again on each new document.
    pub fn style_script(&self) -> String {
        let css = serde_json::to_string(&self.css).unwrap();
        format!("(() => {{const s = document.createElement('style'); s.textContent = {css}; document.head.appendChild(s);}})()")
    }
}

fn drive_path(s: &str) -> bool {
    matches!(s.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

// File URLs are restricted to drive-qualified HTML pages. In particular,
// never interpret a network share, device path or encoded separator as local.
fn local_html(url: &Url) -> Option<String> {
    if url.has_host() {
        return None;
    }
    let path = url.path().strip_prefix('/')?;
    if !drive_path(path) {
        return None;
    }
    let mut decoded = path[..3].to_owned();
    for (i, segment) in path[3..].split('/').enumerate() {
        let part = percent_decode_str(segment).decode_utf8().ok()?;
        if part.is_empty()
            || part.ends_with([' ', '.'])
            || part.contains(['/', '\\', ':', '?', '*', '"', '<', '>', '|'])
            || part.chars().any(char::is_control)
        {
            return None;
        }
        if i > 0 {
            decoded.push('/');
        }
        decoded.push_str(&part);
    }
    let (_, ext) = decoded.rsplit_once('.')?;
    (ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm")).then_some(decoded)
}

pub fn browser_url(input: &str) -> Option<Url> {
    let input = input.trim();
    if input.encode_utf16().count() > URL_LIMIT || input.chars().any(char::is_control) {
        return None;
    }
    let url = if drive_path(input) {
        // A path chosen by the Windows dialog is literal, including # and %.
        let mut url = Url::parse("file:///").ok()?;
        url.set_path(&input.replace('%', "%25"));
        url
    } else {
        Url::parse(input).ok()?
    };
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    match url.scheme() {
        "http" | "https" if url.has_host() => Some(url),
        "file" if local_html(&url).is_some() => Some(url),
        _ => None,
    }
}

impl BrowserPage {
    pub fn label(&self) -> String {
        self.url
            .host_str()
            .map(str::to_owned)
            .or_else(|| Some(local_html(&self.url)?.rsplit('/').next()?.to_owned()))
            .unwrap_or_else(|| "Local file".into())
    }

    /// The permission to open a file comes from the source dialog only.
    /// Keep a local overlay on that file, allowing query/fragment changes.
    pub fn allows_navigation(&self, uri: &str) -> bool {
        // Escaping spaces and Unicode in a pasted path can expand its length.
        let Ok(next) = Url::parse(uri) else {
            return false;
        };
        if self.url.scheme() == "file" {
            return next.scheme() == "file" && local_html(&next) == local_html(&self.url);
        }
        matches!(next.scheme(), "http" | "https") && browser_url(uri).is_some()
    }
}
