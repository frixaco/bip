use crate::Bundle;
use std::collections::BTreeMap;

pub trait Launcher {
    fn running(&self) -> Vec<Bundle>;
    /// Retain the returned guard. The callback may run on a system thread; enqueue a refresh.
    fn watch_apps(
        &self,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String>;
    /// An alternate spelling for scoring alongside the original, not a replacement query.
    fn latin(&self, text: &str) -> Option<String>;
    /// Check the installed font once per search, even for a grid of thousands of cells.
    fn emoji_coverage(&self) -> impl Fn(&str) -> bool;
    /// Run on a worker: a graceful restart waits up to five seconds for the old instance.
    fn app_action(&self, id: &str, action: &str) -> Result<(), String>;
    /// Replace custom bindings on the main thread. Returns diagnostics for rejected chords.
    fn bind(
        &self,
        bindings: BTreeMap<String, String>,
        notify: impl Fn(String) + Send + Sync + 'static,
    ) -> Vec<String>;
    /// Temporarily capture OS-level key chords (such as `Win+Space` on Windows) while the
    /// Settings/Onboarding shortcut recorder is active. Default no-op on platforms where
    /// window key events already deliver all recordable chords.
    fn set_hotkey_capture(
        &self,
        _active: bool,
        _on_chord: Option<Box<dyn Fn(String) + Send + Sync + 'static>>,
    ) {
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Launcher;
    use crate::{
        Bundle, Mac,
        macos::{FINDER, PANES, app_roots},
    };
    use block2::RcBlock;
    use global_hotkey::{
        GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
        hotkey::{Code, HotKey, Modifiers},
    };
    use notify::{EventKind, PathOp, Watcher};
    use objc2::{
        MainThreadMarker, Message, class, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::{NSObjectProtocol, ProtocolObject},
    };
    use objc2_app_kit::{
        NSApplicationActivationOptions, NSApplicationActivationPolicy, NSFont,
        NSRunningApplication, NSWorkspace, NSWorkspaceDidLaunchApplicationNotification,
        NSWorkspaceDidTerminateApplicationNotification,
    };
    use objc2_foundation::{
        NSArray, NSCharacterSet, NSDictionary, NSNotification, NSNotificationCenter,
        NSOperationQueue, NSString, ns_string,
    };
    use std::{
        cell::{OnceCell, RefCell},
        collections::{BTreeMap, HashMap, HashSet},
        ffi::c_void,
        path::{Path, PathBuf},
        ptr::NonNull,
        sync::{
            Arc, OnceLock, RwLock,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };

fn regular(app: &NSRunningApplication) -> bool {
    app.activationPolicy() == NSApplicationActivationPolicy::Regular && !app.isTerminated()
}

struct EmojiCharset(Option<Retained<NSCharacterSet>>);
// SAFETY: NSCharacterSet is an immutable Foundation value object and thread-safe to read.
unsafe impl Send for EmojiCharset {}
unsafe impl Sync for EmojiCharset {}

impl Launcher for Mac {
    fn emoji_coverage(&self) -> impl Fn(&str) -> bool {
        static CHARS: OnceLock<EmojiCharset> = OnceLock::new();
        let chars = CHARS.get_or_init(|| {
            EmojiCharset(autoreleasepool(|_| {
                NSFont::fontWithName_size(ns_string!("Apple Color Emoji"), 30.0)
                    .map(|font| font.coveredCharacterSet())
            }))
        });
        move |symbol| {
            chars
                .0
                .as_ref()
                .is_none_or(|set| symbol.chars().all(|c| set.longCharacterIsMember(c as u32)))
        }
    }

    fn running(&self) -> Vec<Bundle> {
        autoreleasepool(|_| {
            let mut seen = HashSet::new();
            let apps = NSWorkspace::sharedWorkspace().runningApplications();
            let current = NSRunningApplication::currentApplication();
            (0..apps.count())
                .filter_map(|i| {
                    let app = apps.objectAtIndex(i);
                    if !regular(&app) || app == current {
                        return None;
                    }
                    let id = app.bundleIdentifier()?.to_string();
                    let name = app.localizedName()?.to_string();
                    let path = app.bundleURL()?.path()?.to_string().into();
                    seen.insert(id.clone()).then_some(Bundle {
                        id,
                        name,
                        alternates: vec![],
                        controls: vec![],
                        path,
                        settings: false,
                    })
                })
                .collect()
        })
    }

    fn watch_apps(
        &self,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        let files = tx.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if let Ok(e) = event
                    && !e.need_rescan()
                    && (matches!(e.kind, EventKind::Access(_))
                        || !e.paths.iter().any(|p| bundle_change(p)))
                {
                    return;
                }
                let _ = files.try_send(());
            })
            .map_err(|e| e.to_string())?;
        let roots = app_roots().chain([PathBuf::from(PANES), PathBuf::from(FINDER)]);
        watcher
            .update_paths(roots.map(PathOp::watch_recursive).collect())
            .map_err(|e| e.to_string())?;
        // Coalesce FSEvents bursts from installs before asking for a full catalog scan.
        // Dropping the guard drops all senders and stops this worker.
        std::thread::Builder::new()
            .name("bip-apps".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    std::thread::sleep(Duration::from_millis(75));
                    if matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
                        break;
                    }
                    changed();
                }
            })
            .map_err(|e| e.to_string())?;
        autoreleasepool(|_| {
            let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
            // SAFETY: NSDistributedNotificationCenter subclasses NSNotificationCenter. Carbon
            // publishes its notification names as CFStrings, toll-free bridged to NSString.
            let distributed: Retained<NSNotificationCenter> =
                unsafe { msg_send![class!(NSDistributedNotificationCenter), defaultCenter] };
            let apps = unsafe {
                [
                    NSWorkspaceDidLaunchApplicationNotification,
                    NSWorkspaceDidTerminateApplicationNotification,
                ]
            };
            let layouts = unsafe {
                [
                    kTISNotifyEnabledKeyboardInputSourcesChanged,
                    kTISNotifySelectedKeyboardInputSourceChanged,
                ]
            };
            let app_observers = apps.map(|name| {
                let tx = tx.clone();
                observe(&workspace, name, move || {
                    let _ = tx.try_send(());
                })
            });
            let input_observers = layouts.map(|name| observe(&distributed, name, refresh_layouts));
            refresh_layouts();
            Ok(Box::new((watcher, app_observers, input_observers)) as Box<dyn Send>)
        })
    }

    fn latin(&self, text: &str) -> Option<String> {
        if LAYOUTS.read().unwrap().is_none() {
            refresh_layouts();
        }
        translate(text, LAYOUTS.read().unwrap().as_ref()?)
    }

    fn app_action(&self, id: &str, action: &str) -> Result<(), String> {
        autoreleasepool(|_| {
            let id = NSString::from_str(id);
            let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
            let app = (0..apps.count())
                .map(|i| apps.objectAtIndex(i))
                .filter(|a| regular(a))
                .max_by_key(|a| a.isActive());
            if app.as_ref() == Some(&NSRunningApplication::currentApplication()) {
                return Err("Use Quit Bip to close the launcher".into());
            }
            let workspace = NSWorkspace::sharedWorkspace();
            let accepted = match (action, app) {
                ("hide", Some(app)) => app.hide(),
                ("quit-app" | "quit", Some(app)) => app.terminate(),
                ("force-quit", Some(app)) => app.forceTerminate(),
                ("restart-app" | "restart", Some(app)) => {
                    if MainThreadMarker::new().is_some() {
                        return Err("Restart must run off the main thread".into());
                    }
                    let url = app
                        .bundleURL()
                        .ok_or("Cannot locate the running application")?;
                    if !app.terminate() {
                        return Err("The application could not quit".into());
                    }
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !app.isTerminated() {
                        if Instant::now() >= deadline {
                            return Err("The application did not quit; restart cancelled".into());
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    workspace.openURL(&url)
                }
                ("toggle", Some(app)) if app.isActive() => app.hide(),
                ("toggle" | "open", app) => {
                    // Opening the running copy, rather than just activating it, reopens windows.
                    let url = app
                        .as_ref()
                        .and_then(|a| a.bundleURL())
                        .or_else(|| workspace.URLForApplicationWithBundleIdentifier(&id));
                    if url.is_some_and(|url| workspace.openURL(&url)) {
                        return Ok(());
                    }
                    let app = app.ok_or("Cannot open the application")?;
                    app.unhide();
                    app.activateWithOptions(NSApplicationActivationOptions::empty())
                }
                (_, None) => return Err("Application no longer running".into()),
                _ => return Err("Unknown application action".into()),
            };
            accepted
                .then_some(())
                .ok_or_else(|| format!("macOS refused to {action} the application"))
        })
    }

    fn bind(
        &self,
        bindings: BTreeMap<String, String>,
        notify: impl Fn(String) + Send + Sync + 'static,
    ) -> Vec<String> {
        let mut errors = Vec::new();
        if let Err(error) = with_keys(|manager, active| {
            errors = apply_bindings(
                active,
                bindings,
                notify,
                |key| manager.register(key),
                |key| manager.unregister(key),
            );
            Ok(())
        }) {
            errors.push(error);
        }
        errors
    }
}

fn bundle_change(path: &Path) -> bool {
    // Ignore writes deep in app packages, but include grouped installs and their metadata.
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("app") || s.eq_ignore_ascii_case("appex"))
        || path.ends_with("Contents/Info.plist")
        || path.ends_with("InfoPlist.strings")
        || (path.starts_with(PANES) && path.extension().is_some_and(|s| s == "searchTerms"))
        || !path
            .ancestors()
            .any(|p| p.extension().is_some_and(|s| s == "app" || s == "appex"))
}

