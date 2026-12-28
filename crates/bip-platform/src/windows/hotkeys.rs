//! Global hotkey registration on Windows via Win32 `RegisterHotKey` + `WH_KEYBOARD_LL` fallback.
//!
//! Standard chords use `RegisterHotKey` (zero hook overhead). Chords reserved by the Windows shell
//! (such as `Win+Space`, `Win+S`, `Win+V`, `Win+1`…) or claimed by another app transparently bind
//! on a `WH_KEYBOARD_LL` hook on the same message thread, swallowing the keystroke and injecting
//! a harmless `VK_NONAME` mask key so releasing `Win` never opens the Start Menu.
//!
//! Hotkey and capture callbacks are dispatched on a separate worker thread so slow callbacks
//! never stall the `WH_KEYBOARD_LL` hook thread past Windows' 300ms `LowLevelHooksTimeout`.

use super::focus;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    mem::size_of,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
            KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
            RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_BACK, VK_CAPITAL,
            VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME, VK_INSERT,
            VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT, VK_OEM_1,
            VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA,
            VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT,
            VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
        },
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW,
            GetWindowThreadProcessId, HHOOK, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
            PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
            WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_USER,
        },
    },
};

const WM_UPDATE_BINDINGS: u32 = WM_USER + 1;
const WM_HOOK_HOTKEY: u32 = WM_USER + 2;
const WM_SET_CAPTURE: u32 = WM_USER + 3;
const WM_CAPTURE_RESULT: u32 = WM_USER + 4;
const WM_REFRESH_HOOK: u32 = WM_USER + 5;

/// Maximum valid application hotkey ID per Win32 `RegisterHotKey` (`0x0000..=0xBFFF`).
const MAX_HOTKEY_ID: i32 = 0xBFFF;

/// Unassigned virtual key injected when swallowing a `Win+*` combo so Windows Explorer
/// knows a chord happened and suppresses the Start Menu popup on `Win` key-up.
const VK_MASK_NONAME: u16 = 0xFC;
/// Marker in `KBDLLHOOKSTRUCT.dwExtraInfo` so our hook ignores its own mask keystrokes.
const BIP_SYNTHETIC_EXTRA: usize = 0x4249_504B;

type NotifyFn = Arc<dyn Fn(String) + Send + Sync + 'static>;
type CaptureFn = Arc<dyn Fn(String) + Send + Sync + 'static>;

enum DispatchEvent {
    Hotkey(NotifyFn, String),
    Capture(CaptureFn, String),
}

struct UpdateReq {
    bindings: BTreeMap<String, String>,
    notify: NotifyFn,
    reply: mpsc::SyncSender<Vec<String>>,
}

struct CaptureReq {
    active: bool,
    on_chord: Option<CaptureFn>,
}

struct HotkeyService {
    thread_id: u32,
    pending_updates: Arc<Mutex<VecDeque<UpdateReq>>>,
    pending_captures: Arc<Mutex<VecDeque<CaptureReq>>>,
}

static SERVICE: OnceLock<HotkeyService> = OnceLock::new();

#[derive(Default)]
struct HookRuntime {
    thread_id: u32,
    /// `(mods, vk) -> action` for chords intercepted via `WH_KEYBOARD_LL`.
    bindings: HashMap<(u32, u32), String>,
    capture_active: bool,
    /// Keys currently swallowed on key-down so overlapping repeats and matching key-ups are swallowed.
    swallowed_vks: HashSet<u32>,
    pending_actions: VecDeque<String>,
    pending_captures: VecDeque<String>,
}

struct HookDecision {
    swallow: bool,
    mask_win: bool,
    post_msg: Option<(u32, u32)>,
}

