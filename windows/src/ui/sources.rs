use super::*;

impl View<'_> {
    pub(super) fn horizontal_sources(
        &mut self,
        ui: &Editor,
        mid: impl Fn(f32, f32) -> Rect,
        offset: usize,
    ) {
        let scene = ui.doc.scene();
        self.c.fit_text(
            mid(-8., 24.),
            "Share the input and effects. Position it separately.",
            14.,
            false,
            MUTED,
        );
        let rows = scene.order(0);
        let total = rows.len();
        if total == 0 {
            self.c.centre(
                mid(95., 40.),
                "Add a horizontal source first.",
                14.,
                false,
                MUTED,
            );
        }
        for (k, i) in rows.skip(offset).take(TARGET_PAGE_SIZE).enumerate() {
            let layer = &scene.layers[i];
            let r = mid(24. + k as f32 * 42., 40.);
            let action = Action::LinkHorizontal(i);
            if !layer.linked() {
                if self.over(action) {
                    self.c.round(r, LIGHT, 6.);
                }
                self.hit(r, action);
            }
            let ink = if layer.linked() { DIM } else { WHITE };
            self.c.fit_text(
                rect(r.x + 8., r.y, r.w - 102., r.h),
                &layer.label(),
                14.,
                true,
                ink,
            );
            self.c.right(
                r.r() - 10.,
                r.cy(),
                if layer.linked() { "Linked" } else { "Link" },
                13.,
                true,
                if layer.linked() { MUTED } else { ACCENT },
            );
        }
        let nav = mid(296., 36.);
        self.button(
            rect(nav.x, nav.y, 100., nav.h),
            None,
            "Back",
            Action::Open(Page::AddSource),
            false,
        );
        if offset > 0 {
            self.button(
                rect(nav.r() - 214., nav.y, 100., nav.h),
                None,
                "Previous",
                Action::Open(Page::HorizontalSources(
                    offset.saturating_sub(TARGET_PAGE_SIZE),
                )),
                false,
            );
        }
        if offset + TARGET_PAGE_SIZE < total {
            self.button(
                rect(nav.r() - 106., nav.y, 106., nav.h),
                None,
                "Next",
                Action::Open(Page::HorizontalSources(offset + TARGET_PAGE_SIZE)),
                false,
            );
        }
    }

    pub(super) fn source_effects(&mut self, ui: &Editor, mid: impl Fn(f32, f32) -> Rect, i: usize) {
        let layer = &ui.doc.scene().layers[i];
        let fx = layer.effects;
        self.c
            .fit_text(mid(-12., 22.), &layer.label(), 14., true, WHITE);
        self.c.fit_text(
            mid(12., 22.),
            if layer.linked() {
                "Linked · Changes apply to both canvases."
            } else {
                "Changes apply only to this source."
            },
            13.,
            false,
            MUTED,
        );
        for (n, (name, value)) in [
            ("Opacity", fx.opacity),
            ("Saturation", fx.saturation),
            ("Blur", fx.blur),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 44. + 70. * n as f32;
            self.c.fit_text(mid(y, 22.), name, 13., true, WHITE);
            self.segments(
                mid(y + 24., 36.),
                if n == 2 {
                    &["Off", "Light", "Medium", "Strong", "Max"]
                } else {
                    &["0%", "25%", "50%", "75%", "100%"]
                },
                usize::from(value / 25),
                |k| {
                    let v = (k * 25) as u8;
                    let next = match n {
                        0 => Effects { opacity: v, ..fx },
                        1 => Effects {
                            saturation: v,
                            ..fx
                        },
                        _ => Effects { blur: v, ..fx },
                    };
                    Action::SetEffects(i, next)
                },
            );
        }
        let r = mid(270., 38.);
        self.button(
            rect(r.x, r.y, 110., r.h),
            None,
            "Reset",
            Action::SetEffects(i, Effects::default()),
            false,
        );
        self.button(
            rect(r.r() - 110., r.y, 110., r.h),
            None,
            "Done",
            Action::Close,
            true,
        );
    }
}
