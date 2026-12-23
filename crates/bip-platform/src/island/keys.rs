//! An active, system-defined-events-only session tap. Never register a shortcut
//! or change a symbolic hotkey: closing the port alone gives every key back.
mod levels;

use super::{CFRelease, IslandDisplay, Ref};
use crate::{Mac, cleaning::InputGuard};
use block2::RcBlock;
use objc2::{
    Encoding, RefEncode, available, class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::{NSDictionary, NSOperationQueue, NSProcessInfo, NSString, ns_string};
use std::{
    ffi::{CStr, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

pub trait MediaKeys {
    /// Only successful presses emit ("volume" or "brightness", 0..=1, muted).
    /// Keep the returned guard for exactly as long as takeover is enabled.
    fn watch_media_keys(
        &self,
        notify: impl Fn(&'static str, f32, bool) + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String>;

    /// Refresh on every island context request. A new subscription starts
    /// hidden; false or a gap of 2.5 seconds hands the keys back to macOS.
    fn media_keys_visible(&self, visible: bool);
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Change {
    Volume(f32),
    Brightness(f32),
    Mute,
}

const SYSTEM_DEFINED: u32 = 14;
const MASK: u64 = 1 << SYSTEM_DEFINED;
const SHIFT_OPTION: u64 = (1 << 17) | (1 << 19);
const HEARTBEAT: Duration = Duration::from_millis(2500);

// IOKit/hidsystem/{IOLLEvent,ev_keymap}.h. Only take the release and
// repeats of a press we actually handled. A failed repeat ends ownership.
#[derive(Default)]
struct Keys {
    visible: Option<Instant>,
    held: u8,
}

impl Keys {
    fn fresh(&self, now: Instant) -> bool {
        self.visible
            .is_some_and(|last| now.duration_since(last) < HEARTBEAT)
    }

    fn heartbeat(&mut self, visible: bool, now: Instant) {
        // A new heartbeat after a gap must not revive an old held key, even
        // when no event arrived during the gap to observe the timeout.
        if !visible || !self.fresh(now) {
            self.held = 0;
        }
        self.visible = visible.then_some(now);
    }

    fn filter(
        &mut self,
        now: Instant,
        data: isize,
        flags: u64,
        apply: impl FnOnce(Change) -> bool,
    ) -> bool {
        if !self.fresh(now) {
            *self = Self::default();
            return false;
        }
        let code = data >> 16;
        if !matches!(code, 0..=3 | 7) {
            return false;
        }
        let bit = 1 << code;
        let owned = self.held & bit != 0;
        self.held &= !bit;
        match data & 0xffff {
            0x0b00 | 0x0b01 => return owned,
            0x0a00 => (),
            0x0a01 if owned => (),
            _ => return false,
        }
        // Leave Option (Settings), Shift (sound feedback), Command and
        // Control combinations alone. Caps Lock and device flags don't count.
        let step = match flags & 0x001e_0000 {
            0 => 1.0 / 16.0,
            SHIFT_OPTION if code != 7 => 1.0 / 64.0,
            _ => return false,
        };
        let change = match code {
            0 => Change::Volume(step),
            1 => Change::Volume(-step),
            2 => Change::Brightness(step),
            3 => Change::Brightness(-step),
            _ => Change::Mute,
        };
        if (code == 7 && data & 1 != 0) || apply(change) {
            self.held |= bit;
            return true;
        }
        false
    }
}

type Event = *mut c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: Ref) -> u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetEventTapList(max: u32, taps: *mut TapInfo, count: &mut u32) -> i32;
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
    fn CGEventGetFlags(event: Event) -> u64;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: Ref;
    fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRunLoopGetMain() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRunLoopContainsSource(run_loop: Ref, source: Ref, mode: Ref) -> u8;
    fn CFRunLoopRemoveSource(run_loop: Ref, source: Ref, mode: Ref);
}

// CGEventTypes.h: CGEventTapInformation. Listen-only and per-app taps
// cannot take these keys globally. Don't compete with an active filter.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct TapInfo {
    id: u32,
    location: u32,
    options: u32,
    events: u64,
    owner: i32,
    target: i32,
    enabled: bool,
    latency: [f32; 3],
}

impl TapInfo {
    fn conflicts(&self, own: i32) -> bool {
        self.enabled
            && self.owner != own
            && self.target == 0
            && self.options & 1 == 0
            && self.events & MASK != 0
    }
}

fn uncontested() -> bool {
    for id in [
        ns_string!("com.vorssaint.utils"),
        ns_string!("com.vorssaint.utils.dev"),
    ] {
        if NSRunningApplication::runningApplicationsWithBundleIdentifier(id).count() != 0 {
            return false;
        }
    }
    let mut taps = [TapInfo::default(); 128];
    let mut count = 0;
    // SAFETY: bounded output array; a full or truncated snapshot isn't proof.
    let status = unsafe { CGGetEventTapList(taps.len() as u32, taps.as_mut_ptr(), &mut count) };
    status == 0
        && (count as usize) < taps.len()
        && !taps[..count as usize]
            .iter()
            .any(|t| t.conflicts(std::process::id() as i32))
}

fn trusted() -> bool {
    // SAFETY: AXUIElement.h's two CFString constants are required on 27.3+.
    // No prompt option, no cached grant, no fallback to chosen apps only.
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

fn available() -> Result<(), &'static str> {
    if !trusted() {
        return Err("Volume and brightness keys need Accessibility for the entire Mac");
    }
    // Use cleaning's main-thread Carbon probe, including at each press.
    Mac.check_start()
        .map_err(|_| "Secure Input is active or could not be checked")?;
    if !uncontested() {
        return Err(
            "Cannot take volume and brightness keys while another utility may control them",
        );
    }
    Ok(())
}

struct Tap {
    port: Ref,
    source: Ref,
}

// SAFETY: CoreFoundation permits cross-thread removal and invalidation.
// No client pointer is passed to C. All access is serialized by ACTIVE.
unsafe impl Send for Tap {}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: both Create references belong exclusively to this guard.
        unsafe {
            CGEventTapEnable(self.port, false);
            CFMachPortInvalidate(self.port);
            if !self.source.is_null() {
                CFRunLoopRemoveSource(CFRunLoopGetMain(), self.source, kCFRunLoopCommonModes);
                CFRelease(self.source);
            }
            CFRelease(self.port);
        }
    }
}

struct Listener {
    id: usize,
    tap: Tap,
    keys: Keys,
    notify: Arc<dyn Fn(&'static str, f32, bool) + Send + Sync>,
}

static ACTIVE: Mutex<Option<Listener>> = Mutex::new(None);

struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        let listener = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(listener); // No user destructor runs under ACTIVE.
    }
}

