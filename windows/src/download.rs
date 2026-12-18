//! Windows uses Schannel and the OS certificate store. Check both the
//! downloaded numeric tables and the packed inference weights.
use capture_studio::sound::weights;
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::Arc,
    time::Duration,
};

const MODEL:&str="https://raw.githubusercontent.com/falcum-source/voice-app/3a8d4fce2530f11f5389e0c82935fe792c4e2e6d/app/native/rnnoise2/rnnoise_data_little.c";
const TABLE_SHA: &str = "eea1aa6fd8726d161876508a6f7d79022bf6ec82508660b4c1ac27c4f9b76c04";
const TABLE_LEN: u64 = 30_121_147;

pub fn https() -> io::Result<ureq::Agent> {
    let ssl = native_tls::TlsConnector::new().map_err(io::Error::other)?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(ssl))
        .https_only(true)
        .redirects(0)
        .user_agent(concat!("CaptureStudio/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .timeout_write(Duration::from_secs(10))
        .build())
}
pub fn copy_verified(src: impl Read, dest: &Path, len: u64, sha: &str) -> io::Result<()> {
    let mut out = OpenOptions::new().create_new(true).write(true).open(dest)?;
    capture_studio::updates::verify(src, &mut out, len, sha)?;
    out.sync_all()
}
extern "C" {
    fn cs_pack_model(input: *const u16, output: *const u16) -> i32;
}
pub fn model(path: &Path) -> io::Result<()> {
    if weights(path).is_some() {
        return Ok(());
    }
    let raw = path.with_extension(format!("{}.tables", std::process::id()));
    let packed = raw.with_extension("pack");
    let result = (|| {
        let response = https()?.get(MODEL).call().map_err(io::Error::other)?;
        if response.status() != 200 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        copy_verified(response.into_reader(), &raw, TABLE_LEN, TABLE_SHA)?;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&packed)?;
        drop(output);
        if unsafe { cs_pack_model(wide(&raw).as_ptr(), wide(&packed).as_ptr()) } == 0
            || weights(&packed).is_none()
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        fs::rename(&packed, path)
    })();
    let _ = fs::remove_file(raw);
    let _ = fs::remove_file(packed);
    result
}
