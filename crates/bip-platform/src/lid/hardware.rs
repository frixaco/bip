use super::{Host, Marker, grant, journal::Journal};
use crate::{
    Mac,
    power::{Conditions, Power},
};
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, ns_string};
use std::{
    ffi::{c_char, c_void},
    process::Command,
    ptr, thread,
    time::Duration,
};

fn disabled(text: &str) -> Result<bool, String> {
    let mut values = text.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == Some("SleepDisabled")).then(|| words.collect::<Vec<_>>())
    });
    match (values.next().as_deref(), values.next()) {
        (Some(["0"]), None) => Ok(false),
        (Some(["1"]), None) => Ok(true),
        _ => Err("Cannot determine SleepDisabled from pmset".into()),
    }
}

impl Host for Journal {
    fn load(&self) -> Result<Option<Marker>, String> {
        self.read()
            .map_err(|e| format!("Cannot read lid recovery: {e}"))
    }

    fn save(&mut self, marker: Option<Marker>) -> Result<(), String> {
        self.write(marker)
            .map_err(|e| format!("Cannot save lid recovery: {e}"))
    }

    fn disabled(&self) -> Result<bool, String> {
        let out = Command::new("/usr/bin/pmset")
            .arg("-g")
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("Could not read macOS sleep settings".into());
        }
        disabled(&String::from_utf8_lossy(&out.stdout))
    }

    fn set_disabled(&mut self, disabled: bool) -> Result<(), String> {
        grant::set_disabled(disabled, &self.lock)
    }

    fn sleep_if_closed(&mut self) -> Result<(), String> {
        // pmset can return before the kernel accepts sleep again. Recheck
        // the actual lid, dock and assertion policy before every request.
        for attempt in 0..10 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(500));
            }
            if !should_sleep(Mac.observe(&[])?, || autoreleasepool(|_| policy()))? {
                return Ok(());
            }
            // SAFETY: a nonzero IOPM connection is owned until IOServiceClose.
            // The console user may request sleep without becoming root.
            unsafe {
                let port = IOPMFindPowerManagement(0);
                if port != 0 {
                    let status = IOPMSleepSystem(port);
                    IOServiceClose(port);
                    if status == 0 {
                        return Ok(());
                    }
                }
            }
        }
        Err("macOS refused sleep with the lid closed".into())
    }

    fn display_asleep(&self) -> Result<bool, String> {
        // An offline built-in panel in docked mode is already off.
        Ok(displays()?
            .0
            .is_none_or(|id| unsafe { CGDisplayIsAsleep(id) != 0 }))
    }

    fn sleep_display(&mut self) {
        // The display arrangement can change in transit from the kernel.
        if matches!(displays(), Ok((Some(_), false))) {
            let _ = Command::new("/usr/bin/pmset")
                .arg("displaysleepnow")
                .output();
            thread::sleep(Duration::from_millis(150));
        }
    }

    fn brightness(&self) -> Result<f32, String> {
        brightness(None).ok_or_else(|| "Cannot read built-in brightness".into())
    }

    fn set_brightness(&mut self, value: f32) -> Result<(), String> {
        // On opening the lid the panel may take a moment to come online.
        let attempts = if value == 0.0 { 1 } else { 6 };
        for i in 0..attempts {
            if i > 0 {
                thread::sleep(Duration::from_millis(500));
            }
            if brightness(Some(value)).is_some_and(|n| (n - value).abs() < 0.001) {
                return Ok(());
            }
        }
        Err("Could not verify built-in brightness".into())
    }
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(class: *const c_char) -> *const c_void;
    fn IOServiceGetMatchingService(port: u32, matching: *const c_void) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: &NSString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut NSNumber;
    fn IOObjectRelease(entry: u32) -> i32;
    fn IOPMCopyAssertionsByProcess(assertions: *mut *mut NSDictionary) -> i32;
    fn IOPMFindPowerManagement(port: u32) -> u32;
    fn IOPMSleepSystem(port: u32) -> i32;
    fn IOServiceClose(port: u32) -> i32;
}

fn should_sleep(
    now: Conditions,
    policy: impl FnOnce() -> Option<(bool, bool)>,
) -> Result<bool, String> {
    if !now.lid_closed || (now.external && now.on_power) {
        return Ok(false);
    }
    let (allowed, held) = policy().ok_or("Cannot check lid sleep policy")?;
    Ok(allowed && !held)
}