struct Observer {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

// SAFETY: The opaque token is only passed back to its thread-safe notification center.
// The registered callback is Send + Sync and does not borrow the token or guard.
unsafe impl Send for Observer {}

fn observe(
    center: &NSNotificationCenter,
    name: &NSString,
    callback: impl Fn() + Send + Sync + 'static,
) -> Observer {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| callback());
    // SAFETY: no object filter or queue, and the block can be called from any thread.
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
    };
    Observer {
        center: center.retain(),
        token,
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        // SAFETY: this guard owns the registration and unregisters it exactly once.
        unsafe { self.center.removeObserver((*self.token).as_ref()) };
    }
}

// Carbon registrations and the global-hotkey crate's single event handler live for the
// process, not the UI subscription. Only the main thread accesses either map or manager.
type Handlers = BTreeMap<u32, (HotKey, Arc<dyn Fn() + Send + Sync>)>;
thread_local! {
    static MANAGER: OnceCell<GlobalHotKeyManager> = const { OnceCell::new() };
    static HANDLERS: RefCell<Handlers> = const { RefCell::new(BTreeMap::new()) };
}

fn with_keys(
    f: impl FnOnce(&GlobalHotKeyManager, &mut Handlers) -> Result<(), String>,
) -> Result<(), String> {
    MainThreadMarker::new().ok_or("Register hotkeys on the main thread")?;
    MANAGER.with(|slot| {
        if slot.get().is_none() {
            let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
            GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
                if event.state == HotKeyState::Pressed {
                    let handler = HANDLERS.with_borrow(|map| map.get(&event.id).cloned());
                    if let Some((_, callback)) = handler {
                        callback();
                    }
                }
            }));
            slot.set(manager).ok();
        }
        HANDLERS.with_borrow_mut(|handlers| f(slot.get().unwrap(), handlers))
    })
}

