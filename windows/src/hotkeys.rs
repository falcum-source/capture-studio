use capture_studio::{keys::Binding, studio::Studio};
use windows::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

#[derive(Default)]
pub struct Hotkeys {
    registered: Vec<Option<Binding>>,
}
impl Hotkeys {
    fn requested(doc: &Studio) -> Vec<Option<Binding>> {
        if doc.shortcuts.enabled {
            doc.bindings()
                .map(|b| b.filter(|key| key.canvas_action().is_none()))
                .collect()
        } else {
            Vec::new()
        }
    }
    unsafe fn install(&mut self, h: HWND, requested: &[Option<Binding>]) -> Result<(), String> {
        // Release changed assignments before adding any. This also covers a scene
        // being deleted and later entries moving down by one.
        for (i, key) in self.registered.iter_mut().enumerate() {
            if key.is_some() && requested.get(i) != Some(key) {
                let _ = UnregisterHotKey(h, i as i32);
                *key = None;
            }
        }
        self.registered.resize(requested.len(), None);
        let mut outcome = Ok(());
        for (i, desired) in requested.iter().enumerate() {
            if let Some(key) = desired.filter(|_| self.registered[i].is_none()) {
                if key.valid()
                    && RegisterHotKey(
                        h,
                        i as i32,
                        HOT_KEY_MODIFIERS(key.mods) | MOD_NOREPEAT,
                        key.key as u32,
                    )
                    .is_ok()
                {
                    self.registered[i] = Some(key);
                } else {
                    outcome = Err(format!(
                        "{} is unavailable. Choose a different shortcut.",
                        key.label()
                    ));
                }
            }
        }
        outcome
    }
    pub unsafe fn sync(&mut self, h: HWND, doc: &Studio) -> Result<(), String> {
        self.install(h, &Self::requested(doc))
    }
    pub unsafe fn change(&mut self, h: HWND, doc: &Studio, next: &Studio) -> Result<(), String> {
        if Self::requested(doc) == Self::requested(next) {
            return Ok(());
        }
        let before = self.registered.clone();
        if let Err(message) = self.sync(h, next) {
            let _ = self.install(h, &before);
            return Err(message);
        }
        Ok(())
    }
    pub fn binding(&self, id: usize) -> Option<Binding> {
        self.registered.get(id).copied().flatten()
    }
    pub unsafe fn clear(&mut self, h: HWND) {
        let _ = self.install(h, &[]);
    }
}

pub unsafe fn pressed(key: VIRTUAL_KEY) -> Option<Binding> {
    if matches!(
        key,
        VK_SHIFT
            | VK_CONTROL
            | VK_MENU
            | VK_LWIN
            | VK_RWIN
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_LMENU
            | VK_RMENU
    ) {
        return None;
    }
    let held = |k: VIRTUAL_KEY| u32::from(GetKeyState(k.0 as i32) < 0);
    Some(Binding {
        key: key.0,
        mods: held(VK_MENU) | (held(VK_CONTROL) << 1) | (held(VK_SHIFT) << 2),
    })
}