impl MediaKeys for Mac {
    fn watch_media_keys(
        &self,
        notify: impl Fn(&'static str, f32, bool) + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String> {
        if !self.interactive() {
            return Err("Media keys require an interactive session".into());
        }
        autoreleasepool(|_| available())?;
        if !levels::supported() {
            return Err("No controllable audio output or built-in display".into());
        }
        let mut slot = ACTIVE.lock().map_err(|_| "Media keys unavailable")?;
        if slot.is_some() {
            return Err("Already watching volume and brightness keys".into());
        }
        // An opaque generation, never dereferenced. A queued event from a
        // dropped tap must not reach a subsequent subscription.
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        // SAFETY: session tail, after cleaning's HID filter. Run on main for
        // Carbon and AppKit. Tap's destructor also covers partial setup.
        let tap = unsafe {
            let port = CGEventTapCreate(1, 1, 0, MASK, filter, ptr::without_provenance(id));
            if port.is_null() {
                return Err("macOS refused the media key filter".into());
            }
            let source = CFMachPortCreateRunLoopSource(ptr::null(), port, 0);
            let tap = Tap { port, source };
            if source.is_null() {
                return Err("Cannot schedule the media key filter".into());
            }
            let main = CFRunLoopGetMain();
            CFRunLoopAddSource(main, source, kCFRunLoopCommonModes);
            if CFRunLoopContainsSource(main, source, kCFRunLoopCommonModes) == 0
                || !CGEventTapIsEnabled(port)
            {
                return Err("Cannot enable the media key filter".into());
            }
            tap
        };
        *slot = Some(Listener {
            id,
            tap,
            keys: Keys::default(),
            notify: Arc::new(notify),
        });
        Ok(Box::new(Guard))
    }

    fn media_keys_visible(&self, visible: bool) {
        if let Ok(mut slot) = ACTIVE.lock()
            && let Some(listener) = slot.as_mut()
        {
            listener.keys.heartbeat(visible, Instant::now());
        }
    }
}

struct CGEvent;
// SAFETY: NSEvent.h's +eventWithCGEvent: takes an opaque __CGEvent pointer.
unsafe impl RefEncode for CGEvent {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CGEvent", &[]));
}

unsafe extern "C" fn filter(_: Ref, kind: u32, event: Event, context: Ref) -> Event {
    if kind != SYSTEM_DEFINED || event.is_null() {
        return event; // Includes tap-disabled notifications. Never force it back on.
    }
    let consumed = catch_unwind(|| {
        // SAFETY: the borrowed event is valid for this call. Read data1 only
        // for system-defined NX_SUBTYPE_AUX_CONTROL_BUTTONS, never text.
        let (data, flags, timestamp) = unsafe {
            let key: Option<Retained<AnyObject>> =
                msg_send![class!(NSEvent), eventWithCGEvent: event.cast::<CGEvent>()];
            let key = key?;
            let ty: usize = msg_send![&*key, type];
            if ty != SYSTEM_DEFINED as usize {
                return None;
            }
            let subtype: i16 = msg_send![&*key, subtype];
            if subtype != 8 {
                return None;
            }
            let timestamp: f64 = msg_send![&*key, timestamp];
            (msg_send![&*key, data1], CGEventGetFlags(event), timestamp)
        };
        let id = context.addr();
        let mut slot = ACTIVE.try_lock().ok()?;
        let listener = slot.as_mut().filter(|l| l.id == id)?;
        // Never replay a delayed press after a main-loop stall. WindowServer
        // may have already given it to macOS by the time this tap resumes.
        if !listener.keys.fresh(Instant::now())
            || available().is_err()
            || !unsafe { CGEventTapIsEnabled(listener.tap.port) }
            || !(0.0..0.15).contains(&(NSProcessInfo::processInfo().systemUptime() - timestamp))
        {
            listener.keys = Keys::default();
            return None;
        }
        Some(listener.keys.filter(Instant::now(), data, flags, |change| {
            let Some((kind, level, muted)) = levels::apply(change) else {
                return false;
            };
            // SAFETY: only Send scalars cross to the queue. Recheck the
            // subscription, then invoke client code off the tap and its lock.
            unsafe {
                NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(move || {
                    let notify = ACTIVE.lock().ok().and_then(|slot| {
                        let current = slot.as_ref()?;
                        (current.id == id && current.keys.fresh(Instant::now()))
                            .then(|| Arc::clone(&current.notify))
                    });
                    if let Some(notify) = notify {
                        let _ = catch_unwind(AssertUnwindSafe(|| notify(kind, level, muted)));
                    }
                }));
            }
            true
        }))
    });
    if matches!(consumed, Ok(Some(true))) {
        ptr::null_mut()
    } else {
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fresh_visible_shell_can_take_a_key() {
        let mut keys = Keys::default();
        let t = Instant::now();
        assert!(!keys.filter(t, 0x0a00, 0, |_| panic!()));
        keys.heartbeat(true, t);
        assert!(keys.filter(t, 0x0a00, 0, |_| true));
        let t = t + Duration::from_secs(1);
        keys.heartbeat(true, t);
        assert!(keys.filter(t + Duration::from_millis(2499), 0x0a01, 0, |_| true));
        let t = t + Duration::from_millis(2500);
        assert!(!keys.filter(t, 0x0a00, 0, |_| panic!()));
        keys.heartbeat(true, t);
        assert!(!keys.filter(t, 0x0a01, 0, |_| panic!()));
        assert!(keys.filter(t, 0x0a00, 0, |_| true));
        keys.heartbeat(false, t);
        assert!(!keys.filter(t, 0x0a00, 0, |_| panic!()));
        keys.heartbeat(true, t);
        assert!(!keys.filter(t, 0x0b00, 0, |_| panic!()));
        assert!(keys.filter(t, 0x0a00, 0, |_| true));
        let t = t + Duration::from_secs(3);
        keys.heartbeat(true, t);
        assert!(!keys.filter(t, 0x0a01, 0, |_| panic!()));
    }

    #[test]
    fn normal_and_fine_steps_but_never_other_keys_or_shortcuts() {
        let mut keys = Keys::default();
        let now = Instant::now();
        keys.heartbeat(true, now);
        for (flags, n) in [(0, 16.0), (SHIFT_OPTION, 64.0)] {
            for (data, expected) in [
                (0x0a00, Change::Volume(1.0 / n)),
                (0x10a00, Change::Volume(-1.0 / n)),
                (0x20a00, Change::Brightness(1.0 / n)),
                (0x30a00, Change::Brightness(-1.0 / n)),
            ] {
                assert!(keys.filter(now, data, flags, |change| change == expected));
                assert!(keys.filter(now, data + 1, flags, |change| change == expected));
                assert!(keys.filter(now, data + 0x100, flags, |_| panic!()));
            }
        }
        for flags in [1 << 17, 1 << 18, 1 << 19, 1 << 20, SHIFT_OPTION | (1 << 20)] {
            assert!(!keys.filter(now, 0x0a00, flags, |_| panic!()));
        }
        for data in [0x0a02, 0x60a00, 0x100a00, 0x150a00, -1] {
            assert!(!keys.filter(now, data, 0, |_| panic!()));
        }
    }

    #[test]
    fn a_failed_write_releases_just_that_key_and_mute_never_repeats() {
        let mut keys = Keys::default();
        let now = Instant::now();
        keys.heartbeat(true, now);
        assert!(keys.filter(now, 0x70a00, 0, |c| c == Change::Mute));
        assert!(!keys.filter(now, 0x20a00, 0, |_| false));
        assert!(!keys.filter(now, 0x20b00, 0, |_| panic!()));
        assert!(keys.filter(now, 0x0a00, 0, |_| true));
        assert!(!keys.filter(now, 0x0a01, 0, |_| false));
        assert!(!keys.filter(now, 0x0a01, 0, |_| panic!()));
        assert!(!keys.filter(now, 0x0b00, 0, |_| panic!()));
        assert!(keys.filter(now, 0x70a01, 0, |_| panic!()));
        assert!(keys.filter(now, 0x70b00, 0, |_| panic!()));
        assert!(!keys.filter(now, 0x70b00, 0, |_| panic!()));
    }

    #[test]
    fn only_other_global_active_filters_of_system_events_conflict() {
        let tap = TapInfo {
            owner: 10,
            enabled: true,
            events: u64::MAX,
            ..Default::default()
        };
        assert!(tap.conflicts(20));
        assert!(!tap.conflicts(10));
        assert!(
            !TapInfo {
                enabled: false,
                ..tap
            }
            .conflicts(20)
        );
        assert!(!TapInfo { options: 1, ..tap }.conflicts(20));
        assert!(!TapInfo { target: 30, ..tap }.conflicts(20));
        assert!(
            !TapInfo {
                events: 1 << 10,
                ..tap
            }
            .conflicts(20)
        );
    }
}