impl HookRuntime {
    fn handle_key(
        &mut self,
        msg: u32,
        vk: u32,
        mods: u32,
        foreground_is_self: bool,
    ) -> HookDecision {
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

        if is_up {
            if self.swallowed_vks.remove(&vk) {
                return HookDecision {
                    swallow: true,
                    mask_win: false,
                    post_msg: None,
                };
            }
            return HookDecision {
                swallow: false,
                mask_win: false,
                post_msg: None,
            };
        }
        if !is_down {
            return HookDecision {
                swallow: false,
                mask_win: false,
                post_msg: None,
            };
        }
        if self.swallowed_vks.contains(&vk) {
            // Suppress auto-repeat of an already-swallowed hotkey chord.
            return HookDecision {
                swallow: true,
                mask_win: false,
                post_msg: None,
            };
        }

        // 1. Live shortcut recording mode (active only while Bip's own window is foreground).
        if self.capture_active && foreground_is_self {
            if is_modifier_vk(vk) {
                return HookDecision {
                    swallow: false,
                    mask_win: false,
                    post_msg: None,
                };
            }
            if vk == u32::from(VK_ESCAPE.0) && mods == 0 {
                self.capture_active = false;
                self.swallowed_vks.insert(vk);
                self.pending_captures.push_back("__cancel__".into());
                return HookDecision {
                    swallow: true,
                    mask_win: false,
                    post_msg: Some((self.thread_id, WM_CAPTURE_RESULT)),
                };
            }
            if (vk == u32::from(VK_BACK.0) || vk == u32::from(VK_DELETE.0)) && mods == 0 {
                self.capture_active = false;
                self.swallowed_vks.insert(vk);
                self.pending_captures.push_back("__clear__".into());
                return HookDecision {
                    swallow: true,
                    mask_win: false,
                    post_msg: Some((self.thread_id, WM_CAPTURE_RESULT)),
                };
            }
            self.swallowed_vks.insert(vk);
            let mask_win = (mods & MOD_WIN.0) != 0;
            if let Some(chord) = format_captured_chord(mods, vk) {
                self.capture_active = false;
                self.pending_captures.push_back(chord);
            } else {
                self.pending_captures.push_back("__error__".into());
            }
            return HookDecision {
                swallow: true,
                mask_win,
                post_msg: Some((self.thread_id, WM_CAPTURE_RESULT)),
            };
        }

        // 2. Global hook-bound hotkeys (e.g. Win+Space and other Windows-reserved chords).
        if self.bindings.is_empty() || is_modifier_vk(vk) {
            return HookDecision {
                swallow: false,
                mask_win: false,
                post_msg: None,
            };
        }
        if let Some(action) = self.bindings.get(&(mods, vk)).cloned() {
            self.swallowed_vks.insert(vk);
            let mask_win = (mods & MOD_WIN.0) != 0;
            self.pending_actions.push_back(action);
            return HookDecision {
                swallow: true,
                mask_win,
                post_msg: Some((self.thread_id, WM_HOOK_HOTKEY)),
            };
        }

        HookDecision {
            swallow: false,
            mask_win: false,
            post_msg: None,
        }
    }
}

thread_local! {
    static HOOK_RUNTIME: RefCell<HookRuntime> = RefCell::new(HookRuntime::default());
}

fn is_key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { (GetAsyncKeyState(i32::from(vk.0)) as u16 & 0x8000) != 0 }
}

fn current_modifiers() -> u32 {
    let mut mods = 0u32;
    if is_key_down(VK_CONTROL) || is_key_down(VK_LCONTROL) || is_key_down(VK_RCONTROL) {
        mods |= MOD_CONTROL.0;
    }
    if is_key_down(VK_MENU) || is_key_down(VK_LMENU) || is_key_down(VK_RMENU) {
        mods |= MOD_ALT.0;
    }
    if is_key_down(VK_SHIFT) || is_key_down(VK_LSHIFT) || is_key_down(VK_RSHIFT) {
        mods |= MOD_SHIFT.0;
    }
    if is_key_down(VK_LWIN) || is_key_down(VK_RWIN) {
        mods |= MOD_WIN.0;
    }
    mods
}

fn is_modifier_vk(vk: u32) -> bool {
    matches!(
        vk as u16,
        x if x == VK_SHIFT.0
            || x == VK_LSHIFT.0
            || x == VK_RSHIFT.0
            || x == VK_CONTROL.0
            || x == VK_LCONTROL.0
            || x == VK_RCONTROL.0
            || x == VK_MENU.0
            || x == VK_LMENU.0
            || x == VK_RMENU.0
            || x == VK_LWIN.0
            || x == VK_RWIN.0
            || x == VK_CAPITAL.0
    )
}

