use super::*;
mod chat;

use crate::{
    audience::{
        controls::{Control, Moderation, TIKTOK_FILTER},
        Line, Tab, ORIGINS, TIKTOK_CHAT,
    },
    panels::Panel,
};

fn timestamp(line: &Line, twelve_hour: bool) -> String {
    local_time(line.received, twelve_hour, false)
}

pub(super) fn clock(at: std::time::Instant, seconds: bool) -> String {
    local_time(at, false, seconds)
}

fn local_time(at: std::time::Instant, twelve_hour: bool, seconds: bool) -> String {
    #[cfg(windows)]
    let now = {
        let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        u64::from(time.wHour) * 3600 + u64::from(time.wMinute) * 60 + u64::from(time.wSecond)
    };
    #[cfg(not(windows))]
    let now = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs();
    let t = (now + 86400 - at.elapsed().as_secs() % 86400) % 86400;
    let hour = t / 3600;
    let minute = t / 60 % 60;
    if twelve_hour {
        let suffix = if hour < 12 { "am" } else { "pm" };
        format!("{:02}:{minute:02} {suffix}", (hour + 11) % 12 + 1)
    } else if seconds {
        format!("{hour:02}:{minute:02}:{:02}", t % 60)
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

fn wrap<'a>(c: &Canvas, mut text: &'a str, width: f32) -> Vec<&'a str> {
    let mut rows = Vec::new();
    while !text.is_empty() {
        let mut space = 0;
        let mut used = 0.;
        let mut end = text.len();
        for (i, ch) in text.char_indices() {
            used += c.measure(ch.encode_utf8(&mut [0; 4]), 14., false);
            if ch.is_whitespace() {
                space = i
            }
            if used > width && i > 0 {
                end = if space > 0 { space } else { i };
                break;
            }
        }
        rows.push(&text[..end]);
        text = text[end..].trim_start();
    }
    rows
}

