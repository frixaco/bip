use crate::Bundle;
use std::path::Path;

pub trait OpenWith {
    fn open_with_apps(&self, path: &Path) -> Result<Vec<Bundle>, String>;
    /// Use a fresh result from open_with_apps, never an app path from the view.
    fn open_with(&self, path: &Path, app: &Bundle) -> Result<(), String>;
}

#[cfg(target_os = "macos")]
pub(in crate::commands) use mac::{checked_name, copy, file_url, share};

#[cfg(target_os = "macos")]
mod mac {
    use super::OpenWith;
    use crate::{Bundle, Mac, pasteboard::Pasteboard};
    use block2::RcBlock;
    use objc2::{
        available, class, msg_send,
        rc::{Allocated, Retained, autoreleasepool},
        runtime::AnyObject,
    };
    use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
    use objc2_foundation::{
        NSArray, NSBundle, NSError, NSFileManager, NSOperationQueue, NSPoint, NSString, NSURL,
    };
    use std::{
        collections::HashSet,
        path::{Component, Path},
        sync::mpsc,
        time::Duration,
    };

pub(in crate::commands) fn checked_name(path: &Path) -> Result<&str, String> {
    if !path.is_absolute()
        || path.file_name().is_none()
        || path.components().any(|c| c == Component::ParentDir)
    {
        return Err("Expected an absolute file path".into());
    }
    path.to_str()
        .filter(|s| !s.contains('\0'))
        .ok_or_else(|| "Invalid file name".into())
}

pub(in crate::commands) fn file_url(path: &Path) -> Result<Retained<NSURL>, String> {
    let name = checked_name(path)?;
    let meta = path.metadata().map_err(|e| e.to_string())?;
    if !meta.is_dir() && !meta.is_file() {
        return Err("Expected a file or folder".into());
    }
    Ok(NSURL::fileURLWithPath_isDirectory(
        &NSString::from_str(name),
        meta.is_dir(),
    ))
}

pub(in crate::commands) fn copy(board: &impl Pasteboard, url: &NSURL, paste: bool) -> Result<(), String> {
    let reference = url.absoluteString().ok_or("Invalid file URL")?.to_string();
    board.write(&[vec![("public.file-url".into(), reference.into_bytes())]])?;
    // The write receipt belongs to this worker. Never retry against a different target.
    if paste {
        board.paste()?;
    }
    Ok(())
}

pub(in crate::commands) fn share(url: Retained<NSURL>) -> Result<(), String> {
    if !available!(macos = 13.0) {
        return Err("Sharing requires macOS 13 or later".into());
    }
    // showRelativeToRect: requires mouseDown. The standard Share menu item also
    // works for keyboard actions, with no dependency on the palette's lifetime.
    // SAFETY: mainQueue owns the block and the retained URL is thread-safe. All
    // AppKit objects live on the main thread through synchronous menu tracking.
    unsafe {
        NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(move || {
            let items = NSArray::from_slice(&[&*url]);
            let alloc: Allocated<AnyObject> = msg_send![class!(NSSharingServicePicker), alloc];
            let picker: Retained<AnyObject> = msg_send![alloc, initWithItems: &*items];
            let item: Retained<AnyObject> = msg_send![&*picker, standardShareMenuItem];
            let menu: Retained<AnyObject> = msg_send![class!(NSMenu), new];
            let _: () = msg_send![&*menu, addItem: &*item];
            let point: NSPoint = msg_send![class!(NSEvent), mouseLocation];
            let _: bool = msg_send![&*menu, popUpMenuPositioningItem: &*item,
                atLocation: point, inView: None::<&AnyObject>];
        }));
    }
    Ok(())
}

fn item_url(path: &Path) -> Result<Retained<NSURL>, String> {
    if path.is_absolute() {
        return file_url(path);
    }
    let target = path.to_str().ok_or("Invalid quicklink")?;
    if !["https://", "http://", "file://", "claude://"]
        .iter()
        .any(|prefix| target.starts_with(prefix))
    {
        return Err("Invalid quicklink".into());
    }
    NSURL::URLWithString(&NSString::from_str(target)).ok_or_else(|| "Invalid quicklink".into())
}

