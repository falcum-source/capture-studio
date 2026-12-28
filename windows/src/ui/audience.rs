use super::*;
use crate::audience::{self, chat::NameSetting, Command as Cmd, Tab, COLOURS, ORIGINS, STYLES};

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
        let width = if matches!(t, Tab::Overlay | Tab::ChatDesign) {
            876.
        } else {
            766.
        };
        let d = rect(b.cx() - width / 2., b.cy() - 266., width, 532.);
        self.popup(d);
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
            "Chat designer",
            "Accounts",
            "Direct setup",
        ];
        let bot = ui.doc.audience.streamerbot.is_some();
        let n = if ui.live.is_some() {
            4
        } else if bot {
            5
        } else {
            6
        };
        let selected = if t == Tab::Subscribers {
            Tab::Direct
        } else {
            t
        };
        self.segments(
            rect(x, y + 59., w, 38.),
            &tabs[..n],
            selected as usize,
            |i| {
                tab([
                    Tab::Chat,
                    Tab::Alerts,
                    Tab::Overlay,
                    Tab::ChatDesign,
                    Tab::Accounts,
                    Tab::Direct,
                ][i])
            },
        );
        let row = |dy: f32, h: f32| rect(x, y + dy, w, h);
        let info =
            |view: &mut Self, dy: f32, s: &str| view.c.fit_text(row(dy, 21.), s, 13., false, MUTED);
        match t {
            Tab::Chat | Tab::Alerts => {
                let alerts = t == Tab::Alerts;
                let cell = (w - 14.) / 3.;
                for (i, c) in stats.channels.iter().enumerate() {
                    let left = x + (cell + 7.) * i as f32;
                    let active = if bot {
                        i < 2
                    } else if i == 0 {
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
                        } else if bot && i == 2 {
                            "Waiting for a second feed"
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
                            "Open Accounts to connect Twitch and YouTube through Streamer.bot."
                        }
                    } else if ui.live.is_none() && !desk.testing && !desk.listening() {
                        "Test your accounts here or start a stream to connect."
                    } else if bot && desk.testing && !alerts {
                        "Send a new message in your channel now. Earlier chat won’t appear here."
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
                let opts = ui.doc.audience_options();
                let visible = opts.permitted(audience::simulcast(&ui.doc))
                    && (if alerts { opts.alerts } else { opts.chat });
                let hint = if ui.live.is_some() && !desk.protected {
                    "Screen capture may include this window. Keep it off the captured display."
                } else if !alerts
                    && desk.chat_frame().is_some()
                    && (!desk.testing || !stats.lines.is_empty())
                {
                    "Your Chat overlay keeps updating in the preview when you end the test or close Audience."
                } else if bot && desk.testing && !alerts {
                    if stats.lines.is_empty() {
                        "Try sending directly from Twitch. For YouTube, check that Streamer.bot is monitoring the broadcast."
                    } else {
                        "Message received. Choose End test when you’re done. Your connection settings will stay saved."
                    }
                } else if bot && !visible {
                    "Private feed  ·  Streamer.bot  ·  Counts appear when the channels report them."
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
            Tab::ChatDesign => self.chat_designer(ui, row(109., 406.)),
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
                self.c.fill(row(108., 86.), 0x141721);
                self.c.image(&tile.bitmap, row(108., 86.).fit(600. / 80.));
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
                    self.c.text(
                        x,
                        y + 343.,
                        "Select an event to override its shared settings.",
                        12.,
                        false,
                        MUTED,
                    );
                    self.c.fill(row(364., 1.), BORDER);
                    self.c.text(
                        x,
                        y + 389.,
                        "Add Chat overlay or Alert overlay under Sources.",
                        14.,
                        true,
                        WHITE,
                    );
                    self.c.text(
                        x,
                        y + 414.,
                        "Drag each source on the canvas. Use its eye to hide it.",
                        13.,
                        false,
                        MUTED,
                    );
                    self.switch(
                        row(437., 38.),
                        "Allow combined overlays during Twitch simulcasts",
                        opts.simulcast,
                        cmd(Cmd::Simulcast),
                        true,
                    );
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
                if ui.live.is_none() && ui.doc.audience_options().alerts && !rule.disabled {
                    self.button(
                        rect(d.x + 22., y + 481., 166., 34.),
                        Some(Icon::Heart),
                        "Simulate on canvas",
                        Action::Simulate,
                        false,
                    );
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
                if desk.linking.is_none() {
                    self.button(
                        row(422., 31.),
                        None,
                        if desk.permissions {
                            "New sign-in: send and moderate chat"
                        } else {
                            "New sign-in: read only · click to enable moderation"
                        },
                        Action::Audience(Cmd::Permissions),
                        desk.permissions,
                    );
                }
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
                self.c
                    .text(x, y + 125., "Link Streamer.bot", 18., true, WHITE);
                if bot {
                    self.button(
                        rect(right - 132., y + 108., 132., 34.),
                        None,
                        "Disconnect",
                        cmd(Cmd::ForgetStreamerBot),
                        false,
                    );
                } else {
                    self.c
                        .right(right, y + 125., "No developer keys needed", 13., true, MINT);
                }

                let step = |view: &mut Self,
                            number: &str,
                            top: f32,
                            title: &str,
                            detail: &str,
                            width: f32| {
                    let marker = rect(x, y + top, 24., 24.);
                    view.c.round_alpha(marker, ACCENT, 12., 32, false);
                    view.c.centre(marker, number, 13., true, ACCENT);
                    view.c.text(x + 36., marker.cy(), title, 14., true, WHITE);
                    view.c.fit_text(
                        rect(x + 36., marker.b(), width - 36., 20.),
                        detail,
                        13.,
                        false,
                        MUTED,
                    );
                };
                step(self, "1", 149., "Open Streamer.bot on this PC and sign in",
                    "Go to Platforms → Twitch or YouTube → Accounts. Sign in under Broadcaster Account.", w);
                step(self, "2", 202., "Start the WebSocket server in Streamer.bot",
                    "Open Servers/Clients → WebSocket Server. Set the address to 127.0.0.1 and click Start Server.", w);
                step(
                    self,
                    "3",
                    255.,
                    "Match the server settings here",
                    "Keep port 8080 and endpoint “/” unless you changed them in Streamer.bot.",
                    w,
                );

                let left = x + 36.;
                self.c.text(left, y + 325., "Port", 14., false, WHITE);
                self.field(rect(x + 155., y + 307., 128., 36.), Field::Name);
                self.c
                    .text(x + 321., y + 325., "Endpoint", 14., false, WHITE);
                self.field(rect(x + 410., y + 307., w - 410., 36.), Field::Server);
                self.c.text(left, y + 370., "Password", 14., false, WHITE);
                self.field(rect(x + 155., y + 352., w - 155., 36.), Field::Key);
                self.c.fit_text(
                    rect(left, y + 393., w - 36., 20.),
                    if desk.bot_password {
                        "Leave blank to keep your saved WebSocket password. Disconnect to remove it."
                    } else {
                        "Enter the WebSocket password only if authentication is on. Never enter your stream key."
                    },
                    13., false, MUTED,
                );

                step(
                    self,
                    "4",
                    426.,
                    "Choose Save and test",
                    "Send a new message in your channel and look for it in Chat.",
                    w - 196.,
                );
                self.button(
                    rect(right - 184., y + 429., 184., 39.),
                    None,
                    "Save and test",
                    cmd(Cmd::SaveStreamerBot),
                    true,
                );
                self.c.fill(row(481., 1.), BORDER);
                if ui.message.is_empty() {
                    info(self, 495., match (bot, ui.doc.audience.direct_accounts()) {
                        (true, true) => "Direct accounts are paused. Disconnect Streamer.bot to use them again.",
                        (false, true) => "Your direct accounts are active. Saving Streamer.bot will pause them.",
                        _ => "Keep Streamer.bot open while streaming. Testing won’t start a stream.",
                    });
                } else {
                    self.c.fit_text(
                        row(495., 21.),
                        &ui.message,
                        13.,
                        true,
                        if ui.error { RED } else { MINT },
                    );
                }
            }
            Tab::Direct => {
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
                    self.button(
                        row(194., 30.),
                        None,
                        if desk.permissions {
                            "New sign-in: send and moderate chat"
                        } else {
                            "New sign-in: read only · click to enable moderation"
                        },
                        cmd(Cmd::Permissions),
                        desk.permissions,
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
                    rect(right - 354., y + 438., 166., 39.),
                    None,
                    "YouTube subs",
                    tab(Tab::Subscribers),
                    false,
                );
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

impl View<'_> {
    fn chat_effects(&mut self, ui: &Editor, r: Rect) {
        use audience::chat;
        let s = &ui.doc.audience.chat_style;
        let x = r.x;
        let y = r.y;
        let count = s.paints.count_ones();
        self.c.text(
            x + 4.,
            y + 65.,
            &format!("{} of {} effects selected", count, chat::PAINTS.len()),
            15.,
            true,
            WHITE,
        );
        self.c.right(
            r.r() - 285.,
            y + 65.,
            &format!("Shuffle {}", s.shuffle),
            13.,
            false,
            MUTED,
        );
        let all = count != chat::PAINTS.len() as u32;
        self.button(
            rect(r.r() - 268., y + 48., 113., 34.),
            None,
            if all { "Select all" } else { "Clear all" },
            cmd(Cmd::ChatAllPaints(all)),
            false,
        );
        self.button(
            rect(r.r() - 147., y + 48., 147., 34.),
            None,
            "Shuffle viewers",
            cmd(Cmd::ChatShuffle),
            false,
        );
        let top = y + 92.;
        for i in 0..chat::PAINTS.len() {
            let b = rect(
                x + (i % 4) as f32 * 210.,
                top + (i / 4) as f32 * 36.,
                202.,
                32.,
            );
            let action = cmd(Cmd::ChatPaint(i));
            let checked = s.paints & (1 << i) != 0;
            self.c.round(
                b,
                if self.over(action) {
                    LIGHT
                } else if checked {
                    RAIL
                } else {
                    CARD
                },
                7.,
            );
            let box_area = rect(b.x + 12., b.cy() - 8., 16., 16.);
            self.c
                .round(box_area, if checked { ACCENT } else { LIGHT }, 4.);
            if checked {
                self.c
                    .icon(Icon::Check, box_area.cx(), box_area.cy(), 14., 0x121317);
            }
            self.hit(b, action);
        }
        ui.audience
            .chat_preview
            .borrow_mut()
            .paint(self.c, rect(x, top, 840., 288.), s, true);
        let status = if !s.names || s.effect == 0 {
            "Name effects are off. Enable names under Messages and choose who gets effects under Names."
        } else if count == 0 {
            "No effects selected. Click any effect to add it back."
        } else {
            "Each eligible viewer keeps one random effect. Choose who gets effects under Names."
        };
        self.c
            .fit_text(rect(x, y + 380., r.w, 24.), status, 13., false, MUTED);
    }

    fn name_dropdown(&mut self, ui: &Editor, row: Rect, label: &str, field: NameSetting) -> Rect {
        let area = rect(row.x + 166., row.y, row.w - 166., row.h);
        let action = cmd(Cmd::NameMenu(field));
        let expanded = ui.audience.name_menu == Some(field);
        let selected = field.selected(&ui.doc.audience.chat_style);
        self.c.text(row.x + 6., area.cy(), label, 13.5, true, WHITE);
        if expanded || self.over(action) {
            self.c.border(area, LIGHT, ACCENT);
        } else {
            self.c.round(area, LIGHT, 5.);
        }
        self.c.text(
            area.x + 13.,
            area.cy(),
            field.choices()[selected],
            13.5,
            true,
            WHITE,
        );
        self.c.icon(
            if expanded { Icon::Up } else { Icon::Down },
            area.r() - 18.,
            area.cy(),
            17.,
            ACCENT,
        );
        self.hit(area, action);
        area
    }

    fn name_choices(&mut self, field: NameSetting, area: Rect, selected: usize) {
        const ROW: f32 = 30.;
        let choices = field.choices();
        let list = rect(
            area.x,
            area.b() + 4.,
            area.w,
            8. + ROW * choices.len() as f32,
        );
        self.c.round_alpha(
            rect(list.x - 2., list.y + 2., list.w + 4., list.h + 3.),
            0,
            6.,
            82,
            false,
        );
        self.c.border(list, 0x26282e, BORDER);
        self.hit(list, cmd(Cmd::NameDismiss));
        for (i, label) in choices.iter().enumerate() {
            let option = rect(list.x + 4., list.y + 4. + ROW * i as f32, list.w - 8., ROW);
            let action = cmd(Cmd::NamePick(field, i));
            if i == selected {
                self.c.round(option, SELECTED, 4.);
                self.c
                    .icon(Icon::Check, area.r() - 18., option.cy(), 16., ACCENT);
            } else if self.over(action) || self.focus == Some(action) {
                self.c.round(option, LIGHT, 4.);
            }
            self.c.text(
                area.x + 13.,
                option.cy(),
                label,
                13.5,
                i == selected,
                if i == selected { ACCENT } else { WHITE },
            );
            self.hit(option, action);
        }
    }

    fn chat_designer(&mut self, ui: &Editor, r: Rect) {
        use audience::chat::{self, Control::*};
        let s = &ui.doc.audience.chat_style;
        let section = ui.audience.chat_section;
        let x = r.x;
        let y = r.y;
        self.segments(
            rect(x, y, r.w, 36.),
            &[
                "Appearance",
                "Layout",
                "Names",
                "Effects",
                "Messages",
                "Motion",
                "Filtering",
                "Import link",
            ],
            section,
            |i| cmd(Cmd::ChatSection(i)),
        );
        if section == 3 {
            self.chat_effects(ui, r);
            return;
        }
        let row = |i: usize| rect(x, y + 47. + i as f32 * 40., 402., 35.);
        let choice = |v: &mut Self, i, label: &str, value: &str, field| {
            let b = row(i);
            v.c.text(x + 6., b.cy(), label, 13.5, true, WHITE);
            let area = rect(x + 166., b.y, b.w - 166., b.h);
            v.c.round(area, LIGHT, 5.);
            v.small(
                area.x + 18.,
                b.cy(),
                Icon::Down,
                cmd(Cmd::ChatAdjust(field, -1)),
                ACCENT,
            );
            v.small(
                area.r() - 18.,
                b.cy(),
                Icon::Up,
                cmd(Cmd::ChatAdjust(field, 1)),
                ACCENT,
            );
            v.c.centre(
                rect(area.x + 36., area.y, area.w - 72., b.h),
                value,
                13.5,
                false,
                WHITE,
            );
        };
        let toggle = |v: &mut Self, i, label: &str, value, field| {
            v.switch(row(i), label, value, cmd(Cmd::ChatAdjust(field, 1)), true)
        };
        let colour = |v: &mut Self, i, label: &str, k: usize| {
            let b = row(i);
            let ink = s.colours[k];
            let a = cmd(Cmd::ChatColour(k));
            v.c.text(x + 6., b.cy(), label, 13.5, true, WHITE);
            let area = rect(x + 166., b.y, b.w - 166., b.h);
            v.button(area, None, &format!("#{ink:06X}"), a, false);
            v.c.round(rect(area.x + 10., area.y + 7., 28., 21.), ink, 3.);
            v.c.icon(Icon::Edit, area.r() - 18., area.cy(), 15., MUTED);
        };
        let hint = |v: &mut Self, i, text: &str| v.c.fit_text(row(i), text, 13., false, MUTED);
        match section {
            0 => {
                choice(
                    self,
                    0,
                    "Text size",
                    ["Small · 20 px", "Medium · 34 px", "Large · 48 px"][s.size],
                    Size,
                );
                choice(self, 1, "Font", chat::FONTS[s.font], Font);
                self.c
                    .text(x + 6., row(2).cy(), "Custom font", 13.5, true, WHITE);
                let name = s
                    .custom_font
                    .as_ref()
                    .and_then(|p| p.file_name()?.to_str())
                    .unwrap_or("Choose TTF or OTF");
                self.button(
                    rect(x + 166., row(2).y, 236., 35.),
                    Some(Icon::Folder),
                    name,
                    cmd(Cmd::ChatFont),
                    false,
                );
                choice(self, 3, "Text weight", chat::WEIGHTS[s.weight], Weight);
                choice(self, 4, "Text stroke", chat::STROKES[s.stroke], Stroke);
                choice(self, 5, "Text shadow", chat::SHADOWS[s.shadow], Shadow);
                colour(self, 6, "Message colour", 0);
                choice(
                    self,
                    7,
                    "Platform indicator",
                    chat::INDICATORS[s.indicator],
                    Indicator,
                );
            }
            1 => {
                choice(self, 0, "Chat scale", &format!("{}%", s.scale), Scale);
                choice(
                    self,
                    1,
                    "Emote scale",
                    &format!("{}%", s.emote_scale),
                    EmoteScale,
                );
                choice(self, 2, "Line height", chat::SPACING[s.spacing], Spacing);
                choice(self, 3, "Message limit", &s.messages.to_string(), Messages);
                toggle(self, 4, "Centre lines", s.centre, Centre);
                toggle(self, 5, "Newest message first", s.reverse, Reverse);
                colour(
                    self,
                    6,
                    if s.glass { "Glass tint" } else { "Background" },
                    4,
                );
                choice(
                    self,
                    7,
                    if s.glass {
                        "Glass strength"
                    } else {
                        "Background opacity"
                    },
                    &format!("{}%", if s.glass { s.glass_opacity } else { s.opacity }),
                    if s.glass { GlassOpacity } else { Opacity },
                );
            }
            2 => {
                let mut menu = None;
                for (i, (field, label)) in [
                    (NameSetting::Effect, "Animated names"),
                    (NameSetting::Speed, "Effect speed"),
                    (NameSetting::Glow, "Name glow"),
                ]
                .into_iter()
                .enumerate()
                {
                    let area = self.name_dropdown(ui, row(i), label, field);
                    if ui.audience.name_menu == Some(field) {
                        menu = Some((field, area));
                    }
                }
                colour(self, 3, "Silk wave base", 2);
                colour(self, 4, "Silk wave highlight", 3);
                toggle(self, 5, "Brighten dark chat colours", s.readable, Readable);
                toggle(self, 6, "One colour for regular names", s.uniform, Uniform);
                colour(self, 7, "Regular name", 1);
                // Place list hits last so covered controls never receive the click.
                if let Some((field, area)) = menu {
                    self.name_choices(field, area, field.selected(s));
                }
            }
            4 => {
                toggle(self, 0, "Animate messages", s.animate, Animate);
                let timeout = chat::LIFETIMES[s.lifetime];
                choice(
                    self,
                    1,
                    "Hide after",
                    &if timeout == 0 {
                        "Never".into()
                    } else {
                        format!("{timeout} seconds")
                    },
                    Lifetime,
                );
                toggle(self, 2, "Show names", s.names, Names);
                toggle(self, 3, "Colon after names", s.colon, Colon);
                toggle(self, 4, "Role badges", s.badges, Badges);
                toggle(self, 5, "Twitch emotes", s.emotes, Emotes);
                toggle(
                    self,
                    6,
                    "Show commands starting with ! or /",
                    s.commands,
                    Commands,
                );
                toggle(self, 7, "Show common chat bots", s.bots, Bots);
            }
            5 => {
                use chat::{Direction as D, MessageEffect as M};
                toggle(self, 0, "Animate messages", s.animate, Animate);
                if s.animate {
                    let effects = [M::SlideFade, M::Slide, M::Fade, M::Pop, M::Off];
                    let directions = [D::Auto, D::Left, D::Right, D::Top, D::Bottom];
                    for (i, label, side, effect, direction) in [
                        (1, "Entrance", "From", s.entrance, s.from),
                        (4, "Exit", "To", s.exit, s.to),
                    ] {
                        self.c.text(x + 6., row(i).cy(), label, 14., true, WHITE);
                        self.segments(
                            row(i + 1),
                            &["Slide + fade", "Slide", "Fade", "Pop", "Off"],
                            effects.iter().position(|&e| e == effect).unwrap(),
                            |n| {
                                cmd(Cmd::ChatAdjust(
                                    if i == 1 {
                                        Entrance(effects[n])
                                    } else {
                                        Exit(effects[n])
                                    },
                                    1,
                                ))
                            },
                        );
                        if effect.slides() {
                            let b = row(i + 2);
                            self.c.text(x + 6., b.cy(), side, 13., false, MUTED);
                            self.segments(
                                rect(x + 54., b.y, b.w - 54., b.h),
                                &["Auto", "Left", "Right", "Top", "Bottom"],
                                directions.iter().position(|&d| d == direction).unwrap(),
                                |n| {
                                    cmd(Cmd::ChatAdjust(
                                        if i == 1 {
                                            From(directions[n])
                                        } else {
                                            To(directions[n])
                                        },
                                        1,
                                    ))
                                },
                            );
                        }
                    }
                    self.button(
                        row(7),
                        Some(Icon::Replay),
                        "Replay animation",
                        cmd(Cmd::ChatReplay),
                        true,
                    );
                } else {
                    hint(
                        self,
                        1,
                        "Turn on motion to choose entrance and exit styles.",
                    );
                }
            }
            6 => {
                choice(self, 0, "Platform", chat::PLATFORMS[s.platform], Platform);
                toggle(
                    self,
                    1,
                    "Subscribers and members only",
                    s.supporters_only,
                    Supporters,
                );
                hint(self, 2, "Hide these names, separated by commas");
                self.field(row(3), Field::Name);
                hint(
                    self,
                    4,
                    "Show only these names, or leave blank for everyone",
                );
                self.field(row(5), Field::Server);
                self.button(
                    row(6),
                    None,
                    "Apply name filters",
                    cmd(Cmd::SaveFilters),
                    false,
                );
                self.switch(
                    row(7),
                    "Allow combined overlays on Twitch simulcasts",
                    ui.doc.audience.overlay.simulcast,
                    cmd(Cmd::Simulcast),
                    true,
                );
            }
            _ => {
                self.c
                    .text(x + 5., row(0).cy(), "Cyan Chat v2", 16., true, WHITE);
                hint(
                    self,
                    1,
                    "Paste a chat.johnnycyan.com/v2/ link to apply its style.",
                );
                self.field(row(2), Field::Name);
                self.button(
                    row(3),
                    None,
                    "Import appearance",
                    cmd(Cmd::ChatImport),
                    true,
                );
                hint(self, 4, "The link stays on this PC and isn't saved.");
                hint(
                    self,
                    5,
                    "Connections, filters and voice commands aren't imported.",
                );
                hint(self, 6, "Choose Accounts to connect Twitch and YouTube.");
            }
        }
        let left = x + 428.;
        let w = r.r() - left;
        self.c.text(left, y + 62., "Sample chat", 15., true, WHITE);
        self.switch(
            rect(r.r() - 112., y + 44., 112., 36.),
            "Glass",
            s.glass,
            cmd(Cmd::ChatAdjust(Glass, 1)),
            true,
        );
        let stage = rect(
            left,
            y + 84.,
            w,
            w * chat::HEIGHT as f32 / chat::WIDTH as f32,
        );
        self.c.fill(stage, 0x121317);
        ui.audience
            .chat_preview
            .borrow_mut()
            .paint(self.c, stage, s, false);
        let btn = |i: f32| rect(left + i * (w + 8.) / 2., y + 337., (w - 8.) / 2., 35.);
        self.button(
            btn(0.),
            None,
            "Reset chat style",
            cmd(Cmd::ChatReset),
            false,
        );
        if ui.live.is_none() && ui.doc.audience_options().chat {
            self.button(
                btn(1.),
                Some(Icon::Chat),
                "Simulate on canvas",
                Action::Simulate,
                true,
            );
        } else {
            self.button(
                btn(1.),
                Some(Icon::Chat),
                "Open chat",
                tab(Tab::Chat),
                false,
            );
        }
        let status = if !ui.message.is_empty() {
            ui.message.as_str()
        } else if section == 2 {
            "Glow follows the colours of animated names. Choose your favourites under Effects."
        } else if section == 5 {
            "Auto follows the message order. Exit applies when a message times out or leaves a full overlay."
        } else if !ui.doc.audience_options().chat {
            "Add or show a Chat overlay under Sources to use this style."
        } else if audience::simulcast(&ui.doc) && !ui.doc.audience.overlay.simulcast {
            "Combined overlays are private. See Filtering for simulcasts."
        } else {
            "Style changes apply to all chat overlays and save automatically."
        };
        self.c.fit_text(
            rect(x, y + 380., r.w, 24.),
            status,
            13.,
            false,
            if ui.error { RED } else { MUTED },
        );
    }
}
