//! Import previews are kept separate from the current studio until the
//! user chooses a collection or target output.
use super::{append, Collection, ObsProfile};
use crate::{
    editor::{Editor, Effect, Page},
    outputs::RECORDING,
    studio::{Scene, MAX_SCENES},
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Home,
    Scenes,
    Profile,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Scenes,
    Profile,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Pick(Pick),
    Import,
    Output(usize),
    ApplyProfile,
}
#[derive(Default)]
pub struct Workspace {
    pub collection: Option<Collection>,
    pub profile: Option<ObsProfile>,
    pub slot: usize,
}
impl Editor {
    pub fn obs_file(&mut self, pick: Pick, path: &Path) -> Result<(), String> {
        match pick {
            Pick::Scenes => {
                self.obs.collection = Some(Collection::read(path)?);
                self.open(Page::Obs(Tab::Scenes));
            }
            Pick::Profile => {
                self.obs.profile = Some(ObsProfile::read(path)?);
                self.obs.slot = RECORDING;
                self.open(Page::Obs(Tab::Profile));
            }
        }
        Ok(())
    }
    fn add_imports(&mut self, scenes: Vec<Scene>, active: usize) -> Result<Effect, String> {
        let count = append(&mut self.doc, scenes, active)?;
        self.open(Page::Studio);
        self.reset_scene();
        self.notice(
            &format!(
                "Added {count} OBS scene{}.",
                if count == 1 { "" } else { "s" }
            ),
            false,
        );
        Ok(Effect::Persist)
    }
    pub fn obs_command(&mut self, cmd: Command) -> Result<Effect, String> {
        match cmd {
            Command::Pick(kind) => return Ok(Effect::PickObs(kind)),
            Command::Import => {
                if self.doc.scenes.len() >= MAX_SCENES {
                    return Err("Remove a scene before importing.".into());
                }
                let c = self
                    .obs
                    .collection
                    .take()
                    .ok_or("Select a collection first.")?;
                let active = c.active;
                return self.add_imports(c.import(false), active);
            }
            Command::Output(slot) => {
                if slot <= RECORDING {
                    self.obs.slot = slot;
                }
            }
            Command::ApplyProfile => {
                let slot = self.obs.slot;
                let profile = self.obs.profile.take().ok_or("Select a profile first.")?;
                let quality = profile.suggested(&self.doc, slot);
                *self.doc.outputs.edit(slot) = quality;
                self.doc.normalise();
                self.open(Page::Studio);
                self.notice(
                    &format!("Imported OBS quality · {}", quality.label()),
                    false,
                );
                return Ok(Effect::Persist);
            }
        }
        Ok(Effect::Redraw)
    }
}
