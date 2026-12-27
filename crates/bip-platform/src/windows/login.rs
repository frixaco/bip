//! Windows Start at Login via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

use super::focus::wide;
use crate::login::{Launch, LoginStatus};
use std::env;
use windows::{
    Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    },
    core::PCWSTR,
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Bip";

fn is_dev_or_test_profile() -> bool {
    cfg!(test)
        || env::var_os("BIP_DATA_DIR").is_some()
        || env::var_os("BIP_CONFIG_DIR").is_some()
}

pub(crate) fn login_status() -> LoginStatus {
    if is_dev_or_test_profile() {
        return LoginStatus::Unavailable;
    }
    let subkey = wide(RUN_SUBKEY);
    let name = wide(VALUE_NAME);
    let mut hkey = Default::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), Some(0), KEY_READ, &mut hkey) }
        .is_err()
    {
        return LoginStatus::NotRegistered;
    }
    let mut size = 0u32;
    let exists = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        )
    }
    .is_ok()
        && size > 2;
    let _ = unsafe { RegCloseKey(hkey) };
    if exists {
        LoginStatus::Enabled
    } else {
        LoginStatus::NotRegistered
    }
}

pub(crate) fn set_login_enabled(enabled: bool) -> Result<LoginStatus, String> {
    if is_dev_or_test_profile() {
        return Err("Start at login is disabled for isolated dev/test profiles".into());
    }
    let subkey = wide(RUN_SUBKEY);
    let name = wide(VALUE_NAME);
    let mut hkey = Default::default();
    unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        )
    }
    .ok()
    .map_err(|e| e.to_string())?;

    let result = if enabled {
        let exe = env::current_exe().map_err(|e| e.to_string())?;
        let quoted = wide(&format!("\"{}\"", exe.to_string_lossy()));
        let bytes: Vec<u8> = quoted.iter().flat_map(|w| w.to_le_bytes()).collect();
        unsafe { RegSetValueExW(hkey, PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(&bytes)) }
            .ok()
            .map_err(|e| e.to_string())
    } else {
        let _ = unsafe { RegDeleteValueW(hkey, PCWSTR(name.as_ptr())) };
        Ok(())
    };
    let _ = unsafe { RegCloseKey(hkey) };
    result?;
    Ok(if enabled {
        LoginStatus::Enabled
    } else {
        LoginStatus::NotRegistered
    })
}

pub(crate) fn launch() -> Result<Launch, String> {
    Ok(Launch::Ordinary)
}
