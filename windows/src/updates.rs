//! Stable Windows releases from the project's GitHub repository.
//! Never accept a download address from a settings file or user input.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD_LABEL: &str = concat!("v", env!("CARGO_PKG_VERSION"));
pub const LATEST: &str =
    "https://api.github.com/repos/falcum-source/capture-studio/releases/latest";
pub const MAX_JSON: usize = 512 * 1024;
const REPOSITORY: &str = "https://github.com/falcum-source/capture-studio/releases/download";
const FILE: &str = "Capture-Studio-Windows-x64.exe";
const MANIFEST: &str = "Capture-Studio-Windows-x64.json";
const STABLE: &str = "https://github.com/falcum-source/capture-studio/releases/latest/download/Capture-Studio-Windows-x64.json";
const INVALID: &str = "The release information could not be verified.";
const NETWORK: &str = "Couldn’t reach GitHub. Check your connection and try again.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub size: u64,
    pub digest: String,
    pub address: String,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Checking,
    Unpublished,
    Current,
    Available(Release),
    Downloading,
    Ready(Release),
    Error(&'static str),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Check,
    Download,
    Install,
}

impl State {
    /// Periodic checks may retry a failed request. Completion callbacks may
    /// only advance an existing download, never trigger another check loop.
    pub fn automatic(&self, periodic: bool, busy: bool) -> Option<Command> {
        if busy {
            return None;
        }
        match self {
            Self::Idle => Some(Command::Check),
            Self::Current | Self::Unpublished | Self::Error(_) if periodic => Some(Command::Check),
            Self::Available(_) => Some(Command::Download),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct GitHub {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
    digest: Option<String>,
    state: String,
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let v = parts.next()?;
        if v.len() > 6
            || v.is_empty()
            || (v.len() > 1 && v.starts_with('0'))
            || !v.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        *n = v.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The caller disables automatic redirects. GitHub's stable download link
/// identifies the latest tag without consuming the shared REST API quota.
pub fn check(mut get: impl FnMut(&str) -> Option<ureq::Response>) -> Result<State, &'static str> {
    if let Some(response) = get(STABLE) {
        if matches!(response.status(), 301 | 302 | 303 | 307 | 308) {
            let location = response.header("Location").ok_or(INVALID)?;
            let tag = location
                .strip_prefix(&format!("{REPOSITORY}/v"))
                .and_then(|s| s.strip_suffix(&format!("/{MANIFEST}")))
                .ok_or(INVALID)?;
            if version(tag).ok_or(INVALID)? <= version(VERSION).ok_or(INVALID)? {
                return Ok(State::Current);
            }
            let mut url = location.to_owned();
            for _ in 0..4 {
                let Some(asset) = get(&url) else { break };
                match asset.status() {
                    200 => return inspect_tag(&body(asset)?, Some(tag)),
                    301 | 302 | 303 | 307 | 308 => {
                        url = asset
                            .header("Location")
                            .filter(|s| redirected(s))
                            .ok_or(INVALID)?
                            .to_owned();
                    }
                    _ => break,
                }
            }
        }
    }

    // Older releases may have no manifest. Never fall back on invalid metadata.
    let response = get(LATEST).ok_or(NETWORK)?;
    match response.status() {
        200 => inspect(&body(response)?),
        404 => Ok(State::Unpublished),
        403 | 429 => Err("GitHub blocked both checks. Try later or use GitHub Releases."),
        _ => Err(NETWORK),
    }
}

fn body(response: ureq::Response) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_JSON as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| NETWORK)?;
    Ok(bytes)
}

pub fn inspect(body: &[u8]) -> Result<State, &'static str> {
    inspect_tag(body, None)
}

