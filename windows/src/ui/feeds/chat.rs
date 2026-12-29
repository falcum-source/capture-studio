//! Private chat is one continuous surface. Only the text and badges are
//! painted over the panel, so the editor's backdrop remains visible.
use super::*;

struct Word<'a> {
    x: f32,
    row: usize,
    text: &'a str,
    image: Option<&'a tiny_skia::Pixmap>,
}

// Reserve space for the author only on the first line. Break words only when
// they cannot fit on a whole line (for example a URL or unspaced chat).
fn words<'a>(
    c: &Canvas,
    ui: &'a Editor,
    line: &'a Line,
    mut x: f32,
    width: f32,
    size: f32,
) -> Vec<Word<'a>> {
    let mut result = Vec::new();
    let mut row = 0;
    let gap = c.measure(" ", size, false);
    for token in line.text.split_whitespace() {
        let image = line
            .emotes
            .iter()
            .find(|(code, _)| code == token)
            .filter(|_| ui.doc.audience.chat_style.emotes)
            .and_then(|(_, id)| ui.feed_emote(id));
        let advance = if image.is_some() {
            size * 1.25
        } else {
            c.measure(token, size, false)
        };
        if x > 0. && x + advance > width {
            row += 1;
            x = 0.;
        }
        let mut start = 0;
        if advance > width {
            let mut used = 0.;
            for (i, ch) in token.char_indices() {
                let w = c.measure(ch.encode_utf8(&mut [0; 4]), size, false);
                if used + w > width && i > start {
                    result.push(Word {
                        x,
                        row,
                        text: &token[start..i],
                        image: None,
                    });
                    row += 1;
                    start = i;
                    used = 0.;
                }
                used += w;
            }
        }
        result.push(Word {
            x,
            row,
            text: &token[start..],
            image,
        });
        x += if start == 0 {
            advance
        } else {
            c.measure(&token[start..], size, false)
        } + gap;
    }
    result
}

fn badge(line: &Line) -> Option<(Icon, Ink)> {
    let author = &line.author;
    if author.owner {
        Some((Icon::Camera, 0xe6344c))
    } else if author.moderator {
        Some((Icon::Sword, 0x04ab60))
    } else if author.vip {
        Some((Icon::Heart, 0xed419d))
    } else if author.supporter {
        Some((
            Icon::Star,
            if line.source == 0 { 0x8048d0 } else { 0x21aa71 },
        ))
    } else if author.prime {
        Some((Icon::Crown, 0x6041b8))
    } else {
        None
    }
}

