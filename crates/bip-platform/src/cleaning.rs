//! Filtering only: neither text nor raw key codes cross the platform boundary.
use crate::Mac;
use block2::RcBlock;
use objc2::{MainThreadMarker, available, rc::autoreleasepool};
use objc2_foundation::{NSDictionary, NSOperationQueue, NSString, ns_string};
use std::{
    cell::Cell,
    ffi::{CStr, c_void},
    ptr,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Ready,
    Escape,
    Reset,
    Tick,
}

pub trait InputGuard: Send + 'static {
    fn check_start(&self) -> Result<(), String>;
    /// On the kernel's guard thread. Emit Ready only once installed, tick even
    /// without input, and remove the filter before returning on false or error.
    fn run(self, notify: &mut dyn FnMut(Input) -> bool) -> Result<(), String>;
}

type Ref = *const c_void;
type Event = *mut c_void;
type Pending = Cell<Result<Input, &'static str>>;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: Ref) -> u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> Ref;
    fn CGEventTapCreate(
        location: u32,
        placement: u32,
        options: u32,
        mask: u64,
        callback: unsafe extern "C" fn(Ref, u32, Event, Ref) -> Event,
        context: Ref,
    ) -> Ref;
    fn CGEventTapIsEnabled(port: Ref) -> bool;
    fn CGEventTapEnable(port: Ref, enabled: bool);
    fn CGEventGetIntegerValueField(event: Event, field: u32) -> i64;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: Ref;
    static kCFBooleanTrue: Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRunLoopContainsSource(run_loop: Ref, source: Ref, mode: Ref) -> u8;
    fn CFRunLoopRemoveSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRunLoopRunInMode(mode: Ref, seconds: f64, return_after_source: u8) -> i32;
    fn CFRelease(object: Ref);
}

// On 27.3+ the check without a target also accepts chosen apps only. Resolve
// the new CFString constants dynamically so older systems can still launch.
fn full_access() -> bool {
    // SAFETY: AXUIElement.h exports pointers to immutable CFStrings, toll-free
    // bridged to NSString. Both symbols must exist. No prompt option is set.
    unsafe {
        if !available!(macos = 27.3) {
            return AXIsProcessTrustedWithOptions(ptr::null()) != 0;
        }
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

fn check_session() -> Result<(), String> {
    if !full_access() {
        return Err("In System Settings, allow bip to control the entire Mac under System & App Protection Override (Accessibility), not just selected apps.".into());
    }
    // SAFETY: CGSession.h's kCGSessionOnConsoleKey is a CFBoolean. Release
    // the copied dictionary after inspecting its borrowed value.
    unsafe {
        let session = CGSessionCopyCurrentDictionary();
        if !session.is_null() {
            let key = ptr::from_ref(ns_string!("kCGSSessionOnConsoleKey")).cast();
            let active = CFDictionaryGetValue(session, key) == kCFBooleanTrue;
            CFRelease(session);
            if active {
                return Ok(());
            }
        }
    }
    Err("Cleaning mode needs an active login session".into())
}

// Carbon marks this call non-thread-safe. After startup never wait for the
// main queue: Escape and the safety deadline must work even if it stalls.
fn secure_input() -> mpsc::Receiver<bool> {
    let (send, recv) = mpsc::channel();
    let check = move || {
        // SAFETY: both invocation paths run on the main thread.
        let _ = send.send(unsafe { IsSecureEventInputEnabled() } != 0);
    };
    if MainThreadMarker::new().is_some() {
        check();
    } else {
        // SAFETY: the block captures only a Send channel endpoint.
        unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(check)) };
    }
    recv
}

// CGEventTypes.h and NSEvent.h. None means pass through, including all
// pointer buttons, motion and drags. Repeating Escape never advances the count.
fn classify(kind: u32, code: i64, repeat: bool) -> Option<Input> {
    match kind {
        10 if code == 0x35 => Some(if repeat { Input::Tick } else { Input::Escape }),
        10 | 12 | 14 => Some(Input::Reset), // other key down, flags, system/media
        11 | 22 => Some(Input::Tick),       // key up and scroll
        18..=20 | 29..=34 | 37 | 38 => Some(Input::Tick), // gestures
        _ => None,
    }
}

unsafe extern "C" fn filter(_: Ref, kind: u32, event: Event, context: Ref) -> Event {
    // SAFETY: this port runs only on the creating thread's run loop. Its
    // context outlives the port and the event is borrowed for this call.
    let pending = unsafe { &*context.cast::<Pending>() };
    if kind >= 0xffff_fffe || event.is_null() {
        pending.set(Err("macOS disabled the cleaning input guard"));
        return event;
    }
    let (code, repeat) = if kind == 10 {
        // kCGKeyboardEventKeycode and kCGKeyboardEventAutorepeat
        unsafe {
            (
                CGEventGetIntegerValueField(event, 9),
                CGEventGetIntegerValueField(event, 8) != 0,
            )
        }
    } else {
        (0, false)
    };
    let Some(input) = classify(kind, code, repeat) else {
        return event;
    };
    if pending.get() != Ok(Input::Tick) {
        pending.set(Err("Cleaning input guard lost event order"));
        return event;
    }
    pending.set(Ok(input));
    ptr::null_mut()
}

