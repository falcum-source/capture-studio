use super::*;
use crate::{
    audience::{
        controls::{Control, Moderation},
        Tab, ORIGINS,
    },
    panels::Panel,
};

pub(super) fn clock(at: std::time::Instant, seconds: bool) -> String {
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
    if seconds {
        format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
    } else {
        format!("{:02}:{:02}", t / 3600, t / 60 % 60)
    }
}

fn wrap<'a>(c: &Canvas, mut text: &'a str, width: f32) -> Vec<&'a str> {
    let mut rows = Vec::new();
    while !text.is_empty() && rows.len() < 7 {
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
    if !text.is_empty() {
        rows.push(text)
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
        let mut top = r.y + 34.;
        if panel == Panel::Chat {
            let unit = w / 4.;
            for (i, label) in ["All", "Twitch", "YouTube", "Events"]
                .into_iter()
                .enumerate()
            {
                let tab = rect(x + unit * i as f32, top, unit, 25.);
                let a = action(Control::Filter(i));
                self.c.centre(
                    tab,
                    label,
                    12.,
                    i == filter,
                    if i == filter || self.over(a) {
                        WHITE
                    } else {
                        MUTED
                    },
                );
                if i == filter {
                    self.c
                        .fill(rect(tab.x + 3., tab.b() - 2., tab.w - 6., 2.), ACCENT)
                }
                self.hit(tab, a);
            }
            top += 28.;
        }
        // Copy only references under the listener lock, never render under it.
        let lines = ui
            .with_feed(|b| {
                let list = if events { &b.alerts } else { &b.chat };
                list.iter()
                    .rev()
                    .filter(|l| match filter {
                        1 => l.source == 0,
                        2 => l.source != 0,
                        _ => true,
                    })
                    .cloned()
                    .collect::<Vec<_>>()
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
        } else if ui.doc.audience.streamerbot.is_some() {
            "Streamer.bot"
        } else if ui.live.is_some() {
            "Live"
        } else {
            "Direct"
        };
        self.c
            .dot(x + 6., top + 12., 3., if sim { ACCENT } else { MINT });
        self.c.text(
            x + 15.,
            top + 12.,
            status,
            12.,
            true,
            if sim { ACCENT } else { MUTED },
        );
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
                top + 12.,
                15.,
                if self.over(a) { ACCENT } else { MUTED },
            );
            self.hit(rect(right, top, 22., 24.), a);
        }
        if ui.live.is_none() {
            let (label, a) = if sim {
                if events {
                    ("Next alert", Action::Sample(Feed::Alerts))
                } else {
                    ("New chat", Action::Sample(Feed::Chat))
                }
            } else if events {
                ("Test events", Action::Simulate)
            } else {
                ("Accounts", Action::Open(Page::Audience(Tab::Accounts)))
            };
            let slot = rect(right - 71., top, 71., 24.);
            self.c.centre(
                slot,
                label,
                11.5,
                true,
                if self.over(a) { WHITE } else { ACCENT },
            );
            self.hit(slot, a);
        }
        top += 28.;
        let mut bottom = r.b() - 6.;
        if let Some(selected) = view.selected.as_ref() {
            bottom -= 98.;
            let label = if let Some(mode) = view.confirm {
                format!("{} {}?", mode.label(), selected.name)
            } else {
                format!("{}  ·  {}", ORIGINS[selected.source], selected.name)
            };
            self.c.round(rect(x, bottom, w, 98.), RAIL, 5.);
            self.c.fit_text(
                rect(x + 7., bottom + 2., w - 14., 26.),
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
        } else if !events {
            if filter == 1 {
                view.destination = 0
            }
            if filter == 2 && view.destination == 0 {
                view.destination = 1
            }
            bottom -= 36.;
            let dest = rect(x, bottom, 78., 32.);
            if filter != 1 {
                self.hit(dest, action(Control::Destination))
            }
            self.c.round(dest, LIGHT, 5.);
            self.c.centre(
                dest,
                ORIGINS[view.destination],
                12.,
                true,
                if view.destination == 0 {
                    0xc19aff
                } else {
                    0xff858e
                },
            );
            let input = rect(x + 82., bottom, w - 82., 32.);
            self.c.border(input, BASE, BORDER);
            self.c.fit_text(
                rect(input.x + 7., input.y, input.w - 12., input.h),
                "Send a message…",
                13.,
                false,
                MUTED,
            );
            self.hit(input, action(Control::Compose));
        }
        if !view.notice.is_empty() {
            bottom -= 24.;
            self.c
                .fit_text(rect(x, bottom, w, 22.), &view.notice, 12., true, ACCENT);
        }
        if lines.is_empty() {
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
            } else if !ui.doc.audience.configured() {
                "Connect in Accounts or simulate"
            } else {
                "Waiting for activity…"
            };
            self.c
                .centre(rect(x, y + 17., w, 21.), hint, 12., false, MUTED);
        }
        for (i, l) in lines.iter().skip(view.offset).enumerate() {
            let description;
            let body = if events {
                description = format!(
                    "{} on {}",
                    l.alert,
                    if l.source == 0 { "Twitch" } else { "YouTube" }
                );
                &description
            } else {
                &l.text
            };
            let rows = wrap(self.c, body, w - if events { 55. } else { 18. });
            let h = 32. + 18. * rows.len() as f32;
            if bottom - top < h && i != 0 {
                break;
            }
            let h = h.min(bottom - top);
            if h < 30. {
                break;
            }
            let slot = rect(x, if events { top } else { bottom - h }, w, h - 3.);
            let platform = if l.source == 0 { 0x9747ed } else { 0xed254f };
            let select = action(Control::Select(l.key()));
            let tint = if self.over(select) {
                LIGHT
            } else if l.author.moderator {
                0x17342b
            } else if i % 2 == 0 {
                0x16181d
            } else {
                0x1e2026
            };
            self.c.round(slot, tint, if events { 7. } else { 3. });
            let mut start;
            if events {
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
                start = x + 43.;
            } else {
                self.c
                    .round(rect(x + 6., slot.y + 6., 22., 16.), platform, 4.);
                self.c.centre(
                    rect(x + 6., slot.y + 6., 22., 16.),
                    ["T", "Y1", "Y2"][l.source],
                    11.,
                    true,
                    0xffffff,
                );
                start = x + 34.;
                if l.moderatable() {
                    self.hit(slot, select)
                }
            }
            let role = if l.author.owner {
                "Host  "
            } else if l.author.moderator {
                "Mod  "
            } else if l.author.supporter {
                "Sub  "
            } else {
                ""
            };
            let name = format!("{role}{}", l.name);
            self.c.fit_text(
                rect(start, slot.y + 2., slot.r() - start - 54., 24.),
                &name,
                14.,
                true,
                if events {
                    WHITE
                } else {
                    ui.doc.audience.chat_style.name_colour(l)
                },
            );
            self.c.right(
                slot.r() - 8.,
                slot.y + 14.,
                &clock(l.received, false),
                11.5,
                false,
                MUTED,
            );
            if !events {
                start = x + 9.
            }
            for (j, text) in rows.iter().enumerate() {
                let y = slot.y + 24. + 18. * j as f32;
                if y + 17. > slot.b() {
                    break;
                }
                self.c.fit_text(
                    rect(start, y, slot.r() - start - 7., 18.),
                    text,
                    14.,
                    false,
                    if events && matches!(l.kind, 4 | 9) {
                        0xffd477
                    } else {
                        WHITE
                    },
                );
            }
            if events {
                top += h
            } else {
                bottom -= h
            }
        }
    }
}
