//! Native macOS file drag-out support for the Dynamic Island file shelf.
//!
//! Uses AppKit's `NSDraggingSession` + `NSDraggingItem` with `NSURL` pasteboard
//! writers so single files and multi-file stacks can be dragged straight from
//! Bip into Finder or any other application.

use std::{collections::HashSet, path::PathBuf};

/// Pointer movement in points required before starting a file drag session.
pub const DRAG_THRESHOLD_PT: f64 = 4.0;

/// Icon size in points used for dragged file previews.
pub const DRAG_ICON_SIZE_PT: f64 = 32.0;

/// Returns true once the pointer has moved at least `DRAG_THRESHOLD_PT` from `origin`.
pub fn drag_threshold_exceeded(origin: (f64, f64), current: (f64, f64)) -> bool {
    if !origin.0.is_finite()
        || !origin.1.is_finite()
        || !current.0.is_finite()
        || !current.1.is_finite()
    {
        return false;
    }
    let dx = current.0 - origin.0;
    let dy = current.1 - origin.1;
    dx.hypot(dy) >= DRAG_THRESHOLD_PT
}

/// Normalize raw paths or `file://` URIs into unique absolute `PathBuf`s.
pub fn normalize_drag_paths(paths: &[String]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for raw in paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let candidate = if let Some(rest) = trimmed.strip_prefix("file://") {
            let path_part = rest
                .strip_prefix("localhost")
                .filter(|s| s.starts_with('/'))
                .unwrap_or(rest);
            if !path_part.starts_with('/') {
                continue;
            }
            let decoded = decode_file_uri_path(path_part);
            #[cfg(windows)]
            let decoded = {
                let bytes = decoded.as_bytes();
                if bytes.len() >= 3
                    && bytes[0] == b'/'
                    && bytes[1].is_ascii_alphabetic()
                    && bytes[2] == b':'
                {
                    decoded[1..].replace('/', "\\")
                } else {
                    decoded
                }
            };
            decoded
        } else {
            trimmed.to_owned()
        };
        if candidate.contains('\0') {
            continue;
        }
        let path = PathBuf::from(candidate);
        if !path.is_absolute() {
            continue;
        }
        if seen.insert(path.clone()) {
            result.push(path);
        }
    }
    result
}

/// Filter `paths` down to unique, absolute paths that currently exist on disk.
pub fn validate_drag_paths(paths: &[String]) -> Vec<PathBuf> {
    normalize_drag_paths(paths)
        .into_iter()
        .filter(|path| path.exists())
        .collect()
}

/// Compute `[x, y, width, height]` for the `index`-th dragged file icon anchored at `anchor`.
pub fn stack_item_frame(anchor: (f64, f64), index: usize, icon_size: f64) -> [f64; 4] {
    let size = if icon_size.is_finite() && icon_size > 0.0 {
        icon_size
    } else {
        DRAG_ICON_SIZE_PT
    };
    let step = (index.min(4) as f64) * 4.0;
    let x = anchor.0 - size / 2.0 + step;
    let y = anchor.1 - size / 2.0 - step;
    [x, y, size, size]
}

fn decode_file_uri_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Drag operations allowed for the given AppKit `NSDraggingContext`.
///
/// External apps (`context == 0`) receive `Copy | Generic` so both Finder/Mail
/// copy targets and editor/browser/Terminal open/attach targets accept the drop
/// without ever permitting destructive `Move` or `Delete` operations on shelf
/// references. Within Bip (`context != 0`), returns `None` (`0`) so dragging a
/// chip out of the File Shelf does not trigger the island's own drop target.
pub fn source_operation_mask_for_context(context: isize) -> usize {
    const NS_DRAG_OPERATION_NONE: usize = 0;
    const NS_DRAG_OPERATION_COPY: usize = 1;
    const NS_DRAG_OPERATION_GENERIC: usize = 4;
    const NS_DRAGGING_CONTEXT_OUTSIDE_APP: isize = 0;

    if context == NS_DRAGGING_CONTEXT_OUTSIDE_APP {
        NS_DRAG_OPERATION_COPY | NS_DRAG_OPERATION_GENERIC
    } else {
        NS_DRAG_OPERATION_NONE
    }
}

/// Start a native OS file drag session for the given paths.
///
/// Must be called on the main UI thread while a primary mouse drag is active.
/// Returns the number of existing files attached to the drag session.
#[cfg(target_os = "macos")]
pub fn begin_file_drag(paths: &[String]) -> Result<usize, String> {
    let valid = validate_drag_paths(paths);
    if valid.is_empty() {
        return Err("No available files to drag".into());
    }
    macos::begin(&valid)
}