fn foreground_belongs_to_current_process() -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return false;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid != 0 && pid == unsafe { GetCurrentProcessId() }
}

fn inject_win_mask_key() {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(VK_MASK_NONAME),
                    wScan: 0,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: BIP_SYNTHETIC_EXTRA,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(VK_MASK_NONAME),
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: BIP_SYNTHETIC_EXTRA,
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo == BIP_SYNTHETIC_EXTRA {
            return None;
        }

        let msg = wparam.0 as u32;
        let vk = info.vkCode;
        let mods = current_modifiers();
        let fg_self = foreground_belongs_to_current_process();

        HOOK_RUNTIME.with(|cell| {
            let Ok(mut rt) = cell.try_borrow_mut() else {
                return None;
            };
            Some(rt.handle_key(msg, vk, mods, fg_self))
        })
    }));

    if let Ok(Some(decision)) = res {
        if decision.mask_win {
            inject_win_mask_key();
        }
        if let Some((tid, wm)) = decision.post_msg
            && tid != 0
        {
            unsafe {
                let _ = PostThreadMessageW(tid, wm, WPARAM(0), LPARAM(0));
            }
        }
        if decision.swallow {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

// Windows can silently remove a timed-out low-level hook. Re-arm it as focus
// moves between apps, without polling or dropping a key-up in flight.
unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32,
) {
    unsafe {
        let _ = PostThreadMessageW(GetCurrentThreadId(), WM_REFRESH_HOOK, WPARAM(0), LPARAM(0));
    }
}

fn sync_hook(hook: &mut Option<HHOOK>) -> bool {
    let needed = HOOK_RUNTIME.with(|cell| {
        let rt = cell.borrow();
        !rt.bindings.is_empty() || rt.capture_active
    });
    if needed && hook.is_none() {
        match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0) } {
            Ok(h) => {
                *hook = Some(h);
                true
            }
            Err(_) => false,
        }
    } else if !needed && let Some(h) = hook.take() {
        let _ = unsafe { UnhookWindowsHookEx(h) };
        HOOK_RUNTIME.with(|cell| {
            cell.borrow_mut().swallowed_vks.clear();
        });
        true
    } else {
        true
    }
}

