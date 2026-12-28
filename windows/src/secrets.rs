//! Credentials belong to the current Windows user. No keys go into profile
//! JSON, URLs, UI status messages or diagnostic reports.
use windows::{
    core::{Result, HSTRING, PWSTR},
    Win32::{Foundation::E_INVALIDARG, Security::Credentials::*},
};

pub fn read(target: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut p = std::ptr::null_mut();
        CredReadW(&HSTRING::from(target), CRED_TYPE_GENERIC, 0, &mut p).ok()?;
        let credential = p.as_ref()?;
        let n = credential.CredentialBlobSize as usize;
        let result = if n > 0 && n <= 2560 && !credential.CredentialBlob.is_null() {
            let bytes = std::slice::from_raw_parts_mut(credential.CredentialBlob, n);
            let copy = bytes.to_vec();
            bytes.fill(0);
            Some(copy)
        } else {
            None
        };
        CredFree(p.cast());
        result
    }
}
pub fn write(target: &str, blob: &mut [u8]) -> Result<()> {
    if blob.is_empty() || blob.len() > 2560 || target.contains('\0') {
        blob.fill(0);
        return Err(E_INVALIDARG.into());
    }
    let mut name = target.encode_utf16().chain([0]).collect::<Vec<_>>();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        CredentialBlob: blob.as_mut_ptr(),
        CredentialBlobSize: blob.len() as u32,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    let result = unsafe { CredWriteW(&credential, 0) };
    blob.fill(0);
    result
}

pub fn remove(target: &str) -> bool {
    unsafe {
        match CredDeleteW(&HSTRING::from(target), CRED_TYPE_GENERIC, 0) {
            Ok(()) => true,
            Err(e) => e.code() == windows::Win32::Foundation::ERROR_NOT_FOUND.to_hresult(),
        }
    }
}