impl View<'_> {
    pub(super) fn feed_window(&mut self, ui: &mut Editor, panel: Panel, r: Rect) {
        let index = panel.feed().unwrap();
        let action = |control| Action::FeedControl(panel, control);
        let sim = ui.simulation.is_some();
        let view = &mut ui.audience.feeds[index];
        view.sync(sim);
        let filter = match panel {
            Panel::Chat => view.filter,
            Panel::Twitch => 1,
            Panel::YouTube => 2,
            _ => 3,
        };
        let events = filter == 3;
        let (x, w) = (r.x + 6., r.w - 12.);
        let mut top = r.y + 30.;
        if panel == Panel::Chat {
            self.chat_tabs(
                rect(r.x + 1., top, r.w - 2., 35.),
                filter,
                ui.can_edit_sources(),
            );
            top += 35.;
        }
        // Copy only references under the listener lock, never render under it.
        let (lines, tiktok_status) = ui
            .with_feed(|b| {
                let list = if events { &b.alerts } else { &b.chat };
                let lines = list
                    .iter()
                    .rev()
                    .filter(|l| match filter {
                        1 => l.source == 0,
                        2 => matches!(l.source, 1 | 2),
                        TIKTOK_FILTER => l.source == TIKTOK_CHAT,
                        _ => true,
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                (lines, b.channels[TIKTOK_CHAT].status)
            })
            .unwrap_or_default();
        let view = &mut ui.audience.feeds[index];
        view.offset = view.offset.min(lines.len().saturating_sub(1));
        if view
            .selected
            .as_ref()
            .is_some_and(|s| !lines.iter().any(|l| std::sync::Arc::ptr_eq(s, l)))
        {
            view.reset_selection();
        }
        let status = if sim {
            "Simulation"
        } else if filter == TIKTOK_FILTER {
            if ui.doc.audience.tiktok.enabled() {
                tiktok_status
            } else {
                "TikTok off"
            }
        } else if filter == 0 && ui.doc.audience.tiktok.enabled() {
            "Multi chat"
        } else if ui.doc.audience.streamerbot.is_some() {
            "Streamer.bot"
        } else if ui.live.is_some() {
            "Live"
        } else {
            "Direct"
        };
        // Keep the connection and navigation controls out of the conversation.
        let mut bottom = r.b() - 3.;
        let tools = if events {
            top += 30.;
            top - 27.
        } else {
            bottom -= 26.;
            bottom
        };
        self.c
            .dot(x + 6., tools + 12., 3., if sim { ACCENT } else { MINT });
        let mut right = r.r() - 6.;
        for (delta, icon) in [(-3, Icon::Down), (3, Icon::Up)] {
            if (delta < 0 && view.offset == 0) || (delta > 0 && view.offset + 1 >= lines.len()) {
                continue;
            }
            right -= 22.;
            let a = action(Control::Scroll(delta));
            self.c.icon(
                icon,
                right + 11.,
                tools + 12.,
                15.,
                if self.over(a) { ACCENT } else { MUTED },
            );
            self.hit(rect(right, tools, 22., 24.), a);
        }
        if ui.live.is_none() {
            let (label, a) = if sim {
                if events {
                    ("Next alert", Action::Sample(Feed::Alerts))
                } else {
                    ("New chat", Action::Sample(Feed::Chat))
                }
            } else if filter == TIKTOK_FILTER {
                ("Set up", Action::Open(Page::Audience(Tab::TikTok)))
            } else if events {
                ("Test events", Action::Simulate)
            } else {
                ("Accounts", Action::Open(Page::Audience(Tab::Accounts)))
            };
            right -= 71.;
            let slot = rect(right, tools, 71., 24.);
            self.c.centre(
                slot,
                label,
                11.5,
                true,
                if self.over(a) { WHITE } else { ACCENT },
            );
            self.hit(slot, a);
        }
        self.c.fit_text(
            rect(x + 15., tools, right - x - 15., 24.),
            status,
            11.5,
            false,
            MUTED,
        );
        if let Some(selected) = view.selected.as_ref() {
            bottom -= 98.;
            let label = if let Some(mode) = view.confirm {
                format!("{} {}?", mode.label(), selected.name)
            } else {
                format!("{}  ·  {}", ORIGINS[selected.source], selected.name)
            };
            self.c.round(rect(x, bottom, w, 98.), RAIL, 5.);
            self.c.fit_text(
                rect(x + 7., bottom + 2., w - 38., 26.),
                &label,
                14.,
                true,
                WHITE,
            );
            if let Some(mode) = view.confirm {
                self.c.fit_text(
                    rect(x + 7., bottom + 26., w - 14., 26.),
                    if sim {
                        "Simulation only"
                    } else {
                        ORIGINS[selected.source]
                    },
                    13.,
                    true,
                    MUTED,
                );
                self.button(
                    rect(x + 4., bottom + 58., w / 2. - 6., 32.),
                    None,
                    "Cancel",
                    action(Control::Cancel),
                    false,
                );
                self.button(
                    rect(x + w / 2. + 2., bottom + 58., w / 2. - 6., 32.),
                    None,
                    mode.label(),
                    action(Control::Confirm),
                    true,
                );
            } else {
                self.hit(rect(x + w - 30., bottom, 30., 28.), action(Control::Cancel));
                self.c
                    .icon(Icon::Close, x + w - 15., bottom + 14., 14., MUTED);
                for (i, mode) in [
                    Moderation::Delete,
                    Moderation::Ban,
                    Moderation::Timeout(60),
                    Moderation::Timeout(600),
                ]
                .into_iter()
                .enumerate()
                {
                    let slot = rect(
                        x + 4. + (i % 2) as f32 * w / 2.,
                        bottom + 30. + 32. * (i / 2) as f32,
                        w / 2. - 8.,
                        28.,
                    );
                    self.button(
                        slot,
                        None,
                        mode.label(),
                        action(Control::Choose(mode)),
                        false,
                    );
                }
            }
        } else if filter == TIKTOK_FILTER {
            bottom -= 26.;
            self.c.centre(
                rect(x, bottom, w, 24.),
                "TikTok chat is read-only",
                12.,
                false,
                MUTED,
            );
        } else if !events {
            if filter == 1 {
                view.destination = 0
            }
            if filter == 2 && view.destination == 0 {
                view.destination = 1
            }
            bottom -= 40.;
            self.chat_input(
                panel,
                rect(x, bottom + 3., w, 34.),
                view.destination,
                filter != 1,
            );
        }
        if !view.notice.is_empty() {
            bottom -= 24.;
            self.c
                .fit_text(rect(x, bottom, w, 22.), &view.notice, 12., true, ACCENT);
        }
        if lines.is_empty() && bottom - top >= 80. {
            let y = (top + bottom) / 2.;
            self.c.icon(
                if events { Icon::Heart } else { Icon::Chat },
                r.cx(),
                y - 25.,
                26.,
                MUTED,
            );
            self.c.centre(
                rect(x, y - 5., w, 22.),
                if events {
                    "No events yet"
                } else {
                    "No messages yet"
                },
                14.,
                true,
                WHITE,
            );
            let hint = if sim {
                "Waiting for samples…"
            } else if filter == TIKTOK_FILTER && !ui.doc.audience.tiktok.enabled() {
                "Set up TikTok while idle"
            } else if filter == TIKTOK_FILTER && ui.doc.audience.tiktok.username().is_some() {
                "Waiting for LIVE comments"
            } else if filter == TIKTOK_FILTER {
                "Keep TikFinity Desktop open"
            } else if !ui.doc.audience.configured() && ui.live.is_some() {
                "Connect in Accounts when idle"
            } else if !ui.doc.audience.configured() {
                "Connect in Accounts or simulate"
            } else {
                "Waiting for activity…"
            };
            self.c
                .centre(rect(x, y + 17., w, 21.), hint, 12., false, MUTED);
        }
        let visible = lines.iter().skip(view.offset);
        if events {
            for (i, line) in visible.enumerate() {
                let room = rect(x, top, w, bottom - top);
                let Some(h) = self.event_row(line, room, i) else {
                    break;
                };
                top += h;
            }
        } else {
            let numbered = lines.iter().any(|line| line.source == 2);
            self.c.chat_type = true;
            for (i, line) in visible.enumerate() {
                let room = rect(r.x + 1., top, r.w - 2., bottom - top);
                let Some(h) = self.chat_row(ui, panel, line, room, i == 0, numbered) else {
                    break;
                };
                bottom -= h;
            }
            self.c.chat_type = false;
        }
    }

    fn event_row(&mut self, l: &Line, room: Rect, i: usize) -> Option<f32> {
        let description = format!(
            "{} on {}",
            l.alert,
            if l.source == 0 { "Twitch" } else { "YouTube" }
        );
        let width = room.w - 55.;
        let summary = wrap(self.c, &description, width);
        let message = wrap(self.c, &l.text, width);
        let h = 32. + 18. * (summary.len() + message.len()) as f32;
        if room.h < h && i != 0 || room.h < 30. {
            return None;
        }
        let h = h.min(room.h);
        let x = room.x;
        let slot = rect(x, room.y, room.w, h - 3.);
        let platform = if l.source == 0 { 0x9747ed } else { 0xed254f };
        let tint = if l.author.moderator {
            0x17342b
        } else if i.is_multiple_of(2) {
            0x16181d
        } else {
            0x1e2026
        };
        self.c.round(slot, tint, 7.);
        self.c.dot(x + 21., slot.cy(), 14., platform);
        if matches!(l.kind, 4 | 9) {
            self.c.centre(
                rect(x + 7., slot.cy() - 12., 28., 24.),
                "$",
                16.,
                true,
                0xffffff,
            );
        } else {
            self.c.icon(
                if l.kind == 1 { Icon::Heart } else { Icon::Plus },
                x + 21.,
                slot.cy(),
                17.,
                0xffffff,
            )
        }
        let start = x + 43.;
        let role = if l.author.owner {
            "Host  "
        } else if l.author.moderator {
            "Mod  "
        } else if l.author.supporter {
            "Sub  "
        } else {
            ""
        };
        self.c.fit_text(
            rect(start, slot.y + 2., slot.r() - start - 54., 24.),
            &format!("{role}{}", l.name),
            14.,
            true,
            WHITE,
        );
        self.c.right(
            slot.r() - 8.,
            slot.y + 14.,
            &timestamp(l, false),
            11.5,
            false,
            MUTED,
        );
        let summary_ink = if matches!(l.kind, 4 | 9) {
            0xffd477
        } else {
            WHITE
        };
        let rows = summary
            .iter()
            .map(|text| (text, summary_ink))
            .chain(message.iter().map(|text| (text, MUTED)));
        for (j, (text, ink)) in rows.enumerate() {
            let y = slot.y + 24. + 18. * j as f32;
            if y + 17. > slot.b() {
                break;
            }
            self.c.fit_text(
                rect(start, y, slot.r() - start - 7., 18.),
                text,
                14.,
                false,
                ink,
            );
        }
        Some(h)
    }
}
