//! Import is data-only. Opening a scene collection never loads a library,
//! follows a URL, copies browser-source credentials or changes the OBS files.
mod collection;
mod profile;
mod workspace;
use crate::studio::{Scene, Studio, MAX_SCENES};
pub use collection::{parse_collection, Collection};
pub use profile::ObsProfile;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek},
    path::{Path, PathBuf},
};
pub use workspace::{Command, Pick, Tab, Workspace};

pub const MAX_MODULES: usize = 24;
pub const MAX_COLLECTION: u64 = 16 * 1024 * 1024;
const MAX_DLL: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileRef {
    pub path: PathBuf,
    pub sha256: String,
}
impl FileRef {
    pub fn from_bytes(path: &Path, data: &[u8]) -> Self {
        Self {
            path: path.to_owned(),
            sha256: format!("{:x}", Sha256::digest(data)),
        }
    }
    pub fn checked_bytes(&self) -> Result<Vec<u8>, String> {
        let data = read_limit(&self.path, MAX_COLLECTION)?;
        if Self::from_bytes(&self.path, &data) != *self {
            return Err("The collection changed. Review it again before linking.".into());
        }
        Ok(data)
    }
    pub fn label(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
    }
    pub fn library(path: &Path) -> Result<Self, String> {
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
            || !local(path)
        {
            return Err("Choose a local 64-bit OBS DLL.".into());
        }
        let mut f = File::open(path).map_err(|_| "Can’t read this DLL.")?;
        let meta = f.metadata().map_err(|_| "Can’t read this DLL.")?;
        if !meta.is_file() || meta.len() > MAX_DLL {
            return Err("Choose a DLL under 256 MB.".into());
        }
        validate_pe(
            &mut f,
            path.file_name()
                .unwrap_or_default()
                .eq_ignore_ascii_case("obs.dll"),
        )?;
        f.rewind().map_err(|_| "Can’t read the DLL.")?;
        let mut digest = Sha256::new();
        let size = std::io::copy(&mut f.take(MAX_DLL + 1), &mut digest)
            .map_err(|_| "Can’t check this DLL.")?;
        if size != meta.len() {
            return Err("The file changed while reading it.".into());
        }
        Ok(Self {
            path: path.to_path_buf(),
            sha256: format!("{:x}", digest.finalize()),
        })
    }
    pub fn verify(&self) -> Result<(), String> {
        if &Self::library(&self.path)? != self {
            return Err(format!(
                "{} changed. Import it again to review this version.",
                self.label()
            ));
        }
        Ok(())
    }
}
// Read the export table as data before showing the trust prompt. This
// is a compatibility check, not a way to certify third-party code as safe.
fn validate_pe(file: &mut File, runtime: bool) -> Result<(), String> {
    use object::{
        pe::{IMAGE_FILE_DLL, IMAGE_FILE_MACHINE_AMD64},
        read::{pe::PeFile64, ReadCache},
        LittleEndian,
    };
    let msg = "Choose a Windows x64 DLL for OBS.";
    let cache = ReadCache::new(file);
    let dll = PeFile64::parse(&cache).map_err(|_| msg)?;
    let header = &dll.nt_headers().file_header;
    if header.machine.get(LittleEndian) != IMAGE_FILE_MACHINE_AMD64
        || header.characteristics.get(LittleEndian) & IMAGE_FILE_DLL == 0
    {
        return Err(msg.into());
    }
    let table = dll.export_table().map_err(|_| msg)?.ok_or(msg)?;
    let required = if runtime {
        ["obs_startup", "obs_open_module", "obs_load_sources"]
    } else {
        [
            "obs_module_load",
            "obs_module_set_pointer",
            "obs_module_ver",
        ]
    };
    for name in required {
        if !table.name_iter().take(16384).any(|(ptr, _)| {
            table
                .name_from_pointer(ptr)
                .is_ok_and(|s| s == name.as_bytes())
        }) {
            return Err(format!("This file is missing the OBS function {name}."));
        }
    }
    Ok(())
}
pub fn local(path: &Path) -> bool {
    let s = path.to_string_lossy();
    !s.starts_with(['\\']) && !s.starts_with("//") && !s.contains("://") && !s.contains('\0')
}
pub fn read_limit(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    if !local(path) {
        return Err("Choose a local file.".into());
    }
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(|_| "Can’t read that file.")?;
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= limit)
    {
        return Err("File is too large to import.".into());
    }
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Can’t read that file.")?;
    if bytes.len() as u64 > limit {
        return Err("File is too large to import.".into());
    }
    Ok(bytes)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Module {
    pub file: FileRef,
    pub enabled: bool,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Plugins {
    pub runtime: Option<FileRef>,
    pub modules: Vec<Module>,
}
impl Plugins {
    pub fn add(&mut self, file: FileRef) -> Result<(), String> {
        if file.label().eq_ignore_ascii_case("obs.dll") {
            self.runtime = Some(file);
            return Ok(());
        }
        if let Some(m) = self
            .modules
            .iter_mut()
            .find(|m| m.file.label().eq_ignore_ascii_case(&file.label()))
        {
            m.file = file;
            m.enabled = true;
            return Ok(());
        }
        if self.modules.len() >= MAX_MODULES {
            return Err("Remove a plugin before adding another.".into());
        }
        self.modules.push(Module {
            file,
            enabled: true,
        });
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Link {
    Collection {
        file: FileRef,
        scene: String,
        width: u32,
        height: u32,
    },
    Input {
        id: String,
    },
}
impl Link {
    pub fn label(&self) -> &str {
        match self {
            Self::Collection { scene, .. } => scene,
            Self::Input { id } => id,
        }
    }
}

pub fn append(doc: &mut Studio, mut scenes: Vec<Scene>, active: usize) -> Result<usize, String> {
    let room = MAX_SCENES.saturating_sub(doc.scenes.len());
    if room == 0 || scenes.is_empty() {
        return Err("Make room in Scenes before importing.".into());
    }
    scenes.truncate(room);
    let count = scenes.len();
    let first = doc.scenes.len();
    for mut scene in scenes {
        let stem = scene.name.chars().take(68).collect::<String>();
        let mut n = 2;
        while doc
            .scenes
            .iter()
            .any(|s| s.name.eq_ignore_ascii_case(&scene.name))
        {
            scene.name = format!("{stem} ({n})");
            n += 1;
        }
        doc.scenes.push(scene);
    }
    doc.active = first + if active < count { active } else { 0 };
    doc.normalise();
    Ok(count)
}

#[test]
fn no_network_paths_or_executables_from_json() {
    assert!(!local(Path::new(r"\\network\share\picture.png")));
    assert!(!local(Path::new("//host/file.png")));
    assert!(!local(Path::new("https://example.org/overlay.png")));
    assert!(FileRef::library(Path::new("plugin.dll")).is_err());
}
