//! Protect the whole optional configuration (including CSS) with user-scoped
//! Windows DPAPI. The scene stores only the resulting opaque device ID. Copying
//! a scene shares that ID, while applying a new source generates a new one.
use super::BrowserDraft;
use base64::{engine::general_purpose::STANDARD, Engine};
use windows::Win32::{
    Foundation::{LocalFree, HLOCAL},
    Security::Cryptography::*,
};

const PREFIX: &str = "browser-v1:";

fn dpapi(input: &mut [u8], protect: bool) -> Option<Vec<u8>> {
    let blob = |data: &mut [u8]| CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_mut_ptr(),
    };
    let input = blob(input);
    let mut purpose = *b"Capture Studio browser source v1";
    let entropy = blob(&mut purpose);
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(
                &input,
                None,
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .ok()?;
        if output.pbData.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = data.to_vec();
        data.fill(0);
        let _ = LocalFree(HLOCAL(output.pbData.cast()));
        Some(result)
    }
}

pub(super) fn save(address: &str, options: &BrowserDraft) -> Option<String> {
    if !options.remember {
        return Some(String::new());
    }
    let mut data = serde_json::to_vec(&(address, options)).ok()?;
    let encrypted = dpapi(&mut data, true);
    data.fill(0);
    Some(format!("{PREFIX}{}", STANDARD.encode(encrypted?)))
}

pub(in crate::desktop) fn read(device: &str) -> Option<(String, BrowserDraft)> {
    if device.len() > 96 * 1024 {
        return None;
    }
    let mut encrypted = STANDARD.decode(device.strip_prefix(PREFIX)?).ok()?;
    let mut data = dpapi(&mut encrypted, false)?;
    let result = serde_json::from_slice::<(String, BrowserDraft)>(&data);
    data.fill(0);
    result
        .ok()
        .filter(|(address, opts)| opts.remember && opts.validate(address).is_ok())
}

#[test]
fn remember_is_opt_in_and_windows_restores_the_original_settings() {
    let address = "file:///C:/Users/Test/overlay.html?token=private";
    let mut options = BrowserDraft::default();
    assert_eq!(save(address, &options).unwrap(), "");
    assert!(read(address).is_none());
    options.remember = true;
    options.mute = true;
    options.width = "1920".into();
    let protected = save(address, &options).unwrap();
    assert!(!protected.contains("overlay.html") && !protected.contains("token="));
    let (page, restored) = read(&protected).unwrap();
    assert_eq!(page, address);
    assert!(restored.mute && restored.remember);
    assert_eq!(restored.width, "1920");
    assert_eq!(restored.css, options.css);
}
