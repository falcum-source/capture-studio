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
fn browser_sources_survive_a_studio_restart_without_saving_plain_text() {
    use capture_studio::{
        editor::{Action, Editor, Effect, SourceList},
        studio::{Studio, VideoSource},
    };

    for (address, local) in [
        (r"C:\Overlays\100% #1\Live banner.html", true),
        ("https://example.org/overlay.html?token=private#live", false),
        ("http://localhost:9000/widget", false),
    ] {
        let mut ui = Editor::new(Studio::default());
        ui.action(Action::Browse(SourceList::Browser), "");
        ui.browser.local = local;
        ui.browser.mute = true;
        ui.browser.width = "1920".into();
        ui.browser.css = "body { color: lime; }".into();
        assert_eq!(ui.action(Action::Apply, address), Effect::OpenBrowser);
        let device = save(address, &ui.browser).unwrap();
        assert!(ui.select_target(VideoSource {
            kind: SourceList::Browser,
            device,
            name: String::new(),
            session: Some((1, "Browser · session label".into())),
        }));

        let json = serde_json::to_string(&ui.doc).unwrap();
        for private in [
            "Live banner.html",
            "token=private",
            "localhost:",
            "color: lime",
            "session label",
        ] {
            assert!(!json.contains(private));
        }
        let doc = Studio::read(&json, || 0);
        let source = doc.scene().layers[0].video().unwrap();
        assert!(source.session.is_none());
        let (page, restored) = read(&source.device).unwrap();
        assert_eq!(page, address);
        assert_eq!(restored.local, local);
        assert!(restored.mute && restored.remember);
        assert_eq!(restored.width, "1920");
        assert_eq!(restored.css, "body { color: lime; }");
    }
}

#[test]
fn session_only_pages_leave_no_saved_link() {
    let address = "https://example.org/overlay.html?token=private";
    let options = BrowserDraft {
        remember: false,
        ..BrowserDraft::default()
    };
    assert_eq!(save(address, &options).unwrap(), "");
    assert!(read("").is_none());
    assert!(read(address).is_none());
}
