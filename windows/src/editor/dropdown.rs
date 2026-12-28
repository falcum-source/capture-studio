use super::{Action, Editor, Effect, Page};
use crate::audience::{chat, Tab};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropdown {
    Size,
    Font,
    Weight,
    Stroke,
    Shadow,
    Indicator,
    Scale,
    EmoteScale,
    Spacing,
    Messages,
    Opacity,
    GlassOpacity,
    NameEffect,
    Speed,
    Glow,
    Lifetime,
    Platform,
    Duration,
    Volume,
    Scene,
}

impl Dropdown {
    // Use the stored values as item IDs. Imported percentages can fall between presets.
    pub fn selected(self, ui: &Editor) -> usize {
        let config = &ui.doc.audience;
        let s = &config.chat_style;
        match self {
            Self::Size => s.size,
            Self::Font => s.font,
            Self::Weight => s.weight,
            Self::Stroke => s.stroke,
            Self::Shadow => s.shadow,
            Self::Indicator => s.indicator,
            Self::Scale => s.scale.into(),
            Self::EmoteScale => s.emote_scale.into(),
            Self::Spacing => s.spacing,
            Self::Messages => s.messages,
            Self::Opacity => s.opacity.into(),
            Self::GlassOpacity => s.glass_opacity.into(),
            Self::NameEffect => s.effect,
            Self::Speed => usize::from(s.speed - 1),
            Self::Glow => s.glow,
            Self::Lifetime => s.lifetime,
            Self::Platform => s.platform,
            Self::Duration => config.resolve(ui.audience.kind).seconds.into(),
            Self::Volume => config.volume(ui.audience.kind).into(),
            Self::Scene => match ui.page {
                Page::SceneKeys(i) => i,
                _ => ui.preview_doc().active,
            },
        }
    }

    fn labels(self, ui: &Editor) -> &'static [&'static str] {
        match self {
            Self::Size => &["Small · 20 px", "Medium · 34 px", "Large · 48 px"],
            Self::Font if ui.doc.audience.chat_style.custom_font.is_none() => &chat::FONTS[..3],
            Self::Font => &chat::FONTS,
            Self::Weight => &chat::WEIGHTS,
            Self::Stroke => &chat::STROKES,
            Self::Shadow => &chat::SHADOWS,
            Self::Indicator => &chat::INDICATORS,
            Self::Spacing => &chat::SPACING,
            Self::NameEffect => &chat::EFFECTS,
            Self::Speed => &["Slow", "Normal", "Fast", "Fastest"],
            Self::Glow => &chat::GLOWS,
            Self::Platform => &chat::PLATFORMS,
            _ => &[],
        }
    }

    pub(crate) fn label(self, ui: &Editor, value: usize) -> Cow<'_, str> {
        match self {
            Self::Scale | Self::EmoteScale | Self::Opacity | Self::GlassOpacity | Self::Volume => {
                format!("{value}%").into()
            }
            Self::Messages => value.to_string().into(),
            Self::Lifetime if value == 0 => "Never".into(),
            Self::Lifetime => format!("{} seconds", chat::LIFETIMES[value]).into(),
            Self::Duration => format!("{value} s").into(),
            Self::Scene => ui.preview_doc().scenes[value].name.as_str().into(),
            _ => self.labels(ui)[value].into(),
        }
    }

    fn values(self, ui: &Editor) -> Vec<usize> {
        let mut values: Vec<_> = match self {
            Self::Scale => (10..=150).step_by(10).collect(),
            Self::EmoteScale => (50..=300).step_by(25).collect(),
            Self::Opacity | Self::GlassOpacity | Self::Volume => (0..=100).step_by(10).collect(),
            Self::Messages => (1..=chat::MAX_MESSAGES).collect(),
            Self::Lifetime => (0..chat::LIFETIMES.len()).collect(),
            Self::Duration => (2..=15).collect(),
            Self::Scene => (0..ui.preview_doc().scenes.len()).collect(),
            _ => (0..self.labels(ui).len()).collect(),
        };
        let current = self.selected(ui);
        if let Err(i) = values.binary_search(&current) {
            values.insert(i, current);
        }
        values
    }

    fn available(self, ui: &Editor) -> bool {
        match ui.page {
            Page::SceneKeys(_) => self == Self::Scene && ui.live.is_none(),
            Page::Audience(Tab::Overlay) => {
                self == if ui.audience.advanced {
                    Self::Volume
                } else {
                    Self::Duration
                }
            }
            Page::Audience(Tab::ChatDesign) => match ui.audience.chat_section {
                0 => matches!(
                    self,
                    Self::Size
                        | Self::Font
                        | Self::Weight
                        | Self::Stroke
                        | Self::Shadow
                        | Self::Indicator
                ),
                1 => {
                    matches!(
                        self,
                        Self::Scale | Self::EmoteScale | Self::Spacing | Self::Messages
                    ) || self
                        == if ui.doc.audience.chat_style.glass {
                            Self::GlassOpacity
                        } else {
                            Self::Opacity
                        }
                }
                2 => matches!(self, Self::NameEffect | Self::Speed | Self::Glow),
                4 => self == Self::Lifetime,
                6 => self == Self::Platform,
                _ => false,
            },
            _ => false,
        }
    }

    fn apply(self, ui: &mut Editor, value: usize) -> Effect {
        let config = &mut ui.doc.audience;
        let s = &mut config.chat_style;
        let kind = ui.audience.kind;
        match self {
            Self::Size => s.size = value,
            Self::Font => s.font = value,
            Self::Weight => s.weight = value,
            Self::Stroke => s.stroke = value,
            Self::Shadow => s.shadow = value,
            Self::Indicator => s.indicator = value,
            Self::Scale => s.scale = value as u8,
            Self::EmoteScale => s.emote_scale = value as u16,
            Self::Spacing => s.spacing = value,
            Self::Messages => s.messages = value,
            Self::Opacity => s.opacity = value as u8,
            Self::GlassOpacity => s.glass_opacity = value as u8,
            Self::NameEffect => s.effect = value,
            Self::Speed => s.speed = value as u8 + 1,
            Self::Glow => s.glow = value,
            Self::Lifetime => s.lifetime = value,
            Self::Platform => s.platform = value,
            Self::Duration if kind == 0 => config.overlay.seconds = value as u8,
            Self::Duration => config.rules[kind].seconds = Some(value as u8),
            Self::Volume => config.rules[kind].volume = Some(value as u8),
            Self::Scene => {
                ui.open(Page::SceneKeys(value));
                ui.focus = Some(Action::ShowChoices(self));
                return Effect::Redraw;
            }
        }
        Effect::Persist
    }
}

