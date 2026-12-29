#[cfg(target_os = "macos")]
use crate::{Accessibility, Mac};
use serde_json::Value;
#[cfg(target_os = "macos")]
use std::ffi::{CStr, c_char};

pub trait Switcher {
    fn configure_switcher(&self, enabled: bool, pictures: bool, hide: &str) -> Result<(), String>;
    fn windows(&self) -> Result<Value, String>;
    fn focus_window(&self, id: u32) -> Result<(), String>;
    fn screen_access(&self) -> bool;
    fn request_screen_access(&self);
}

// Carbon virtual key codes used by the macOS CGEventTap in Switcher.swift.
const KEY_TAB: i32 = 48;
const KEY_RETURN: i32 = 36;
const KEY_KEYPAD_ENTER: i32 = 76;
const KEY_ESCAPE: i32 = 53;
const KEY_LEFT: i32 = 123;
const KEY_RIGHT: i32 = 124;
const KEY_DOWN: i32 = 125;
const KEY_UP: i32 = 126;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum KeyAction {
    PassThrough = 0,
    BeginForward = 1,
    BeginBackward = 2,
    SelectNext = 3,
    SelectPrev = 4,
    Commit = 5,
    Cancel = 6,
}

/// Pure key-dispatch decision for the App Switcher (Decision 9: clean ⌘Tab switching only;
/// no H/Q hide/quit shortcuts).
fn decide_key(active: bool, key: i32, shift: bool, repeating: bool) -> KeyAction {
    if !active {
        return if key == KEY_TAB && !repeating {
            if shift {
                KeyAction::BeginBackward
            } else {
                KeyAction::BeginForward
            }
        } else {
            KeyAction::PassThrough
        };
    }

    match key {
        KEY_TAB if shift => KeyAction::SelectPrev,
        KEY_TAB | KEY_RIGHT | KEY_DOWN => KeyAction::SelectNext,
        KEY_LEFT | KEY_UP => KeyAction::SelectPrev,
        KEY_RETURN | KEY_KEYPAD_ENTER => KeyAction::Commit,
        KEY_ESCAPE => KeyAction::Cancel,
        _ => KeyAction::PassThrough,
    }
}

/// Fallback when there is no previous app or the user opens in reverse.
/// When the frontmost app is present, step forward/backward from its fixed slot;
/// otherwise start at the first (forward) or last (backward) app.
fn initial_selection(count: usize, front_index: Option<usize>, backward: bool) -> usize {
    if count == 0 {
        return 0;
    }
    match front_index.filter(|&index| index < count) {
        Some(index) if backward => (index + count - 1) % count,
        Some(index) => (index + 1) % count,
        None if backward => count - 1,
        None => 0,
    }
}

