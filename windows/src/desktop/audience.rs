use super::*;
use crate::watch;
use capture_studio::audience::{
    network::{pair, Cancel, Pairing, StreamerBot},
    video_ids, Command,
};

#[derive(Default)]
pub(super) struct Guests {
    owner: Option<Link>,
    pairing: Option<(Cancel, std::sync::mpsc::Receiver<Pairing>)>,
}
use capture_studio::audience::network::subscribers::{link, Owner};
type Link = (
    Cancel,
    std::sync::mpsc::Receiver<std::result::Result<Owner, &'static str>>,
);
impl Drop for Guests {
    fn drop(&mut self) {
        if let Some((c, _)) = self.owner.take() {
            c.stop();
        }
        if let Some((cancel, _)) = self.pairing.take() {
            cancel.stop();
        }
    }
}

impl Window {
    pub(super) unsafe fn view_audience(&mut self) -> bool {
        self.ui
            .audience
            .view(self.ui.page == Page::Audience(Tab::Alerts))
    }
    pub(super) unsafe fn sync_audience(&mut self) {
        if self.ui.sync_chat_preview(watch::listen) {
            self.view_audience();
            self.timer(self.focused());
        }
        self.ui.sync_tiktok_chat();
    }
    unsafe fn set_test(&mut self, testing: bool) {
        self.ui.audience.testing = testing;
        self.sync_audience();
    }
    unsafe fn end_pair(&mut self) {
        if let Some((cancel, _)) = self.guests.pairing.take() {
            cancel.stop();
        }
        self.ui.audience.pairing = false;
        self.ui.audience.code.clear();
    }
    pub(super) unsafe fn audience_page(&mut self, old: Page) {
        self.ui.audience.permissions = false;
        if old == Page::Audience(Tab::Subscribers) {
            self.cancel_link();
        }
        if self.ui.page == Page::Audience(Tab::Subscribers) {
            self.set_test(false);
            self.ui.audience.owners =
                std::array::from_fn(|i| watch::owner(i).map_or_else(String::new, |o| o.name));
        }
        let accounts = |page| {
            matches!(
                page,
                Page::Audience(Tab::Accounts | Tab::Direct | Tab::TikTok)
            )
        };
        if matches!(old, Page::Audience(_)) && !matches!(self.ui.page, Page::Audience(_)) {
            self.set_test(false);
        }
        if accounts(old) || accounts(self.ui.page) {
            self.end_pair();
            self.set(Field::Key, "");
            self.set(Field::Server, &self.ui.edit_value(Field::Server));
            if accounts(self.ui.page) {
                self.set_test(false);
            }
            if self.ui.page == Page::Audience(Tab::Accounts) {
                self.ui.audience.bot_password = watch::bot_password().is_some();
            } else if self.ui.page == Page::Audience(Tab::Direct) {
                self.ui.audience.account = if self.ui.doc.audience.twitch {
                    watch::twitch().map_or_else(String::new, |v| v.name)
                } else {
                    String::new()
                };
                self.ui.audience.google = watch::google().is_some();
            }
        }
    }
    pub(super) unsafe fn audience_action(&mut self, cmd: Command) {
        use Command::*;
        if self.ui.page == Page::Audience(Tab::ChatDesign) {
            match cmd {
                ChatColour(i) if i < 5 => {
                    let _ = PostMessageW(self.h, CHAT_FILE, WPARAM(i), LPARAM(0));
                }
                ChatFont => {
                    let _ = PostMessageW(self.h, CHAT_FILE, WPARAM(5), LPARAM(0));
                }
                ChatImport => match capture_studio::audience::chat::ChatStyle::from_cyan(
                    &self.read(Field::Name),
                ) {
                    Ok(mut style) => {
                        let current = &mut self.ui.doc.audience.chat_style;
                        style.blocked = std::mem::take(&mut current.blocked);
                        style.allowed = std::mem::take(&mut current.allowed);
                        style.platform = current.platform;
                        style.paints = current.paints;
                        style.shuffle = current.shuffle;
                        if style.effect != 0 {
                            style.effect = current.effect;
                        }
                        style.speed = current.speed;
                        style.glow = current.glow;
                        style.colours[2..4].copy_from_slice(&current.colours[2..4]);
                        style.supporters_only = current.supporters_only;
                        *current = style;
                        self.set(Field::Name, "");
                        self.ui.notice(
                            "Imported the chat style. Your connected accounts are unchanged.",
                            false,
                        );
                        self.persist();
                    }
                    Err(message) => self.ui.notice(message, true),
                },
                SaveFilters => {
                    self.ui.doc.audience.chat_style.blocked = self.read(Field::Name);
                    self.ui.doc.audience.chat_style.allowed = self.read(Field::Server);
                    self.ui.doc.audience.chat_style.clean();
                    self.persist();
                    self.ui.notice("Name filters saved.", false);
                }
                _ => {}
            }
            return;
        }
        if self.ui.page == Page::Audience(Tab::Overlay) {
            let n = self.ui.audience.kind;
            match cmd {
                SaveTitle => {
                    self.ui.doc.audience.rules[n].title = self.read(Field::Name).trim().to_owned();
                    self.ui.doc.audience.clean();
                    self.persist();
                }
                PickColour(i) if i < 5 => {
                    let _ = PostMessageW(self.h, ALERT_FILE, WPARAM(i), LPARAM(n as isize));
                }
                Image | Wave => {
                    let _ = PostMessageW(
                        self.h,
                        ALERT_FILE,
                        WPARAM(if cmd == Image { 5 } else { 6 }),
                        LPARAM(n as isize),
                    );
                }
                Play if self.capture.is_none() => {
                    let design = self.ui.doc.audience.design(n);
                    if let Some(samples) = design.samples() {
                        std::thread::spawn(move || {
                            use windows::Win32::Media::Audio::{
                                PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC,
                            };
                            let wave = capture_studio::audience::sound::wav(&samples);
                            let _ = PlaySoundW(
                                windows::core::PCWSTR(wave.as_ptr().cast()),
                                None,
                                SND_MEMORY | SND_NODEFAULT | SND_SYNC,
                            );
                        });
                    } else {
                        self.ui
                            .notice("Choose a chime or a 16-bit PCM WAV file first.", true);
                    }
                }
                _ => {}
            }
            return;
        }
        if self.capture.is_some() {
            return;
        }
        if self.ui.page == Page::Audience(Tab::TikTok) {
            use capture_studio::audience::TikTokChat;
            let source = match cmd {
                ConnectTikTok => match TikTokChat::from_username(&self.read(Field::Name)) {
                    Ok(chat) => chat,
                    Err(message) => {
                        self.ui.notice(message, true);
                        return;
                    }
                },
                UseTikFinity => TikTokChat::TikFinity,
                DisconnectTikTok => TikTokChat::Off,
                _ => return,
            };
            let enabled = source.enabled();
            self.ui.doc.audience.tiktok = source;
            self.ui.audience.reset_listener();
            if enabled {
                self.ui.open(Page::Audience(Tab::Chat));
            } else {
                self.set(Field::Name, "");
            }
            self.persist();
            self.set_test(enabled);
            return;
        }
        if cmd == Test && matches!(self.ui.page, Page::Audience(Tab::Chat | Tab::Alerts)) {
            if self.ui.audience.testing {
                self.set_test(false);
            } else if self.ui.doc.audience.configured() {
                self.set_test(true);
            }
            return;
        }
        if self.ui.page == Page::Audience(Tab::Subscribers) {
            match cmd {
                ConnectOwner(i @ 0..=1) => {
                    if self.guests.owner.is_some() {
                        self.cancel_link();
                    } else {
                        let _ = PostMessageW(self.h, OWNER_PICK, WPARAM(i), LPARAM(0));
                    }
                }
                DisconnectOwner(i @ 0..=1) if self.guests.owner.is_none() => {
                    if watch::set_owner(i, None) {
                        self.ui.audience.owners[i].clear();
                        self.ui.doc.audience.subscribers[i] = false;
                        self.ui.audience.reset_listener();
                        self.persist();
                    } else {
                        self.ui
                            .notice("Could not remove the connection from Windows.", true);
                    }
                }
                _ => {}
            }
            return;
        }
        if self.ui.page == Page::Audience(Tab::Accounts) {
            match cmd {
                SaveStreamerBot => {
                    let bot = match StreamerBot::parse(
                        &self.read(Field::Name),
                        &self.read(Field::Server),
                    ) {
                        Ok(bot) => bot,
                        Err(msg) => {
                            self.ui.notice(msg, true);
                            return;
                        }
                    };
                    let password = self.read(Field::Key);
                    if !password.is_empty() && !watch::set_bot_password(Some(password)) {
                        self.ui.notice(
                            "Could not save your WebSocket password in Credential Manager.",
                            true,
                        );
                        return;
                    }
                    self.ui.doc.audience.streamerbot = Some(bot);
                    // A saved password can change without changing the address.
                    self.ui.audience.reset_listener();
                    self.ui.open(Page::Audience(Tab::Chat));
                    self.persist();
                    self.set_test(true);
                }
                ForgetStreamerBot => {
                    if !watch::set_bot_password(None) {
                        self.ui.notice(
                            "Could not remove your WebSocket password from Credential Manager.",
                            true,
                        );
                        return;
                    }
                    self.ui.doc.audience.streamerbot = None;
                    self.ui.audience.bot_password = false;
                    self.ui.audience.reset_listener();
                    self.timer(self.focused());
                    self.view_audience();
                    self.set(Field::Key, "");
                    self.set(Field::Name, &self.ui.edit_value(Field::Name));
                    self.set(Field::Server, &self.ui.edit_value(Field::Server));
                    self.ui.notice("Streamer.bot disconnected.", false);
                    self.persist();
                }
                _ => {}
            }
            return;
        }
        if self.ui.page != Page::Audience(Tab::Direct) {
            return;
        }
        match cmd {
            SaveYouTube => {
                let text = self.read(Field::Server);
                let ids = match video_ids(&text) {
                    Ok(ids) if !ids.is_empty() => ids,
                    _ => {
                        self.ui
                            .notice("Enter one or two YouTube video IDs or watch links.", true);
                        return;
                    }
                };
                let input = self.read(Field::Key);
                let key = input.trim();
                if (key.is_empty() && !self.ui.audience.google)
                    || (!key.is_empty() && !watch::save_google(key))
                {
                    self.ui.notice(
                        "Couldn’t save the API key. Check your YouTube Data API key.",
                        true,
                    );
                    return;
                }
                self.ui.audience.google = true;
                self.ui.doc.audience.videos = ids;
                self.ui.audience.reset_listener();
                self.set(Field::Key, "");
                self.set(Field::Server, &self.ui.edit_value(Field::Server));
                self.ui
                    .notice("Saved. Open Chat to test your connection.", false);
                self.persist();
            }
            ForgetTwitch | ForgetYouTube => {
                if !watch::forget(cmd == ForgetYouTube) {
                    self.ui.notice(
                        "Could not remove this credential. Check Credential Manager.",
                        true,
                    );
                    return;
                }
                if cmd == ForgetYouTube {
                    self.ui.audience.google = false;
                    self.ui.doc.audience.videos.clear();
                    self.set(Field::Server, "");
                    self.set(Field::Key, "");
                } else {
                    self.ui.audience.account.clear();
                    self.ui.doc.audience.twitch = false;
                }
                self.ui.audience.reset_listener();
                self.view_audience();
                self.ui.notice("Disconnected from this PC.", false);
                self.persist();
            }
            Pair => {
                if self.ui.audience.pairing {
                    self.end_pair();
                    return;
                }
                let client = self.read(Field::Name);
                if client.trim().is_empty() {
                    self.ui.notice(
                        "Enter the public client ID from your Twitch developer console.",
                        true,
                    );
                    return;
                }
                let (tx, rx) = std::sync::mpsc::sync_channel(2);
                let hwnd = self.h.0 as usize;
                self.ui.audience.pairing = true;
                let cancel = Cancel::default();
                self.guests.pairing = Some((cancel.clone(), rx));
                let manage = std::mem::take(&mut self.ui.audience.permissions);
                if std::thread::Builder::new()
                    .name("Twitch sign-in".into())
                    .spawn(move || {
                        pair(client, cancel, manage, |result| {
                            if tx.try_send(result).is_ok() {
                                let _ = PostMessageW(HWND(hwnd as _), PAIRED, WPARAM(0), LPARAM(0));
                            }
                        })
                    })
                    .is_err()
                {
                    self.end_pair();
                    self.ui.notice("Could not start Twitch sign-in.", true);
                }
            }
            Activate if !self.ui.audience.code.is_empty() => {
                let ok = windows::Win32::UI::Shell::ShellExecuteW(
                    self.h,
                    w!("open"),
                    w!("https://www.twitch.tv/activate"),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
                if ok.0 as usize <= 32 {
                    self.ui
                        .notice("Go to twitch.tv/activate in your browser.", true);
                }
            }
            _ => {}
        }
    }
    pub(super) unsafe fn paired(&mut self) {
        if self.ui.page != Page::Audience(Tab::Direct) || self.capture.is_some() {
            return;
        }
        let Some(info) = self
            .guests
            .pairing
            .as_ref()
            .and_then(|(_, rx)| rx.try_recv().ok())
        else {
            return;
        };
        match info {
            Pairing::Code(s) => self.ui.audience.code = s,
            Pairing::Failed(reason) => {
                self.end_pair();
                self.ui.notice(reason, true);
            }
            Pairing::Connected(login) => {
                self.end_pair();
                if watch::save(&login) {
                    self.ui.doc.audience.twitch = true;
                    self.ui.audience.reset_listener();
                    self.ui.audience.account = login.name;
                    self.ui
                        .notice("Twitch connected. Open Chat to run a test.", false);
                    self.persist();
                } else {
                    self.ui.notice(
                        "Could not save your Twitch login in Credential Manager.",
                        true,
                    );
                }
            }
        }
        self.redraw();
    }
}

impl Window {
    fn cancel_link(&mut self) {
        if let Some((c, _)) = self.guests.owner.take() {
            c.stop();
        }
        self.ui.audience.linking = None;
    }
    pub(super) unsafe fn link_owner(&mut self, slot: usize, path: PathBuf) {
        if slot >= 2
            || self.ui.page != Page::Audience(Tab::Subscribers)
            || self.capture.is_some()
            || self.guests.owner.is_some()
        {
            return;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let cancel = Cancel::default();
        let task = cancel.clone();
        let manage = std::mem::take(&mut self.ui.audience.permissions);
        let hwnd = self.h.0 as usize;
        let worker = std::thread::Builder::new()
            .name("YouTube consent".into())
            .spawn(move || {
                use std::io::Read;
                let result = (|| {
                    let mut bytes = Vec::new();
                    fs::File::open(path)
                        .and_then(|f| f.take(65537).read_to_end(&mut bytes))
                        .map_err(|_| "Could not read the selected file.")?;
                    if bytes.len() > 65536 {
                        return Err("Choose a Google desktop client JSON under 64 KB.");
                    }
                    let result = link(&bytes, task, manage, |url| {
                        windows::Win32::UI::Shell::ShellExecuteW(
                            None,
                            w!("open"),
                            &HSTRING::from(url),
                            None,
                            None,
                            SW_SHOWNORMAL,
                        )
                        .0 as usize
                            > 32
                    });
                    bytes.fill(0);
                    result
                })();
                if tx.send(result).is_ok() {
                    let _ = PostMessageW(HWND(hwnd as _), OWNER_READY, WPARAM(0), LPARAM(0));
                }
            });
        if worker.is_ok() {
            self.ui.audience.linking = Some(slot);
            self.guests.owner = Some((cancel, rx));
            self.ui
                .notice("Finish the Google sign-in in your browser.", false);
        } else {
            self.ui.notice("Could not start YouTube sign-in.", true);
        }
        self.redraw();
    }
    pub(super) unsafe fn linked(&mut self) {
        let Some(slot) = self.ui.audience.linking else {
            return;
        };
        let Some(result) = self
            .guests
            .owner
            .as_ref()
            .and_then(|(_, rx)| rx.try_recv().ok())
        else {
            return;
        };
        self.cancel_link();
        match result {
            Err(message) => self.ui.notice(message, true),
            Ok(owner) => {
                if self.ui.doc.audience.subscribers[1 - slot]
                    && watch::owner(1 - slot).is_some_and(|o| o.channel == owner.channel)
                {
                    self.ui.notice("This channel is already connected.", true);
                } else if watch::set_owner(slot, Some(&owner)) {
                    self.ui.doc.audience.subscribers[slot] = true;
                    self.ui.audience.reset_listener();
                    self.ui.audience.owners[slot] = owner.name;
                    self.ui
                        .notice("Connected. Use Events to test the connection.", false);
                    self.persist();
                } else {
                    self.ui.notice(
                        "Could not save this connection in Windows Credential Manager.",
                        true,
                    );
                }
            }
        }
        self.redraw();
    }
}

impl Window {
    pub(super) fn reload_art(&mut self) {
        let d = self.ui.doc.audience.design(self.ui.audience.kind);
        self.ui.audience.artwork = d.image.as_deref().and_then(capture_studio::editor::picture);
    }
}

pub(super) unsafe fn file_dialog(h: HWND, field: usize, n: usize) {
    use capture_studio::audience::Sound;
    if n >= capture_studio::audience::KINDS.len() || field > 6 {
        return;
    }
    let mut valid = false;
    let mut initial = 0;
    with_window(|window| {
        valid = window.ui.page == Page::Audience(Tab::Overlay) && window.ui.audience.kind == n;
        if field < 5 {
            initial = window.ui.doc.audience.design(n).colours[field];
        }
    });
    if !valid {
        return;
    }
    let mut colour = None;
    let path = match field {
        5 => choose_image(h),
        6 => choose_file(
            h,
            w!("16-bit PCM WAV\0*.wav\0\0"),
            w!("Choose a WAV up to 5 MB"),
        ),
        _ => {
            colour = choose_colour(h, initial);
            None
        }
    };
    with_window(|window| {
        if window.ui.page != Page::Audience(Tab::Overlay) || window.ui.audience.kind != n {
            return;
        }
        let config = &mut window.ui.doc.audience;
        if let Some(rgb) = colour {
            config.rules[n].colours[field] = Some(rgb);
        } else if let Some(path) = path {
            if field == 5 {
                let Some(image) = capture_studio::editor::picture(&path) else {
                    window
                        .ui
                        .notice("Choose a PNG under 8 MB and four megapixels.", true);
                    window.redraw();
                    return;
                };
                window.ui.audience.artwork = Some(image);
                config.rules[n].image = Some(path);
            } else {
                let mut design = config.design(n);
                design.sound = Sound::Wav(path);
                if design.samples().is_none() {
                    window
                        .ui
                        .notice("Choose a 16-bit mono or stereo PCM WAV under 5 MB.", true);
                    window.redraw();
                    return;
                }
                config.rules[n].sound = Some(design.sound);
            }
        } else {
            return;
        }
        window.persist();
        window.redraw();
    });
}

unsafe fn choose_colour(h: HWND, initial: u32) -> Option<u32> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let convert = |c: u32| (c & 0xff00) | ((c & 255) << 16) | ((c >> 16) & 255);
    let mut custom = [COLORREF(0); 16];
    let mut select = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: h,
        rgbResult: COLORREF(convert(initial)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    if ChooseColorW(&mut select).as_bool() {
        return Some(convert(select.rgbResult.0));
    }
    None
}

pub(super) unsafe fn chat_dialog(h: HWND, field: usize) {
    let mut initial = None;
    with_window(|window| {
        if window.ui.page == Page::Audience(Tab::ChatDesign) && field <= 5 {
            initial = Some(window.ui.doc.audience.chat_style.colours[field.min(4)]);
        }
    });
    let Some(initial) = initial else { return };
    // Native dialogs run a nested message loop. Don't hold the window borrow.
    let mut path = None;
    let mut rgb = None;
    if field == 5 {
        path = choose_file(
            h,
            w!("TrueType or OpenType font\0*.ttf;*.otf\0\0"),
            w!("Choose a local chat font"),
        );
    } else {
        rgb = choose_colour(h, initial);
    }
    with_window(|window| {
        if window.ui.page != Page::Audience(Tab::ChatDesign) {
            return;
        }
        let style = &mut window.ui.doc.audience.chat_style;
        if let Some(path) = path {
            if capture_studio::audience::chat::font_file(&path).is_none() {
                window
                    .ui
                    .notice("Choose a local TTF or OTF font up to 12 MB.", true);
                window.redraw();
                return;
            }
            style.custom_font = Some(path);
            style.font = 3;
            window.ui.audience.chat_preview.take();
        } else if let Some(ink) = rgb {
            style.colours[field] = ink;
            if field == 1 {
                style.uniform = true;
            }
        } else {
            return;
        }
        window.persist();
        window.redraw();
    });
}