fn inspect_tag(body: &[u8], expected_tag: Option<&str>) -> Result<State, &'static str> {
    if body.len() > MAX_JSON {
        return Err(INVALID);
    }
    let meta: GitHub = serde_json::from_slice(body).map_err(|_| INVALID)?;
    if meta.draft || meta.prerelease {
        return Err(INVALID);
    }
    let tag = meta.tag_name.strip_prefix('v').ok_or(INVALID)?;
    if expected_tag.is_some_and(|expected| expected != tag) {
        return Err(INVALID);
    }
    if version(tag).ok_or(INVALID)? <= version(VERSION).ok_or(INVALID)? {
        return Ok(State::Current);
    }
    let mut found = meta.assets.into_iter().filter(|a| a.name == FILE);
    let asset = found
        .next()
        .ok_or("This release has no Windows x64 update yet.")?;
    let expected = format!("{REPOSITORY}/v{tag}/{FILE}");
    if asset.browser_download_url != expected
        || !(65_536..=67_108_864).contains(&asset.size)
        || asset.state != "uploaded"
        || found.next().is_some()
    {
        return Err(INVALID);
    }
    let digest = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or(INVALID)?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(INVALID);
    }
    Ok(State::Available(Release {
        version: tag.into(),
        size: asset.size,
        digest: digest.to_ascii_lowercase(),
        address: expected,
    }))
}

pub fn redirected(address: &str) -> bool {
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none()
        && matches!(
            url.host_str(),
            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        )
}

