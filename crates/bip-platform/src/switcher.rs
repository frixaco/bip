use crate::{Accessibility, Mac};
use serde_json::Value;
use std::ffi::{CStr, c_char};

pub trait Switcher {
    fn configure_switcher(&self, enabled: bool, pictures: bool, hide: &str) -> Result<(), String>;
    fn windows(&self) -> Result<Value, String>;
    fn focus_window(&self, id: u32) -> Result<(), String>;
    fn screen_access(&self) -> bool;
    fn request_screen_access(&self);
}

unsafe extern "C" {
    fn bip_switcher(
        enabled: bool,
        pictures: bool,
        filter: u8,
        trusted: extern "C" fn() -> bool,
    ) -> u8;
    fn bip_windows() -> *mut c_char;
    fn bip_focus_window(id: u32) -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

extern "C" fn trusted() -> bool {
    Mac.full_access()
}

fn filter(pictures: bool, hide: &str) -> Option<u8> {
    match hide {
        "none" if !pictures => None,
        "none" => Some(0),
        "finder" => Some(1),
        _ => Some(2),
    }
}

impl Switcher for Mac {
    fn configure_switcher(&self, enabled: bool, pictures: bool, hide: &str) -> Result<(), String> {
        let mode = filter(pictures, hide);
        // SAFETY: registration runs on the AppKit thread. The callback has static lifetime.
        match unsafe {
            bip_switcher(
                enabled && mode.is_some(),
                pictures,
                mode.unwrap_or(0),
                trusted,
            )
        } {
            0 => Ok(()),
            1 => Err("Allow Accessibility for the entire Mac to use ⌘Tab.".into()),
            2 => Err("Quit FinderTab, then try again.".into()),
            _ => Err("Couldn’t listen for ⌘Tab. macOS still handles it.".into()),
        }
    }

    fn windows(&self) -> Result<Value, String> {
        if !trusted() {
            return Err("Window listing requires full Accessibility access.".into());
        }
        // SAFETY: the bridge returns an owned strdup buffer or null.
        unsafe {
            let ptr = bip_windows();
            if ptr.is_null() {
                return Err("Couldn’t list windows.".into());
            }
            let result = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes());
            libc::free(ptr.cast());
            result.map_err(|e| e.to_string())
        }
    }

    fn focus_window(&self, id: u32) -> Result<(), String> {
        // SAFETY: the bridge resolves the live window from the numeric ID.
        if trusted() && unsafe { bip_focus_window(id) } {
            Ok(())
        } else {
            Err("Window unavailable or Accessibility access missing.".into())
        }
    }

    fn screen_access(&self) -> bool {
        unsafe { CGPreflightScreenCaptureAccess() }
    }
    fn request_screen_access(&self) {
        unsafe {
            CGRequestScreenCaptureAccess();
        }
    }
}

#[test]
fn only_unfiltered_icons_leave_the_shortcut_unregistered() {
    assert_eq!(filter(false, "none"), None);
    assert_eq!(filter(true, "none"), Some(0));
    for pictures in [false, true] {
        assert_eq!(filter(pictures, "finder"), Some(1));
        assert_eq!(filter(pictures, "all"), Some(2));
    }
}
