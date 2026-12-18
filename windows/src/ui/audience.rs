use super::*;
use crate::audience::{self, Command as Cmd, Tab, COLOURS, ORIGINS, STYLES};

fn cmd(c: Cmd) -> Action {
    Action::Audience(c)
}
fn tab(t: Tab) -> Action {
    Action::Open(Page::Audience(t))
}
const TWITCH: Ink = 0xc6a7ff;
const YOUTUBE: Ink = 0xff9696;

impl View<'_> {
    pub(super) fn audience_dialog(&mut self, ui: &Editor, b: Rect, t: Tab) {
        self.c.tint(b, 0x030407, 165);
        let width = if t == Tab::Overlay { 876. } else { 704. };
        let d = rect(b.cx() - width / 2., b.cy() - 266., width, 532.);
        self.c.border(d, DIALOG, BORDER);
        let x = d.x + 22.;
        let y = d.y;
        let w = d.w - 44.;
        let right = x + w;
        self.c.text(x, y + 31., "Audience", 19., true, WHITE);
        self.small(right - 6., y + 31., Icon::Close, Action::Close, MUTED);
        let desk = &ui.audience;
        let stats = &desk.snapshot;
        let total = stats.viewers().map_or_else(
            || "Viewers unavailable".into(),
            |n| format!("{n} watching  ·  combined"),
        );
        self.c.right(
            right - 46.,
            y + 31.,
            &total,
            14.,
            true,
            if stats.viewers().is_some() {
                MINT
            } else {
                MUTED
            },
        );
        let tabs = [
            "Chat",
            "Events",
            "Alert designer",
            "Accounts",
            "YouTube subs",
        ];
        let n = if ui.live.is_some() { 3 } else { 5 };
        self.segments(rect(x, y + 59., w, 38.), &tabs[..n], t as usize, |i| {
            tab([
                Tab::Chat,
                Tab::Alerts,
                Tab::Overlay,
                Tab::Accounts,
                Tab::Subscribers,
            ][i])
        });
        let row = |dy: f32, h: f32| rect(x, y + dy, w, h);
        let info =
            |view: &mut Self, dy: f32, s: &str| view.c.fit_text(row(dy, 21.), s, 13., false, MUTED);
        match t {
            Tab::Chat | Tab::Alerts => {
                let alerts = t == Tab::Alerts;
                let cell = (w - 14.) / 3.;
                for (i, c) in stats.channels.iter().enumerate() {
                    let left = x + (cell + 7.) * i as f32;
                    let active = if i == 0 {
                        ui.doc.audience.twitch
                    } else {
                        ui.doc.audience.videos.len() >= i || ui.doc.audience.subscribers[i - 1]
                    };
                    self.c.fill(rect(left, y + 111., cell, 59.), CARD);
                    self.c.text(
                        left + 12.,
                        y + 129.,
                        ORIGINS[i],
                        13.,
                        true,
                        if i == 0 { TWITCH } else { YOUTUBE },
                    );
                    let number = c.count.map_or_else(|| "—".into(), |n| n.to_string());
                    self.c
                        .right(left + cell - 12., y + 129., &number, 14., true, WHITE);
                    self.c.fit_text(
                        rect(left + 12., y + 141., cell - 24., 21.),
                        if !c.status.is_empty() {
                            c.status
                        } else if i > 0 && !stats.subscriber_status[i - 1].is_empty() {
                            stats.subscriber_status[i - 1]
                        } else if active {
                            "Ready"
                        } else {
                            "Not connected"
                        },
                        12.5,
                        false,
                        MUTED,
                    );
                }
                let example = if alerts {
                    "No alerts yet"
                } else {
                    "No chat messages yet"
                };
                if stats.lines.is_empty() {
                    let setup = ui.doc.audience.configured();
                    let title = if !setup {
                        "Bring your channels together"
                    } else {
                        example
                    };
                    self.c.icon(
                        if alerts { Icon::Heart } else { Icon::Chat },
                        d.cx(),
                        y + 249.,
                        30.,
                        ACCENT,
                    );
                    self.c.centre(row(275., 32.), title, 17., true, WHITE);
                    let sub = if !setup {
                        if ui.live.is_some() {
                            "Set up Accounts after capture stops."
                        } else {
                            "Open Accounts to connect Twitch and up to two YouTube broadcasts."
                        }
                    } else if ui.live.is_none() && !desk.testing {
                        "Test your accounts here or start a stream to connect."
                    } else if alerts {
                        "New follows, subscriptions, raids, bits and Super Chats appear here."
                    } else {
                        "New messages from your connected channels appear here."
                    };
                    self.c.centre(row(310., 30.), sub, 13.5, false, MUTED);
                    if !setup && ui.live.is_none() {
                        self.button(
                            rect(d.cx() - 87., y + 355., 174., 38.),
                            None,
                            "Connect accounts",
                            tab(Tab::Accounts),
                            true,
                        );
                    }
                }
                for (i, event) in stats.lines.iter().enumerate() {
                    let a = y + 186. + 49. * i as f32;
                    let name = if alerts {
                        format!("{} {}", event.name, event.alert)
                    } else {
                        event.name.clone()
                    };
                    self.c.fit_text(
                        rect(x + 5., a, 93., 22.),
                        ORIGINS[event.source],
                        12.5,
                        true,
                        if event.source == 0 { TWITCH } else { YOUTUBE },
                    );
                    self.c
                        .fit_text(rect(x + 103., a, w - 107., 22.), &name, 14., true, WHITE);
                    if !event.text.is_empty() {
                        self.c.fit_text(
                            rect(x + 103., a + 21., w - 107., 20.),
                            &event.text,
                            13.5,
                            false,
                            MUTED,
                        );
                    }
                    self.c.fill(rect(x, a + 46., w, 1.), BORDER);
                }
                let opts = ui.doc.audience.overlay;
                let visible = opts.permitted(audience::simulcast(&ui.doc))
                    && (if alerts { opts.alerts } else { opts.chat });
                let hint = if ui.live.is_some() && !desk.protected {
                    "Screen capture may include this window. Keep it off the captured display."
                } else if visible {
                    "On-screen display enabled. Viewer counts can include the same person twice."
                } else {
                    "Private feed  ·  Viewer counts can include the same person twice."
                };
                info(self, 441., hint);
                if ui.live.is_none() && ui.doc.audience.configured() {
                    self.button(
                        rect(x, y + 476., 160., 36.),
                        None,
                        if desk.testing {
                            "End test"
                        } else {
                            "Test connection"
                        },
                        cmd(Cmd::Test),
                        false,
                    );
                }
                if alerts {
                    self.button(
                        rect(x + 170., y + 476., 132., 36.),
                        None,
                        "Pop out",
                        Action::Events,
                        false,
                    );
                }
                if stats.total != 0 {
                    let text = format!(
                        "{}–{} of {}",
                        desk.offset + 1,
                        desk.offset + stats.lines.len(),
                        stats.total
                    );
                    self.c
                        .right(right - 90., y + 494., &text, 13., false, MUTED);
                    if desk.offset > 0 {
                        self.small(right - 56., y + 494., Icon::Up, cmd(Cmd::Newer), ACCENT);
                    }
                    if desk.offset + stats.lines.len() < stats.total {
                        self.small(right - 14., y + 494., Icon::Down, cmd(Cmd::Older), ACCENT);
                    }
                }
            }
            Tab::Overlay => {
                let n = desk.kind;
                let config = &ui.doc.audience;
                let opts = config.resolve(n);
                let rule = &config.rules[n];
                for (i, label) in audience::KINDS.iter().enumerate() {
                    let r = rect(x, y + 110. + i as f32 * 36., 166., 33.);
                    let a = cmd(Cmd::Kind(i));
                    if i == n {
                        self.c.fill(r, SELECTED);
                    } else if self.over(a) {
                        self.c.fill(r, LIGHT);
                    }
                    self.c.text(
                        x + 9.,
                        r.cy(),
                        label,
                        13.,
                        true,
                        if i == n {
                            ACCENT
                        } else if config.rules[i].disabled {
                            DIM
                        } else {
                            WHITE
                        },
                    );
                    if config.rules[i].disabled {
                        self.c.right(r.r() - 4., r.cy(), "Off", 11., false, RED);
                    }
                    self.hit(r, a);
                }
                let x = x + 185.;
                let w = right - x;
                let row = |dy, h| rect(x, y + dy, w, h);
                let example = config.preview(n);
                let tile = audience::paint_with(&example, desk.artwork.as_ref());
                self.c.fill(row(108., 86.), 0x20291f);
                self.c
                    .image(&tile.bitmap, rect(x + 23., y + 111., 600., 80.));
                self.segments(
                    rect(x, y + 203., 304., 33.),
                    &["Design", "Text & media"],
                    desk.advanced as usize,
                    |i| cmd(Cmd::Advanced(i == 1)),
                );
                if n > 0 {
                    self.switch(
                        rect(x + 316., y + 203., 157., 33.),
                        "Enabled",
                        !rule.disabled,
                        cmd(Cmd::EnableKind),
                        true,
                    );
                    self.button(
                        rect(right - 160., y + 203., 160., 33.),
                        None,
                        "Use shared style",
                        cmd(Cmd::Restore),
                        false,
                    );
                }
                if !desk.advanced {
                    self.segments(row(246., 34.), &STYLES, opts.style, |i| cmd(Cmd::Style(i)));
                    self.c.text(x, y + 307., "Accent", 13., true, MUTED);
                    for (i, &colour) in COLOURS.iter().enumerate() {
                        let r = rect(x + 62. + i as f32 * 34., y + 294., 26., 26.);
                        let a = cmd(Cmd::Colour(i));
                        self.c.border(
                            r,
                            BASE,
                            if colour == example.design.colours[0] || self.over(a) {
                                WHITE
                            } else {
                                BORDER
                            },
                        );
                        self.c.fill(r.inset(4.), colour);
                        self.hit(r, a);
                    }
                    self.c
                        .text(x + 253., y + 307., "Duration", 13., true, MUTED);
                    if opts.seconds > 2 {
                        self.small(
                            x + 340.,
                            y + 307.,
                            Icon::Down,
                            cmd(Cmd::Duration(-1)),
                            ACCENT,
                        );
                    }
                    self.c.centre(
                        rect(x + 357., y + 290., 48., 34.),
                        &format!("{} s", opts.seconds),
                        14.,
                        true,
                        WHITE,
                    );
                    if opts.seconds < 15 {
                        self.small(x + 420., y + 307., Icon::Up, cmd(Cmd::Duration(1)), ACCENT);
                    }
                    self.c
                        .text(right - 186., y + 319., "Position", 13., true, MUTED);
                    for i in 0..9 {
                        let a = cmd(Cmd::Anchor(i));
                        let r = rect(
                            right - 112. + (i % 3) as f32 * 39.,
                            y + 287. + (i / 3) as f32 * 23.,
                            34.,
                            20.,
                        );
                        self.c.fill(
                            r,
                            if i == opts.anchor {
                                ACCENT
                            } else if self.over(a) {
                                MUTED
                            } else {
                                LIGHT
                            },
                        );
                        self.hit(r, a);
                    }
                    self.c.text(
                        x,
                        y + 341.,
                        "Select an event to override its shared settings.",
                        12.,
                        false,
                        MUTED,
                    );
                    for (i, (label, value, action)) in [
                        ("Show combined chat", opts.chat, Cmd::Chat),
                        ("Show combined alerts", opts.alerts, Cmd::Alerts),
                        (
                            "Allow combined overlays during Twitch simulcasts",
                            opts.simulcast,
                            Cmd::Simulcast,
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let top = 361. + i as f32 * 38.;
                        self.c.fill(row(top, 1.), BORDER);
                        self.switch(row(top, 38.), label, value, cmd(action), true);
                    }
                } else {
                    self.c.text(x, y + 262., "Title", 13., true, MUTED);
                    self.field(rect(x + 54., y + 245., w - 164., 35.), Field::Name);
                    self.button(
                        rect(right - 99., y + 245., 99., 35.),
                        None,
                        "Set title",
                        cmd(Cmd::SaveTitle),
                        false,
                    );
                    self.c.text(
                        x,
                        y + 297.,
                        "Use {name} and {event}. Leave blank to use the default title.",
                        13.,
                        false,
                        MUTED,
                    );
                    for (i, label) in ["Accent", "Title", "Message", "Background", "Glow"]
                        .into_iter()
                        .enumerate()
                    {
                        let r = rect(x + i as f32 * 108., y + 316., 104., 33.);
                        self.c.fill(r, LIGHT);
                        self.c.fill(
                            rect(r.x + 5., r.y + 9., 15., 15.),
                            example.design.colours[i],
                        );
                        self.c.text(r.x + 25., r.cy(), label, 12., false, WHITE);
                        self.hit(r, cmd(Cmd::PickColour(i)));
                    }
                    self.button(
                        rect(right - 101., y + 316., 101., 33.),
                        None,
                        "Reset",
                        cmd(Cmd::ResetColours),
                        false,
                    );
                    self.button(
                        rect(x, y + 362., 141., 34.),
                        None,
                        if example.design.image.is_some() {
                            "Replace PNG"
                        } else {
                            "Choose PNG"
                        },
                        cmd(Cmd::Image),
                        false,
                    );
                    if rule.image.is_some() {
                        self.button(
                            rect(x + 146., y + 362., 108., 34.),
                            None,
                            "Remove",
                            cmd(Cmd::RemoveImage),
                            false,
                        );
                    }
                    self.c.text(x + 281., y + 379., "Sound", 13., true, MUTED);
                    let sound = match &example.design.sound {
                        audience::Sound::Off => 0,
                        audience::Sound::Chime => 1,
                        _ => 2,
                    };
                    self.segments(
                        rect(x + 348., y + 362., w - 348., 34.),
                        &["Off", "Chime", "WAV"],
                        sound,
                        |i| {
                            cmd(if i == 2 {
                                Cmd::Wave
                            } else {
                                Cmd::Sound(i == 1)
                            })
                        },
                    );
                    self.c.text(x, y + 429., "Volume", 13., true, MUTED);
                    self.small(x + 86., y + 429., Icon::Down, cmd(Cmd::Volume(-10)), ACCENT);
                    self.c.centre(
                        rect(x + 105., y + 412., 60., 34.),
                        &format!("{}%", example.design.volume),
                        14.,
                        true,
                        WHITE,
                    );
                    self.small(x + 184., y + 429., Icon::Up, cmd(Cmd::Volume(10)), ACCENT);
                    if ui.live.is_none() {
                        self.button(
                            rect(right - 146., y + 412., 146., 34.),
                            None,
                            "Test sound",
                            cmd(Cmd::Play),
                            false,
                        );
                    }
                    self.c.text(x,y+462.,"Alert audio goes to all outputs sharing this mix, including the recording.",12.5,false,MUTED);
                }
                let hint = if !ui.message.is_empty() {
                    ui.message.as_str()
                } else if audience::simulcast(&ui.doc) && !opts.simulcast {
                    "Combined overlays are private during simulcasts."
                } else {
                    "The example stays in the editor. Outputs sharing video get the same overlays."
                };
                self.c.fit_text(
                    row(489., 23.),
                    hint,
                    12.5,
                    false,
                    if ui.error { RED } else { MUTED },
                );
            }
            Tab::Subscribers => {
                self.c
                    .text(x, y + 130., "YouTube subscriber alerts", 17., true, WHITE);
                info(self,151.,"Connect each channel you own. New public subscribers appear in Events across all streams.");
                info(
                    self,
                    175.,
                    "Google keeps private subscribers hidden. Updates can be delayed.",
                );
                for i in 0..2 {
                    let top = 216. + i as f32 * 72.;
                    self.c.fill(row(top, 64.), CARD);
                    let connected = ui.doc.audience.subscribers[i];
                    let name = if desk.owners[i].is_empty() {
                        format!("YouTube channel {}", i + 1)
                    } else {
                        desk.owners[i].clone()
                    };
                    self.c.fit_text(
                        rect(x + 14., y + top + 4., w - 205., 30.),
                        &name,
                        15.,
                        true,
                        WHITE,
                    );
                    self.c.text(
                        x + 14.,
                        y + top + 43.,
                        if connected {
                            "Linked for subscriber alerts"
                        } else {
                            "No account linked"
                        },
                        13.,
                        false,
                        MUTED,
                    );
                    if desk.linking.is_none() || desk.linking == Some(i) {
                        let (label, cmd) = if connected {
                            ("Disconnect", Cmd::DisconnectOwner(i))
                        } else if desk.linking == Some(i) {
                            ("Cancel", Cmd::ConnectOwner(i))
                        } else {
                            ("Connect channel", Cmd::ConnectOwner(i))
                        };
                        self.button(
                            rect(right - 177., y + top + 12., 165., 40.),
                            None,
                            label,
                            Action::Audience(cmd),
                            !connected,
                        );
                    }
                }
                info(self,376.,"Choose your Google OAuth desktop client JSON, then sign in through your browser.");
                info(
                    self,
                    401.,
                    "Use your own Google Cloud project with YouTube Data API v3 enabled.",
                );
                info(self,426.,"Access is read-only. You can still use a public API key for chat and viewer counts.");
                if !ui.message.is_empty() {
                    self.c.fit_text(
                        row(475., 28.),
                        &ui.message,
                        13.,
                        true,
                        if ui.error { RED } else { MINT },
                    );
                }
            }
            Tab::Accounts => {
                self.c.text(x, y + 127., "Twitch", 16., true, TWITCH);
                self.c.right(
                    right,
                    y + 127.,
                    "Viewer count, chat, follows, subs, bits and raids",
                    12.5,
                    false,
                    MUTED,
                );
                if desk.pairing {
                    if !desk.code.is_empty() {
                        self.c.text(x, y + 168., &desk.code, 23., true, WHITE);
                        self.button(
                            rect(right - 300., y + 150., 189., 37.),
                            None,
                            "Open Twitch",
                            cmd(Cmd::Activate),
                            true,
                        );
                    } else {
                        self.c
                            .text(x, y + 168., "Getting your sign-in code…", 14., false, MUTED);
                    }
                    self.button(
                        rect(right - 99., y + 150., 99., 37.),
                        None,
                        "Cancel",
                        cmd(Cmd::Pair),
                        false,
                    );
                    info(self,196.,"Enter this code at twitch.tv/activate. Keep this panel open until Twitch connects.");
                } else if !desk.account.is_empty() {
                    self.c.fit_text(
                        rect(x, y + 151., 446., 37.),
                        &format!("Connected as {}", desk.account),
                        16.,
                        true,
                        WHITE,
                    );
                    self.button(
                        rect(right - 150., y + 151., 150., 37.),
                        None,
                        "Disconnect",
                        cmd(Cmd::ForgetTwitch),
                        false,
                    );
                    info(
                        self,
                        196.,
                        "Disconnect removes your Twitch login from this PC.",
                    );
                } else {
                    self.c
                        .text(x, y + 168., "Public client ID", 14., false, WHITE);
                    self.field(rect(x + 155., y + 149., 327., 38.), Field::Name);
                    self.button(
                        rect(right - 164., y + 149., 164., 38.),
                        None,
                        "Connect Twitch",
                        cmd(Cmd::Pair),
                        true,
                    );
                    info(
                        self,
                        196.,
                        "Use your public Twitch app ID. You’ll authorize access on Twitch.",
                    );
                }
                self.c.fill(row(231., 1.), BORDER);
                self.c.text(x, y + 260., "YouTube", 16., true, YOUTUBE);
                self.c.right(
                    right,
                    y + 260.,
                    "Public broadcasts only",
                    12.5,
                    false,
                    MUTED,
                );
                self.c
                    .text(x, y + 301., "Watch links or IDs", 14., false, WHITE);
                self.field(rect(x + 155., y + 282., w - 155., 38.), Field::Server);
                self.c.text(x, y + 349., "Data API key", 14., false, WHITE);
                self.field(rect(x + 155., y + 330., w - 155., 38.), Field::Key);
                info(
                    self,
                    376.,
                    "Use a space between two links. Keep your stream keys in Settings.",
                );
                info(
                    self,
                    399.,
                    if desk.google {
                        "Leave the API key blank to use the saved key."
                    } else {
                        "Enable YouTube Data API v3 for this key in Google Cloud."
                    },
                );
                if desk.google || !ui.doc.audience.videos.is_empty() {
                    self.button(
                        rect(x, y + 438., 148., 39.),
                        None,
                        "Disconnect",
                        cmd(Cmd::ForgetYouTube),
                        false,
                    );
                }
                self.button(
                    rect(right - 176., y + 438., 176., 39.),
                    None,
                    "Save YouTube",
                    cmd(Cmd::SaveYouTube),
                    true,
                );
                if ui.message.is_empty() {
                    info(self,490.,"Credentials stay in Windows Credential Manager. Connecting never starts a stream.");
                } else {
                    self.c.fit_text(
                        row(490., 24.),
                        &ui.message,
                        13.,
                        true,
                        if ui.error { RED } else { MINT },
                    );
                }
            }
        }
    }
}
