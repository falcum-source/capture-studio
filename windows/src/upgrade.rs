//! The update endpoint is compiled into the app.
//! No shell, external updater, admin rights, command-line paths or automatic restart.
use capture_studio::updates::{self, Release, State, VERSION};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{core::HSTRING, Win32::Storage::FileSystem::*};

type Result<T> = std::result::Result<T, &'static str>;
const NETWORK: &str = "Couldn’t reach GitHub. Check your connection and try again.";
const WRITE: &str = "Extract Capture Studio to a folder you can write to, then retry.";
const INVALID: &str = "The downloaded update failed verification. Check again.";
const FILE: &str = "Couldn’t find the app. Restart Capture Studio and try again.";

pub fn check() -> Result<State> {
    let agent = crate::download::https().map_err(|_| NETWORK)?;
    let response = match agent
        .get(updates::LATEST)
        .set("Cache-Control", "no-cache")
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(r) if r.status() == 200 => r,
        Err(ureq::Error::Status(404, _)) => return Ok(State::Unpublished),
        Err(ureq::Error::Status(403 | 429, _)) => {
            return Err("GitHub is limiting update checks. Please try again later.")
        }
        _ => return Err(NETWORK),
    };
    let mut body = Vec::new();
    response
        .into_reader()
        .take(updates::MAX_JSON as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|_| NETWORK)?;
    updates::inspect(&body)
}

fn executable() -> Result<PathBuf> {
    let path = std::env::current_exe().map_err(|_| FILE)?;
    let meta = fs::symlink_metadata(&path).map_err(|_| FILE)?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(FILE);
    }
    Ok(path)
}

// Keep a rollback executable usable even if the latest release is broken.
pub fn automatic() -> bool {
    executable().is_ok_and(|path| auto_enabled(&path))
}

fn auto_enabled(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        !name
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with("capture-studio-previous-")
    })
}

fn staged(exe: &Path, release: &Release) -> PathBuf {
    exe.with_file_name(format!(".capture-studio-{}.download", release.digest))
}

fn program(file: &mut File) -> bool {
    use object::{
        pe::{IMAGE_FILE_DLL, IMAGE_FILE_EXECUTABLE_IMAGE, IMAGE_FILE_MACHINE_AMD64},
        read::{pe::PeFile64, ReadCache},
        LittleEndian,
    };
    let cache = ReadCache::new(file);
    let Ok(pe) = PeFile64::parse(&cache) else {
        return false;
    };
    let header = &pe.nt_headers().file_header;
    header.machine.get(LittleEndian) == IMAGE_FILE_MACHINE_AMD64
        && header.characteristics.get(LittleEndian) & (IMAGE_FILE_DLL | IMAGE_FILE_EXECUTABLE_IMAGE)
            == IMAGE_FILE_EXECUTABLE_IMAGE
}

fn validated(path: &Path, expected: &Release) -> Result<File> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(|_| INVALID)?;
    let info = file.metadata().map_err(|_| INVALID)?;
    if !info.is_file()
        || info.len() != expected.size
        || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
    {
        return Err(INVALID);
    }
    updates::verify(&mut file, io::sink(), expected.size, &expected.digest).map_err(|_| INVALID)?;
    file.rewind().map_err(|_| INVALID)?;
    if !program(&mut file) {
        return Err(INVALID);
    }
    Ok(file)
}

struct Interruptible<'a, R>(R, &'a AtomicBool);
impl<R: Read> Read for Interruptible<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.0.read(buf)
    }
}

pub fn download(release: Release, paused: &AtomicBool) -> Result<State> {
    let path = staged(&executable()?, &release);
    if validated(&path, &release).is_ok() {
        return Ok(State::Ready(release));
    }
    let agent = crate::download::https().map_err(|_| NETWORK)?;
    let mut url = release.address.clone();
    for _ in 0..4 {
        if paused.load(Ordering::Relaxed) {
            return Ok(State::Available(release));
        }
        let response = agent.get(&url).call().map_err(|_| NETWORK)?;
        if matches!(response.status(), 301 | 302 | 303 | 307 | 308) {
            url = response
                .header("Location")
                .filter(|s| updates::redirected(s))
                .ok_or(INVALID)?
                .to_string();
            continue;
        }
        if response.status() != 200 {
            return Err(NETWORK);
        }
        return stage(&path, release, response.into_reader(), paused);
    }
    Err(INVALID)
}

fn stage(path: &Path, release: Release, reader: impl Read, paused: &AtomicBool) -> Result<State> {
    let temp = path.with_extension(format!(
        "{:016x}.partial",
        getrandom::u64().map_err(|_| WRITE)?
    ));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)
        .map_err(|_| WRITE)?;
    let result = (|| {
        let copy = updates::verify(
            Interruptible(reader, paused),
            &mut file,
            release.size,
            &release.digest,
        )
        .and_then(|_| file.sync_all());
        drop(file);
        if paused.load(Ordering::Relaxed) {
            return Ok(State::Available(release));
        }
        copy.map_err(|_| INVALID)?;
        validated(&temp, &release)?;
        fs::rename(&temp, path).map_err(|_| WRITE)?;
        Ok(State::Ready(release))
    })();
    if !matches!(result, Ok(State::Ready(_))) {
        let _ = fs::remove_file(temp);
    }
    result
}