impl OpenWith for Mac {
    fn open_with_apps(&self, path: &Path) -> Result<Vec<Bundle>, String> {
        autoreleasepool(|_| {
            let file = item_url(path)?;
            let urls = NSWorkspace::sharedWorkspace().URLsForApplicationsToOpenURL(&file);
            let manager = NSFileManager::defaultManager();
            // Launch Services supplies the most suitable copy of each app first.
            let mut seen = HashSet::new();
            Ok(urls
                .to_vec()
                .into_iter()
                .filter_map(|url| {
                    let path = url.path()?;
                    let id = NSBundle::bundleWithURL(&url)?
                        .bundleIdentifier()?
                        .to_string();
                    (!id.is_empty() && seen.insert(id.clone())).then(|| Bundle {
                        id,
                        name: manager.displayNameAtPath(&path).to_string(),
                        alternates: vec![],
                        controls: vec![],
                        path: path.to_string().into(),
                        settings: false,
                    })
                })
                .collect())
        })
    }

    fn open_with(&self, path: &Path, app: &Bundle) -> Result<(), String> {
        autoreleasepool(|_| {
            let file = item_url(path)?;
            let application = file_url(&app.path)?;
            let (tx, rx) = mpsc::channel();
            let done = RcBlock::new(
                move |running: *mut NSRunningApplication, error: *mut NSError| {
                    // SAFETY: NSWorkspace lends the nullable NSError for this callback.
                    let result = if let Some(e) = unsafe { error.as_ref() } {
                        Err(e.localizedDescription().to_string())
                    } else if running.is_null() {
                        Err("macOS could not open this item".into())
                    } else {
                        Ok(())
                    };
                    let _ = tx.send(result);
                },
            );
            NSWorkspace::sharedWorkspace()
                .openURLs_withApplicationAtURL_configuration_completionHandler(
                    &NSArray::from_slice(&[&*file]),
                    &application,
                    &NSWorkspaceOpenConfiguration::configuration(),
                    Some(&done),
                );
            rx.recv_timeout(Duration::from_secs(30))
                .map_err(|_| "macOS did not confirm opening this item")?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pasteboard::Item;
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Default)]
    struct Board {
        written: Mutex<Vec<Item>>,
        pastes: AtomicUsize,
        fail_write: bool,
    }

    impl Pasteboard for Board {
        fn always_allowed(&self) -> bool {
            panic!()
        }
        fn change_count(&self) -> Option<isize> {
            panic!()
        }
        fn frontmost_bundle_id(&self) -> Option<String> {
            panic!()
        }
        fn read(&self, _: usize) -> Option<Vec<Item>> {
            panic!()
        }
        fn write(&self, items: &[Item]) -> Result<(), String> {
            if self.fail_write {
                return Err("write failed".into());
            }
            *self.written.lock().unwrap() = items.to_vec();
            Ok(())
        }
        fn paste(&self) -> Result<(), String> {
            assert!(!self.written.lock().unwrap().is_empty());
            self.pastes.fetch_add(1, Ordering::Relaxed);
            Err("clipboard changed".into())
        }
    }

    #[test]
    fn copies_a_reference_and_only_attempts_a_verified_paste_after_writing() {
        let mut board = Board::default();
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str("/a #%.txt"), false);
        copy(&board, &url, false).unwrap();
        assert_eq!(board.pastes.load(Ordering::Relaxed), 0);
        let expected = vec![("public.file-url".into(), b"file:///a%20%23%25.txt".to_vec())];
        assert_eq!(board.written.lock().unwrap().pop(), Some(expected.clone()));
        assert_eq!(copy(&board, &url, true).unwrap_err(), "clipboard changed");
        assert_eq!(board.written.lock().unwrap().as_slice(), [expected]);
        board.fail_write = true;
        assert_eq!(copy(&board, &url, true).unwrap_err(), "write failed");
        assert_eq!(board.pastes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn rejects_invalid_paths_before_calling_macos() {
        for path in ["", "relative", "/", "/root/../other", "/file\0name"] {
            assert!(checked_name(Path::new(path)).is_err());
        }
    }
}
}
