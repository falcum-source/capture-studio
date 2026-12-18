use super::*;
impl View<'_> {
    pub(super) fn menu(&mut self, ui: &Editor, b: Rect, active: Option<usize>) {
        use Action::Open;
        use Page::*;
        if active.is_some() {
            self.hit(b, Action::Close);
        }
        self.c
            .round_alpha(rect(0., 0., b.w, 34.), RAIL, 0., self.c.opacity(RAIL), true);
        self.c.icon(Icon::Logo, 22., 17., 20., ACCENT);
        for (i, label) in ["File", "Edit", "View", "Tools", "Settings"]
            .iter()
            .enumerate()
        {
            let x = 43. + i as f32 * 67.;
            let r = rect(x, 3., if i == 4 { 88. } else { 63. }, 28.);
            let a = if active == Some(i) {
                Action::Close
            } else {
                Open(Menu(i))
            };
            if self.over(a) || active == Some(i) {
                self.c.round(r, LIGHT, 7.);
            }
            self.c.centre(r, label, 13., true, WHITE);
            self.hit(r, a);
        }
        let Some(index) = active else {
            return;
        };
        let items: &[(&str, Action)] = match index {
            0 => &[
                ("Open recordings", Action::Recordings),
                ("Import from OBS", Open(Obs(crate::obs::Tab::Home))),
                ("Settings", Open(Page::View)),
                ("Get latest update", Open(Updates)),
            ],
            1 => &[
                ("New scene", Open(AddScene)),
                ("Scene options", Open(SceneOptions)),
                ("Add source", Open(AddSource)),
                ("Keybinds", Open(Keys)),
            ],
            2 => &[
                (
                    if ui.doc.preview {
                        "Hide preview"
                    } else {
                        "Show preview"
                    },
                    Action::TogglePreview,
                ),
                ("Preview settings", Open(Page::View)),
                ("Appearance", Open(Page::Appearance)),
                ("Stream events", Action::Events),
                ("Performance", Open(Performance)),
            ],
            3 => &[
                ("PC check", Open(Hardware)),
                ("Audio mixer", Open(Audio)),
                (
                    "Chat and events",
                    Open(Audience(crate::audience::Tab::Chat)),
                ),
                (
                    "Alert designer",
                    Open(Audience(crate::audience::Tab::Overlay)),
                ),
            ],
            _ => &[
                ("Preview", Open(Page::View)),
                ("Recording", Open(Profile(crate::outputs::RECORDING))),
                ("Streaming", Open(Output)),
                ("Audio", Open(Audio)),
                ("Replay", Open(Replay)),
                ("Keybinds", Open(Keys)),
                ("Appearance", Open(Page::Appearance)),
                ("Updates", Open(Updates)),
            ],
        };
        let x = 43. + index as f32 * 67.;
        self.c.border(
            rect(x, 34., 208., items.len() as f32 * 34. + 12.),
            DIALOG,
            BORDER,
        );
        for (n, (label, a)) in items.iter().enumerate() {
            let r = rect(x + 6., 40. + n as f32 * 34., 196., 33.);
            if self.over(*a) {
                self.c.round(r, LIGHT, 7.);
            }
            self.c.text(r.x + 12., r.cy(), label, 14., false, WHITE);
            self.hit(r, *a);
        }
    }
}