// Exact size and SHA-256 from the authenticated GitHub response, checked
// again against the file on disk immediately before replacing the program.
pub fn verify(
    mut source: impl Read,
    mut destination: impl Write,
    len: u64,
    digest: &str,
) -> io::Result<()> {
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut total = 0;
    loop {
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > len {
            return Err(io::ErrorKind::InvalidData.into());
        }
        hash.update(&buf[..n]);
        destination.write_all(&buf[..n])?;
    }
    if total != len || format!("{:x}", hash.finalize()) != digest {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn redirect(location: &str) -> ureq::Response {
        format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\n\r\n")
            .parse()
            .unwrap()
    }

    #[test]
    fn stable_download_needs_no_api_quota_and_checks_the_tag() {
        let address = format!("{REPOSITORY}/v9.1.0/{MANIFEST}");
        let cdn = "https://release-assets.githubusercontent.com/metadata";
        let info = json!({"tag_name":"v9.1.0","draft":false,"prerelease":false,
            "assets":[{"name":FILE,"state":"uploaded","size":100_000,
                "browser_download_url":format!("{REPOSITORY}/v9.1.0/{FILE}"),
                "digest":format!("sha256:{}", "a".repeat(64))}]})
        .to_string();
        let run = |body: &str| {
            check(|url| {
                Some(match url {
                    STABLE => redirect(&address),
                    s if s == address => redirect(cdn),
                    s if s == cdn => ureq::Response::new(200, "OK", body).unwrap(),
                    _ => panic!("unexpected request"),
                })
            })
        };
        assert!(matches!(run(&info), Ok(State::Available(r)) if r.version == "9.1.0"));
        assert_eq!(run(&info.replace("9.1.0", "9.1.1")), Err(INVALID));
        assert_eq!(run(&"x".repeat(MAX_JSON + 1)), Err(INVALID));
        assert_eq!(
            check(|url| {
                assert_eq!(url, STABLE);
                Some(redirect(&format!("{REPOSITORY}/v{VERSION}/{MANIFEST}")))
            }),
            Ok(State::Current)
        );
    }

    #[test]
    fn release_redirects_are_pinned_and_missing_manifest_falls_back_once() {
        for unsafe_url in [
            format!("https://example.com/v9.1.0/{MANIFEST}"),
            format!("{REPOSITORY}/v9.1.0-beta/{MANIFEST}"),
            format!("{REPOSITORY}/v9.1.0/{FILE}"),
        ] {
            assert_eq!(
                check(|url| {
                    assert_eq!(url, STABLE);
                    Some(redirect(&unsafe_url))
                }),
                Err(INVALID)
            );
        }
        let mut calls = vec![];
        let result = check(|url| {
            calls.push(url.to_owned());
            Some(match url {
                STABLE => ureq::Response::new(404, "Missing", "").unwrap(),
                LATEST => ureq::Response::new(
                    200,
                    "OK",
                    r#"{"tag_name":"v0.0.1","draft":false,"prerelease":false,"assets":[]}"#,
                )
                .unwrap(),
                _ => panic!("unexpected request"),
            })
        });
        assert_eq!(result, Ok(State::Current));
        assert_eq!(calls, [STABLE, LATEST]);
    }

    #[test]
    fn background_updates_defer_during_capture_and_never_request_restart() {
        use State::*;
        let release = Release {
            version: "9.0.0".into(),
            address: String::new(),
            size: 100_000,
            digest: "a".repeat(64),
        };
        assert_eq!(Idle.automatic(false, false), Some(Command::Check));
        assert_eq!(
            Available(release.clone()).automatic(false, false),
            Some(Command::Download)
        );
        for state in [Current, Unpublished, Error("Offline")] {
            assert_eq!(state.automatic(false, false), None);
            assert_eq!(state.automatic(true, false), Some(Command::Check));
        }
        for state in [Idle, Available(release.clone()), Current, Error("Offline")] {
            assert_eq!(state.automatic(true, true), None);
        }
        for state in [Checking, Downloading, Ready(release)] {
            assert_eq!(state.automatic(true, false), None);
        }
    }
    #[test]
    fn only_a_newer_verified_release_from_this_repo() {
        let mut data = json!({"tag_name":"v9.10.1","draft":false,"prerelease":false,
          "assets":[{"name":FILE,"state":"uploaded","browser_download_url":format!("{REPOSITORY}/v9.10.1/{FILE}"),"size":2100345,"digest":format!("sha256:{}","a".repeat(64))}]});
        let read = |v: &serde_json::Value| inspect(&serde_json::to_vec(v).unwrap());
        assert!(matches!(read(&data), Ok(State::Available(_))));
        for (k, v) in [
            ("size", json!(0)),
            ("digest", json!(null)),
            ("digest", json!("sha256:invalid")),
            (
                "browser_download_url",
                json!("https://example.com/update.exe"),
            ),
            ("state", json!("pending")),
        ] {
            let mut bad = data.clone();
            bad["assets"][0][k] = v;
            assert!(read(&bad).is_err());
        }
        for flag in ["draft", "prerelease"] {
            let mut hidden = data.clone();
            hidden[flag] = json!(true);
            assert!(read(&hidden).is_err());
        }
        for tag in ["v2.9.9-beta", "v1.0", "v1.0.0/../", "v01.2.3", "v1.2.3.4"] {
            data["tag_name"] = json!(tag);
            assert!(read(&data).is_err());
        }
        data["tag_name"] = json!(format!("v{VERSION}"));
        assert_eq!(read(&data), Ok(State::Current));
        data["tag_name"] = json!("v0.0.0");
        assert_eq!(read(&data), Ok(State::Current));
        data["prerelease"] = json!(true);
        assert!(read(&data).is_err());
        assert!(version("1.11.0") > version("1.9.2"));
    }
    #[test]
    fn verify_content_and_redirects() {
        assert!(redirected(
            "https://release-assets.githubusercontent.com/a?t=1"
        ));
        for url in [
            "http://release-assets.githubusercontent.com/a",
            "https://objects.githubusercontent.com.bad.site/a",
            "https://objects.githubusercontent.com:777/a",
            "https://user@objects.githubusercontent.com/a",
        ] {
            assert!(!redirected(url));
        }
        let bytes = b"test program";
        let hash = format!("{:x}", Sha256::digest(bytes));
        let mut dest = Vec::new();
        verify(&bytes[..], &mut dest, 12, &hash).unwrap();
        assert_eq!(&dest, bytes);
        for size in [11, 12, 13] {
            assert!(verify(&bytes[..], io::sink(), size, "tampered").is_err());
        }
        for size in [11, 13] {
            assert!(verify(&bytes[..], io::sink(), size, &hash).is_err());
        }
    }
}
