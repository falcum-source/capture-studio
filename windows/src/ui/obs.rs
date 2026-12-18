use super::*;
use crate::{
    obs::{Command as Do, Pick, Tab},
    outputs::RECORDING,
};

fn command(c: Do) -> Action {
    Action::Obs(c)
}
fn tab(t: Tab) -> Action {
    Action::Open(Page::Obs(t))
}

impl View<'_> {
    pub(super) fn obs_dialog(&mut self, ui: &Editor, b: Rect, t: Tab) {
        self.c.tint(b, 0x030407, 165);
        let height = match t {
            Tab::Home => 316.,
            _ => 482.,
        };
        let dialog = rect(b.cx() - 277., b.cy() - height / 2., 554., height);
        self.c.border(dialog, DIALOG, BORDER);
        let x = dialog.x + 24.;
        let right = dialog.r() - 24.;
        let top = dialog.y + 72.;
        let w = right - x;
        let row = |y: f32, h: f32| rect(x, top + y, w, h);
        let title = match t {
            Tab::Home => "Import from OBS",
            Tab::Scenes => "Scene collection",
            Tab::Profile => "Video settings",
        };
        if t != Tab::Home {
            self.small(x + 8., dialog.y + 33., Icon::Back, tab(Tab::Home), MUTED);
        }
        self.c.text(
            if t == Tab::Home { x } else { x + 34. },
            dialog.y + 33.,
            title,
            19.,
            true,
            WHITE,
        );
        self.small(
            right - 8.,
            dialog.y + 33.,
            Icon::Close,
            Action::Close,
            MUTED,
        );
        self.c
            .fill(rect(dialog.x + 1., top - 8., dialog.w - 2., 1.), BORDER);
        let info =
            |v: &mut Self, y: f32, text: &str| v.c.fit_text(row(y, 22.), text, 13., false, MUTED);
        match t {
            Tab::Home => {
                info(
                    self,
                    5.,
                    "Create an editable copy. Your OBS files stay unchanged.",
                );
                for (i, (icon, title, note, action)) in [
                    (
                        Icon::Layers,
                        "Scene collection",
                        "Select an exported scene collection or a local JSON file.",
                        command(Do::Pick(Pick::Scenes)),
                    ),
                    (
                        Icon::Sliders,
                        "Video profile",
                        "Copy quality settings from basic.ini to one output.",
                        command(Do::Pick(Pick::Profile)),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = row(42. + i as f32 * 76., 69.);
                    self.c
                        .fill(r, if self.over(action) { 0x373c48 } else { LIGHT });
                    self.c.icon(icon, x + 26., r.cy(), 21., ACCENT);
                    self.c.text(x + 54., r.cy() - 11., title, 15., true, WHITE);
                    self.c.text(x + 54., r.cy() + 12., note, 13., false, MUTED);
                    self.hit(r, action);
                }
            }
            Tab::Scenes => {
                if let Some(c) = &ui.obs.collection {
                    self.c.fit_text(
                        row(5., 29.),
                        if c.name.is_empty() {
                            "OBS collection"
                        } else {
                            &c.name
                        },
                        17.,
                        true,
                        WHITE,
                    );
                    let count = c.scenes.len();
                    let room = MAX_SCENES.saturating_sub(ui.doc.scenes.len());
                    let n = count.min(room);
                    let layers = c
                        .scenes
                        .iter()
                        .take(n)
                        .map(|s| s.layers.len())
                        .sum::<usize>();
                    let left = count + c.extra - n;
                    info(
                        self,
                        39.,
                        &format!(
                            "{n} scenes   ·   {} × {}   ·   {} filters   ·   {left} over the limit",
                            c.canvas.0, c.canvas.1, c.filters
                        ),
                    );
                    info(
                        self,
                        64.,
                        &c.scenes
                            .iter()
                            .take(n)
                            .map(|s| s.name.as_str())
                            .collect::<Vec<_>>()
                            .join("   ·   "),
                    );
                    self.c.fill(row(103., 1.), BORDER);
                    self.c
                        .text(x, top + 128., "Editable copy", 15., true, WHITE);
                    info(
                        self,
                        142.,
                        &format!(
                            "{layers} text or PNG layers. {} items skipped, {} approximations.",
                            c.skipped, c.approximated
                        ),
                    );
                    info(
                        self,
                        165.,
                        "Uses the selected screen. Styles and complex transforms can differ.",
                    );
                    self.c
                        .text(x, top + 219., "Before you import", 15., true, WHITE);
                    info(
                        self,
                        235.,
                        "Keep your PNGs in place. OBS plugins and filters stay in OBS.",
                    );
                    info(
                        self,
                        258.,
                        "The imported scenes use your selected display or window.",
                    );
                    info(
                        self,
                        281.,
                        "Existing scenes and shortcuts stay as they are.",
                    );
                    if n > 0 {
                        self.button(
                            rect(right - 224., top + 323., 224., 42.),
                            Some(Icon::Copy),
                            "Import editable copy",
                            command(Do::Import),
                            true,
                        );
                    } else {
                        info(self, 335., "Make space in Scenes before importing.");
                    }
                }
            }
            Tab::Profile => {
                if let Some(p) = &ui.obs.profile {
                    self.c.fit_text(row(9., 31.), &p.name, 18., true, WHITE);
                    info(
                        self,
                        46.,
                        &format!(
                            "{} × {} at {:.2} fps   ·   {}",
                            p.output.0,
                            p.output.1,
                            p.fps,
                            p.kbps
                                .map_or("Keep current bitrate".into(), |r| format!("{r} kbps"))
                        ),
                    );
                    self.c.text(x, top + 106., "Apply to", 14., true, WHITE);
                    self.segments(
                        row(126., 42.),
                        &["Output 1", "Output 2", "Output 3", "Recording"],
                        ui.obs.slot,
                        |i| command(Do::Output(i)),
                    );
                    let q = p.suggested(&ui.doc, ui.obs.slot);
                    self.c.fill(row(198., 58.), SELECTED);
                    self.c.centre(row(198., 58.), &q.label(), 16., true, ACCENT);
                    info(
                        self,
                        269.,
                        "Uses the nearest supported format and respects the output limits.",
                    );
                    info(
                        self,
                        291.,
                        if ui.obs.slot == RECORDING {
                            "Recording will use a separate quality profile."
                        } else {
                            "Your destination and saved stream key stay the same."
                        },
                    );
                    self.button(
                        rect(right - 180., top + 325., 180., 42.),
                        None,
                        "Apply quality",
                        command(Do::ApplyProfile),
                        true,
                    );
                }
            }
        }
        if !ui.message.is_empty() {
            self.c.fit_text(
                rect(x, dialog.b() - 32., w, 22.),
                &ui.message,
                13.,
                false,
                if ui.error { RED } else { MINT },
            );
        }
    }
}