/// Next selection index when cycling. Non-repeating presses wrap around; autorepeat clamps at ends.
fn next_selection(count: usize, current: usize, backward: bool, repeating: bool) -> usize {
    if count == 0 {
        return 0;
    }
    let current = current.min(count - 1);
    if repeating {
        if backward {
            current.saturating_sub(1)
        } else {
            (current + 1).min(count - 1)
        }
    } else if backward {
        (current + count - 1) % count
    } else {
        (current + 1) % count
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn bip_switcher(
        enabled: bool,
        pictures: bool,
        filter: u8,
        trusted: extern "C" fn() -> bool,
        decide: extern "C" fn(bool, i32, bool, bool) -> u8,
        initial: extern "C" fn(i32, i32, i32, bool) -> i32,
        step: extern "C" fn(i32, i32, bool, bool) -> i32,
    ) -> u8;
    fn bip_windows() -> *mut c_char;
    fn bip_focus_window(id: u32) -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[cfg(target_os = "macos")]
extern "C" fn trusted() -> bool {
    Mac.full_access()
}

extern "C" fn decide(active: bool, key: i32, shift: bool, repeating: bool) -> u8 {
    decide_key(active, key, shift, repeating) as u8
}

extern "C" fn initial(count: i32, front_index: i32, previous: i32, backward: bool) -> i32 {
    if count <= 0 {
        return 0;
    }
    if !backward && previous != front_index && (0..count).contains(&previous) {
        return previous;
    }
    let front = usize::try_from(front_index).ok();
    initial_selection(count as usize, front, backward) as i32
}

extern "C" fn step(count: i32, current: i32, backward: bool, repeating: bool) -> i32 {
    if count <= 0 {
        return 0;
    }
    next_selection(count as usize, current.max(0) as usize, backward, repeating) as i32
}

fn filter(pictures: bool, hide: &str) -> Option<u8> {
    match hide {
        "none" if !pictures => None,
        "none" => Some(0),
        "finder" => Some(1),
        _ => Some(2),
    }
}

fn parse_windows_json(bytes: &[u8]) -> Result<Value, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if !value.is_array() {
        return Err("Expected JSON array of windows".into());
    }
    Ok(value)
}

#[cfg(target_os = "macos")]
impl Switcher for Mac {
    fn configure_switcher(&self, enabled: bool, pictures: bool, hide: &str) -> Result<(), String> {
        let mode = filter(pictures, hide);
        // SAFETY: registration runs on the AppKit thread. All callbacks have static lifetime.
        match unsafe {
            bip_switcher(
                enabled && mode.is_some(),
                pictures,
                mode.unwrap_or(0),
                trusted,
                decide,
                initial,
                step,
            )
        } {
            0 => Ok(()),
            1 => Err("Allow Accessibility for the entire Mac to use ⌘Tab.".into()),
            2 => Err("Quit FinderTab, then try again.".into()),
            _ => Err("Couldn’t listen for ⌘Tab. macOS still handles it.".into()),
        }
    }

    fn windows(&self) -> Result<Value, String> {
        if !trusted() {
            return Err("Window listing requires full Accessibility access.".into());
        }
        // SAFETY: the bridge returns an owned strdup buffer or null.
        unsafe {
            let ptr = bip_windows();
            if ptr.is_null() {
                return Err("Couldn’t list windows.".into());
            }
            let result = parse_windows_json(CStr::from_ptr(ptr).to_bytes());
            libc::free(ptr.cast());
            result
        }
    }

    fn focus_window(&self, id: u32) -> Result<(), String> {
        // SAFETY: the bridge resolves the live window from the numeric ID.
        if trusted() && unsafe { bip_focus_window(id) } {
            Ok(())
        } else {
            Err("Window unavailable or Accessibility access missing.".into())
        }
    }

    fn screen_access(&self) -> bool {
        unsafe { CGPreflightScreenCaptureAccess() }
    }
    fn request_screen_access(&self) {
        unsafe {
            CGRequestScreenCaptureAccess();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_H: i32 = 4; // kVK_ANSI_H
    const KEY_Q: i32 = 12; // kVK_ANSI_Q

    #[test]
    fn only_unfiltered_icons_leave_the_shortcut_unregistered() {
        assert_eq!(filter(false, "none"), None);
        assert_eq!(filter(true, "none"), Some(0));
        for pictures in [false, true] {
            assert_eq!(filter(pictures, "finder"), Some(1));
            assert_eq!(filter(pictures, "all"), Some(2));
        }
    }

    #[test]
    fn non_switcher_keys_and_unknown_filter_modes_are_safe() {
        const KEY_W: i32 = 13;
        const KEY_M: i32 = 46;
        for active in [false, true] {
            for shift in [false, true] {
                for repeating in [false, true] {
                    for key in [KEY_H, KEY_Q, KEY_W, KEY_M] {
                        assert_eq!(
                            decide_key(active, key, shift, repeating),
                            KeyAction::PassThrough,
                            "key {key} must not trigger any switcher action"
                        );
                    }
                }
            }
        }
        assert_eq!(filter(false, "unknown"), Some(2));
        assert_eq!(filter(true, ""), Some(2));
    }

    #[test]
    fn windows_json_parsing_validates_payload_shape() {
        let parsed = parse_windows_json(
            br#"[{"id":42,"pid":100,"title":"Notes","minimized":false,"hidden":false,"app":"Notes","bundle":"com.apple.Notes"}]"#,
        )
        .unwrap();
        let rows = parsed.as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], 42);
        assert_eq!(rows[0]["bundle"], "com.apple.Notes");

        assert_eq!(parse_windows_json(b"[]").unwrap(), serde_json::json!([]));
        assert!(parse_windows_json(b"{\"id\":1}").is_err());
        assert!(parse_windows_json(b"not-json").is_err());
    }

    #[test]
    fn clean_cmd_tab_navigation_commit_and_cancel() {
        // Inactive: only non-repeating Tab / Shift+Tab opens the switcher.
        assert_eq!(
            decide_key(false, KEY_TAB, false, false),
            KeyAction::BeginForward
        );
        assert_eq!(
            decide_key(false, KEY_TAB, true, false),
            KeyAction::BeginBackward
        );
        assert_eq!(
            decide_key(false, KEY_TAB, false, true),
            KeyAction::PassThrough
        );
        assert_eq!(
            decide_key(false, KEY_ESCAPE, false, false),
            KeyAction::PassThrough
        );
        assert_eq!(
            decide_key(false, KEY_LEFT, false, false),
            KeyAction::PassThrough
        );

        // Active: Tab / Shift+Tab, arrows, Return/Enter, Escape.
        assert_eq!(
            decide_key(true, KEY_TAB, false, false),
            KeyAction::SelectNext
        );
        assert_eq!(
            decide_key(true, KEY_TAB, true, false),
            KeyAction::SelectPrev
        );
        assert_eq!(
            decide_key(true, KEY_RIGHT, false, false),
            KeyAction::SelectNext
        );
        assert_eq!(
            decide_key(true, KEY_LEFT, false, false),
            KeyAction::SelectPrev
        );
        assert_eq!(
            decide_key(true, KEY_DOWN, false, false),
            KeyAction::SelectNext
        );
        assert_eq!(decide_key(true, KEY_UP, false, false), KeyAction::SelectPrev);
        assert_eq!(
            decide_key(true, KEY_RETURN, false, false),
            KeyAction::Commit
        );
        assert_eq!(
            decide_key(true, KEY_KEYPAD_ENTER, false, false),
            KeyAction::Commit
        );
        assert_eq!(
            decide_key(true, KEY_ESCAPE, false, false),
            KeyAction::Cancel
        );
    }

    #[test]
    fn selection_cycling_wraps_on_tap_and_clamps_on_repeat() {
        // Initial selection steps forward/backward from the frontmost app's fixed slot.
        assert_eq!(initial_selection(4, Some(0), false), 1);
        assert_eq!(initial_selection(4, Some(0), true), 3);
        assert_eq!(initial_selection(4, Some(2), false), 3);
        assert_eq!(initial_selection(4, Some(2), true), 1);
        assert_eq!(initial_selection(4, Some(3), false), 0);
        assert_eq!(initial_selection(4, Some(3), true), 2);
        assert_eq!(initial_selection(4, None, false), 0);
        assert_eq!(initial_selection(4, None, true), 3);
        assert_eq!(initial_selection(4, Some(99), false), 0);
        assert_eq!(initial_selection(4, Some(99), true), 3);
        assert_eq!(initial_selection(1, Some(0), false), 0);
        assert_eq!(initial_selection(1, Some(0), true), 0);
        assert_eq!(initial_selection(0, Some(0), false), 0);

        // Non-repeating taps wrap cleanly in both directions.
        assert_eq!(next_selection(3, 0, false, false), 1);
        assert_eq!(next_selection(3, 2, false, false), 0);
        assert_eq!(next_selection(3, 0, true, false), 2);
        assert_eq!(next_selection(3, 1, true, false), 0);

        // Autorepeat clamps at edges instead of wrapping endlessly.
        assert_eq!(next_selection(3, 1, false, true), 2);
        assert_eq!(next_selection(3, 2, false, true), 2);
        assert_eq!(next_selection(3, 1, true, true), 0);
        assert_eq!(next_selection(3, 0, true, true), 0);

        // Single-item and empty edge cases.
        assert_eq!(next_selection(1, 0, false, false), 0);
        assert_eq!(next_selection(1, 0, true, false), 0);
        assert_eq!(next_selection(0, 0, false, false), 0);
    }

    #[test]
    fn switcher_session_flow_ignores_h_and_q_and_preserves_fixed_app_order() {
        let apps = vec!["Safari", "Rex", "Finder", "Notes"];
        let mut active = false;
        let mut front = 0usize; // Safari is frontmost

        // Open forward with ⌘Tab (frontmost is Safari at 0 -> selects Rex at 1).
        assert_eq!(
            decide_key(active, KEY_TAB, false, false),
            KeyAction::BeginForward
        );
        active = true;
        let mut selection = initial_selection(apps.len(), Some(front), false);
        assert_eq!(apps[selection], "Rex");

        // Cycle forward with Right arrow -> Finder, commit -> front becomes Finder (2).
        assert_eq!(
            decide_key(active, KEY_RIGHT, false, false),
            KeyAction::SelectNext
        );
        selection = next_selection(apps.len(), selection, false, false);
        assert_eq!(apps[selection], "Finder");

        // Pressing H or Q does nothing: app list and selection remain untouched.
        assert_eq!(
            decide_key(active, KEY_H, false, false),
            KeyAction::PassThrough
        );
        assert_eq!(
            decide_key(active, KEY_Q, false, false),
            KeyAction::PassThrough
        );
        assert_eq!(apps, vec!["Safari", "Rex", "Finder", "Notes"]);
        assert_eq!(apps[selection], "Finder");

        assert_eq!(
            decide_key(active, KEY_RETURN, false, false),
            KeyAction::Commit
        );
        front = selection;
        active = false;

        // A fresh press returns to Safari, skipping Notes without moving the tiles.
        assert_eq!(
            decide_key(active, KEY_TAB, false, false),
            KeyAction::BeginForward
        );
        active = true;
        selection = initial(apps.len() as i32, front as i32, 0, false) as usize;
        assert_eq!(apps, vec!["Safari", "Rex", "Finder", "Notes"]);
        assert_eq!(apps[selection], "Safari");
        assert_eq!(initial(4, selection as i32, front as i32, false), 2);

        // Cycle backward with ⇧⌘Tab -> Notes, then Left arrow -> Finder, then Esc cancels.
        assert_eq!(
            decide_key(active, KEY_TAB, true, false),
            KeyAction::SelectPrev
        );
        selection = next_selection(apps.len(), selection, true, false);
        assert_eq!(apps[selection], "Notes");

        assert_eq!(
            decide_key(active, KEY_LEFT, false, false),
            KeyAction::SelectPrev
        );
        selection = next_selection(apps.len(), selection, true, false);
        assert_eq!(apps[selection], "Finder");

        assert_eq!(
            decide_key(active, KEY_ESCAPE, false, false),
            KeyAction::Cancel
        );
        active = false;
        assert!(!active);
    }

    #[test]
    fn ffi_bridge_callbacks_match_rust_logic() {
        assert_eq!(
            decide(false, KEY_TAB, false, false),
            KeyAction::BeginForward as u8
        );
        assert_eq!(decide(true, KEY_H, false, false), KeyAction::PassThrough as u8);
        assert_eq!(decide(true, KEY_Q, false, false), KeyAction::PassThrough as u8);
        assert_eq!(initial(4, 0, -1, false), 1);
        assert_eq!(initial(4, 0, 2, true), 3);
        assert_eq!(initial(4, 2, 2, false), 3);
        assert_eq!(initial(4, 2, 0, true), 1);
        assert_eq!(initial(4, -1, 4, false), 0);
        assert_eq!(initial(4, -1, -1, true), 3);
        assert_eq!(initial(0, 0, -1, false), 0);
        assert_eq!(initial(-5, 0, -1, false), 0);
        assert_eq!(step(3, 2, false, false), 0);
        assert_eq!(step(3, 2, false, true), 2);
        assert_eq!(step(0, 0, false, false), 0);
        assert_eq!(step(-3, 0, false, false), 0);
        assert_eq!(step(3, -1, false, false), 1);
        assert_eq!(step(3, 99, false, false), 0);
        assert_eq!(step(3, 99, false, true), 2);
    }

    #[test]
    fn active_navigation_commit_and_cancel_work_with_shift_and_autorepeat() {
        for shift in [false, true] {
            for repeating in [false, true] {
                assert_eq!(
                    decide_key(true, KEY_RIGHT, shift, repeating),
                    KeyAction::SelectNext
                );
                assert_eq!(
                    decide_key(true, KEY_DOWN, shift, repeating),
                    KeyAction::SelectNext
                );
                assert_eq!(
                    decide_key(true, KEY_LEFT, shift, repeating),
                    KeyAction::SelectPrev
                );
                assert_eq!(
                    decide_key(true, KEY_UP, shift, repeating),
                    KeyAction::SelectPrev
                );
                assert_eq!(
                    decide_key(true, KEY_RETURN, shift, repeating),
                    KeyAction::Commit
                );
                assert_eq!(
                    decide_key(true, KEY_KEYPAD_ENTER, shift, repeating),
                    KeyAction::Commit
                );
                assert_eq!(
                    decide_key(true, KEY_ESCAPE, shift, repeating),
                    KeyAction::Cancel
                );
            }
        }
        // Inactive repeating Shift+Tab must not re-open the switcher.
        assert_eq!(
            decide_key(false, KEY_TAB, true, true),
            KeyAction::PassThrough
        );
        // Active repeating Tab / Shift+Tab continues stepping in the chosen direction.
        assert_eq!(
            decide_key(true, KEY_TAB, false, true),
            KeyAction::SelectNext
        );
        assert_eq!(
            decide_key(true, KEY_TAB, true, true),
            KeyAction::SelectPrev
        );
    }

    #[test]
    fn large_app_list_cycling_wraps_and_clamps_cleanly() {
        let count = 18;
        let mut sel = initial_selection(count, Some(0), false);
        assert_eq!(sel, 1);

        // Step across all 18 apps and wrap back to index 1.
        for _ in 0..count {
            sel = next_selection(count, sel, false, false);
        }
        assert_eq!(sel, 1);

        // Autorepeat forward clamps at last app (17), never wraps.
        sel = 16;
        sel = next_selection(count, sel, false, true);
        assert_eq!(sel, 17);
        sel = next_selection(count, sel, false, true);
        assert_eq!(sel, 17);

        // Autorepeat backward clamps at first app (0), never wraps.
        sel = 1;
        sel = next_selection(count, sel, true, true);
        assert_eq!(sel, 0);
        sel = next_selection(count, sel, true, true);
        assert_eq!(sel, 0);
    }
}
