//! Global hotkey registration on Windows via Win32 `RegisterHotKey` on a dedicated message thread.

use super::focus;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
            RegisterHotKey, UnregisterHotKey, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
            VK_F1, VK_HOME, VK_INSERT, VK_LEFT, VK_NEXT, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4,
            VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS,
            VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
        },
        WindowsAndMessaging::{
            GetMessageW, MSG, PeekMessageW, PM_NOREMOVE, PostThreadMessageW, WM_HOTKEY, WM_USER,
        },
    },
};

const WM_UPDATE_BINDINGS: u32 = WM_USER + 1;

type NotifyFn = Arc<dyn Fn(String) + Send + Sync + 'static>;

struct UpdateReq {
    bindings: BTreeMap<String, String>,
    notify: NotifyFn,
    reply: mpsc::SyncSender<Vec<String>>,
}

struct HotkeyService {
    thread_id: u32,
    pending: Arc<Mutex<Option<UpdateReq>>>,
}

static SERVICE: OnceLock<HotkeyService> = OnceLock::new();

fn service() -> &'static HotkeyService {
    SERVICE.get_or_init(|| {
        let pending: Arc<Mutex<Option<UpdateReq>>> = Arc::new(Mutex::new(None));
        let thread_pending = pending.clone();
        let (tid_tx, tid_rx) = mpsc::sync_channel(1);
        let _ = thread::Builder::new()
            .name("bip-hotkeys".into())
            .spawn(move || {
                // Ensure the thread message queue exists before publishing the thread ID.
                let mut msg = MSG::default();
                unsafe {
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                }
                let tid = unsafe { GetCurrentThreadId() };
                let _ = tid_tx.send(tid);

                let mut registered: HashMap<i32, (String, String, u32, u32)> = HashMap::new();
                let mut by_chord: HashMap<String, i32> = HashMap::new();
                let mut next_id: i32 = 1;
                let mut active_notify: Option<NotifyFn> = None;

                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                    if msg.message == WM_UPDATE_BINDINGS {
                        let req = thread_pending.lock().unwrap().take();
                        if let Some(req) = req {
                            active_notify = Some(req.notify);
                            let warnings = apply_diff(
                                &mut registered,
                                &mut by_chord,
                                &mut next_id,
                                req.bindings,
                            );
                            let _ = req.reply.send(warnings);
                        }
                    } else if msg.message == WM_HOTKEY {
                        let id = msg.wParam.0 as i32;
                        if let Some((_, action, _, _)) = registered.get(&id) {
                            // Snapshot the active external window before Bip opens or steals focus.
                            focus::remember_foreground();
                            if let Some(ref notify) = active_notify {
                                notify(action.clone());
                            }
                        }
                    }
                }
            });
        let thread_id = tid_rx.recv().unwrap_or(0);
        HotkeyService { thread_id, pending }
    })
}

fn apply_diff(
    registered: &mut HashMap<i32, (String, String, u32, u32)>,
    by_chord: &mut HashMap<String, i32>,
    next_id: &mut i32,
    desired: BTreeMap<String, String>,
) -> Vec<String> {
    // 1. Unregister chords removed from desired bindings.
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

    // 2. Register new chords or update action targets on existing chords.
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
        let id = *next_id;
        *next_id = next_id.wrapping_add(1).max(1);
        let res = unsafe {
            RegisterHotKey(
                None,
                id,
                HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0),
                vk,
            )
        };
        match res {
            Ok(()) => {
                by_chord.insert(chord.clone(), id);
                registered.insert(id, (chord, action, mods, vk));
            }
            Err(_) => {
                warnings.push(format!(
                    "{chord}: already in use by another application or Windows"
                ));
            }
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
    *svc.pending.lock().unwrap() = Some(UpdateReq {
        bindings,
        notify: Arc::new(notify),
        reply: reply_tx,
    });
    let posted = unsafe { PostThreadMessageW(svc.thread_id, WM_UPDATE_BINDINGS, WPARAM(0), LPARAM(0)) };
    if posted.is_err() {
        return vec!["Could not update Windows hotkeys".into()];
    }
    reply_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or_else(|_| vec!["Timed out updating Windows hotkeys".into()])
}

/// Parse a Bip hotkey chord (e.g. `"alt+space"`, `"ctrl+shift+c"`, `"cmd+1"`) into Win32 `(modifiers, vk)`.
pub(crate) fn parse_chord(chord: &str) -> Option<(u32, u32)> {
    let mut mods = 0u32;
    let mut key_token: Option<&str> = None;

    for raw in chord.split('+') {
        let part = raw.trim().to_ascii_lowercase();
        if part.is_empty() {
            return None;
        }
        match part.as_str() {
            "cmd" | "command" | "meta" | "super" | "win" => mods |= MOD_WIN.0,
            "ctrl" | "control" => mods |= MOD_CONTROL.0,
            "alt" | "opt" | "option" => mods |= MOD_ALT.0,
            "shift" => mods |= MOD_SHIFT.0,
            _ => {
                if key_token.is_some() {
                    return None;
                }
                key_token = Some(raw.trim());
            }
        }
    }
    if mods == 0 {
        return None;
    }
    let vk = parse_vk(key_token?)?;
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
        "space" => VK_SPACE.0,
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
        "equal" | "equals" | "=" => VK_OEM_PLUS.0,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_chords_and_rejects_unmodified_keys() {
        assert_eq!(parse_chord("alt+space"), Some((MOD_ALT.0, u32::from(VK_SPACE.0))));
        assert_eq!(
            parse_chord("ctrl+shift+c"),
            Some((MOD_CONTROL.0 | MOD_SHIFT.0, u32::from(b'C')))
        );
        assert_eq!(parse_chord("cmd+1"), Some((MOD_WIN.0, u32::from(b'1'))));
        assert_eq!(parse_chord("ctrl+f12"), Some((MOD_CONTROL.0, u32::from(VK_F1.0) + 11)));
        assert_eq!(parse_chord("space"), None);
        assert_eq!(parse_chord("alt+"), None);
    }

    #[test]
    fn registers_and_unregisters_a_live_windows_hotkey() {
        let mut map = BTreeMap::new();
        // Use an obscure chord unlikely to be bound by anything.
        map.insert("ctrl+alt+shift+f20".into(), "bip.toggle".into());
        let warnings = bind(map, |_| {});
        assert!(warnings.is_empty(), "unexpected hotkey warnings: {warnings:?}");
        // Unregister cleanly.
        assert!(bind(BTreeMap::new(), |_| {}).is_empty());
    }
}