#[cfg(not(target_os = "macos"))]
pub fn begin_file_drag(paths: &[String]) -> Result<usize, String> {
    let valid = validate_drag_paths(paths);
    if valid.is_empty() {
        return Err("No available files to drag".into());
    }
    Err("Native file drag is not supported on this platform".into())
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use objc2::{
        MainThreadMarker, class, msg_send,
        rc::{Allocated, Retained, autoreleasepool},
        runtime::{AnyClass, AnyObject, AnyProtocol, Bool, ClassBuilder, Sel},
        sel,
    };
    use objc2_app_kit::{NSEvent, NSImage, NSWorkspace};
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
    use std::cell::OnceCell;
    use std::sync::OnceLock;

    const NS_EVENT_TYPE_LEFT_MOUSE_DOWN: usize = 1;
    const NS_EVENT_TYPE_LEFT_MOUSE_DRAGGED: usize = 6;
    const NS_DRAGGING_FORMATION_PILE: isize = 3;

    unsafe extern "C-unwind" fn source_operation_mask(
        _this: *mut AnyObject,
        _cmd: Sel,
        _session: *mut AnyObject,
        context: isize,
    ) -> usize {
        source_operation_mask_for_context(context)
    }

    unsafe extern "C-unwind" fn ignore_modifier_keys(
        _this: *mut AnyObject,
        _cmd: Sel,
        _session: *mut AnyObject,
    ) -> Bool {
        Bool::NO
    }

    fn delegate_class() -> &'static AnyClass {
        static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
        CLASS.get_or_init(|| {
            if let Some(existing) = AnyClass::get(c"BipFileDragSourceDelegate") {
                return existing;
            }
            let superclass = AnyClass::get(c"NSObject").expect("NSObject class available");
            let mut builder = ClassBuilder::new(c"BipFileDragSourceDelegate", superclass)
                .expect("register BipFileDragSourceDelegate");
            if let Some(proto) = AnyProtocol::get(c"NSDraggingSource") {
                builder.add_protocol(proto);
            }
            // SAFETY: Method signatures match AppKit's NSDraggingSource protocol exactly.
            unsafe {
                builder.add_method(
                    sel!(draggingSession:sourceOperationMaskForDraggingContext:),
                    source_operation_mask
                        as unsafe extern "C-unwind" fn(
                            *mut AnyObject,
                            Sel,
                            *mut AnyObject,
                            isize,
                        ) -> usize,
                );
                builder.add_method(
                    sel!(ignoreModifierKeysForDraggingSession:),
                    ignore_modifier_keys
                        as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Bool,
                );
            }
            builder.register()
        })
    }

    fn drag_delegate(_mtm: MainThreadMarker) -> Retained<AnyObject> {
        thread_local! {
            static DELEGATE: OnceCell<Retained<AnyObject>> = const { OnceCell::new() };
        }
        DELEGATE.with(|slot| {
            slot.get_or_init(|| {
                let cls = delegate_class();
                // SAFETY: `cls` is a registered NSObject subclass.
                unsafe { msg_send![cls, new] }
            })
            .clone()
        })
    }

    fn point_in_rect(point: NSPoint, rect: NSRect) -> bool {
        point.x >= rect.origin.x
            && point.x <= rect.origin.x + rect.size.width
            && point.y >= rect.origin.y
            && point.y <= rect.origin.y + rect.size.height
    }

    fn find_window(
        app: &AnyObject,
        current_event: Option<&NSEvent>,
        screen_loc: NSPoint,
    ) -> Option<Retained<AnyObject>> {
        // SAFETY: Reading NSApplication / NSEvent / NSWindow read-only properties on the main thread.
        unsafe {
            if let Some(ev) = current_event
                && let Some(win) = msg_send![ev, window]
            {
                let win: Retained<AnyObject> = win;
                let visible: bool = msg_send![&*win, isVisible];
                if visible {
                    return Some(win);
                }
            }
            let windows: Retained<NSArray<AnyObject>> = msg_send![app, windows];
            let mut best: Option<(isize, Retained<AnyObject>)> = None;
            for i in 0..windows.count() {
                let win = windows.objectAtIndex(i);
                let visible: bool = msg_send![&*win, isVisible];
                if !visible {
                    continue;
                }
                let frame: NSRect = msg_send![&*win, frame];
                if !point_in_rect(screen_loc, frame) {
                    continue;
                }
                let level: isize = msg_send![&*win, level];
                if best.as_ref().is_none_or(|(best_level, _)| level >= *best_level) {
                    best = Some((level, win));
                }
            }
            if let Some((_, win)) = best {
                return Some(win);
            }
            let key: Option<Retained<AnyObject>> = msg_send![app, keyWindow];
            key.filter(|win| msg_send![&**win, isVisible])
        }
    }

    pub(super) fn begin(paths: &[PathBuf]) -> Result<usize, String> {
        let mtm = MainThreadMarker::new().ok_or("File drag must start on the main thread")?;
        autoreleasepool(|_| unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let current_event: Option<Retained<NSEvent>> = msg_send![&*app, currentEvent];
            let screen_loc: NSPoint = msg_send![class!(NSEvent), mouseLocation];

            let window = find_window(&app, current_event.as_deref(), screen_loc)
                .ok_or("No active window available for file drag")?;
            let content_view: Option<Retained<AnyObject>> = msg_send![&*window, contentView];
            let content_view = content_view.ok_or("Window has no content view for file drag")?;

            let window_number: isize = msg_send![&*window, windowNumber];
            let drag_event: Retained<NSEvent> = match current_event {
                Some(ev) if {
                    let ty: usize = msg_send![&*ev, type];
                    let ev_win: isize = msg_send![&*ev, windowNumber];
                    (ty == NS_EVENT_TYPE_LEFT_MOUSE_DOWN || ty == NS_EVENT_TYPE_LEFT_MOUSE_DRAGGED)
                        && ev_win == window_number
                } =>
                {
                    ev
                }
                _ => {
                    let pressed: usize = msg_send![class!(NSEvent), pressedMouseButtons];
                    if pressed & 1 == 0 {
                        return Err("Primary mouse button is no longer pressed".into());
                    }
                    let win_point: NSPoint =
                        msg_send![&*window, convertPointFromScreen: screen_loc];
                    let mods: usize = msg_send![class!(NSEvent), modifierFlags];
                    let proc_info: Retained<AnyObject> =
                        msg_send![class!(NSProcessInfo), processInfo];
                    let timestamp: f64 = msg_send![&*proc_info, systemUptime];
                    let nil_ctx: *const AnyObject = std::ptr::null();
                    let synthetic: Option<Retained<NSEvent>> = msg_send![
                        class!(NSEvent),
                        mouseEventWithType: NS_EVENT_TYPE_LEFT_MOUSE_DRAGGED,
                        location: win_point,
                        modifierFlags: mods,
                        timestamp: timestamp,
                        windowNumber: window_number,
                        context: nil_ctx,
                        eventNumber: 0isize,
                        clickCount: 1isize,
                        pressure: 1.0f32
                    ];
                    synthetic.ok_or("Could not create mouse drag event")?
                }
            };

            let loc_in_win: NSPoint = msg_send![&*drag_event, locationInWindow];
            let nil_view: *const AnyObject = std::ptr::null();
            let anchor: NSPoint =
                msg_send![&*content_view, convertPoint: loc_in_win, fromView: nil_view];

            let items: Retained<AnyObject> =
                msg_send![class!(NSMutableArray), arrayWithCapacity: paths.len()];
            let workspace = NSWorkspace::sharedWorkspace();
            let mut attached = 0usize;
            for path in paths {
                let ns_path = NSString::from_str(&path.to_string_lossy());
                let url = NSURL::fileURLWithPath_isDirectory(&ns_path, path.is_dir());
                let alloc: Allocated<AnyObject> = msg_send![class!(NSDraggingItem), alloc];
                let Some(item): Option<Retained<AnyObject>> =
                    msg_send![alloc, initWithPasteboardWriter: &*url]
                else {
                    continue;
                };
                let icon: Retained<NSImage> = workspace.iconForFile(&ns_path);
                icon.setSize(NSSize::new(DRAG_ICON_SIZE_PT, DRAG_ICON_SIZE_PT));
                let [x, y, w, h] =
                    stack_item_frame((anchor.x, anchor.y), attached, DRAG_ICON_SIZE_PT);
                let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
                let _: () = msg_send![&*item, setDraggingFrame: frame, contents: &*icon];
                let _: () = msg_send![&*items, addObject: &*item];
                attached += 1;
            }
            if attached == 0 {
                return Err("Could not prepare files for dragging".into());
            }

            let delegate = drag_delegate(mtm);
            let session: Option<Retained<AnyObject>> = msg_send![
                &*content_view,
                beginDraggingSessionWithItems: &*items,
                event: &*drag_event,
                source: &*delegate
            ];
            let session = session.ok_or("macOS declined to start the file drag session")?;
            let _: () = msg_send![&*session, setAnimatesToStartingPositionsOnCancelOrFail: true];
            if attached > 1 {
                let _: () = msg_send![&*session, setDraggingFormation: NS_DRAGGING_FORMATION_PILE];
            }
            Ok(attached)
        })
    }
}