fn service() -> &'static HotkeyService {
    SERVICE.get_or_init(|| {
        let pending_updates: Arc<Mutex<VecDeque<UpdateReq>>> =
            Arc::new(Mutex::new(VecDeque::new()));
        let pending_captures: Arc<Mutex<VecDeque<CaptureReq>>> =
            Arc::new(Mutex::new(VecDeque::new()));
        let thread_updates = pending_updates.clone();
        let thread_captures = pending_captures.clone();

        // Dedicated callback worker thread so slow hotkey/capture handlers never block
        // the WH_KEYBOARD_LL message pump past Windows' 300ms LowLevelHooksTimeout.
        let (dispatch_tx, dispatch_rx) = mpsc::channel::<DispatchEvent>();
        let _ = thread::Builder::new()
            .name("bip-hotkeys-dispatch".into())
            .spawn(move || {
                while let Ok(ev) = dispatch_rx.recv() {
                    match ev {
                        DispatchEvent::Hotkey(notify, action) => notify(action),
                        DispatchEvent::Capture(cb, chord) => cb(chord),
                    }
                }
            });

        let (tid_tx, tid_rx) = mpsc::sync_channel(1);
        let _ = thread::Builder::new()
            .name("bip-hotkeys".into())
            .spawn(move || {
                let mut msg = MSG::default();
                unsafe {
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                }
                let tid = unsafe { GetCurrentThreadId() };
                HOOK_RUNTIME.with(|cell| {
                    cell.borrow_mut().thread_id = tid;
                });
                let _ = tid_tx.send(tid);

                let mut registered: HashMap<i32, (String, String, u32, u32)> = HashMap::new();
                let mut by_chord: HashMap<String, i32> = HashMap::new();
                let mut next_id: i32 = 1;
                let mut active_notify: Option<NotifyFn> = None;
                let mut capture_cb: Option<CaptureFn> = None;
                let mut hook: Option<HHOOK> = None;
                // Let Windows grant foreground activation for intercepted Win chords.
                // ID zero is reserved for the mask; only the hook dispatches the action.
                let mask = unsafe { RegisterHotKey(None, 0, MOD_WIN, VK_MASK_NONAME.into()) };
                let foreground = unsafe {
                    SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None,
                        Some(foreground_changed), 0, 0, WINEVENT_OUTOFCONTEXT,
                    )
                };

                loop {
                    let rc = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
                    if rc <= 0 {
                        break;
                    }
                    if msg.message == WM_UPDATE_BINDINGS {
                        let batch: Vec<UpdateReq> = thread_updates
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .drain(..)
                            .collect();
                        for req in batch {
                            active_notify = Some(req.notify);
                            let warnings = apply_diff(
                                &mut registered,
                                &mut by_chord,
                                &mut next_id,
                                &mut hook,
                                req.bindings,
                            );
                            let _ = req.reply.send(warnings);
                        }
                    } else if msg.message == WM_SET_CAPTURE {
                        let batch: Vec<CaptureReq> = thread_captures
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .drain(..)
                            .collect();
                        for req in batch {
                            HOOK_RUNTIME.with(|cell| {
                                let mut rt = cell.borrow_mut();
                                rt.capture_active = req.active;
                                if !req.active {
                                    rt.pending_captures.clear();
                                }
                            });
                            capture_cb = if req.active { req.on_chord } else { None };
                            let _ = sync_hook(&mut hook);
                        }
                    } else if msg.message == WM_REFRESH_HOOK {
                        if hook.is_some()
                            && let Ok(next) = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0) }
                            && let Some(old) = hook.replace(next)
                        {
                            let _ = unsafe { UnhookWindowsHookEx(old) };
                        }
                    } else if msg.message == WM_HOTKEY {
                        let id = msg.wParam.0 as i32;
                        let capturing = HOOK_RUNTIME.with(|c| c.borrow().capture_active)
                            && foreground_belongs_to_current_process();
                        if !capturing && let Some((_, action, _, _)) = registered.get(&id) {
                            focus::remember_foreground();
                            if let Some(ref notify) = active_notify {
                                let _ = dispatch_tx
                                    .send(DispatchEvent::Hotkey(notify.clone(), action.clone()));
                            }
                        }
                    } else if msg.message == WM_HOOK_HOTKEY {
                        let actions: Vec<String> = HOOK_RUNTIME.with(|cell| {
                            cell.borrow_mut().pending_actions.drain(..).collect()
                        });
                        for action in actions {
                            focus::remember_foreground();
                            if let Some(ref notify) = active_notify {
                                let _ = dispatch_tx
                                    .send(DispatchEvent::Hotkey(notify.clone(), action));
                            }
                        }
                    } else if msg.message == WM_CAPTURE_RESULT {
                        let chords: Vec<String> = HOOK_RUNTIME.with(|cell| {
                            cell.borrow_mut().pending_captures.drain(..).collect()
                        });
                        let _ = sync_hook(&mut hook);
                        for chord in chords {
                            if let Some(ref cb) = capture_cb {
                                let _ =
                                    dispatch_tx.send(DispatchEvent::Capture(cb.clone(), chord));
                            }
                        }
                        let still_active = HOOK_RUNTIME.with(|c| c.borrow().capture_active);
                        if !still_active {
                            capture_cb = None;
                        }
                    } else {
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
                let _ = unsafe { UnhookWinEvent(foreground) };
                if mask.is_ok() {
                    let _ = unsafe { UnregisterHotKey(None, 0) };
                }
            });
        let thread_id = tid_rx.recv().unwrap_or(0);
        HotkeyService {
            thread_id,
            pending_updates,
            pending_captures,
        }
    })
}

fn alloc_hotkey_id<V>(registered: &HashMap<i32, V>, next_id: &mut i32) -> Option<i32> {
    let mut candidate = if (1..=MAX_HOTKEY_ID).contains(next_id) {
        *next_id
    } else {
        1
    };
    for _ in 0..MAX_HOTKEY_ID {
        let id = candidate;
        candidate = if candidate >= MAX_HOTKEY_ID {
            1
        } else {
            candidate + 1
        };
        if !registered.contains_key(&id) {
            *next_id = candidate;
            return Some(id);
        }
    }
    None
}

