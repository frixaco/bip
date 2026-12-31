//! Display-local window coverage and optional trackpad feedback. No pixels,
//! window titles or application names are needed for the coverage check.
pub mod drag;
mod keys;
mod sound;

pub use keys::MediaKeys;
pub use sound::Agents;

pub trait IslandDisplay {
    /// Background hosts must leave the user's keyboard alone.
    fn interactive(&self) -> bool;
    fn covered(&self, bounds: [f64; 4]) -> bool;
    fn feedback(&self, opening: bool);
}

#[cfg(target_os = "macos")]
use mac::{CFRelease, Ref};

#[cfg(target_os = "macos")]
mod mac {
    use super::IslandDisplay;
    use crate::Mac;
    use block2::RcBlock;
    use objc2::{
        class, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::AnyObject,
    };
    use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
    use objc2_foundation::NSOperationQueue;
    use std::{ffi::c_void, path::Path, time::Instant};

    pub(super) type Ref = *const c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(options: u32, relative_to: u32) -> Ref;
        fn CGRectMakeWithDictionaryRepresentation(dict: Ref, rect: *mut Rect) -> bool;
        static kCGWindowBounds: Ref;
        static kCGWindowOwnerPID: Ref;
        static kCGWindowLayer: Ref;
        static kCGWindowAlpha: Ref;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: Ref) -> isize;
        fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
        fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
        fn CFNumberGetValue(number: Ref, ty: isize, out: *mut c_void) -> u8;
        pub(super) fn CFRelease(value: Ref);
    }

#[repr(C)]
#[derive(Default)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn fills(&self, [x, y, width, height]: [f64; 4]) -> bool {
        // Quartz and the shell both use points from the primary display's
        // upper-left corner. A zoomed window below the menu bar isn't enough.
        (self.x - x).abs() < 1.0
            && (self.y - y).abs() < 1.0
            && (self.width - width).abs() < 1.0
            && (self.height - height).abs() < 1.0
    }
}

fn can_cover_display(layer: f64, alpha: f64, owner: NSApplicationActivationPolicy) -> bool {
    // Accessory apps can leave invisible, display-sized overlays at alpha 1.
    // Games can draw above the menu bar, even on a display without focus.
    layer >= 0.0 && alpha >= 0.99 && owner == NSApplicationActivationPolicy::Regular
}

impl IslandDisplay for Mac {
    fn interactive(&self) -> bool {
        // AppKit tests pass --keep-window-size (and optionally --headless).
        // The in-memory runner has no AppKit arguments or desktop at all.
        let mut args = std::env::args_os();
        let runner = args.next().is_some_and(|arg| {
            Path::new(&arg)
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with("nsh-app-") && s.ends_with("-test"))
        });
        !cfg!(test)
            && !runner
            && !args.any(|arg| arg == "--headless" || arg == "--keep-window-size")
            && NSRunningApplication::currentApplication().activationPolicy()
                != NSApplicationActivationPolicy::Prohibited
    }

    fn covered(&self, bounds: [f64; 4]) -> bool {
        // SAFETY: CGWindow.h specifies these required number and dictionary
        // keys. Keep the copied array alive for all borrowed rows and release
        // it once. CGRect is two pairs of CGFloat (f64 on this platform).
        unsafe {
            // On-screen only, excluding desktop elements. No capture API.
            let windows = CGWindowListCopyWindowInfo(1 | (1 << 4), 0);
            if windows.is_null() {
                return false;
            }
            let own = std::process::id() as f64;
            let covered = (0..CFArrayGetCount(windows)).any(|i| {
                let row = CFArrayGetValueAtIndex(windows, i);
                let number = |key| {
                    let n = CFDictionaryGetValue(row, key);
                    let mut value = 0f64;
                    // kCFNumberFloat64Type; the integer keys fit exactly.
                    (!n.is_null() && CFNumberGetValue(n, 6, (&raw mut value).cast()) != 0)
                        .then_some(value)
                };
                let mut rect = Rect::default();
                if !CGRectMakeWithDictionaryRepresentation(
                    CFDictionaryGetValue(row, kCGWindowBounds),
                    &mut rect,
                ) || !rect.fills(bounds)
                {
                    return false;
                }
                let (Some(pid), Some(layer), Some(alpha)) = (
                    number(kCGWindowOwnerPID),
                    number(kCGWindowLayer),
                    number(kCGWindowAlpha),
                ) else {
                    return false;
                };
                if pid <= 0.0 || pid == own {
                    return false;
                }
                autoreleasepool(|_| {
                    NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32)
                        .is_some_and(|app| can_cover_display(layer, alpha, app.activationPolicy()))
                })
            });
            CFRelease(windows);
            covered
        }
    }

    fn feedback(&self, opening: bool) {
        let queued = Instant::now();
        // SAFETY: the block captures only Send values. Resolve the current
        // performer on AppKit's queue. NSHapticFeedback.h uses NSInteger for
        // the pattern and NSUInteger for performance time (Now = 1).
        unsafe {
            NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(move || {
                if queued.elapsed().as_millis() > 40 {
                    return;
                }
                let performer: Retained<AnyObject> =
                    msg_send![class!(NSHapticFeedbackManager), defaultPerformer];
                let pattern = if opening { 0isize } else { 1isize }; // Generic / Alignment
                let _: () =
                    msg_send![&*performer, performFeedbackPattern: pattern, performanceTime: 1usize];
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_overlays_do_not_hide_the_island_but_fullscreen_games_do() {
        use NSApplicationActivationPolicy as Policy;

        // Screenshot and Notification Center both report full-display, alpha-1 windows.
        assert!(!can_cover_display(24.0, 1.0, Policy::Accessory));
        assert!(!can_cover_display(23.0, 1.0, Policy::Accessory));
        assert!(!can_cover_display(0.0, 1.0, Policy::Prohibited));
        assert!(can_cover_display(0.0, 1.0, Policy::Regular));
        assert!(can_cover_display(24.0, 1.0, Policy::Regular));
        assert!(can_cover_display(25.0, 1.0, Policy::Regular));
    }

    #[test]
    fn only_a_window_filling_the_island_display_counts() {
        let display = [-1600.0, 85.0, 1600.0, 900.0];
        let mut window = Rect {
            x: 0.0,
            y: 85.0,
            width: 1600.0,
            height: 900.0,
        };
        assert!(!window.fills(display));
        window.x = -1600.0;
        assert!(window.fills(display));
        window.y += 24.0;
        window.height -= 24.0;
        assert!(!window.fills(display));
    }
}
}
