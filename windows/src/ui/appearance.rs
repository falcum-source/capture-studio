use super::*;

impl View<'_> {
    pub(super) fn slider(&mut self, track: Rect, fraction: f32, enabled: bool, action: Action) {
        let w = track.w * fraction.clamp(0., 1.);
        self.c.round(track, 0x41434a, 2.);
        self.c.round(
            rect(track.x, track.y, w, 4.),
            if enabled { ACCENT } else { DIM },
            2.,
        );
        let x = track.x + w;
        let y = track.cy();
        self.c
            .round_alpha(rect(x - 8., y - 7., 16., 17.), 0, 8., 65, false);
        self.c
            .dot(x, y, if self.over(action) { 7.5 } else { 6.5 }, 0xffffff);
        self.hit(rect(track.x, track.cy() - 13., track.w, 26.), action);
    }

    pub(super) fn appearance(&mut self, style: Appearance, x: f32, y: f32, width: f32) {
        let start = x + 166.;
        let end = x + width;
        let row = |dy: f32| rect(x, y + dy, width, 38.);
        self.c.text(x, y + 19., "Accent colour", 14., true, WHITE);
        for (i, ink) in ACCENTS.into_iter().enumerate() {
            let a = Action::Accent(i);
            let cx = start + 16. + i as f32 * (end - start - 32.) / 5.;
            let cy = y + 19.;
            if self.over(a) {
                self.c.dot(cx, cy, 18., LIGHT);
            }
            // Swatches are literal colours even when the first is the active theme token.
            self.c.dot(cx, cy, 12., ink);
            if style.accent == i {
                self.c.icon(Icon::Check, cx, cy, 16., RAIL);
            }
            self.hit(rect(cx - 18., cy - 18., 36., 36.), a);
        }
        self.c.text(x, y + 68., "Typeface", 14., true, WHITE);
        self.segments(
            rect(start, y + 49., end - start, 38.),
            &["Inter", "Semibold", "Segoe UI"],
            style.font,
            Action::Typeface,
        );
        for (i, (label, kind, value, ratio)) in [
            (
                "Text size",
                StyleSlider::Text,
                style.scale,
                (style.scale as f32 - 80.) / 60.,
            ),
            (
                "Darkness",
                StyleSlider::Darkness,
                style.darkness,
                style.darkness as f32 / 100.,
            ),
            (
                "Frosted glass",
                StyleSlider::Glass,
                style.glass,
                style.glass as f32 / 100.,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let cy = y + 120. + i as f32 * 49.;
            self.c.text(x, cy, label, 14., true, WHITE);
            self.slider(
                rect(start + 7., cy - 2., end - start - 78., 4.),
                ratio,
                true,
                Action::Style(kind),
            );
            self.c
                .right(end - 4., cy, &format!("{value}%"), 14., false, MUTED);
        }
        let hint = if style.glass > 0 && !self.c.glass_supported {
            "Glass unavailable here. The editor will stay opaque."
        } else {
            "Windows 11 controls glass availability. Recordings stay unchanged."
        };
        self.c.fit_text(row(231.), hint, 13., false, MUTED);
        self.c.fill(rect(x, y + 276., width, 1.), BORDER);
        self.switch(
            row(286.),
            "Rounded corners",
            style.rounded,
            Action::Rounded,
            true,
        );
        self.c.right(
            end - 4.,
            y + 356.,
            "Sample text",
            14. * style.scale as f32 / 100.,
            false,
            MUTED,
        );
        self.button(
            rect(x, y + 338., 150., 36.),
            None,
            "Reset appearance",
            Action::ResetAppearance,
            false,
        );
    }
}
