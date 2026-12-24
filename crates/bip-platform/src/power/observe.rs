use super::Conditions;
use objc2::rc::Retained;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::{NSDictionary, NSNumber, NSProcessInfo, NSString, ns_string};
use std::{
    ffi::{c_char, c_void},
    ptr,
};

type Ref = *const c_void;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> Ref;
    fn IOPSGetProvidingPowerSourceType(info: Ref) -> *const NSString;
    fn IOPSCopyPowerSourcesList(info: Ref) -> Ref;
    fn IOPSGetPowerSourceDescription(info: Ref, source: Ref) -> *const NSDictionary;
    fn IOServiceMatching(class: *const c_char) -> Ref;
    fn IOServiceGetMatchingService(port: u32, matching: Ref) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: &NSString,
        allocator: Ref,
        options: u32,
    ) -> *mut NSNumber;
    fn IOObjectRelease(entry: u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFRelease(value: Ref);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetOnlineDisplayList(max: u32, ids: *mut u32, count: &mut u32) -> i32;
    fn CGDisplayIsBuiltin(id: u32) -> u32;
    fn CGSessionCopyCurrentDictionary() -> Ref;
}

pub(super) fn conditions(apps: &[String]) -> Result<Conditions, String> {
    let (on_power, battery) = supply()?;
    let running = |id: &NSString| {
        NSRunningApplication::runningApplicationsWithBundleIdentifier(id).count() != 0
    };
    Ok(Conditions {
        on_power,
        battery,
        external: external()?,
        app_running: apps.iter().any(|id| running(&NSString::from_str(id))),
        locked: locked()?,
        lid_closed: lid_closed()?,
        thermal: NSProcessInfo::processInfo().thermalState().0.clamp(0, 3) as u8,
        competing: running(ns_string!("com.vorssaint.utils"))
            || running(ns_string!("com.vorssaint.utils.dev")),
    })
}

struct CopyRef(Ref);

impl Drop for CopyRef {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: owned Copy-rule references, including on early return.
            unsafe { CFRelease(self.0) };
        }
    }
}

fn supply() -> Result<(bool, Option<u8>), String> {
    // SAFETY: retain both copies until done with all borrowed source handles
    // and their toll-free bridged CFString/CFDictionary descriptions.
    unsafe {
        let info = CopyRef(IOPSCopyPowerSourcesInfo());
        if info.0.is_null() {
            return Err("Could not read power sources".into());
        }
        let source = IOPSGetProvidingPowerSourceType(info.0)
            .as_ref()
            .ok_or("No power source")?;
        let list = CopyRef(IOPSCopyPowerSourcesList(info.0));
        if list.0.is_null() {
            return Err("Could not list power sources".into());
        }
        let mut battery = None;
        for i in 0..CFArrayGetCount(list.0) {
            let handle = CFArrayGetValueAtIndex(list.0, i);
            let Some(d) = IOPSGetPowerSourceDescription(info.0, handle).as_ref() else {
                continue;
            };
            if !d.objectForKey(ns_string!("Type")).is_some_and(|t| {
                t.downcast_ref::<NSString>() == Some(ns_string!("InternalBattery"))
            }) {
                continue;
            }
            let capacity = |key: &NSString| {
                d.objectForKey(key)?
                    .downcast_ref::<NSNumber>()
                    .map(NSNumber::intValue)
            };
            battery = percentage(
                capacity(ns_string!("Current Capacity")),
                capacity(ns_string!("Max Capacity")),
            );
            break;
        }
        if source == ns_string!("Battery Power") && battery.is_none() {
            return Err("Could not read the battery level".into());
        }
        Ok((source == ns_string!("AC Power"), battery))
    }
}

fn percentage(current: Option<i32>, max: Option<i32>) -> Option<u8> {
    let (current, max) = (current?, max?);
    (max > 0 && (0..=max).contains(&current))
        .then(|| (100 * i64::from(current) / i64::from(max)) as u8)
}

fn lid_closed() -> Result<bool, String> {
    // SAFETY: matching consumes the dictionary. IOPM.h specifies a CFBoolean
    // (bridged to NSNumber), absent on hardware without a clamshell.
    unsafe {
        let matching = IOServiceMatching(c"IOPMrootDomain".as_ptr());
        if matching.is_null() {
            return Err("Could not look up the power domain".into());
        }
        let root = IOServiceGetMatchingService(0, matching);
        if root == 0 {
            return Err("Could not read the power domain".into());
        }
        let lid = Retained::from_raw(IORegistryEntryCreateCFProperty(
            root,
            ns_string!("AppleClamshellState"),
            ptr::null(),
            0,
        ));
        IOObjectRelease(root);
        Ok(lid.is_some_and(|value| value.boolValue()))
    }
}

fn external() -> Result<bool, String> {
    let mut ids = [0; 32];
    let mut count = 0;
    // SAFETY: bounded array; online includes displays mirroring another one.
    unsafe {
        if CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) != 0
            || count as usize > ids.len()
        {
            return Err("Could not read online displays".into());
        }
        Ok(ids[..count as usize]
            .iter()
            .any(|&id| id != 0 && CGDisplayIsBuiltin(id) == 0))
    }
}

fn locked() -> Result<bool, String> {
    // SAFETY: the Copy-rule CFDictionary bridges to NSDictionary. The lock
    // flag is normally absent when unlocked. User switching also leaves the console.
    let copy = CopyRef(unsafe { CGSessionCopyCurrentDictionary() });
    let session = unsafe { copy.0.cast::<NSDictionary>().as_ref() }.ok_or("No login session")?;
    let flag = |key: &NSString| {
        session
            .objectForKey(key)?
            .downcast_ref::<NSNumber>()
            .map(NSNumber::boolValue)
    };
    Ok(flag(ns_string!("CGSSessionScreenIsLocked")) == Some(true)
        || flag(ns_string!("kCGSSessionOnConsoleKey")) == Some(false))
}

#[test]
fn battery_capacity_handles_percent_and_charge_units() {
    assert_eq!(percentage(Some(20), Some(100)), Some(20));
    assert_eq!(percentage(Some(1050), Some(5000)), Some(21));
    assert_eq!(percentage(Some(0), Some(5000)), Some(0));
    assert_eq!(percentage(Some(50), Some(0)), None);
    assert_eq!(percentage(None, Some(100)), None);
}