/// Convenience check used by callers to verify whether any path is eligible for drag-out.
pub fn has_draggable_paths(paths: &[String]) -> bool {
    !validate_drag_paths(paths).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn drag_threshold_checks_euclidean_distance_and_rejects_non_finite() {
        assert!(!drag_threshold_exceeded((10.0, 10.0), (10.0, 10.0)));
        assert!(!drag_threshold_exceeded((10.0, 10.0), (12.0, 12.0)));
        assert!(drag_threshold_exceeded((10.0, 10.0), (14.0, 10.0)));
        assert!(drag_threshold_exceeded((10.0, 10.0), (13.0, 13.0)));
        assert!(!drag_threshold_exceeded((f64::NAN, 0.0), (100.0, 0.0)));
        assert!(!drag_threshold_exceeded((0.0, 0.0), (f64::INFINITY, 0.0)));
    }

    #[test]
    fn normalize_drag_paths_handles_uris_deduplication_and_rejects_relative() {
        #[cfg(not(windows))]
        let (inputs, expected) = (
            vec![
                "  ".into(),
                "relative/file.txt".into(),
                "/tmp/alpha.txt".into(),
                "file:///tmp/alpha.txt".into(),
                "file://localhost/tmp/my%20report%20%231.pdf".into(),
                "file:///tmp/nul%00byte.txt".into(),
                "/tmp/raw\0nul.txt".into(),
                "file://remote-host/share/secret.txt".into(),
                "/tmp/beta.png".into(),
            ],
            vec![
                PathBuf::from("/tmp/alpha.txt"),
                PathBuf::from("/tmp/my report #1.pdf"),
                PathBuf::from("/tmp/beta.png"),
            ],
        );
        #[cfg(windows)]
        let (inputs, expected) = (
            vec![
                "  ".into(),
                "relative\\file.txt".into(),
                "C:\\tmp\\alpha.txt".into(),
                "file:///C:/tmp/alpha.txt".into(),
                "file://localhost/C:/tmp/my%20report%20%231.pdf".into(),
                "file:///C:/tmp/nul%00byte.txt".into(),
                "C:\\tmp\\raw\0nul.txt".into(),
                "file://remote-host/share/secret.txt".into(),
                "C:\\tmp\\beta.png".into(),
            ],
            vec![
                PathBuf::from("C:\\tmp\\alpha.txt"),
                PathBuf::from("C:\\tmp\\my report #1.pdf"),
                PathBuf::from("C:\\tmp\\beta.png"),
            ],
        );
        let normalized = normalize_drag_paths(&inputs);
        assert_eq!(normalized, expected);
    }

    #[test]
    fn source_operation_mask_allows_external_copy_and_generic_but_blocks_internal_self_drop() {
        let outside = source_operation_mask_for_context(0);
        assert_eq!(outside, 1 | 4); // NSDragOperationCopy | NSDragOperationGeneric
        assert_eq!(outside & 16, 0); // Never NSDragOperationMove
        assert_eq!(outside & 32, 0); // Never NSDragOperationDelete
        assert_eq!(source_operation_mask_for_context(1), 0); // NSDragOperationNone within app
    }

    #[test]
    fn validate_drag_paths_keeps_only_existing_files() {
        let dir = std::env::temp_dir().join(format!("bip-drag-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let existing = dir.join("shelf-item.txt");
        fs::write(&existing, b"hello").unwrap();
        let missing = dir.join("missing.txt");

        let valid = validate_drag_paths(&[
            existing.to_string_lossy().into_owned(),
            missing.to_string_lossy().into_owned(),
            "not-absolute.txt".into(),
        ]);
        assert_eq!(valid, vec![existing.clone()]);
        assert!(has_draggable_paths(&[existing
            .to_string_lossy()
            .into_owned()]));
        let existing_uri = if cfg!(windows) {
            format!("file:///{}", existing.to_string_lossy().replace('\\', "/"))
        } else {
            format!("file://{}", existing.to_string_lossy())
        };
        assert!(has_draggable_paths(&[existing_uri]));
        assert!(!has_draggable_paths(&[missing
            .to_string_lossy()
            .into_owned()]));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stack_item_frame_offsets_and_caps_multi_file_pile() {
        assert_eq!(stack_item_frame((100.0, 50.0), 0, 32.0), [84.0, 34.0, 32.0, 32.0]);
        assert_eq!(stack_item_frame((100.0, 50.0), 1, 32.0), [88.0, 30.0, 32.0, 32.0]);
        assert_eq!(
            stack_item_frame((100.0, 50.0), 4, 32.0),
            stack_item_frame((100.0, 50.0), 9, 32.0)
        );
        // Invalid size falls back to default icon size.
        assert_eq!(stack_item_frame((100.0, 50.0), 0, 0.0)[2], DRAG_ICON_SIZE_PT);
    }

    #[test]
    fn begin_file_drag_rejects_empty_or_missing_paths() {
        let err = begin_file_drag(&[]).unwrap_err();
        assert!(err.contains("No available files"));
        let err = begin_file_drag(&["/nonexistent/bip-drag-missing-file".into()]).unwrap_err();
        assert!(err.contains("No available files"));
    }
}