fn chord(text: &str) -> Result<HotKey, &'static str> {
    // The config schema accepts Mac and UI spellings that global-hotkey does not.
    let normalized = text
        .to_ascii_lowercase()
        .split('+')
        .map(|s| match s.trim() {
            "opt" => "alt",
            "return" => "enter",
            "plus" => "=",
            "spacebar" => "space",
            part => part,
        })
        .collect::<Vec<_>>()
        .join("+");
    let key = normalized.parse::<HotKey>().map_err(|_| "invalid chord")?;
    let cmd = Modifiers::META;
    if key.matches(cmd, Code::Tab) || key.matches(cmd | Modifiers::SHIFT, Code::Tab) {
        return Err("reserved for the app switcher");
    }
    // global-hotkey uses a permission-gated event tap for media keys. Only use Carbon.
    let name = key.key.to_string();
    if name.starts_with("Media")
        || matches!(
            key.key,
            Code::CapsLock
                | Code::AltLeft
                | Code::AltRight
                | Code::ControlLeft
                | Code::ControlRight
                | Code::MetaLeft
                | Code::MetaRight
                | Code::ShiftLeft
                | Code::ShiftRight
                | Code::Fn
                | Code::FnLock
        )
    {
        return Err("media and modifier keys are not supported");
    }
    let function = name
        .strip_prefix('F')
        .and_then(|s| s.parse::<u8>().ok())
        .is_some_and(|n| (1..=20).contains(&n));
    if !function
        && !key
            .mods
            .intersects(cmd | Modifiers::ALT | Modifiers::CONTROL)
    {
        return Err("add Command, Control or Option");
    }
    if text.matches('+').count() != key.mods.bits().count_ones() as usize {
        return Err("duplicate modifier");
    }
    Ok(key)
}

