//! Windows Cleaning Mode keyboard lock via `WH_KEYBOARD_LL`.
//! Swallows all keyboard input while forwarding 5× Escape (non-repeating) to unlock,
//! leaving mouse clicks free for the Cleaning overlay's Unlock button.

use crate::cleaning::Input;
use std::{
    cell::RefCell,
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    time::Instant,
};
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, WAIT_FAILED, WPARAM},
    UI::{
        Input::KeyboardAndMouse::VK_ESCAPE,
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, HHOOK, KBDLLHOOKSTRUCT, MSG, MWMO_INPUTAVAILABLE,
            MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, SetWindowsHookExW,
            TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
            WM_SYSKEYDOWN, WM_SYSKEYUP,
        },
    },
};

struct HookState {
    esc_down: bool,
    events: VecDeque<Input>,
}

thread_local! {
    static HOOK_STATE: RefCell<HookState> = const {
        RefCell::new(HookState {
            esc_down: false,
            events: VecDeque::new(),
        })
    };
}

fn classify_key(msg: u32, vk: u32, esc_down: &mut bool) -> Option<Input> {
    let is_esc = vk == u32::from(VK_ESCAPE.0);
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if is_esc {
                if *esc_down {
                    Some(Input::Tick)
                } else {
                    *esc_down = true;
                    Some(Input::Escape)
                }
            } else {
                Some(Input::Reset)
            }
        }
        WM_KEYUP | WM_SYSKEYUP => {
            if is_esc {
                *esc_down = false;
            }
            Some(Input::Tick)
        }
        _ => None,
    }
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        HOOK_STATE.with(|cell| {
            if let Ok(mut state) = cell.try_borrow_mut()
                && let Some(input) = classify_key(msg, info.vkCode, &mut state.esc_down)
            {
                state.events.push_back(input);
            }
        });
    }));
    // Always return non-zero to swallow the keystroke so apps behind the cleaning overlay never see it.
    LRESULT(1)
}

struct HookGuard(HHOOK);

impl Drop for HookGuard {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
        HOOK_STATE.with(|cell| {
            if let Ok(mut state) = cell.try_borrow_mut() {
                state.esc_down = false;
                state.events.clear();
            }
        });
    }
}

pub(crate) fn check_start() -> Result<(), String> {
    Ok(())
}

pub(crate) fn run(notify: &mut dyn FnMut(Input) -> bool) -> Result<(), String> {
    if !notify(Input::Tick) {
        return Ok(());
    }
    HOOK_STATE.with(|cell| {
        if let Ok(mut state) = cell.try_borrow_mut() {
            state.esc_down = false;
            state.events.clear();
        }
    });
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0) }
        .map_err(|e| format!("Could not install Windows cleaning keyboard hook: {e}"))?;
    let _guard = HookGuard(hook);

    let mut running = notify(Input::Ready);
    let mut last_tick = Instant::now();
    while running {
        let wait =
            unsafe { MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if wait == WAIT_FAILED {
            break;
        }
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
            let _ = unsafe { TranslateMessage(&msg) };
            unsafe { DispatchMessageW(&msg) };
        }
        let mut drained_any = false;
        loop {
            let next = HOOK_STATE.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut s| s.events.pop_front())
            });
            let Some(input) = next else { break };
            drained_any = true;
            if !notify(input) {
                running = false;
                break;
            }
        }
        if running && (!drained_any || last_tick.elapsed().as_millis() >= 50) {
            last_tick = Instant::now();
            running = notify(Input::Tick);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_escape_repeats_syskeys_other_keys_and_releases() {
        let mut esc_down = false;
        assert_eq!(
            classify_key(WM_KEYDOWN, u32::from(VK_ESCAPE.0), &mut esc_down),
            Some(Input::Escape)
        );
        // Auto-repeat while Escape is held must not advance the 5-press counter.
        assert_eq!(
            classify_key(WM_KEYDOWN, u32::from(VK_ESCAPE.0), &mut esc_down),
            Some(Input::Tick)
        );
        assert_eq!(
            classify_key(WM_SYSKEYDOWN, u32::from(VK_ESCAPE.0), &mut esc_down),
            Some(Input::Tick)
        );
        assert_eq!(
            classify_key(WM_KEYUP, u32::from(VK_ESCAPE.0), &mut esc_down),
            Some(Input::Tick)
        );
        assert!(!esc_down);
        assert_eq!(
            classify_key(WM_SYSKEYDOWN, u32::from(VK_ESCAPE.0), &mut esc_down),
            Some(Input::Escape)
        );
        assert_eq!(
            classify_key(WM_SYSKEYUP, u32::from(VK_ESCAPE.0), &mut esc_down),
            Some(Input::Tick)
        );
        // Any non-Escape keydown resets the streak.
        assert_eq!(
            classify_key(WM_KEYDOWN, u32::from(b'A'), &mut esc_down),
            Some(Input::Reset)
        );
        assert_eq!(classify_key(0, u32::from(b'A'), &mut esc_down), None);
    }

    #[test]
    fn exits_cleanly_before_installing_hook_when_cancelled_immediately() {
        let mut calls = 0usize;
        run(&mut |input| {
            calls += 1;
            assert_eq!(input, Input::Tick);
            false
        })
        .expect("early exit without installing global keyboard hook");
        assert_eq!(calls, 1);
    }
}
