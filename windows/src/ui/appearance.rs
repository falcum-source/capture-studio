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
        self.c.fill(
            rect(x - 4., y - 8., 8., 16.),
            if self.over(action) { ACCENT } else { WHITE },
        );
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
                "Transparency",
                StyleSlider::Transparency,
                style.transparency,
                style.transparency as f32 / 100.,
            ),
            (
                "Dark tint",
                StyleSlider::Darkness,
                style.darkness,
                style.darkness as f32 / 100.,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let cy = y + 111. + i as f32 * 40.;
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
        self.c.text(x, y + 231., "Frosted", 14., true, WHITE);
        self.segments(
            rect(start, y + 214., end - start, 34.),
            &["No", "Yes"],
            style.frosted as usize,
            |v| Action::Frosted(v == 1),
        );
        use crate::studio::Backdrop;
        let hint = match (style.backdrop(), self.c.backdrop) {
            (Backdrop::Opaque, _) => "Increase transparency to see through the editor.",
            (Backdrop::Acrylic, Backdrop::Opaque) => {
                "Frosting is unavailable. The editor uses a solid background."
            }
            (_, Backdrop::Opaque) => "Transparency unavailable here. The editor stays opaque.",
            (_, Backdrop::Acrylic) => {
                "Frosted stays on when you switch apps. Windows may show a solid colour."
            }
            _ => "Clear transparency · Preview and output keep their own opacity.",
        };
        self.c.fit_text(row(249.), hint, 13., false, MUTED);
        self.switch(
            row(288.),
            "Round button corners",
            style.rounded_controls,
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
