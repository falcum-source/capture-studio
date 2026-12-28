use super::*;

impl View<'_> {
    pub(super) fn choice_field(&mut self, ui: &Editor, area: Rect, field: Dropdown) {
        let action = Action::ShowChoices(field);
        let expanded = ui.dropdown.as_ref().is_some_and(|m| m.field == field);
        if expanded || self.over(action) {
            self.c.border(area, LIGHT, ACCENT);
        } else {
            self.c.round(area, LIGHT, 5.);
        }
        self.c.fit_text(
            rect(area.x + 13., area.y, area.w - 44., area.h),
            &field.label(ui, field.selected(ui)),
            13.5,
            true,
            WHITE,
        );
        self.c.icon(
            if expanded { Icon::Up } else { Icon::Down },
            area.r() - 18.,
            area.cy(),
            17.,
            ACCENT,
        );
        self.hit(area, action);
    }

    // Paint and register the menu last, above every control it covers.
    pub(super) fn choice_list(&mut self, ui: &Editor) {
        let Some(menu) = &ui.dropdown else { return };
        let field = menu.field;
        let Some(anchor) = self
            .hits
            .iter()
            .find(|h| h.action == Action::ShowChoices(field))
        else {
            return;
        };
        let area = anchor.area;
        let selected = field.selected(ui);
        let rows = menu.rows();
        let count = menu.visible();
        let columns = count.div_ceil(rows);
        let scroll = count < menu.values.len();
        // End chat menus in the gap between controls, away from the next label.
        let row_height = if matches!(ui.page, Page::Audience(crate::audience::Tab::ChatDesign)) {
            let pitch = crate::ui::audience::CHAT_ROW;
            let block = ((28. * rows as f32 + 12.) / pitch).round() * pitch;
            (block - 12.) / rows as f32
        } else {
            28.
        };
        let height = 8. + row_height * rows as f32;
        // The native edit boxes on Filtering sit immediately below Platform.
        let above = field == Dropdown::Platform
            || area.b() + height + 4. > self.popup.unwrap_or_else(|| self.c.bounds()).b() - 6.;
        let top = if above {
            area.y - height - 4.
        } else {
            area.b() + 4.
        };
        let list = rect(area.x, top, area.w, height);
        self.c.round_alpha(
            rect(list.x - 2., list.y + 2., list.w + 4., list.h + 3.),
            0,
            6.,
            82,
            false,
        );
        self.c.border(list, 0x26282e, BORDER);
        self.hit(list, Action::DismissChoices);
        let width = (list.w - 8. - if scroll { 16. } else { 0. }) / columns as f32;
        for (i, &value) in menu.values[menu.first..menu.first + count]
            .iter()
            .enumerate()
        {
            let option = rect(
                list.x + 4. + width * (i / rows) as f32,
                list.y + 4. + row_height * (i % rows) as f32,
                width,
                row_height,
            );
            let action = Action::Choose(field, value);
            if value == selected {
                self.c.round(option, SELECTED, 4.);
                self.c
                    .icon(Icon::Check, option.r() - 14., option.cy(), 16., ACCENT);
            } else if self.over(action) || self.focus == Some(action) {
                self.c.round(option, LIGHT, 4.);
            }
            self.c.fit_text(
                rect(option.x + 9., option.y, option.w - 34., option.h),
                &field.label(ui, value),
                13.5,
                value == selected,
                if value == selected { ACCENT } else { WHITE },
            );
            self.hit(option, action);
        }

        if scroll {
            let track = rect(list.r() - 20., list.y + 4., 16., list.h - 8.);
            let unit = track.h / menu.values.len() as f32;
            let thumb = rect(
                track.x + 5.,
                track.y + unit * menu.first as f32,
                6.,
                unit * count as f32,
            );
            self.c.round(track, RAIL, 4.);
            self.c.round(thumb, MUTED, 3.);
            self.hit(track, Action::ChoiceScrollbar);
        }
    }
}
