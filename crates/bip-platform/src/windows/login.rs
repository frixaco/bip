//! Windows Start at Login via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

use super::win_util::{RegKey, wide};
use crate::login::{Launch, LoginStatus};
use std::{env, path::Path};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegDeleteValueW, RegSetValueExW,
        },
    },
    core::PCWSTR,
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Bip";

fn is_dev_or_test_profile() -> bool {
    cfg!(test)
        || env::var_os("BIP_DATA_DIR").is_some_and(|v| !v.is_empty())
        || env::var_os("BIP_CONFIG_DIR").is_some_and(|v| !v.is_empty())
}

fn normalize_exe_path(raw: &str) -> String {
    let trimmed = raw.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed)
        .trim();
    let stripped = unquoted.strip_prefix(r"\\?\").unwrap_or(unquoted);
    stripped.replace('/', "\\").to_ascii_lowercase()
}

fn matches_current_exe(reg_value: &str, current_exe: &Path) -> bool {
    let reg_norm = normalize_exe_path(reg_value);
    if reg_norm.is_empty() {
        return false;
    }
    let cur_norm = normalize_exe_path(&current_exe.to_string_lossy());
    if reg_norm == cur_norm {
        return true;
    }
    if let Ok(canon) = current_exe.canonicalize() {
        return reg_norm == normalize_exe_path(&canon.to_string_lossy());
    }
    false
}

pub(crate) fn login_status() -> LoginStatus {
    if is_dev_or_test_profile() {
        return LoginStatus::Unavailable;
    }
    let Ok(exe) = env::current_exe() else {
        return LoginStatus::NotRegistered;
    };
    let Ok(key) = RegKey::open(HKEY_CURRENT_USER, RUN_SUBKEY, KEY_READ) else {
        return LoginStatus::NotRegistered;
    };
    match key.read_string(VALUE_NAME, &[REG_SZ]) {
        Some((kind, val)) if kind == REG_SZ && matches_current_exe(&val, &exe) => {
            LoginStatus::Enabled
        }
        _ => LoginStatus::NotRegistered,
    }
}

pub(crate) fn set_login_enabled(enabled: bool) -> Result<LoginStatus, String> {
    if is_dev_or_test_profile() {
        return Err("Start at login is disabled for isolated dev/test profiles".into());
    }
    let key = RegKey::open(HKEY_CURRENT_USER, RUN_SUBKEY, KEY_WRITE)
        .map_err(|e| windows::core::Error::from(e).to_string())?;
    let name = wide(VALUE_NAME);

    if enabled {
        let exe = env::current_exe().map_err(|e| e.to_string())?;
        let quoted = wide(&format!("\"{}\"", exe.to_string_lossy()));
        let bytes: Vec<u8> = quoted.iter().flat_map(|w| w.to_le_bytes()).collect();
        unsafe { RegSetValueExW(key.raw(), PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(&bytes)) }
            .ok()
            .map_err(|e| e.to_string())?;
        Ok(LoginStatus::Enabled)
    } else {
        let err = unsafe { RegDeleteValueW(key.raw(), PCWSTR(name.as_ptr())) };
        if err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND {
            Ok(LoginStatus::NotRegistered)
        } else {
            Err(windows::core::Error::from(err).to_string())
        }
    }
}

pub(crate) fn launch() -> Result<Launch, String> {
    Ok(Launch::Ordinary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn matches_quoted_unquoted_and_case_insensitive_exe_paths() {
        let exe = PathBuf::from(r"C:\Users\Alice\AppData\Local\Programs\Bip\Bip.exe");
        assert!(matches_current_exe(
            r#""C:\Users\Alice\AppData\Local\Programs\Bip\Bip.exe""#,
            &exe
        ));
        assert!(matches_current_exe(
            r"c:\users\alice\appdata\local\programs\bip\bip.exe",
            &exe
        ));
        assert!(!matches_current_exe(
            r#""C:\Other\Bip.exe""#,
            &exe
        ));
        assert!(!matches_current_exe("", &exe));
    }

    #[test]
    fn test_profile_reports_unavailable_and_refuses_registry_mutation() {
        assert_eq!(login_status(), LoginStatus::Unavailable);
        assert!(set_login_enabled(true).is_err());
        assert!(set_login_enabled(false).is_err());
    }
}