fn apply_diff(
    registered: &mut HashMap<i32, (String, String, u32, u32)>,
    by_chord: &mut HashMap<String, i32>,
    next_id: &mut i32,
    hook: &mut Option<HHOOK>,
    desired: BTreeMap<String, String>,
) -> Vec<String> {
    // 1. Unregister RegisterHotKey chords removed from desired bindings.
    let removed: Vec<String> = by_chord
        .keys()
        .filter(|chord| !desired.contains_key(*chord))
        .cloned()
        .collect();
    for chord in removed {
        if let Some(id) = by_chord.remove(&chord) {
            registered.remove(&id);
            unsafe {
                let _ = UnregisterHotKey(None, id);
            }
        }
    }

    // 2. Register new chords via RegisterHotKey, falling back to WH_KEYBOARD_LL for
    //    Windows-reserved chords (e.g. Win+Space, Win+S, Win+V, Win+1…) or collisions.
    let mut next_hook_bindings: HashMap<(u32, u32), String> = HashMap::new();
    let mut warnings = Vec::new();
    for (chord, action) in desired {
        if let Some(&id) = by_chord.get(&chord) {
            if let Some(entry) = registered.get_mut(&id) {
                entry.1 = action;
            }
            continue;
        }
        let Some((mods, vk)) = parse_chord(&chord) else {
            warnings.push(format!("{chord}: unsupported Windows shortcut"));
            continue;
        };
        // The shell can claim Win chords after login, even after registration succeeds.
        if mods & MOD_WIN.0 != 0 {
            next_hook_bindings.insert((mods, vk), action);
            continue;
        }
        let Some(id) = alloc_hotkey_id(registered, next_id) else {
            next_hook_bindings.insert((mods, vk), action);
            continue;
        };
        let res = unsafe {
            RegisterHotKey(None, id, HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0), vk)
        };
        match res {
            Ok(()) => {
                by_chord.insert(chord.clone(), id);
                registered.insert(id, (chord, action, mods, vk));
            }
            Err(_) => {
                next_hook_bindings.insert((mods, vk), action);
            }
        }
    }

    HOOK_RUNTIME.with(|cell| {
        cell.borrow_mut().bindings = next_hook_bindings;
    });
    if !sync_hook(hook) {
        let failed: Vec<(u32, u32)> = HOOK_RUNTIME.with(|cell| {
            cell.borrow_mut().bindings.drain().map(|(k, _)| k).collect()
        });
        for (mods, vk) in failed {
            let label = format_captured_chord(mods, vk).unwrap_or_else(|| format!("vk:{vk}"));
            warnings.push(format!(
                "{label}: already in use by another application or Windows"
            ));
        }
    }
    warnings
}

/// Replace all active Windows global hotkeys using live diffing.
pub(crate) fn bind(
    bindings: BTreeMap<String, String>,
    notify: impl Fn(String) + Send + Sync + 'static,
) -> Vec<String> {
    let svc = service();
    if svc.thread_id == 0 {
        return vec!["Global hotkey service unavailable".into()];
    }
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    svc.pending_updates
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push_back(UpdateReq {
            bindings,
            notify: Arc::new(notify),
            reply: reply_tx,
        });
    let posted = unsafe {
        PostThreadMessageW(svc.thread_id, WM_UPDATE_BINDINGS, WPARAM(0), LPARAM(0))
    };
    if posted.is_err() {
        return vec!["Could not update Windows hotkeys".into()];
    }
    reply_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or_else(|_| vec!["Timed out updating Windows hotkeys".into()])
}

/// Enable or disable OS-level shortcut capture while a Settings/Onboarding recorder is active.
pub(crate) fn set_capture(
    active: bool,
    on_chord: Option<Box<dyn Fn(String) + Send + Sync + 'static>>,
) {
    let svc = service();
    if svc.thread_id == 0 {
        return;
    }
    svc.pending_captures
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push_back(CaptureReq {
            active,
            on_chord: on_chord.map(Arc::from),
        });
    unsafe {
        let _ = PostThreadMessageW(svc.thread_id, WM_SET_CAPTURE, WPARAM(0), LPARAM(0));
    }
}