type ParsedBindings = BTreeMap<u32, (HotKey, String, String)>;

fn parse_bindings(bindings: BTreeMap<String, String>) -> (ParsedBindings, Vec<String>) {
    let mut wanted = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut errors = Vec::new();
    for (text, command) in bindings {
        match chord(&text) {
            Err(e) => errors.push(format!("{text}: {e}")),
            Ok(key) if !seen.insert(key.id()) => {
                wanted.remove(&key.id());
                errors.push(format!("{text}: duplicate hotkey"));
            }
            Ok(_) if command.trim().is_empty() => errors.push(format!("{text}: missing command")),
            Ok(key) => {
                wanted.insert(key.id(), (key, text, command));
            }
        }
    }
    (wanted, errors)
}

fn format_register_error(text: &str, err: &global_hotkey::Error) -> String {
    match err {
        global_hotkey::Error::AlreadyRegistered(_) => {
            format!("{text}: already in use by another app or system shortcut")
        }
        global_hotkey::Error::FailedToRegister(reason) => {
            format!("{text}: could not register shortcut ({reason})")
        }
        other => format!("{text}: {other}"),
    }
}

fn apply_bindings(
    active: &mut Handlers,
    bindings: BTreeMap<String, String>,
    notify: impl Fn(String) + Send + Sync + 'static,
    mut register: impl FnMut(HotKey) -> global_hotkey::Result<()>,
    mut unregister: impl FnMut(HotKey) -> global_hotkey::Result<()>,
) -> Vec<String> {
    let (wanted, mut errors) = parse_bindings(bindings);
    let notify = Arc::new(notify);
    active.retain(|id, (key, _)| {
        if wanted.contains_key(id) {
            return true;
        }
        if let Err(e) = unregister(*key) {
            errors.push(format!("{key}: {e}"));
        }
        false
    });
    for (id, (key, text, command)) in wanted {
        if !active.contains_key(&id)
            && let Err(e) = register(key)
        {
            errors.push(format_register_error(&text, &e));
            continue;
        }
        let notify = notify.clone();
        active.insert(id, (key, Arc::new(move || notify(command.clone()))));
    }
    errors
}

