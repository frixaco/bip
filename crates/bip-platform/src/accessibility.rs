pub trait Accessibility {
    /// Checks access to the entire Mac without showing a prompt.
    fn full_access(&self) -> bool;
    fn request_access(&self) -> Result<(), String>;
    fn reveal_app(&self) -> Result<(), String>;
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Accessibility;
    use crate::{Desktop, Mac};
    use objc2::available;
    use objc2_foundation::{NSBundle, NSDictionary, NSNumber, NSString};
    use std::{
        ffi::{CStr, c_void},
        ptr,
    };

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
        static kAXTrustedCheckOptionPrompt: *const NSString;
    }

    impl Accessibility for Mac {
        fn request_access(&self) -> Result<(), String> {
            // Only an explicit click can register the running app with macOS.
            // A prompt is asynchronous and is not evidence of a full grant.
            if !self.full_access() {
                // SAFETY: ApplicationServices exports this immutable CFString key.
                unsafe {
                    let options = NSDictionary::from_slices(
                        &[&*kAXTrustedCheckOptionPrompt],
                        &[&*NSNumber::new_bool(true)],
                    );
                    AXIsProcessTrustedWithOptions(ptr::from_ref(&*options).cast());
                }
            }
            self.open(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
                false,
            )
        }

        fn reveal_app(&self) -> Result<(), String> {
            let path = NSBundle::mainBundle().bundlePath().to_string();
            if !path.ends_with(".app") {
                return Err("Open the packaged Bip app to manage access.".into());
            }
            self.open(&path, true)
        }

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
}