// MoveFileW won't overwrite another copy or an existing backup.
fn move_file(from: &Path, to: &Path) -> bool {
    unsafe {
        MoveFileW(
            &HSTRING::from(from.as_os_str()),
            &HSTRING::from(to.as_os_str()),
        )
        .is_ok()
    }
}

pub fn restart(release: &Release) -> Result<()> {
    replace(&executable()?, release, |exe| {
        std::process::Command::new(exe).spawn().map(|_| ())
    })
}

pub fn install_on_exit(release: &Release) -> Result<()> {
    replace(&executable()?, release, |_| Ok(()))
}

fn replace(
    exe: &Path,
    release: &Release,
    start: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<()> {
    let path = staged(exe, release);
    validated(&path, release)?;
    let nonce = getrandom::u64().map_err(|_| WRITE)?;
    let backup = exe.with_file_name(format!("Capture-Studio-previous-{VERSION}-{nonce:08x}.exe"));
    if !move_file(exe, &backup) {
        return Err(WRITE);
    }
    let installed = move_file(&path, exe);
    if installed {
        // Keep the installed file locked against writes/deletion through CreateProcess.
        if let Ok(_lock) = validated(exe, release) {
            if start(exe).is_ok() {
                return Ok(());
            }
        }
        let _ = move_file(exe, &path);
    }
    if move_file(&backup, exe) {
        Err("Couldn’t install the update. Your original app has been restored.")
    } else {
        Err("Update failed. Open Capture-Studio-previous in the app folder.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn stable_update_stages_and_installs_only_on_exit() {
        use updates::Command;
        let dir = std::env::temp_dir().join(format!("cs-auto-{}", getrandom::u64().unwrap()));
        fs::create_dir(&dir).unwrap();
        let old = dir.join("capture-studio.exe");
        fs::write(&old, b"old version").unwrap();
        assert!(auto_enabled(&old));
        let bytes = fs::read(std::env::current_exe().unwrap()).unwrap();
        let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        let response = serde_json::json!({
            "tag_name":"v9.9.9", "draft":false, "prerelease":false,
            "assets":[{"name":"Capture-Studio-Windows-x64.exe","state":"uploaded",
                "browser_download_url":"https://github.com/falcum-source/capture-studio/releases/download/v9.9.9/Capture-Studio-Windows-x64.exe",
                "size":bytes.len(),"digest":digest}]
        });
        let state = updates::inspect(response.to_string().as_bytes()).unwrap();
        assert_eq!(state.automatic(false, false), Some(Command::Download));
        let State::Available(release) = state else {
            panic!()
        };
        let path = staged(&old, &release);
        let paused = AtomicBool::new(true);
        assert!(matches!(
            stage(&path, release.clone(), &bytes[..], &paused),
            Ok(State::Available(_))
        ));
        paused.store(false, Ordering::Relaxed);
        assert_eq!(
            stage(&path, release.clone(), &bytes[..128], &paused),
            Err(INVALID)
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let state = stage(&path, release.clone(), &bytes[..], &paused).unwrap();
        assert_eq!(state, State::Ready(release.clone()));
        assert_eq!(fs::read(&old).unwrap(), b"old version");
        assert_eq!(state.automatic(true, false), None);
        replace(&old, &release, |_| Ok(())).unwrap();
        assert_eq!(fs::read(&old).unwrap(), bytes);
        let backup = fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().path())
            .find(|p| p != &old)
            .unwrap();
        assert!(!auto_enabled(&backup));
        assert_eq!(fs::read(backup).unwrap(), b"old version");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn capture_can_interrupt_download_without_accepting_partial_data() {
        let pause = AtomicBool::new(true);
        let mut reader = Interruptible(&b"data"[..], &pause);
        assert_eq!(
            reader.read(&mut [0; 4]).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(reader.0.len(), 4);
    }
    #[test]
    fn checks_and_rolls_back_before_launch() {
        // Only use fresh temporary copies. No network or real restart.
        let dir = std::env::temp_dir().join(format!("cs-upgrade-{}", getrandom::u64().unwrap()));
        fs::create_dir(&dir).unwrap();
        let old = dir.join("capture-studio.exe");
        fs::write(&old, b"original").unwrap();
        let image = fs::read(std::env::current_exe().unwrap()).unwrap();
        let release = Release {
            size: image.len() as u64,
            digest: format!("{:x}", Sha256::digest(&image)),
            version: "9.9.9".into(),
            address: String::new(),
        };
        let path = staged(&old, &release);
        fs::write(&path, b"broken").unwrap();
        assert_eq!(replace(&old, &release, |_| panic!()), Err(INVALID));
        assert_eq!(fs::read(&old).unwrap(), b"original");
        fs::write(&path, &image).unwrap();
        assert!(replace(&old, &release, |_| Err(
            io::ErrorKind::PermissionDenied.into()
        ))
        .unwrap_err()
        .contains("restored"));
        assert_eq!(fs::read(&old).unwrap(), b"original");
        replace(&old, &release, |exe| {
            assert_eq!(fs::read(exe)?, image);
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