// Text Input Sources is main-thread-only. Publish a character map so that searching on
// the engine thread never calls Carbon or reads a keyboard event.
static LAYOUTS: RwLock<Option<HashMap<char, char>>> = RwLock::new(None);
static LAYOUT_REFRESH_PENDING: AtomicBool = AtomicBool::new(false);

fn translate(text: &str, map: &HashMap<char, char>) -> Option<String> {
    if map.is_empty() {
        return None;
    }
    let result: String = text
        .chars()
        .map(|c| map.get(&c).copied().unwrap_or(c))
        .collect();
    (result != text).then_some(result)
}

fn add_layout(
    map: &mut HashMap<char, char>,
    current: bool,
    keys: impl Iterator<Item = (char, char)>,
) {
    for (from, to) in keys {
        if from == to || !to.is_ascii_graphic() {
            continue;
        }
        if current {
            map.insert(from, to);
        } else if !from.is_ascii() {
            // An enabled but inactive layout should not reinterpret ordinary ASCII.
            map.entry(from).or_insert(to);
        }
    }
}

fn refresh_layouts() {
    if let Some(main) = MainThreadMarker::new() {
        LAYOUT_REFRESH_PENDING.store(false, Ordering::Release);
        let map = layout_map(main).unwrap_or_default();
        *LAYOUTS.write().unwrap() = Some(map);
    } else if LAYOUT_REFRESH_PENDING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        // SAFETY: the block captures nothing, and mainQueue runs it on the main thread.
        unsafe {
            NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(refresh_layouts))
        };
    }
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFDataGetLength(data: *const c_void) -> isize;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISNotifyEnabledKeyboardInputSourcesChanged: &'static NSString;
    static kTISNotifySelectedKeyboardInputSourceChanged: &'static NSString;
    static kTISPropertyInputSourceID: &'static NSString;
    static kTISPropertyInputSourceIsSelected: &'static NSString;
    static kTISPropertyUnicodeKeyLayoutData: &'static NSString;
    fn TISCreateInputSourceList(
        filter: *const NSDictionary<NSString, NSString>,
        all: u8,
    ) -> *mut NSArray;
    fn TISGetInputSourceProperty(source: *const c_void, key: &NSString) -> *const c_void;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFBooleanGetValue(value: *const c_void) -> u8;
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead: *mut u32,
        capacity: usize,
        length: *mut usize,
        output: *mut u16,
    ) -> i32;
}

