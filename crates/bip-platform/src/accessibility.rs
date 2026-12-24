use crate::Mac;
use objc2::available;
use objc2_foundation::{NSDictionary, NSString};
use std::{
    ffi::{CStr, c_void},
    ptr,
};

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
}

pub trait Accessibility {
    /// Checks access to the entire Mac without showing a prompt.
    fn full_access(&self) -> bool;
}

impl Accessibility for Mac {
    fn full_access(&self) -> bool {
        // SAFETY: AXUIElement.h exports CFStringRefs bridged to NSString. Resolve
        // the new constants at runtime so macOS 26 can still load this binary.
        unsafe {
            if !available!(macos = 27.3) {
                return AXIsProcessTrustedWithOptions(ptr::null()) != 0;
            }
            // On 27.3 a check without an explicit target also accepts a
            // grant for a single app. Never fall back to that check.
            let symbol = |name: &CStr| {
                libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr())
                    .cast::<*const NSString>()
                    .as_ref()?
                    .as_ref()
            };
            let Some(key) = symbol(c"kAXTrustedCheckOptionTargetBundleIdentifier") else {
                return false;
            };
            let Some(all) = symbol(c"kAXTrustedCheckTargetAllApplications") else {
                return false;
            };
            let options = NSDictionary::from_slices(&[key], &[all]);
            AXIsProcessTrustedWithOptions(ptr::from_ref(&*options).cast()) != 0
        }
    }
}
