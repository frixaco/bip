//! OS keychain secret storage for extensions, scoped by service (`com.frixaco.bip.ext.<name>`).

#[cfg(target_os = "macos")]
use crate::Mac;

pub trait Secrets {
    fn secret_get(&self, service: &str, account: &str) -> Result<Option<String>, String>;
    fn secret_set(&self, service: &str, account: &str, value: &str) -> Result<(), String>;
    fn secret_delete(&self, service: &str, account: &str) -> Result<(), String>;
}

#[cfg(target_os = "macos")]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

#[cfg(target_os = "macos")]
impl Secrets for Mac {
    fn secret_get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        use security_framework::passwords::{PasswordOptions, generic_password};
        match generic_password(PasswordOptions::new_generic_password(service, account)) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| "Stored secret is not valid UTF-8".into()),
            Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn secret_set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        security_framework::passwords::set_generic_password(service, account, value.as_bytes())
            .map_err(|e| e.to_string())
    }

    fn secret_delete(&self, service: &str, account: &str) -> Result<(), String> {
        match security_framework::passwords::delete_generic_password(service, account) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}
