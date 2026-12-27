//! Keep-awake primitives. The kernel owns the session and its timers.
#[cfg(target_os = "macos")]
mod observe;
#[cfg(target_os = "macos")]
mod pointer;

#[derive(Debug, Default, Clone, Copy)]
pub struct Conditions {
    pub on_power: bool,
    pub battery: Option<u8>,
    pub external: bool,
    pub app_running: bool,
    pub locked: bool,
    pub lid_closed: bool,
    pub thermal: u8,
    pub competing: bool,
}

pub trait Power {
    fn observe(&self, apps: &[String]) -> Result<Conditions, String>;
    /// Drop the returned handle to release both idle-sleep assertions.
    fn assert_awake(&self, display: bool) -> Result<Box<dyn Send>, String>;
    fn move_pointer(&self) -> Result<(), String>;
    fn display_warning(&self) -> Option<String>;
    fn notify_power(&self, message: &str);
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Conditions, Power, observe, pointer};
    use crate::Mac;
    use block2::{Block, RcBlock};
    use objc2::{
        class, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::AnyObject,
    };
    use objc2_foundation::{NSBundle, NSError, NSString, ns_string};
    use std::{process::Command, ptr};

impl Power for Mac {
    fn observe(&self, apps: &[String]) -> Result<Conditions, String> {
        autoreleasepool(|_| observe::conditions(apps))
    }

    fn assert_awake(&self, display: bool) -> Result<Box<dyn Send>, String> {
        autoreleasepool(|_| {
            let system = hold(ns_string!("PreventUserIdleSystemSleep"))?;
            // If display creation fails, the system assertion drops here too.
            let screen = display
                .then(|| hold(ns_string!("PreventUserIdleDisplaySleep")))
                .transpose()?;
            Ok(Box::new((system, screen)) as Box<dyn Send>)
        })
    }

    fn move_pointer(&self) -> Result<(), String> {
        autoreleasepool(|_| pointer::nudge())
    }

    fn display_warning(&self) -> Option<String> {
        let output = Command::new("/usr/bin/pmset")
            .args(["-g", "custom"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        warning(&String::from_utf8_lossy(&output.stdout))
    }

    fn notify_power(&self, message: &str) {
        autoreleasepool(|_| {
            // The notification center requires an app bundle, not a test or CLI.
            if NSBundle::mainBundle().bundleIdentifier().is_none() {
                return;
            }
            let message = message.to_owned();
            // SAFETY: UserNotifications copies the block. Only the owned string
            // crosses queues. Check existing authorization without requesting it.
            unsafe {
                let center = || -> Retained<AnyObject> {
                    msg_send![class!(UNUserNotificationCenter), currentNotificationCenter]
                };
                let check = RcBlock::new(move |settings: &AnyObject| {
                    autoreleasepool(|_| {
                        let auth: isize = msg_send![settings, authorizationStatus];
                        // Only authorized or provisional grants allow delivery.
                        if !matches!(auth, 2 | 3) {
                            return;
                        }
                        let content: Retained<AnyObject> =
                            msg_send![class!(UNMutableNotificationContent), new];
                        let _: () = msg_send![&*content, setTitle: ns_string!("Bip Keep Awake")];
                        let _: () = msg_send![&*content, setBody: &*NSString::from_str(&message)];
                        let request: Retained<AnyObject> = msg_send![
                            class!(UNNotificationRequest),
                            requestWithIdentifier: ns_string!("bip.keep-awake"),
                            content: &*content, trigger: ptr::null::<AnyObject>()
                        ];
                        let _: () = msg_send![
                            &*center(), addNotificationRequest: &*request,
                            withCompletionHandler: None::<&Block<dyn Fn(*mut NSError)>>
                        ];
                    })
                });
                let _: () =
                    msg_send![&*center(), getNotificationSettingsWithCompletionHandler: &*check];
            }
        });
    }
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        kind: &NSString,
        level: u32,
        name: &NSString,
        id: &mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

struct Assertion(u32);

fn hold(kind: &NSString) -> Result<Assertion, String> {
    let mut id = 0;
    // SAFETY: toll-free CFStrings, kIOPMAssertionLevelOn and writable ID.
    let status =
        unsafe { IOPMAssertionCreateWithName(kind, 255, ns_string!("Bip keep awake"), &mut id) };
    if status != 0 {
        return Err(format!("Could not create {kind} assertion ({status:#x})"));
    }
    Ok(Assertion(id))
}

impl Drop for Assertion {
    fn drop(&mut self) {
        // SAFETY: each successful Create owns exactly one release.
        autoreleasepool(|_| unsafe { IOPMAssertionRelease(self.0) });
    }
}

fn warning(settings: &str) -> Option<String> {
    let (mut battery, mut ac) = (false, false);
    let mut section = "";
    for line in settings.lines().map(str::trim) {
        if line.ends_with(':') {
            section = line;
        } else if line.split_whitespace().eq(["displaysleep", "0"]) {
            battery |= section == "Battery Power:";
            ac |= section == "AC Power:";
        }
    }
    let source = match (battery, ac) {
        (true, true) => "on battery or on the charger",
        (true, false) => "on battery",
        (false, true) => "on the charger",
        _ => return None,
    };
    Some(format!(
        "macOS never turns the screen off {source}. Set a time in Lock Screen settings."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_never_display_timers_name_their_power_sources() {
        let timers = |battery, ac| {
            warning(&format!(
                "Battery Power:\n sleep 0\n displaysleep   {battery}\nAC Power:\n displaysleep\t{ac}\nUPS Power:\n displaysleep 0"
            ))
        };
        assert_eq!(timers(30, 20), None);
        assert_eq!(
            timers(30, 0).unwrap(),
            "macOS never turns the screen off on the charger. Set a time in Lock Screen settings."
        );
        assert!(timers(0, 20).unwrap().contains("on battery."));
        assert!(
            timers(0, 0)
                .unwrap()
                .contains("on battery or on the charger.")
        );
    }
}
}
