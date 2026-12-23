use super::{OWN_WRITE, allowed};
use crate::Mac;
use block2::RcBlock;
use objc2::{
    MainThreadMarker, available,
    rc::{Retained, autoreleasepool},
};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSPasteboard, NSRunningApplication, NSWorkspace,
};
use objc2_foundation::{NSDictionary, NSOperationQueue, NSString};
use std::{
    cell::Cell,
    ffi::{CStr, c_void},
    ptr,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

const TARGET_LOST: &str = "Copied. Couldn't verify the original app. Switch back and press ⌘V.";
const CHANGED: &str = "The clipboard changed. Paste cancelled.";
const DENIED: &str =
    "Copied. To verify the clipboard, set Paste from Other Apps to Always Allow for bip.";

struct Target {
    app: Retained<NSRunningApplication>,
    pid: i32,
}

static TARGET: Mutex<Option<Arc<Target>>> = Mutex::new(None);
pub(super) static WRITER: Mutex<()> = Mutex::new(());

/// Synchronously at the hotkey, before showing or activating bip. Never infer
/// a destination from whichever application happens to be frontmost at paste time.
pub fn remember_target(_: &Mac) {
    let target = autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let pid = app.processIdentifier();
        (pid > 0 && !app.isTerminated() && app != NSRunningApplication::currentApplication())
            .then(|| Arc::new(Target { app, pid }))
    });
    if let Ok(mut slot) = TARGET.lock() {
        *slot = target;
    }
}

// Each worker can paste only its own most recent successful write, once. A
// second hotkey invalidates the receipt even if it targets the very same app.
thread_local! { static WRITTEN: Cell<Option<Receipt>> = const { Cell::new(None) }; }

pub(super) struct Receipt {
    target: Weak<Target>,
    pub(super) marker: u64,
    count: Option<isize>,
}

impl Receipt {
    pub(super) fn begin() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        WRITTEN.take();
        let target = TARGET
            .lock()
            .ok()
            .and_then(|t| t.as_ref().map(Arc::downgrade));
        Self {
            target: target.unwrap_or_default(),
            marker: NEXT.fetch_add(1, Ordering::Relaxed),
            count: None,
        }
    }

    pub(super) fn finish(mut self, board: &NSPasteboard) {
        if self.target.strong_count() > 0 && allowed(board) {
            self.count = Some(board.changeCount());
        }
        WRITTEN.set(Some(self));
    }

    fn check(&self, board: &NSPasteboard) -> Result<(), &'static str> {
        self.verify(
            || allowed(board).then(|| board.changeCount()),
            || {
                board
                    .dataForType(&NSString::from_str(OWN_WRITE))
                    .filter(|data| data.length() == 8)
                    .map(|data| data.to_vec())
            },
        )
    }

    fn verify(
        &self,
        count: impl Fn() -> Option<isize>,
        marker: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Result<(), &'static str> {
        let expected = self.count.ok_or(DENIED)?;
        if count().ok_or(DENIED)? != expected {
            return Err(CHANGED);
        }
        // The marker also detects a competing writer that won *before* we
        // obtained the post-write count. Never read any of the user's formats.
        if marker().as_deref() != Some(&self.marker.to_ne_bytes()[..])
            || count().ok_or(DENIED)? != expected
        {
            return Err(CHANGED);
        }
        Ok(())
    }
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightPostEventAccess() -> bool;
    fn CGEventSourceFlagsState(source: i32) -> u64;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPostToPid(pid: i32, event: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

fn trusted() -> bool {
    // SAFETY: these are non-prompting checks. On 27.3+ a check without
    // the all-applications option can succeed for an unrelated grant.
    unsafe {
        if !CGPreflightPostEventAccess() {
            return false;
        }
        if !available!(macos = 27.3) {
            return AXIsProcessTrustedWithOptions(ptr::null()) != 0;
        }
        // AXUIElement.h declares immutable CFStringRef constants. Resolve
        // them at runtime so older systems can still load the executable.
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

const COMMAND: u64 = 1 << 20;
// NX Shift, Control, Option, Command, Help and Fn. Caps Lock is a toggle.
const MODIFIERS: u64 = 0x00de_0000;

fn input_ready(trusted: bool, secure: Option<bool>, flags: u64) -> Result<(), &'static str> {
    if !trusted {
        Err(
            "Copied. Allow bip to control the entire Mac under Accessibility (System & App Protection Override) to paste.",
        )
    } else if secure != Some(false) {
        Err("Copied. Secure Input is on or couldn't be checked. Paste manually with ⌘V.")
    } else if flags & MODIFIERS != 0 {
        Err("Copied. Release the modifier keys and press ⌘V in the original app.")
    } else {
        Ok(())
    }
}

fn check_input() -> Result<(), &'static str> {
    let (tx, rx) = mpsc::channel();
    // SAFETY: Carbon's non-thread-safe call runs only on the main queue.
    // The block only samples state: if the worker times out it cannot post later.
    unsafe {
        NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(move || {
            let _ = tx.send(IsSecureEventInputEnabled() != 0);
        }));
    }
    let access = trusted();
    let secure = rx.recv_timeout(Duration::from_millis(500)).ok();
    // SAFETY: CGEventSourceStateCombinedSessionState and HIDSystemState.
    let flags = unsafe { CGEventSourceFlagsState(0) | CGEventSourceFlagsState(1) };
    input_ready(access, secure, flags)
}