fn layout_map(_main: MainThreadMarker) -> Option<HashMap<char, char>> {
    // SAFETY: the Create-rule arrays are toll-free bridged to NSArray and kept alive
    // while reading the borrowed TIS properties and their native-endian 'uchr' data.
    unsafe {
        let filter = NSDictionary::from_slices(
            &[kTISPropertyInputSourceID],
            &[ns_string!("com.apple.keylayout.US")],
        );
        let us = Retained::from_raw(TISCreateInputSourceList(&*filter, 1))?;
        let enabled = Retained::from_raw(TISCreateInputSourceList(std::ptr::null(), 0))?;
        let keyboard = u32::from(LMGetKbdType());
        let data_type = CFDataGetTypeID();
        let layout = |source| {
            let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
            (!data.is_null() && CFGetTypeID(data) == data_type && CFDataGetLength(data) > 0)
                .then(|| CFDataGetBytePtr(data))
                .filter(|p| !p.is_null())
        };
        let key_char = |layout, key, shift| {
            let mut output = [0u16; 4];
            let mut count = 0;
            // Key down, no dead keys; Shift is Carbon's shiftKey >> 8.
            let status = UCKeyTranslate(
                layout,
                key,
                0,
                shift,
                keyboard,
                1,
                &mut 0,
                output.len(),
                &mut count,
                output.as_mut_ptr(),
            );
            (status == 0 && count == 1)
                .then(|| char::from_u32(output[0].into()))
                .flatten()
        };
        if us.count() == 0 {
            return None;
        }
        let us_layout = layout(CFArrayGetValueAtIndex(Retained::as_ptr(&us).cast(), 0))?;
        let mut map = HashMap::new();
        for i in 0..enabled.count() {
            let source = CFArrayGetValueAtIndex(Retained::as_ptr(&enabled).cast(), i as isize);
            let Some(data) = layout(source) else { continue };
            let selected = TISGetInputSourceProperty(source, kTISPropertyInputSourceIsSelected);
            let current = !selected.is_null() && CFBooleanGetValue(selected) != 0;
            for shift in [0, 2] {
                // The ANSI character keys run from kVK_ANSI_A to kVK_ANSI_Grave.
                let pairs = (0..=0x32).filter_map(|key| {
                    key_char(data, key, shift).zip(key_char(us_layout, key, shift))
                });
                add_layout(&mut map, current, pairs);
            }
        }
        Some(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_custom_chords_and_rejects_switcher_or_invalid_chords() {
        for key in [
            "Command+Space",
            "cmd+space",
            "shift+meta+KeyC",
            "cmd+shift+c",
            "option+Digit1",
            "alt+1",
            "Opt+1",
            "alt+2",
            "Opt+2",
            "option+control+space",
            "cmd+return",
            "cmd+up",
            "cmd+,",
            "cmd+.",
            "cmd+-",
            "cmd+plus",
            "cmd+=",
            "cmd+backspace",
            "alt+delete",
            "cmd+spacebar",
            "F1",
            "F13",
            "F20",
        ] {
            assert!(chord(key).is_ok(), "{key}");
        }
        for key in ["cmd+tab", "shift+cmd+tab"] {
            assert_eq!(chord(key), Err("reserved for the app switcher"), "{key}");
        }
        for key in [
            "a",
            "shift+a",
            "shift+space",
            "cmd+MediaPlayPause",
            "cmd+MediaTrackNext",
            "cmd+ShiftLeft",
            "cmd+AltRight",
            "cmd+MetaLeft",
            "cmd+ControlLeft",
            "cmd+CapsLock",
            "ctrl+control+s",
            "alt+",
        ] {
            assert!(chord(key).is_err(), "{key}");
        }
        assert_eq!(chord("ctrl+alt+s"), chord("Option + Control + KeyS"));
        assert_eq!(chord("Opt + Return"), chord("alt+enter"));
        assert_eq!(chord("cmd+plus"), chord("cmd+="));
        assert_eq!(chord("cmd+spacebar"), chord("cmd+space"));
    }

    #[test]
    fn ambiguous_bindings_are_never_dispatched() {
        let (keys, errors) = parse_bindings(BTreeMap::from([
            ("cmd+ctrl+r".into(), "one".into()),
            ("control+command+r".into(), "two".into()),
            ("option+3".into(), "app:example".into()),
            ("cmd+space".into(), "bip.toggle".into()),
            ("cmd+tab".into(), "reserved".into()),
        ]));
        assert_eq!(errors.len(), 2);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[&chord("alt+3").unwrap().id()].2, "app:example");
        assert_eq!(keys[&chord("cmd+space").unwrap().id()].2, "bip.toggle");
    }

    #[test]
    fn rebind_unregisters_removed_keys_and_never_routes_failed_registrations() {
        let mut active = Handlers::new();
        let old_toggle = chord("ctrl+alt+space").unwrap();
        let keep = chord("opt+1").unwrap();
        let remove = chord("opt+4").unwrap();
        for key in [old_toggle, keep, remove] {
            active.insert(key.id(), (key, Arc::new(|| panic!("stale handler"))));
        }
        let (tx, rx) = mpsc::channel();
        let mut removed = vec![];
        let mut added = vec![];
        let errors = apply_bindings(
            &mut active,
            BTreeMap::from([
                ("cmd+space".into(), "bip.toggle".into()),
                ("alt+1".into(), "app:com.superlogical.rex".into()),
                ("alt+5".into(), "unavailable".into()),
            ]),
            move |id| tx.send(id).unwrap(),
            |key| {
                added.push(key);
                if key == chord("alt+5").unwrap() {
                    Err(global_hotkey::Error::AlreadyRegistered(key))
                } else {
                    Ok(())
                }
            },
            |key| {
                removed.push(key);
                Ok(())
            },
        );
        assert_eq!(added.len(), 2);
        assert!(added.contains(&chord("cmd+space").unwrap()));
        assert!(added.contains(&chord("alt+5").unwrap()));
        assert!(removed.contains(&old_toggle));
        assert!(removed.contains(&remove));
        assert_eq!(errors.len(), 1);
        assert_eq!(
            errors[0],
            "alt+5: already in use by another app or system shortcut"
        );
        assert!(!errors[0].contains("HotKey {"));
        assert_eq!(active.len(), 2);
        assert!(!active.contains_key(&old_toggle.id()));
        active[&keep.id()].1();
        assert_eq!(rx.try_recv().unwrap(), "app:com.superlogical.rex");
        active[&chord("cmd+space").unwrap().id()].1();
        assert_eq!(rx.try_recv().unwrap(), "bip.toggle");
    }

    #[test]
    fn exclusive_conflict_and_os_registration_errors_name_the_conflicting_chord() {
        let mut active = Handlers::new();
        let conflict_key = chord("cmd+shift+c").unwrap();
        let failed_key = chord("alt+9").unwrap();
        let errors = apply_bindings(
            &mut active,
            BTreeMap::from([
                ("cmd+shift+c".into(), "clipboard.history".into()),
                ("alt+9".into(), "app:com.example.tool".into()),
                ("alt+1".into(), "app:com.superlogical.rex".into()),
            ]),
            |_| {},
            |key| {
                if key == conflict_key {
                    Err(global_hotkey::Error::AlreadyRegistered(key))
                } else if key == failed_key {
                    Err(global_hotkey::Error::FailedToRegister(
                        "OSStatus -9878".into(),
                    ))
                } else {
                    Ok(())
                }
            },
            |_| Ok(()),
        );
        assert_eq!(errors.len(), 2);
        assert!(errors.contains(
            &"cmd+shift+c: already in use by another app or system shortcut".to_string()
        ));
        assert!(errors.contains(
            &"alt+9: could not register shortcut (OSStatus -9878)".to_string()
        ));
        // Only the non-conflicting binding stays active.
        assert_eq!(active.len(), 1);
        assert!(active.contains_key(&chord("alt+1").unwrap().id()));
    }

    #[test]
    fn alternate_queries_preserve_unmapped_text() {
        let mut map = HashMap::new();
        add_layout(&mut map, false, "ασa".chars().zip("asq".chars()));
        add_layout(&mut map, false, "фш".chars().zip("fx".chars()));
        add_layout(&mut map, true, "фыакш".chars().zip("asfri".chars()));
        assert_eq!(translate("ыфафкш 2", &map).as_deref(), Some("safari 2"));
        assert_eq!(translate("σα🌿", &map).as_deref(), Some("sa🌿"));
        assert_eq!(translate("safari", &map), None);
        add_layout(&mut map, true, "az".chars().zip("qw".chars()));
        assert_eq!(translate("az", &map).as_deref(), Some("qw"));
    }

    #[test]
    fn invalidates_installations_not_arbitrary_package_writes() {
        assert!(bundle_change(Path::new("/Applications/Group")));
        assert!(bundle_change(Path::new("/Applications/Group/Tool.app")));
        assert!(bundle_change(Path::new(
            "/Applications/Tool.app/Contents/Info.plist"
        )));
        assert!(!bundle_change(Path::new(
            "/Applications/Tool.app/Contents/MacOS/tool"
        )));
    }
}
}
