//! Windows Credential Manager (`CredReadW` / `CredWriteW` / `CredDeleteW`) for `Secrets`.

use super::focus::wide;
use std::ptr;
use windows::{
    Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
            CredReadW, CredWriteW,
        },
    },
    core::{PCWSTR, PWSTR},
};

fn target_name(service: &str, account: &str) -> String {
    format!("{service}/{account}")
}

pub(crate) fn get(service: &str, account: &str) -> Result<Option<String>, String> {
    let target = wide(&target_name(service, account));
    let mut cred_ptr: *mut CREDENTIALW = ptr::null_mut();
    let ok = unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0), &mut cred_ptr) };
    if ok.is_err() {
        let err = unsafe { GetLastError() };
        if err == ERROR_NOT_FOUND {
            return Ok(None);
        }
        return Err(format!("Could not read Windows credential: {err:?}"));
    }
    if cred_ptr.is_null() {
        return Ok(None);
    }
    let secret = unsafe {
        let cred = &*cred_ptr;
        let len = cred.CredentialBlobSize as usize;
        let result = if len == 0 || cred.CredentialBlob.is_null() {
            Ok(Some(String::new()))
        } else {
            let bytes = std::slice::from_raw_parts(cred.CredentialBlob, len);
            String::from_utf8(bytes.to_vec())
                .map(Some)
                .map_err(|_| "Stored Windows credential is not valid UTF-8".to_owned())
        };
        CredFree(cred_ptr.cast());
        result
    };
    secret
}

pub(crate) fn set(service: &str, account: &str, value: &str) -> Result<(), String> {
    let mut target = wide(&target_name(service, account));
    let mut user = wide(account);
    let mut blob = value.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: if blob.is_empty() {
            ptr::null_mut()
        } else {
            blob.as_mut_ptr()
        },
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_mut_ptr()),
        ..Default::default()
    };
    unsafe { CredWriteW(&cred, 0) }.map_err(|e| format!("Could not save Windows credential: {e}"))
}

pub(crate) fn delete(service: &str, account: &str) -> Result<(), String> {
    let target = wide(&target_name(service, account));
    let res = unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0)) };
    if res.is_err() {
        let err = unsafe { GetLastError() };
        if err == ERROR_NOT_FOUND {
            return Ok(());
        }
        return Err(format!("Could not delete Windows credential: {err:?}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_deletes_windows_credential() {
        let service = format!("com.frixaco.bip.test.{}", std::process::id());
        let account = "unit-secret";
        let _ = delete(&service, account);
        assert_eq!(get(&service, account).unwrap(), None);
        set(&service, account, "top-secret-42").unwrap();
        assert_eq!(get(&service, account).unwrap().as_deref(), Some("top-secret-42"));
        delete(&service, account).unwrap();
        assert_eq!(get(&service, account).unwrap(), None);
    }
}
