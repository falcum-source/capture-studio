//! Private, resizable viewer dock. Draw the same coordinates for a floating
//! client and an editor slot. Hit testing uses the local plot, not the desktop.
use super::{feeds::clock, *};
use crate::{
    audience::{controls::Control, Stats, Tab},
    panels::Panel,
};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Point, SpreadMode, Transform,
};

fn action(control: Control) -> Action {
    Action::FeedControl(Panel::Stats, control)
}

fn count(value: Option<u64>) -> String {
    let Some(n) = value else { return "—".into() };
    match n {
        0..=999 => n.to_string(),
        1000..=99999 => format!("{},{:03}", n / 1000, n % 1000),
        100000..=999999 => format!("{:.1}k", n as f64 / 1000.),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

fn shade(c: &mut Canvas, points: &[(f32, f32)], area: Rect) {
    let mut path = PathBuilder::new();
    path.move_to(points[0].0, area.b());
    for &(x, y) in points {
        path.line_to(x, y);
    }
    path.line_to(points.last().unwrap().0, area.b());
    path.close();
    let ink = c.ink(ACCENT);
    let colour = |a| Color::from_rgba8((ink >> 16) as u8, (ink >> 8) as u8, ink as u8, a);
    let Some(shader) = LinearGradient::new(
        Point::from_xy(0., area.y),
        Point::from_xy(0., area.b()),
        vec![
            GradientStop::new(0., colour(72)),
            GradientStop::new(1., colour(4)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    if let Some(path) = path.finish() {
        let paint = Paint {
            shader,
            ..Paint::default()
        };
        c.pixels.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_scale(c.scale, c.scale),
            None,
        );
    }
}

impl View<'_> {
    pub(super) fn stats_window(&mut self, ui: &Editor, r: Rect) {
        let filter = ui.audience.feeds[Panel::Stats.feed().unwrap()].filter;
        let stats = ui
            .with_feed(|board| board.stats(filter))
            .unwrap_or_default();
        let short = r.h < 265.;
        let pad = if r.w < 280. { 7. } else { 11. };
        let x = r.x + pad;
        let w = r.w - pad * 2.;
        let tabs = rect(
            x,
            r.y + if short { 34. } else { 38. },
            w,
            if short { 23. } else { 28. },
        );
        self.c.round(tabs, RAIL, 6.);
        for (i, (id, label)) in [(0, "All"), (2, "YouTube"), (1, "Twitch")]
            .into_iter()
            .enumerate()
        {
            let slot = rect(x + i as f32 * w / 3., tabs.y, w / 3., tabs.h);
            let a = action(Control::Filter(id));
            let active = filter == id;
            if active || self.over(a) {
                self.c
                    .round(slot.inset(1.), if active { SELECTED } else { LIGHT }, 5.);
            }
            if id != 0 && w >= 250. {
                let left = slot.cx() - self.c.measure(label, 12., active) / 2. - 6.;
                self.c.dot(
                    left,
                    slot.cy(),
                    3.5,
                    if id == 1 { 0xb185ff } else { 0xff425b },
                );
            }
            let mut text = slot;
            if id != 0 && w >= 250. {
                text.x += 6.;
                text.w -= 1.;
            }
            self.c.centre(
                text,
                label,
                12.,
                active,
                if active { ACCENT } else { WHITE },
            );
            self.hit(slot, a);
        }

        let top = tabs.b() + if short { 4. } else { 9. };
        let h = if short { 40. } else { 52. };
        let average = stats.average().map_or_else(
            || "—".to_string(),
            |v| {
                if v >= 10000. {
                    count(Some(v.round() as u64))
                } else {
                    format!("{v:.1}")
                }
            },
        );
        let peak = stats.peak();
        for (i, (name, value)) in [
            (
                if w < 260. { "Watching" } else { "Watching now" },
                count(stats.current),
            ),
            ("Average", average),
            ("Peak", count(peak)),
        ]
        .into_iter()
        .enumerate()
        {
            let unit = w / 3.;
            let left = x + i as f32 * unit;
            if i != 0 {
                self.c.fill(rect(left, top + 5., 1., h - 10.), BORDER);
            }
            self.c.centre(
                rect(left, top, unit, 16.),
                name,
                if w < 250. { 11. } else { 12. },
                false,
                MUTED,
            );
            let font = if short { 17. } else { 22. };
            let size = (font * (unit - 6.) / self.c.measure(&value, font, true)).clamp(11., font);
            self.c.centre(
                rect(left, top + 15., unit, h - 15.),
                &value,
                size,
                true,
                if i == 0 { ACCENT } else { WHITE },
            );
        }

        let mut bottom = r.b() - if short { 28. } else { 35. };
        let revenue = if stats.revenue.is_empty() {
            if stats.current.is_some() {
                "$0.00"
            } else {
                "—"
            }
            .to_owned()
        } else {
            stats.revenue.join(" + ")
        };
        let left = if w < 260. {
            "Est. revenue"
        } else {
            "Estimated revenue"
        };
        let row = rect(x, bottom, w, r.b() - bottom);
        self.c.fill(rect(x, bottom, w, 1.), BORDER);
        self.c.text(x, row.cy(), left, 12., false, MUTED);
        let space = w - self.c.measure(left, 12., false) - 7.;
        let size = (13. * space / self.c.measure(&revenue, 13., true)).clamp(10., 13.);
        let width = self.c.measure(&revenue, size, true).min(space);
        self.c.fit_text(
            rect(row.r() - width, row.y, width, row.h),
            &revenue,
            size,
            true,
            WHITE,
        );
        let mut y = top + h + 5.;
        if !short {
            self.c.text(
                x,
                y + 9.,
                if w < 245. {
                    "Viewers"
                } else {
                    "Concurrent viewers"
                },
                12.,
                true,
                WHITE,
            );
            let note = if ui.simulation.is_some() {
                "Simulation".into()
            } else if let Some(views) = stats.youtube_views {
                format!("{} YT views", count(Some(views)))
            } else if stats.current.is_some() {
                "Live".into()
            } else {
                String::new()
            };
            self.c.right(row.r(), y + 9., &note, 11., false, MUTED);
            y += 22.;
        } else if ui.simulation.is_some() {
            self.c
                .centre(rect(x, y, w, 12.), "Simulation", 10., true, MUTED);
            y += 12.;
        }
        bottom -= 4.;
        let chart = rect(x, y, w, bottom - y);
        if let Some(high) = stats.points.iter().map(|p| p.1).max() {
            self.viewer_plot(chart, &stats, high);
        } else {
            let accounts = !ui.doc.audience.configured() && ui.live.is_none();
            let hint = if accounts {
                "Connect accounts"
            } else if !ui.doc.audience.configured() {
                "No audience account connected"
            } else {
                "Waiting for viewer counts"
            };
            if accounts {
                let a = Action::Open(Page::Audience(Tab::Accounts));
                self.hit(chart, a);
            }
            self.c.centre(
                chart,
                hint,
                12.,
                true,
                if accounts { ACCENT } else { MUTED },
            );
        }
    }

    fn viewer_plot(&mut self, r: Rect, data: &Stats, peak: u64) {
        let steps = if r.h >= 150. {
            4
        } else if r.h >= 90. {
            3
        } else {
            2
        };
        let raw = (peak as f64 / f64::from(steps)).max(1.);
        let power = 10_f64.powf(raw.log10().floor());
        let step = (raw / power).ceil() * power;
        let ceiling = step * f64::from(steps);
        let gutter = self.c.measure(&count(Some(ceiling as u64)), 10., false) + 7.;
        let plot = rect(r.x + gutter, r.y + 8., r.w - gutter - 5., r.h - 28.);
        if plot.h < 16. {
            return;
        }
        for i in 0..=steps {
            let y = plot.b() - plot.h * i as f32 / steps as f32;
            self.c.fill(rect(plot.x, y, plot.w, 1.), BORDER);
            let label = count(Some((step * f64::from(i)) as u64));
            self.c.right(plot.x - 7., y, &label, 10., false, MUTED);
        }
        let samples = &data.points;
        let first = samples[0].0;
        let span = samples
            .last()
            .unwrap()
            .0
            .duration_since(first)
            .as_secs_f32();
        let points: Vec<_> = samples
            .iter()
            .map(|(at, n)| {
                (
                    plot.x + plot.w * at.duration_since(first).as_secs_f32() / span.max(1.),
                    plot.b() - plot.h * (*n as f64 / ceiling) as f32,
                )
            })
            .collect();

        // Missing readings are gaps. Never draw a drop to zero when a feed fails.
        let mut start = 0;
        for i in 1..=points.len() {
            if i < points.len() && samples[i].0.duration_since(samples[i - 1].0).as_secs() < 60 {
                continue;
            }
            let segment = &points[start..i];
            if segment.len() > 1 {
                shade(self.c, segment, plot);
                self.c.line(segment, 1.65, ACCENT);
            } else {
                self.c.dot(segment[0].0, segment[0].1, 2., ACCENT);
            }
            start = i;
        }
        let (end_x, end_y) = points[points.len() - 1];
        self.c.dot(end_x, end_y, 3., ACCENT);
        let baseline = plot.b() + 11.;
        self.c.text(
            plot.x,
            baseline,
            &clock(first, span < 60.),
            10.,
            false,
            MUTED,
        );
        if samples.len() > 1 {
            self.c.right(
                plot.r(),
                baseline,
                &clock(samples.last().unwrap().0, span < 60.),
                10.,
                false,
                MUTED,
            );
            if span >= 120. && plot.w >= 200. {
                let middle = first + std::time::Duration::from_secs_f32(span / 2.);
                self.c.centre(
                    rect(plot.x, baseline - 8., plot.w, 16.),
                    &clock(middle, false),
                    10.,
                    false,
                    MUTED,
                );
            }
        }
        self.hit(plot.inset(-3.), action(Control::Inspect(0)));
        if let Some(Action::FeedControl(Panel::Stats, Control::Inspect(pos))) = self.hover {
            let target = plot.x - 3. + (plot.w + 6.) * f32::from(pos) / f32::from(u16::MAX);
            let i = points.partition_point(|p| p.0 < target);
            let i = if i > 0
                && (i == points.len() || target - points[i - 1].0 < points[i].0 - target)
            {
                i - 1
            } else {
                i
            };
            let (x, y) = points[i];
            let (at, n) = samples[i];
            let mut line = plot.y;
            while line < plot.b() {
                self.c.fill(rect(x, line, 1., 3.), MUTED);
                line += 6.;
            }
            self.c.dot(x, y, 5., ACCENT);
            self.c.dot(x, y, 3.2, RAIL);
            let label = format!("{n} viewer{}", if n == 1 { "" } else { "s" });
            let w = (self.c.measure(&label, 12., true) + 16.).min(r.w);
            let left = if x + 8. + w > r.r() {
                (x - 8. - w).max(r.x)
            } else {
                x + 8.
            };
            let tip = rect(left, (y - 19.).clamp(r.y, (r.b() - 40.).max(r.y)), w, 40.);
            self.c.border(tip, LIGHT, 0x484b55);
            self.c.fit_text(
                rect(left + 8., tip.y + 3., w - 15., 18.),
                &label,
                12.,
                true,
                WHITE,
            );
            self.c
                .text(left + 8., tip.y + 28., &clock(at, true), 11., false, MUTED);
        }
    }
}