fn focus(live: bool, original: bool, bip: bool) -> Result<bool, &'static str> {
    if !live || (!original && !bip) {
        return Err(TARGET_LOST);
    }
    Ok(original)
}

impl Target {
    fn frontmost(&self) -> Result<bool, &'static str> {
        let front = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .ok_or(TARGET_LOST)?;
        // NSRunningApplication equality compares process instances, not just PIDs.
        focus(
            !self.app.isTerminated() && self.app.processIdentifier() == self.pid,
            front == self.app && front.processIdentifier() == self.pid && front.isActive(),
            front == NSRunningApplication::currentApplication(),
        )
    }
}

/// Invoke immediately after Mac.write on the same background worker. Ok means
/// the key pair was posted to the verified PID, not that its app accepted it.
pub fn paste(_: &Mac) -> Result<(), String> {
    let receipt = WRITTEN.take().ok_or("No clipboard write to paste.")?;
    let target = receipt.target.upgrade().ok_or(TARGET_LOST)?;
    if MainThreadMarker::new().is_some() {
        return Err("Copied. Pasting needs a worker thread.".into());
    }
    autoreleasepool(|_| {
        let board = NSPasteboard::generalPasteboard();
        receipt.check(&board)?;
        check_input()?;
        if !target.frontmost()? {
            // Only hand focus back from bip, never steal it from a third app.
            if !current(&target)
                || !target
                    .app
                    .activateWithOptions(NSApplicationActivationOptions::empty())
            {
                return Err(TARGET_LOST.into());
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        // Allocate both events first so a failed allocation cannot leave V held.
        let down = Key::v(true)?;
        let up = Key::v(false)?;
        check_input()?;
        let _writer = WRITER.try_lock().map_err(|_| CHANGED)?;
        receipt.check(&board)?;
        if !target.frontmost()? {
            return Err(TARGET_LOST.into());
        }
        let slot = TARGET.lock().map_err(|_| TARGET_LOST)?;
        if !slot.as_ref().is_some_and(|app| Arc::ptr_eq(app, &target)) {
            return Err(TARGET_LOST.into());
        }
        // SAFETY: both events are live and the original process is still active.
        // Never fall back to session-wide event delivery.
        unsafe {
            CGEventPostToPid(target.pid, down.0);
            CGEventPostToPid(target.pid, up.0);
        }
        Ok(())
    })
}

fn current(target: &Arc<Target>) -> bool {
    TARGET
        .lock()
        .is_ok_and(|slot| slot.as_ref().is_some_and(|app| Arc::ptr_eq(app, target)))
}

struct Key(*mut c_void);

impl Key {
    fn v(down: bool) -> Result<Self, &'static str> {
        // SAFETY: null selects the default event source. Events.h: kVK_ANSI_V.
        let event = unsafe { CGEventCreateKeyboardEvent(ptr::null(), 0x09, down) };
        if event.is_null() {
            return Err("Copied. Could not create the paste shortcut.");
        }
        // SAFETY: the created event is live and owned by this function.
        unsafe { CGEventSetFlags(event, COMMAND) };
        Ok(Self(event))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: exactly one release for each successful Create.
        unsafe { CFRelease(self.0) };
    }
}

#[test]
fn requires_permission_secure_input_off_and_released_modifiers() {
    assert!(input_ready(true, Some(false), 0).is_ok());
    assert!(input_ready(false, Some(false), 0).is_err());
    assert!(input_ready(true, Some(true), 0).is_err());
    assert!(input_ready(true, None, 0).is_err());
    for bit in [17, 18, 19, 20, 22, 23] {
        assert!(input_ready(true, Some(false), 1 << bit).is_err());
    }
}

#[test]
fn only_bip_can_hand_off_focus_and_only_the_live_original_can_receive_keys() {
    assert_eq!(focus(true, true, false), Ok(true));
    assert_eq!(focus(true, false, true), Ok(false));
    assert_eq!(focus(true, false, false), Err(TARGET_LOST));
    assert_eq!(focus(false, true, false), Err(TARGET_LOST));
    assert_eq!(focus(false, false, true), Err(TARGET_LOST));
}

#[test]
fn verifies_exact_write_before_and_after_reading_its_marker() {
    let receipt = Receipt {
        target: Weak::new(),
        marker: 17,
        count: Some(42),
    };
    let marker = || Some(receipt.marker.to_ne_bytes().to_vec());
    assert_eq!(receipt.verify(|| Some(42), marker), Ok(()));
    assert_eq!(receipt.verify(|| None, || panic!("denied")), Err(DENIED));
    assert_eq!(
        receipt.verify(|| Some(43), || panic!("replaced")),
        Err(CHANGED)
    );
    assert_eq!(receipt.verify(|| Some(42), || None), Err(CHANGED));
    assert_eq!(
        receipt.verify(|| Some(42), || Some(16u64.to_ne_bytes().to_vec())),
        Err(CHANGED)
    );
    let count = Cell::new(42);
    assert_eq!(
        receipt.verify(|| Some(count.replace(43)), marker),
        Err(CHANGED)
    );
}
