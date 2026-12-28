use crate::{draw::Icon, studio::Studio};
use serde::{Deserialize, Serialize};

// Win32 virtual key and MOD_ALT/CONTROL/SHIFT values. Persist numbers, not
// keyboard-layout-dependent labels, and never register plain typing keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Binding {
    pub mods: u32,
    pub key: u16,
}
impl Binding {
    pub fn arrow_step(self) -> Option<(i32, i32)> {
        let step = match self.mods {
            0 => 1,
            4 => 10,
            _ => return None,
        };
        match self.key {
            0x25 => Some((-step, 0)),
            0x26 => Some((0, -step)),
            0x27 => Some((step, 0)),
            0x28 => Some((0, step)),
            _ => None,
        }
    }

    pub fn canvas_action(self) -> Option<crate::editor::Action> {
        use crate::editor::{Action, TransformCommand::*};
        match (self.key, self.mods) {
            (0x45, 2) => Some(Action::Transform(Edit)),
            (0x43, 6) => Some(Action::Transform(Copy)),
            (0x56, 6) => Some(Action::Transform(Paste)),
            (0x52, 2) => Some(Action::Transform(Reset)),
            (0x46, 2) => Some(Action::Transform(Fit)),
            (0x53, 2) => Some(Action::Transform(Stretch)),
            (0x44, 2) => Some(Action::Transform(Centre)),
            (0x47, 2) => Some(Action::Group),
            (0x47, 6) => Some(Action::Ungroup),
            (0x5a, 2) => Some(Action::Undo),
            (0x5a, 4 | 6) => Some(Action::Redo),
            _ => None,
        }
    }
    pub fn valid(self) -> bool {
        self.mods<=7 && self.key != 0x7b && // F12 is reserved for the debugger.
        (matches!(self.key,0x70..=0x87) || self.mods & 3 != 0 &&
            matches!(self.key,0x20|0x21..=0x28|0x2d|0x30..=0x39|0x41..=0x5a|0x60..=0x6f))
    }
    pub fn label(self) -> String {
        let mut buf = String::new();
        if self.mods & 2 != 0 {
            buf.push_str("Ctrl + ");
        }
        if self.mods & 1 != 0 {
            buf.push_str("Alt + ");
        }
        if self.mods & 4 != 0 {
            buf.push_str("Shift + ");
        }
        let key = match self.key {
            0x20 => "Space".to_owned(),
            0x21..=0x28 => [
                "Page Up",
                "Page Down",
                "End",
                "Home",
                "Left",
                "Up",
                "Right",
                "Down",
            ][(self.key - 0x21) as usize]
                .into(),
            0x2d => "Insert".into(),
            0x60..=0x69 => format!("Num {}", self.key - 0x60),
            0x6a..=0x6f => format!(
                "Num {}",
                ["*", "+", "Separator", "-", ".", "/"][(self.key - 0x6a) as usize]
            ),
            0x70..=0x87 => format!("F{}", self.key - 0x6f),
            _ => char::from_u32(self.key as u32).unwrap_or('?').to_string(),
        };
        buf + &key
    }
}
pub const ACTIONS: [&str; 7] = [
    "Save replay",
    "Previous scene",
    "Next scene",
    "Mute microphone",
    "Mute device sound",
    "Start / stop recording",
    "Show studio",
];
pub const REPLAY: usize = 0;
pub const PREVIOUS: usize = 1;
pub const NEXT: usize = 2;
pub const MIC: usize = 3;
pub const DEVICE: usize = 4;
pub const RECORD: usize = 5;
pub const SHOW: usize = 6;
pub const SCENES: usize = ACTIONS.len();
pub const ICONS: [(Icon, &str); 8] = [
    (Icon::Layers, "Scene"),
    (Icon::Gamepad, "Gameplay"),
    (Icon::Camera, "Camera"),
    (Icon::Display, "Desktop"),
    (Icon::Chat, "Chat"),
    (Icon::Mic, "Microphone"),
    (Icon::Clock, "Break"),
    (Icon::Stream, "Live"),
];
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
    pub enabled: bool,
    pub actions: [Option<Binding>; SCENES],
}
impl Default for Shortcuts {
    fn default() -> Self {
        let key = |key| Some(Binding { mods: 6, key });
        Self {
            enabled: true,
            actions: [key(0x77), key(0x75), key(0x76), key(0x78), None, None, None],
        }
    }
}
impl Studio {
    pub fn bindings(&self) -> impl Iterator<Item = Option<Binding>> + '_ {
        self.shortcuts
            .actions
            .iter()
            .copied()
            .chain(self.scenes.iter().map(|s| s.shortcut))
    }
    pub fn bind(&mut self, index: usize, b: Option<Binding>) -> Result<(), String> {
        if let Some(key) = b {
            if key.canvas_action().is_some() {
                return Err("That shortcut is reserved for the canvas.".into());
            }
            if !key.valid() {
                return Err("Use Ctrl or Alt with a key, or a function key other than F12.".into());
            }
            if let Some((other, _)) = self
                .bindings()
                .enumerate()
                .find(|(i, k)| *i != index && *k == Some(key))
            {
                let name = if other < SCENES {
                    ACTIONS[other]
                } else {
                    &self.scenes[other - SCENES].name
                };
                return Err(format!("Already assigned to {name}. Clear it first."));
            }
        }
        let target = if index < SCENES {
            &mut self.shortcuts.actions[index]
        } else {
            &mut self
                .scenes
                .get_mut(index - SCENES)
                .ok_or("Scene unavailable")?
                .shortcut
        };
        *target = b;
        Ok(())
    }
    pub fn target_scene(&self, command: usize) -> Option<usize> {
        let count = self.scenes.len();
        match command {
            PREVIOUS => Some((self.active + count - 1) % count),
            NEXT => Some((self.active + 1) % count),
            i if (SCENES..SCENES + count).contains(&i) => Some(i - SCENES),
            _ => None,
        }
    }
}