/// Split a chord like `"ctrl+shift++"` into `["ctrl", "shift", "+"]`, rejecting empty segments
/// such as `"alt+"` or `"+"`.
fn split_chord_tokens(chord: &str) -> Option<Vec<&str>> {
    let trimmed = chord.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(prefix) = trimmed.strip_suffix("++") {
        if prefix.trim().is_empty() {
            return None;
        }
        let mut parts: Vec<&str> = prefix.split('+').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return None;
        }
        parts.push("+");
        return Some(parts);
    }
    let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    Some(parts)
}

/// Parse a Bip hotkey chord (e.g. `"alt+space"`, `"win+space"`, `"cmd+space"`, `"ctrl++"`, `"f12"`)
/// into Win32 `(modifiers, vk)`.
pub(crate) fn parse_chord(chord: &str) -> Option<(u32, u32)> {
    let tokens = split_chord_tokens(chord)?;
    let mut mods = 0u32;
    let mut key_token: Option<&str> = None;

    for raw in tokens {
        let part = raw.to_ascii_lowercase();
        match part.as_str() {
            "cmd" | "command" | "meta" | "super" | "win" => mods |= MOD_WIN.0,
            "ctrl" | "control" => mods |= MOD_CONTROL.0,
            "alt" | "opt" | "option" => mods |= MOD_ALT.0,
            "shift" => mods |= MOD_SHIFT.0,
            _ => {
                if key_token.is_some() {
                    return None;
                }
                key_token = Some(raw);
            }
        }
    }
    let vk = parse_vk(key_token?)?;
    let is_fn_key = vk >= u32::from(VK_F1.0) && vk <= u32::from(VK_F24.0);
    if mods == 0 && !is_fn_key {
        return None;
    }
    Some((mods, vk))
}

fn parse_vk(token: &str) -> Option<u32> {
    let lower = token.to_ascii_lowercase();
    if lower.len() == 1 {
        let b = lower.as_bytes()[0];
        if b.is_ascii_lowercase() {
            return Some(u32::from(b.to_ascii_uppercase()));
        }
        if b.is_ascii_digit() {
            return Some(u32::from(b));
        }
    }
    if let Some(rest) = lower.strip_prefix('f')
        && let Ok(n) = rest.parse::<u32>()
        && (1..=24).contains(&n)
    {
        return Some(u32::from(VK_F1.0) + (n - 1));
    }
    let vk = match lower.as_str() {
        "space" | "spacebar" => VK_SPACE.0,
        "enter" | "return" => VK_RETURN.0,
        "tab" => VK_TAB.0,
        "esc" | "escape" => VK_ESCAPE.0,
        "backspace" | "back" => VK_BACK.0,
        "delete" | "del" => VK_DELETE.0,
        "insert" | "ins" => VK_INSERT.0,
        "home" => VK_HOME.0,
        "end" => VK_END.0,
        "pageup" | "pgup" => VK_PRIOR.0,
        "pagedown" | "pgdn" => VK_NEXT.0,
        "left" => VK_LEFT.0,
        "right" => VK_RIGHT.0,
        "up" => VK_UP.0,
        "down" => VK_DOWN.0,
        "minus" | "-" => VK_OEM_MINUS.0,
        "equal" | "equals" | "plus" | "=" | "+" => VK_OEM_PLUS.0,
        "comma" | "," => VK_OEM_COMMA.0,
        "period" | "." => VK_OEM_PERIOD.0,
        "slash" | "/" => VK_OEM_2.0,
        "semicolon" | ";" => VK_OEM_1.0,
        "quote" | "'" => VK_OEM_7.0,
        "backquote" | "`" => VK_OEM_3.0,
        "bracketleft" | "[" => VK_OEM_4.0,
        "backslash" | "\\" => VK_OEM_5.0,
        "bracketright" | "]" => VK_OEM_6.0,
        _ => return None,
    };
    Some(u32::from(vk))
}

