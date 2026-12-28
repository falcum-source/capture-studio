use super::*;

const ROW: f32 = 26.;
const WIDTH: f32 = 188.;
const SUB_WIDTH: f32 = 288.;
const GAP: f32 = 6.;

pub const TRANSFORMS: [(TransformCommand, &str, &str); 14] = {
    use TransformCommand::*;
    [
        (Edit, "Edit Transform…", "Ctrl+E"),
        (Copy, "Copy Transform", "Ctrl+Shift+C"),
        (Paste, "Paste Transform", "Ctrl+Shift+V"),
        (Reset, "Reset Transform", "Ctrl+R"),
        (Clockwise, "Rotate 90 degrees Clockwise", ""),
        (Anticlockwise, "Rotate 90 degrees Anti-Clockwise", ""),
        (HalfTurn, "Rotate 180 degrees", ""),
        (FlipHorizontal, "Flip Horizontal", ""),
        (FlipVertical, "Flip Vertical", ""),
        (Fit, "Fit to screen", "Ctrl+F"),
        (Stretch, "Stretch to screen", "Ctrl+S"),
        (Centre, "Centre to screen", "Ctrl+D"),
        (CentreVertical, "Centre Vertically", ""),
        (CentreHorizontal, "Centre Horizontally", ""),
    ]
};

impl ContextMenu {
    pub fn rows(self, ui: &Editor) -> Vec<(&'static str, Action, bool)> {
        use Action::*;
        let mut rows = Vec::new();
        if let Some(i) = self.source {
            let layer = &ui.doc.scene().layers[i];
            let row = layer.row(ui.side);
            rows.push(("Transform", TransformMenu, true));
            rows.push(("Duplicate", DuplicateSource(i), ui.can_duplicate(i)));
            rows.push(("Effects", Open(Page::SourceEffects(i)), !row.locked));
            if layer.linked() {
                rows.push(("Make independent", MakeIndependent(i), ui.can_duplicate(i)));
            }
            if ui.can_group() {
                rows.push(("Group", Group, true));
            }
            if ui.can_ungroup() {
                rows.push(("Ungroup", Ungroup, true));
            }
            rows.push((if row.visible { "Hide" } else { "Show" }, Visible(i), true));
            rows.push((if row.locked { "Unlock" } else { "Lock" }, Lock(i), true));
            rows.push(("Remove", Open(Page::RemoveLayer(i)), !row.locked));
            if layer
                .video()
                .is_some_and(|v| v.kind == SourceList::Browser && v.session.is_some())
            {
                rows.push(("Refresh browser", RefreshBrowser(i), true));
            }
            rows.push(("Properties", Open(Page::LayerOptions(i)), true));
        }
        if self.preview {
            rows.push((
                if ui.doc.preview {
                    "Disable Preview"
                } else {
                    "Enable Preview"
                },
                TogglePreview,
                true,
            ));
        }
        rows
    }
}

impl View<'_> {
    fn context_row(
        &mut self,
        r: Rect,
        label: &str,
        shortcut: &str,
        action: Action,
        enabled: bool,
        active: bool,
    ) {
        if enabled && (active || self.over(action)) {
            self.c.round(r, if active { SELECTED } else { LIGHT }, 4.);
        }
        let colour = if enabled { WHITE } else { DIM };
        let available = r.w
            - 24.
            - if shortcut.is_empty() {
                0.
            } else {
                self.c.measure(shortcut, 12., false) + 10.
            };
        self.c.fit_text(
            rect(r.x + 10., r.y, available, r.h),
            label,
            13.,
            false,
            colour,
        );
        if !shortcut.is_empty() {
            self.c.right(
                r.r() - 10.,
                r.cy(),
                shortcut,
                12.,
                false,
                if enabled { MUTED } else { DIM },
            );
        }
        if enabled {
            self.hit(r, action);
        }
    }

    pub(super) fn context_menu(&mut self, ui: &Editor, menu: ContextMenu, b: Rect) {
        use Action::*;
        let rows = menu.rows(ui);
        let area = if menu.preview {
            ui.preview_area
        } else {
            b.inset(4.)
        };
        let height = ROW * rows.len() as f32 + 6.;
        let x = (menu.x as f32).clamp(area.x, (area.r() - WIDTH).max(area.x));
        let y = (menu.y as f32).clamp(area.y, (area.b() - height).max(area.y));
        let panel = rect(x, y, WIDTH, height);
        let left = panel.r() + SUB_WIDTH > b.r() - 4.;
        self.popup(panel);
        for (n, (label, action, enabled)) in rows.into_iter().enumerate() {
            let r = rect(x + 3., y + 3. + n as f32 * ROW, WIDTH - 6., ROW);
            let transform = action == TransformMenu;
            self.context_row(r, label, "", action, enabled, transform && menu.expanded);
            if transform {
                let (x, y) = (r.r() - 14., r.cy());
                let d = if left { -2. } else { 2. };
                self.c
                    .line(&[(x - d, y - 4.), (x + d, y), (x - d, y + 4.)], 1.6, WHITE);
            }
        }
        if !menu.expanded {
            return;
        }
        let height = TRANSFORMS.len() as f32 * ROW + 3. * GAP + 6.;
        let x = if left { panel.x - SUB_WIDTH } else { panel.r() };
        let mut y = y.min(b.b() - height - 4.).max(4.);
        let sub = rect(x, y, SUB_WIDTH, height);
        self.popup(sub);
        // DirectComposition refreshes the entire pair when hovering over either panel.
        self.popup = Some(panel.union(sub));
        y += 3.;
        for (n, (command, label, shortcut)) in TRANSFORMS.into_iter().enumerate() {
            if matches!(n, 4 | 7 | 9) {
                self.c
                    .fill(rect(x + 6., y + GAP / 2., SUB_WIDTH - 12., 1.), BORDER);
                y += GAP;
            }
            let r = rect(x + 3., y, SUB_WIDTH - 6., ROW);
            self.context_row(
                r,
                label,
                shortcut,
                Transform(command),
                ui.can_transform(command),
                false,
            );
            y += ROW;
        }
    }

    pub(super) fn transform_fields(&mut self, x: f32, y: f32, width: f32, bottom: f32) {
        let w = (width - 16.) / 2.;
        for (index, (field, label)) in Field::TRANSFORM
            .into_iter()
            .zip([
                "Position X (px)",
                "Position Y (px)",
                "Full width (px)",
                "Full height (px)",
                "Crop left (%)",
                "Crop top (%)",
                "Crop right (%)",
                "Crop bottom (%)",
            ])
            .enumerate()
        {
            let x = x + (index % 2) as f32 * (w + 16.);
            let y = y + (index / 2) as f32 * 68.;
            self.c.text(x, y + 11., label, 13., false, MUTED);
            self.field(rect(x, y + 24., w, 36.), field);
        }
        self.button(
            rect(x + width - 104., bottom, 104., 40.),
            None,
            "Apply",
            Action::Apply,
            true,
        );
        self.button(
            rect(x + width - 216., bottom, 100., 40.),
            None,
            "Cancel",
            Action::Close,
            false,
        );
    }
}