pub struct ChoiceList {
    pub field: Dropdown,
    pub(crate) values: Vec<usize>,
    pub(crate) first: usize,
}

impl ChoiceList {
    pub(crate) fn rows(&self) -> usize {
        let count = self.values.len();
        match self.field {
            Dropdown::Scene => count.min(10),
            // Leave room above Volume for the native title editor.
            Dropdown::Volume => count.div_ceil(3),
            _ if count > 8 => count.div_ceil(2),
            _ => count,
        }
    }

    pub(crate) fn visible(&self) -> usize {
        if self.field == Dropdown::Scene {
            self.rows()
        } else {
            self.values.len()
        }
    }
}

impl Editor {
    pub fn dismiss_dropdown(&mut self) {
        if let Some(menu) = self.dropdown.take() {
            self.focus = Some(Action::ShowChoices(menu.field));
            self.hover = None;
        }
    }

    pub(super) fn show_choices(&mut self, field: Dropdown) {
        let closing = self.dropdown.as_ref().is_some_and(|m| m.field == field);
        self.dismiss_dropdown();
        if closing || !field.available(self) {
            return;
        }
        self.listening = None;
        let current = field.selected(self);
        let mut menu = ChoiceList {
            field,
            values: field.values(self),
            first: 0,
        };
        if field == Dropdown::Scene {
            menu.first = current
                .saturating_sub(menu.visible() / 2)
                .min(menu.values.len() - menu.visible());
        }
        self.dropdown = Some(menu);
        self.focus = Some(Action::Choose(field, current));
    }

    pub(super) fn choose(&mut self, field: Dropdown, value: usize) -> Effect {
        let valid = self
            .dropdown
            .as_ref()
            .is_some_and(|m| m.field == field && m.values.contains(&value));
        self.dismiss_dropdown();
        if valid && field.available(self) && field.selected(self) != value {
            field.apply(self, value)
        } else {
            Effect::Redraw
        }
    }

    // Only Enter, Space or a click commits the highlighted item.
    pub fn dropdown_key(&mut self, forward: bool, horizontal: bool) -> bool {
        let Some(menu) = &mut self.dropdown else {
            if let Some(Action::ShowChoices(field)) = self.focus.filter(|_| !horizontal) {
                self.show_choices(field);
                return true;
            }
            return false;
        };
        let Some(Action::Choose(_, value)) = self.focus else {
            return true;
        };
        let Some(i) = menu.values.iter().position(|&v| v == value) else {
            return true;
        };
        let step = if horizontal { menu.rows() } else { 1 };
        let next = if forward {
            (i + step).min(menu.values.len() - 1)
        } else {
            i.saturating_sub(step)
        };
        menu.first = menu
            .first
            .clamp((next + 1).saturating_sub(menu.visible()), next);
        self.hover = None;
        self.focus = Some(Action::Choose(menu.field, menu.values[next]));
        true
    }

    pub fn scroll_dropdown(&mut self, delta: i32) {
        if let Some(menu) = &mut self.dropdown {
            let count = menu.visible();
            menu.first = menu
                .first
                .saturating_add_signed(delta as isize)
                .min(menu.values.len() - count);
            let visible = &menu.values[menu.first..menu.first + count];
            if !matches!(self.focus, Some(Action::Choose(_, v)) if visible.contains(&v)) {
                let index = if delta > 0 { 0 } else { count - 1 };
                self.focus = Some(Action::Choose(menu.field, visible[index]));
            }
            self.hover = None;
        }
    }
}