struct Tap {
    port: Ref,
    source: Ref,
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: owned Create references, torn down on their original thread.
        unsafe {
            CGEventTapEnable(self.port, false);
            CFMachPortInvalidate(self.port);
            if !self.source.is_null() {
                CFRunLoopRemoveSource(CFRunLoopGetCurrent(), self.source, kCFRunLoopDefaultMode);
                CFRelease(self.source);
            }
            CFRelease(self.port);
        }
    }
}

const SECURE: &str = "Cleaning mode is unavailable while Secure Input is on";

impl InputGuard for Mac {
    fn check_start(&self) -> Result<(), String> {
        match secure_input().recv_timeout(Duration::from_secs(1)) {
            Ok(false) => Ok(()),
            Ok(true) => Err(SECURE.into()),
            Err(_) => Err("Could not check Secure Input".into()),
        }
    }

    fn run(self, notify: &mut dyn FnMut(Input) -> bool) -> Result<(), String> {
        autoreleasepool(|_| check_session())?;
        // The caller may have cancelled while macOS checked the grant.
        if !notify(Input::Tick) {
            return Ok(());
        }
        let pending: Pending = Cell::new(Ok(Input::Tick));
        let mask = (0..64)
            .filter(|&n| classify(n, 0, false).is_some())
            .fold(0, |mask, n| mask | (1u64 << n));
        // SAFETY: HID, head insert, active filter. Tap drops before pending,
        // including on errors and unwind. No fallback to a weaker tap.
        let tap = unsafe {
            let port = CGEventTapCreate(0, 0, 0, mask, filter, ptr::from_ref(&pending).cast());
            if port.is_null() {
                return Err("macOS refused the HID event tap".into());
            }
            let source = CFMachPortCreateRunLoopSource(ptr::null(), port, 0);
            let tap = Tap { port, source };
            if source.is_null() {
                return Err("Could not create the cleaning run loop source".into());
            }
            let run_loop = CFRunLoopGetCurrent();
            CFRunLoopAddSource(run_loop, source, kCFRunLoopDefaultMode);
            if CFRunLoopContainsSource(run_loop, source, kCFRunLoopDefaultMode) == 0
                || !CGEventTapIsEnabled(port)
            {
                return Err("Could not enable the cleaning input guard".into());
            }
            tap
        };
        let mut probe = autoreleasepool(|_| secure_input());
        let mut checked = Instant::now();
        let mut running = notify(Input::Ready);
        while running {
            // SAFETY: pump one source at a time so the callback never needs to
            // allocate, take a lock, or invoke Rust client code across C.
            let result = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, 1) };
            let input = pending.replace(Ok(Input::Tick))?;
            if !matches!(result, 3 | 4) || !unsafe { CGEventTapIsEnabled(tap.port) } {
                return Err("The cleaning input guard stopped".into());
            }
            // Always honor Escape, stop and the deadline before polling the OS.
            running = notify(input);
            if running && checked.elapsed() >= Duration::from_millis(250) {
                autoreleasepool(|_| check_session())?;
                match probe.try_recv() {
                    Ok(false) => probe = autoreleasepool(|_| secure_input()),
                    Ok(true) => return Err(SECURE.into()),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        return Err("Lost Secure Input check".into());
                    }
                    Err(mpsc::TryRecvError::Empty) => (),
                }
                checked = Instant::now();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_taps_pass_through_and_signal_exit() {
        for kind in [0xffff_fffe, 0xffff_ffff] {
            let pending: Pending = Cell::new(Ok(Input::Tick));
            let context = ptr::from_ref(&pending).cast();
            let event = ptr::dangling_mut();
            // SAFETY: disabled notifications have no event fields to read.
            assert_eq!(unsafe { filter(ptr::null(), kind, event, context) }, event);
            assert!(pending.get().is_err());
        }
    }

    #[test]
    fn key_repeats_modifiers_media_and_pointer() {
        assert_eq!(classify(10, 0x35, false), Some(Input::Escape));
        assert_eq!(classify(10, 0x35, true), Some(Input::Tick));
        for kind in [10, 12, 14] {
            assert_eq!(classify(kind, 0, false), Some(Input::Reset));
        }
        for kind in [11, 18, 22, 29, 30, 31, 32] {
            assert_eq!(classify(kind, 0, false), Some(Input::Tick));
        }
        for kind in (1..=9).chain(25..=27) {
            assert_eq!(classify(kind, 0, false), None);
        }
    }
}