fn vk_to_name(vk: u32) -> Option<String> {
    if (u32::from(b'A')..=u32::from(b'Z')).contains(&vk) {
        return Some((vk as u8 as char).to_ascii_lowercase().to_string());
    }
    if (u32::from(b'0')..=u32::from(b'9')).contains(&vk) {
        return Some((vk as u8 as char).to_string());
    }
    if vk >= u32::from(VK_F1.0) && vk <= u32::from(VK_F24.0) {
        return Some(format!("f{}", vk - u32::from(VK_F1.0) + 1));
    }
    let name = match vk as u16 {
        x if x == VK_SPACE.0 => "space",
        x if x == VK_RETURN.0 => "enter",
        x if x == VK_TAB.0 => "tab",
        x if x == VK_BACK.0 => "backspace",
        x if x == VK_DELETE.0 => "delete",
        x if x == VK_INSERT.0 => "insert",
        x if x == VK_HOME.0 => "home",
        x if x == VK_END.0 => "end",
        x if x == VK_PRIOR.0 => "pageup",
        x if x == VK_NEXT.0 => "pagedown",
        x if x == VK_LEFT.0 => "left",
        x if x == VK_RIGHT.0 => "right",
        x if x == VK_UP.0 => "up",
        x if x == VK_DOWN.0 => "down",
        x if x == VK_OEM_MINUS.0 => "-",
        x if x == VK_OEM_PLUS.0 => "=",
        x if x == VK_OEM_COMMA.0 => ",",
        x if x == VK_OEM_PERIOD.0 => ".",
        x if x == VK_OEM_2.0 => "/",
        x if x == VK_OEM_1.0 => ";",
        x if x == VK_OEM_7.0 => "'",
        x if x == VK_OEM_3.0 => "`",
        x if x == VK_OEM_4.0 => "[",
        x if x == VK_OEM_5.0 => "\\",
        x if x == VK_OEM_6.0 => "]",
        _ => return None,
    };
    Some(name.to_owned())
}