fn policy() -> Option<(bool, bool)> {
    // SAFETY: matching consumes the dictionary. IOPM.h specifies a CFBoolean
    // for AppleClamshellCausesSleep. The copied dictionary holds active
    // assertions grouped by PID, all toll-free bridged to Foundation.
    let (allowed, groups) = unsafe {
        let matching = IOServiceMatching(c"IOPMrootDomain".as_ptr());
        if matching.is_null() {
            return None;
        }
        let domain = IOServiceGetMatchingService(0, matching);
        if domain == 0 {
            return None;
        }
        let flag = Retained::from_raw(IORegistryEntryCreateCFProperty(
            domain,
            ns_string!("AppleClamshellCausesSleep"),
            ptr::null(),
            0,
        ));
        IOObjectRelease(domain);
        let allowed = flag?.boolValue();
        let mut groups = ptr::null_mut();
        if IOPMCopyAssertionsByProcess(&mut groups) != 0 {
            return None;
        }
        (allowed, Retained::from_raw(groups)?)
    };
    for group in groups.allValues().to_vec() {
        for entry in group.downcast_ref::<NSArray>()?.to_vec() {
            let assertion = entry.downcast_ref::<NSDictionary>()?;
            if let Some(held) = assertion.objectForKey(ns_string!("AppliesOnLidClose"))
                && held.downcast_ref::<NSNumber>()?.boolValue()
            {
                return Some((allowed, true));
            }
        }
    }
    Some((allowed, false))
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetOnlineDisplayList(max: u32, ids: *mut u32, count: &mut u32) -> i32;
    fn CGDisplayIsBuiltin(id: u32) -> u32;
    fn CGDisplayIsAsleep(id: u32) -> u32;
}

fn displays() -> Result<(Option<u32>, bool), String> {
    let mut ids = [0; 32];
    let mut n = 0;
    let mut panel = None;
    let mut external = false;
    // SAFETY: only inspect returned online IDs. Never infer the built-in
    // display from the main display, or dim any external screen.
    unsafe {
        if CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) != 0
            || n == 0
            || n as usize >= ids.len()
        {
            return Err("Cannot identify online displays".into());
        }
        for &id in &ids[..n as usize] {
            if CGDisplayIsBuiltin(id) == 0 {
                external = true;
            } else if panel.replace(id).is_some() {
                return Err("Ambiguous built-in display".into());
            }
        }
    }
    Ok((panel, external))
}

fn brightness(write: Option<f32>) -> Option<f32> {
    let id = displays().ok()?.0?;
    // SAFETY: both SPI calls use a CGDirectDisplayID, Float32 and integer
    // status. Keep the library open until the readback and never write when
    // either symbol is unavailable.
    unsafe {
        let path = c"/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices";
        let lib = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if lib.is_null() {
            return None;
        }
        let result = (|| {
            let get = libc::dlsym(lib, c"DisplayServicesGetBrightness".as_ptr());
            let set = libc::dlsym(lib, c"DisplayServicesSetBrightness".as_ptr());
            if get.is_null() || set.is_null() {
                return None;
            }
            let get: unsafe extern "C" fn(u32, *mut f32) -> i32 = std::mem::transmute(get);
            let set: unsafe extern "C" fn(u32, f32) -> i32 = std::mem::transmute(set);
            if let Some(value) = write
                && set(id, value) != 0
            {
                return None;
            }
            let mut n = f32::NAN;
            (get(id, &mut n) == 0 && (0.0..=1.0).contains(&n)).then_some(n)
        })();
        libc::dlclose(lib);
        result
    }
}

#[test]
fn require_an_unambiguous_sleep_readback() {
    assert_eq!(
        disabled("Currently in use:\n SleepDisabled  0\n"),
        Ok(false)
    );
    assert_eq!(disabled("SleepDisabled\t1"), Ok(true));
    for s in [
        "",
        "SleepDisabled 2",
        "SleepDisabled 0\nSleepDisabled 1",
        "SleepDisabled 1 extra",
    ] {
        assert!(disabled(s).is_err());
    }
}

#[test]
fn a_dock_is_ac_and_an_external_screen_and_lid_holds_win() {
    let mut c = Conditions::default();
    let allowed = || Some((true, false));
    assert_eq!(should_sleep(c, || panic!()), Ok(false));
    c.lid_closed = true;
    c.external = true;
    assert_eq!(should_sleep(c, allowed), Ok(true));
    c.on_power = true;
    assert_eq!(should_sleep(c, || panic!()), Ok(false));
    c.external = false;
    assert_eq!(should_sleep(c, allowed), Ok(true));
    assert_eq!(should_sleep(c, || Some((false, false))), Ok(false));
    assert_eq!(should_sleep(c, || Some((true, true))), Ok(false));
    assert!(should_sleep(c, || None).is_err());
}
