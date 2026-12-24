mod paste;
mod vision;

use crate::Mac;
use objc2::{available, rc::autoreleasepool, runtime::ProtocolObject};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardAccessBehavior, NSPasteboardItem, NSPasteboardWriting, NSWorkspace,
};
use objc2_foundation::{NSArray, NSData, NSString, ns_string};
pub use paste::{paste, remember_target};
use std::path::Path;

/// Preserve both item boundaries and the source's order of preferred representations.
pub type Item = Vec<(String, Vec<u8>)>;

/// Separate from capture: only an explicit history action supplies a reader.
pub trait ImageText {
    /// Read one saved image locally. An empty result means no text was detected.
    fn recognize_text(&self, image: &Path) -> Result<String, String>;
}

pub trait Pasteboard: Send + Sync + 'static {
    /// Permission metadata only. Never provoke the system's paste alert.
    fn always_allowed(&self) -> bool;
    fn change_count(&self) -> Option<isize>;
    fn frontmost_bundle_id(&self) -> Option<String>;
    fn read(&self, max_bytes: usize) -> Option<Vec<Item>>;
    fn write(&self, items: &[Item]) -> Result<(), String>;
    /// Call immediately after write on the same worker. Errors are display messages.
    fn paste(&self) -> Result<(), String>;
    /// Trigger the platform's first clipboard permission prompt without capturing contents.
    fn request_pasteboard_access(&self) -> Result<(), String> {
        Ok(())
    }
    /// Snapshot the current target application before opening the palette.
    fn remember_target(&self) {}
}

const OWN_WRITE: &str = "com.frixaco.bip.history";

fn excluded(ty: &str) -> bool {
    matches!(
        ty,
        OWN_WRITE
            | "org.nspasteboard.ConcealedType"
            | "org.nspasteboard.TransientType"
            | "com.apple.is-sensitive"
    )
}

fn charge(remaining: usize, ty: &str, length: usize) -> Option<usize> {
    if ty == "public.file-url" {
        Some(remaining)
    } else {
        remaining.checked_sub(length)
    }
}

/// Recheck at the storage boundary, including data returned by other backends.
pub fn recordable(items: &[Item], mut remaining: usize) -> bool {
    !items.is_empty()
        && items.iter().all(|item| {
            !item.is_empty()
                && item.iter().all(|(ty, data)| {
                    let Some(left) = charge(remaining, ty, data.len()) else {
                        return false;
                    };
                    remaining = left;
                    !excluded(ty)
                })
        })
}

fn allowed(board: &NSPasteboard) -> bool {
    available!(macos = 15.4) && board.accessBehavior() == NSPasteboardAccessBehavior::AlwaysAllow
}

/// Only for the user's explicit first-read button. Before the first alert macOS
/// doesn't list the app in Settings. Neither request nor persist history consent here.
pub fn request_access(_: &Mac) -> Result<(), String> {
    if !available!(macos = 15.4) {
        return Err("Clipboard access controls require macOS 15.4 or later.".into());
    }
    autoreleasepool(|_| {
        let board = NSPasteboard::generalPasteboard();
        first_access(board.accessBehavior(), || {
            // One programmatic read, not a capture. Do not inspect, convert or store the result.
            drop(board.dataForType(ns_string!("public.utf8-plain-text")));
            board.accessBehavior()
        })
    })
}

fn first_access(
    behavior: NSPasteboardAccessBehavior,
    read: impl FnOnce() -> NSPasteboardAccessBehavior,
) -> Result<(), String> {
    if behavior == NSPasteboardAccessBehavior::Default
        && read() == NSPasteboardAccessBehavior::Default
    {
        return Err(
            "No pasteboard alert yet. Copy non-sensitive plain text in another app and try again."
                .into(),
        );
    }
    // Already listed, including Ask and Always Deny. The caller can open Settings.
    Ok(())
}

impl Pasteboard for Mac {
    fn always_allowed(&self) -> bool {
        autoreleasepool(|_| allowed(&NSPasteboard::generalPasteboard()))
    }

    fn change_count(&self) -> Option<isize> {
        autoreleasepool(|_| {
            let board = NSPasteboard::generalPasteboard();
            allowed(&board).then(|| board.changeCount())
        })
    }

    fn frontmost_bundle_id(&self) -> Option<String> {
        autoreleasepool(|_| {
            Some(
                NSWorkspace::sharedWorkspace()
                    .frontmostApplication()?
                    .bundleIdentifier()?
                    .to_string(),
            )
        })
    }

    fn read(&self, mut remaining: usize) -> Option<Vec<Item>> {
        autoreleasepool(|_| {
            let board = NSPasteboard::generalPasteboard();
            allowed(&board).then_some(())?;
            // A marker on any item protects the entire copy. Inspect every type
            // before asking even the first provider to materialize any bytes.
            let mut sources = Vec::new();
            for item in board.pasteboardItems()?.to_vec() {
                allowed(&board).then_some(())?;
                let types = item.types().to_vec();
                if types.iter().any(|ty| excluded(&ty.to_string())) {
                    return None;
                }
                sources.push((item, types));
            }
            let mut items = Vec::new();
            for (source, types) in sources {
                let mut item = Vec::new();
                for ty in types {
                    allowed(&board).then_some(())?;
                    let bytes = source.dataForType(&ty)?;
                    let name = ty.to_string();
                    remaining = charge(remaining, &name, bytes.length())?;
                    item.push((name, bytes.to_vec()));
                }
                items.push(item);
            }
            Some(items)
        })
    }

    fn write(&self, items: &[Item]) -> Result<(), String> {
        autoreleasepool(|_| {
            let receipt = paste::Receipt::begin();
            let marker = NSData::with_bytes(&receipt.marker.to_ne_bytes());
            let mut objects = Vec::new();
            for formats in items {
                let item = NSPasteboardItem::new();
                for (ty, bytes) in formats {
                    if !item.setData_forType(&NSData::with_bytes(bytes), &NSString::from_str(ty)) {
                        return Err("macOS rejected a clipboard format".into());
                    }
                }
                if !item.setData_forType(&marker, &NSString::from_str(OWN_WRITE)) {
                    return Err("Could not mark bip's clipboard write".into());
                }
                objects.push(ProtocolObject::<dyn NSPasteboardWriting>::from_retained(
                    item,
                ));
            }
            // Stage every representation before replacing the current clipboard.
            let _writer = paste::WRITER.lock().map_err(|_| "Clipboard unavailable")?;
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            if !board.writeObjects(&NSArray::from_retained_slice(&objects)) {
                return Err("macOS could not write the clipboard".into());
            }
            receipt.finish(&board);
            Ok(())
        })
    }

    fn paste(&self) -> Result<(), String> {
        paste(self)
    }

    fn request_pasteboard_access(&self) -> Result<(), String> {
        request_access(self)
    }

    fn remember_target(&self) {
        remember_target(self);
    }
}

#[test]
fn first_access_only_probes_an_unlisted_app() {
    use NSPasteboardAccessBehavior as Access;
    assert!(first_access(Access::Default, || Access::Ask).is_ok());
    assert!(first_access(Access::Default, || Access::Default).is_err());
    for access in [Access::Ask, Access::AlwaysDeny, Access::AlwaysAllow] {
        first_access(access, || panic!("must not read an already listed board")).unwrap();
    }
}
