use crate::{Accessibility, Mac};
use objc2_foundation::{NSPoint, NSRect};
use std::{ffi::c_void, ptr, thread, time::Duration};

type Event = *const c_void;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightPostEventAccess() -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    fn CGEventSourceCounterForEventType(state: i32, kind: u32) -> u32;
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    fn CGEventCreate(source: Event) -> Event;
    fn CGEventGetLocation(event: Event) -> NSPoint;
    fn CGGetDisplaysWithPoint(point: NSPoint, max: u32, display: &mut u32, count: &mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> NSRect;
    fn CGEventCreateMouseEvent(source: Event, kind: u32, point: NSPoint, button: u32) -> Event;
    fn CGEventPost(tap: u32, event: Event);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: Event);
}

const MOVED: u32 = 5;

pub(super) fn nudge() -> Result<(), String> {
    // SAFETY: preflight never prompts. Read combined session state; use the
    // global Quartz coordinate space throughout, also on secondary displays.
    unsafe {
        if !Mac.full_access() || !CGPreflightPostEventAccess() {
            return Err("Moving the pointer needs Accessibility for the entire Mac under System & App Protection Override, not just selected apps.".into());
        }
        let pressed = || (0..3).any(|button| CGEventSourceButtonState(0, button));
        let moves = || CGEventSourceCounterForEventType(0, MOVED);
        let before = moves();
        let start = location()?;
        let (mut display, mut count) = (0, 0);
        if CGGetDisplaysWithPoint(start, 1, &mut display, &mut count) != 0 || count == 0 {
            return Err("Could not locate the pointer's display".into());
        }
        let Some(target) = step(start, CGDisplayBounds(display)) else {
            return Ok(());
        };
        // kCGAnyInputEventType. Don't interrupt active input or a held drag.
        if pressed() || CGEventSourceSecondsSinceLastEventType(0, u32::MAX) < 1.0 {
            return Ok(());
        }
        post(target)?;
        thread::sleep(Duration::from_millis(80));
        let now = location()?;
        // Even a small intervening hand movement takes precedence over the return.
        if !pressed()
            && moves().wrapping_sub(before) <= 1
            && (now.x - target.x).hypot(now.y - target.y) <= 2.0
        {
            post(start)?;
        }
    }
    Ok(())
}

fn step(start: NSPoint, bounds: NSRect) -> Option<NSPoint> {
    let NSRect { origin, size } = bounds;
    [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)]
        .into_iter()
        .map(|(x, y)| NSPoint::new(start.x + x, start.y + y))
        .find(|p| {
            (2.0..=size.width - 2.0).contains(&(p.x - origin.x))
                && (2.0..=size.height - 2.0).contains(&(p.y - origin.y))
        })
}

fn location() -> Result<NSPoint, String> {
    // SAFETY: null selects the default source. Release the event after reading.
    unsafe {
        let event = CGEventCreate(ptr::null());
        if event.is_null() {
            return Err("Could not read the pointer position".into());
        }
        let point = CGEventGetLocation(event);
        CFRelease(event);
        Ok(point)
    }
}

fn post(point: NSPoint) -> Result<(), String> {
    // SAFETY: a mouse-moved event, never a click. Post at the HID tap then
    // release the owned event; Quartz copies it for delivery.
    unsafe {
        let event = CGEventCreateMouseEvent(ptr::null(), MOVED, point, 0);
        if event.is_null() {
            return Err("Could not move the pointer".into());
        }
        CGEventPost(0, event);
        CFRelease(event);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_point_within_the_same_display_even_at_negative_origins() {
        let screen = NSRect::new(
            NSPoint::new(-100., -100.),
            objc2_foundation::NSSize::new(100., 100.),
        );
        let next = |x, y| step(NSPoint::new(x, y), screen);
        assert_eq!(next(-40., -20.), Some(NSPoint::new(-39., -20.)));
        assert_eq!(next(-2., -20.), Some(NSPoint::new(-3., -20.)));
        assert_eq!(next(-20., -99.), Some(NSPoint::new(-20., -98.)));
        assert_eq!(next(-20., -1.), Some(NSPoint::new(-20., -2.)));
        assert_eq!(next(-1., -1.), None);
    }
}