impl View<'_> {
    pub(super) fn chat_tabs(&mut self, r: Rect, filter: usize, idle: bool) {
        let labels = ["All", "Twitch", "YouTube", "TikTok", "Events"];
        let filters = [0, 1, 2, TIKTOK_FILTER, 3];
        let icons = [
            Icon::Chat,
            Icon::Twitch,
            Icon::YouTube,
            Icon::Mobile,
            Icon::Star,
        ];
        let available = r.w - if idle { 30. } else { 0. };
        let size = (available / 21.).clamp(8., 12.5);
        let widths = labels.map(|label| self.c.measure(label, size, true));
        let spare = available - widths.iter().sum::<f32>();
        let icon = if spare >= 130. { 19. } else { 0. };
        let padding = (spare / labels.len() as f32 - icon).min(24.);
        let mut x = r.x;
        self.c.fill(rect(r.x, r.b() - 1., r.w, 1.), BORDER);
        for (i, label) in labels.into_iter().enumerate() {
            let w = widths[i] + icon + padding;
            let tab = rect(x, r.y, w, r.h);
            let a = Action::FeedControl(Panel::Chat, Control::Filter(filters[i]));
            let ink = if filters[i] == filter || self.over(a) {
                WHITE
            } else {
                MUTED
            };
            if icon > 0. && filters[i] == TIKTOK_FILTER {
                self.service_icon(x + padding / 2. + 7., r.cy(), TIKTOK, 16.);
            } else if icon > 0. {
                self.c
                    .icon(icons[i], x + padding / 2. + 7., r.cy(), 14., ink);
            }
            self.c
                .text(x + padding / 2. + icon, r.cy(), label, size, true, ink);
            if filters[i] == filter {
                self.c.fill(rect(x, r.b() - 2., w, 2.), WHITE);
            }
            self.hit(tab, a);
            x += w;
        }
        if idle {
            self.small(
                r.r() - 15.,
                r.cy(),
                Icon::Settings,
                Action::Open(Page::Appearance),
                MUTED,
            );
        }
    }

    pub(super) fn chat_input(&mut self, panel: Panel, r: Rect, dest: usize, switchable: bool) {
        let compose = Action::FeedControl(panel, Control::Compose);
        let switch = Action::FeedControl(panel, Control::Destination);
        let colour = if self.over(compose) { MUTED } else { 0x43454b };
        self.c.border(r, 0x17181c, colour);
        let label = ORIGINS[dest];
        let name_w = self.c.measure(label, 12., true);
        let show_label = r.w >= 250.;
        let w =
            34. + if show_label {
                name_w + 5.
            } else if dest != 0 {
                10.
            } else {
                0.
            } + if switchable { 13. } else { 0. };
        let target = rect(r.r() - w, r.y, w, r.h);
        let input = rect(r.x, r.y, target.x - r.x, r.h);
        self.c.fit_text(
            rect(input.x + 10., input.y, input.w - 16., r.h),
            "Send a message…",
            12.5,
            false,
            MUTED,
        );
        self.hit(input, compose);
        self.c.fill(rect(target.x, r.y + 6., 1., r.h - 12.), BORDER);
        let (icon, ink) = if dest == 0 {
            (Icon::Twitch, 0x9146ff)
        } else {
            (Icon::YouTube, 0xff253d)
        };
        self.c.icon(icon, target.x + 17., r.cy(), 16., ink);
        let text = if show_label {
            label
        } else {
            ["", "1", "2"][dest]
        };
        self.c.text(target.x + 29., r.cy(), text, 12., true, WHITE);
        if switchable {
            self.c.icon(
                Icon::Down,
                target.r() - 12.,
                r.cy(),
                15.,
                if self.over(switch) { WHITE } else { MUTED },
            );
            self.hit(target, switch);
        }
    }

    pub(super) fn chat_row(
        &mut self,
        ui: &Editor,
        panel: Panel,
        line: &Line,
        room: Rect,
        newest: bool,
        numbered: bool,
    ) -> Option<f32> {
        let style = &ui.doc.audience.chat_style;
        let size = (room.w / 60. + 10.).clamp(14., 22.).round();
        let leading = (size * 1.4).ceil();
        let pad = (size * 0.32).round();
        let margin = (size * 0.65).round();
        let available = ((room.h - 2. * pad) / leading).floor() as usize;
        if available == 0 {
            return None;
        }
        let time = timestamp(line, room.w >= 430.);
        let time_size = (size * 0.83).round();
        let time_w = self.c.measure("00:00", time_size, false)
            + if room.w >= 430. {
                self.c.measure(" pm", time_size, false)
            } else {
                0.
            };
        let avatar = (size * 1.25).round();
        let badge = badge(line);
        let badge_w = if badge.is_some() { size + 4. } else { 0. };
        let left = room.x + margin;
        let icon_x = left + time_w + 7.;
        let name_x = icon_x + badge_w + avatar + 6.;
        let right = room.r() - margin;
        let separator = self.c.measure(": ", size, false);
        let name_w = self
            .c
            .measure(&line.name, size, true)
            .min(right - name_x - separator);
        let wrap_x = icon_x;
        let body = words(
            self.c,
            ui,
            line,
            name_x + name_w + separator - wrap_x,
            right - wrap_x,
            size,
        );
        let rows = body.last().map_or(1, |word| word.row + 1);
        if !newest && rows > available {
            return None;
        }
        let h = leading * rows.min(available) as f32 + 2. * pad;
        let area = rect(room.x, room.b() - h, room.w, h);
        if line.moderatable() {
            let action = Action::FeedControl(panel, Control::Select(line.key()));
            let selected = ui.audience.feeds[panel.feed().unwrap()].selected.as_deref();
            if selected.is_some_and(|s| std::ptr::eq(s, line)) {
                self.c.tint(area, ACCENT, 30);
            } else if self.over(action) {
                self.c.tint(area, WHITE, 17);
            }
            self.hit(area, action);
        }

        let y = area.y + pad + leading / 2.;
        self.c
            .right(icon_x - 7., y, &time, time_size, false, 0xa2a5af);
        if let Some((icon, color)) = badge {
            self.c
                .round(rect(icon_x, y - size / 2., size, size), color, 3.);
            self.c
                .icon(icon, icon_x + size / 2., y, size * 0.9, 0xffffff);
        }
        let name = style.name_colour(line);
        let cx = icon_x + badge_w + avatar / 2.;
        self.c.dot(cx, y, avatar / 2., mix(name, 0, 55));
        if let Some(initial) = line.name.chars().next() {
            self.c.centre(
                rect(cx - avatar / 2., y - avatar / 2., avatar, avatar),
                initial.encode_utf8(&mut [0; 4]),
                size * 0.65,
                true,
                WHITE,
            );
        }
        // Keep the source visible in the combined feed without a platform column.
        let dot = (cx + avatar * 0.36, y + avatar * 0.36);
        if numbered && matches!(line.source, 1 | 2) {
            let d = (size * 0.68).max(10.);
            self.c.dot(dot.0, dot.1, d / 2., 0xc92236);
            self.c.centre(
                rect(dot.0 - d / 2., dot.1 - d / 2., d, d),
                ["", "1", "2"][line.source],
                d * 0.76,
                true,
                0xffffff,
            );
        } else if panel == Panel::Chat && ui.audience.feeds[0].filter == 0 {
            let colour = match line.source {
                0 => 0xa06bff,
                TIKTOK_CHAT => 0x25f4ee,
                _ => 0xff354d,
            };
            self.c.dot(dot.0, dot.1, avatar * 0.16, colour);
        }
        let label = rect(name_x, y - leading / 2., name_w, leading);
        if let Some(paint) = style.name_paint(line) {
            // Same effect and colours as the overlay, frozen at the start of
            // its cycle. The private history never needs an animation timer.
            self.c
                .fit_painted_text(label, &line.name, size, true, |x, y| {
                    paint.colour(style, x / 4., y + 0.5, 0.)
                });
        } else {
            self.c.fit_text(label, &line.name, size, true, name);
        }
        let ink = style.colours[0];
        self.c.text(name_x + name_w, y, ":", size, false, ink);
        for word in body {
            if word.row >= available {
                break;
            }
            let x = wrap_x + word.x;
            let cy = y + word.row as f32 * leading;
            if rows > available && word.row + 1 == available && word.row > 0 {
                self.c.text(x, cy, "…", size, false, ink);
                break;
            }
            if let Some(image) = word.image {
                let d = size * 1.25;
                self.c.image(image, rect(x, cy - d / 2., d, d));
            } else {
                self.c.text(x, cy, word.text, size, false, ink);
            }
        }
        Some(h)
    }
}
