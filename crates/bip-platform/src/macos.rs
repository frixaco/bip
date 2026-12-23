use super::{Bundle, Desktop, Hotkeys};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use objc2::{AnyThread, rc::autoreleasepool};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
use objc2_foundation::{
    NSBundle, NSDataBase64EncodingOptions, NSDictionary, NSPoint, NSRect, NSSize, NSString,
    ns_string,
};
use std::{
    cell::OnceCell,
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub struct Mac;

fn bundle(path: PathBuf, settings: bool) -> Option<Bundle> {
    let info = NSBundle::bundleWithPath(&NSString::from_str(path.to_str()?))?;
    let id = info.bundleIdentifier()?.to_string();
    if settings {
        let attributes = info.objectForInfoDictionaryKey(ns_string!("EXAppExtensionAttributes"))?;
        let point = attributes
            .downcast_ref::<NSDictionary>()?
            .objectForKey(ns_string!("EXExtensionPointIdentifier"))?;
        if point.downcast_ref::<NSString>()?.to_string() != "com.apple.Settings.extension.ui" {
            return None;
        }
    }
    let name = info
        .objectForInfoDictionaryKey(ns_string!("CFBundleDisplayName"))
        .and_then(|v| v.downcast_ref::<NSString>().map(ToString::to_string))
        .unwrap_or_else(|| path.file_stem().unwrap().to_string_lossy().into_owned());
    let name = if settings {
        name.trim_end_matches("Extension")
            .trim_end_matches("Settings")
            .trim()
            .to_string()
    } else {
        name
    };
    (!name.is_empty()).then_some(Bundle {
        id,
        name,
        path,
        settings,
    })
}

fn scan(dir: &Path, settings: bool, nested: bool, bundles: &mut Vec<Bundle>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .file_name()
            .is_some_and(|s| s.as_encoded_bytes().starts_with(b"."))
        {
            continue;
        }
        if path
            .extension()
            .is_some_and(|s| s == if settings { "appex" } else { "app" })
        {
            bundles.extend(bundle(path, settings));
        } else if nested && entry.file_type().is_ok_and(|f| f.is_dir()) {
            scan(&path, settings, false, bundles);
        }
    }
}

impl Desktop for Mac {
    fn bundles(&self) -> Vec<Bundle> {
        autoreleasepool(|_| {
            let mut entries = Vec::new();
            for dir in [
                "/System/Applications",
                "/Applications",
                "/System/Cryptexes/App/System/Applications",
            ] {
                scan(Path::new(dir), false, true, &mut entries);
            }
            if let Some(home) = std::env::home_dir() {
                scan(&home.join("Applications"), false, true, &mut entries);
            }
            entries.extend(bundle(
                "/System/Library/CoreServices/Finder.app".into(),
                false,
            ));
            scan(
                Path::new("/System/Library/ExtensionKit/Extensions"),
                true,
                false,
                &mut entries,
            );
            entries.sort_by(|a, b| a.path.cmp(&b.path));
            let mut seen = HashSet::new();
            entries.retain(|b| seen.insert(b.id.clone()));
            entries
        })
    }

    fn icon(&self, path: &Path) -> Option<String> {
        autoreleasepool(|_| {
            // Ask for the app itself, without the alias badge on /Applications/Safari.app.
            let path = path.canonicalize().ok()?;
            let image =
                NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path.to_str()?));
            let mut rect = NSRect::new(NSPoint::ZERO, NSSize::new(64., 64.));
            // SAFETY: AppKit may update the writable proposed rect. No custom image hints or encoding properties.
            let png = unsafe {
                let cg = image.CGImageForProposedRect_context_hints(&mut rect, None, None)?;
                let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
                rep.representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )?
            };
            let data = png.base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty());
            Some(format!("data:image/png;base64,{data}"))
        })
    }

    fn open(&self, target: &str, reveal: bool) -> Result<(), String> {
        let mut open = Command::new("/usr/bin/open");
        if reveal {
            open.arg("-R");
        }
        let result = open.arg(target).output().map_err(|e| e.to_string())?;
        if result.status.success() {
            Ok(())
        } else {
            Err("macOS could not open this item".into())
        }
    }
}

impl Hotkeys for Mac {
    fn register_toggle(&self, notify: impl Fn() + Send + Sync + 'static) -> Result<(), String> {
        thread_local! { static MANAGER: OnceCell<GlobalHotKeyManager> = const { OnceCell::new() }; }
        MANAGER.with(|slot| {
            if slot.get().is_some() {
                return Ok(());
            }
            let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
            let key = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space);
            manager.register(key).map_err(|e| e.to_string())?;
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.id == key.id() && event.state == HotKeyState::Pressed {
                    notify();
                }
            }));
            slot.set(manager).ok();
            Ok(())
        })
    }
}