/// Format a captured `(mods, vk)` into Bip's canonical chord syntax (e.g. `"cmd+space"`,
/// `"ctrl+shift+c"`, `"f24"`), requiring a primary modifier (`Ctrl`/`Alt`/`Win`) unless `vk`
/// is a function key (`F1`–`F24`).
pub(crate) fn format_captured_chord(mods: u32, vk: u32) -> Option<String> {
    let key = vk_to_name(vk)?;
    let is_fn_key = vk >= u32::from(VK_F1.0) && vk <= u32::from(VK_F24.0);
    let has_primary = (mods & (MOD_CONTROL.0 | MOD_ALT.0 | MOD_WIN.0)) != 0;
    if !has_primary && !is_fn_key {
        return None;
    }
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if (mods & MOD_CONTROL.0) != 0 {
        parts.push("ctrl");
    }
    if (mods & MOD_ALT.0) != 0 {
        parts.push("alt");
    }
    if (mods & MOD_SHIFT.0) != 0 {
        parts.push("shift");
    }
    if (mods & MOD_WIN.0) != 0 {
        parts.push("cmd");
    }
    parts.push(&key);
    Some(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_chords_including_plus_key_and_f24() {
        assert_eq!(parse_chord("alt+space"), Some((MOD_ALT.0, u32::from(VK_SPACE.0))));
        assert_eq!(parse_chord("win+space"), Some((MOD_WIN.0, u32::from(VK_SPACE.0))));
        assert_eq!(parse_chord("cmd+space"), Some((MOD_WIN.0, u32::from(VK_SPACE.0))));
        assert_eq!(
            parse_chord("ctrl+shift+c"),
            Some((MOD_CONTROL.0 | MOD_SHIFT.0, u32::from(b'C')))
        );
        assert_eq!(
            parse_chord("ctrl++"),
            Some((MOD_CONTROL.0, u32::from(VK_OEM_PLUS.0)))
        );
        assert_eq!(
            parse_chord("ctrl+shift++"),
            Some((MOD_CONTROL.0 | MOD_SHIFT.0, u32::from(VK_OEM_PLUS.0)))
        );
        assert_eq!(parse_chord("cmd+1"), Some((MOD_WIN.0, u32::from(b'1'))));
        assert_eq!(parse_chord("f12"), Some((0, u32::from(VK_F1.0) + 11)));
        assert_eq!(parse_chord("f24"), Some((0, u32::from(VK_F24.0))));
        assert_eq!(parse_chord("ctrl+f12"), Some((MOD_CONTROL.0, u32::from(VK_F1.0) + 11)));
        assert_eq!(parse_chord("space"), None);
        assert_eq!(parse_chord("alt+"), None);
        assert_eq!(parse_chord("+"), None);
        assert_eq!(parse_chord("++"), None);
    }

    #[test]
    fn formats_captured_chords_including_win_space_and_f24() {
        assert_eq!(
            format_captured_chord(MOD_WIN.0, u32::from(VK_SPACE.0)).as_deref(),
            Some("cmd+space")
        );
        assert_eq!(
            format_captured_chord(MOD_CONTROL.0 | MOD_SHIFT.0, u32::from(b'C')).as_deref(),
            Some("ctrl+shift+c")
        );
        assert_eq!(
            format_captured_chord(0, u32::from(VK_F1.0) + 11).as_deref(),
            Some("f12")
        );
        assert_eq!(
            format_captured_chord(0, u32::from(VK_F24.0)).as_deref(),
            Some("f24")
        );
        assert_eq!(format_captured_chord(0, u32::from(VK_SPACE.0)), None);
        assert_eq!(format_captured_chord(MOD_SHIFT.0, u32::from(b'A')), None);
    }

    #[test]
    fn hotkey_id_allocator_wraps_within_win32_bounds_and_skips_in_use() {
        let mut reg: HashMap<i32, ()> = HashMap::new();
        reg.insert(1, ());
        let mut next = MAX_HOTKEY_ID;
        assert_eq!(alloc_hotkey_id(&reg, &mut next), Some(MAX_HOTKEY_ID));
        reg.insert(MAX_HOTKEY_ID, ());
        // Wraps past 0xBFFF to 1, skips 1 because it's registered, returns 2.
        assert_eq!(alloc_hotkey_id(&reg, &mut next), Some(2));
    }

    #[test]
    fn hook_runtime_tracks_overlapping_swallowed_keys_and_capture() {
        let mut rt = HookRuntime {
            thread_id: 99,
            ..Default::default()
        };
        rt.bindings
            .insert((MOD_WIN.0, u32::from(VK_SPACE.0)), "bip.toggle".into());
        rt.bindings
            .insert((MOD_WIN.0, u32::from(b'C')), "bip.clipboard".into());

        // Press Win+Space, then Win+C before releasing Space.
        let d1 = rt.handle_key(WM_KEYDOWN, u32::from(VK_SPACE.0), MOD_WIN.0, false);
        assert!(d1.swallow && d1.mask_win);
        let d2 = rt.handle_key(WM_KEYDOWN, u32::from(b'C'), MOD_WIN.0, false);
        assert!(d2.swallow && d2.mask_win);
        assert_eq!(rt.pending_actions.len(), 2);

        // Auto-repeat on either key is swallowed without queuing another action.
        let rep = rt.handle_key(WM_KEYDOWN, u32::from(VK_SPACE.0), MOD_WIN.0, false);
        assert!(rep.swallow);
        assert_eq!(rt.pending_actions.len(), 2);

        // Both key-ups are swallowed cleanly even out of order!
        assert!(rt.handle_key(WM_KEYUP, u32::from(VK_SPACE.0), MOD_WIN.0, false).swallow);
        assert!(rt.handle_key(WM_KEYUP, u32::from(b'C'), MOD_WIN.0, false).swallow);
        assert!(rt.swallowed_vks.is_empty());

        // Capture mode records Win+Space only when Bip is foreground.
        rt.capture_active = true;
        let not_fg = rt.handle_key(WM_KEYDOWN, u32::from(b'A'), MOD_CONTROL.0, false);
        assert!(!not_fg.swallow);
        let captured = rt.handle_key(WM_KEYDOWN, u32::from(VK_SPACE.0), MOD_WIN.0, true);
        assert!(captured.swallow && captured.mask_win);
        assert!(!rt.capture_active);
        assert_eq!(rt.pending_captures.pop_front().as_deref(), Some("cmd+space"));
    }
}
