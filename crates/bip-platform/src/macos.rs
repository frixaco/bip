use super::{Bundle, Desktop};
use objc2::{AnyThread, rc::autoreleasepool};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
use objc2_foundation::{
    NSArray, NSBundle, NSData, NSDataBase64EncodingOptions, NSDictionary, NSLocale, NSPoint,
    NSPropertyListReadOptions, NSPropertyListSerialization, NSRect, NSSize, NSString, ns_string,
};
use std::{
    collections::HashSet,
    ffi::c_void,
    fs,
    os::macos::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    ptr,
    sync::OnceLock,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct CgPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: *const c_void) -> *const c_void;
    fn CGEventGetLocation(event: *const c_void) -> CgPoint;
    fn CGGetOnlineDisplayList(max: u32, ids: *mut u32, count: &mut u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: *const c_void);
}

#[derive(Clone, Copy)]
pub(crate) struct DisplayServices {
    pub(crate) get: unsafe extern "C" fn(u32, *mut f32) -> i32,
    pub(crate) set: unsafe extern "C" fn(u32, f32) -> i32,
}

/// Resolve and cache `DisplayServices.framework` brightness SPI symbols once per process.
/// Keeping the system framework loaded avoids repeated `dlopen`/`dlsym`/`dlclose` on key repeats.
pub(crate) fn display_services() -> Option<DisplayServices> {
    static SYMBOLS: OnceLock<Option<DisplayServices>> = OnceLock::new();
    *SYMBOLS.get_or_init(|| unsafe {
        let path = c"/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices";
        let lib = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if lib.is_null() {
            return None;
        }
        let get = libc::dlsym(lib, c"DisplayServicesGetBrightness".as_ptr());
        let set = libc::dlsym(lib, c"DisplayServicesSetBrightness".as_ptr());
        if get.is_null() || set.is_null() {
            libc::dlclose(lib);
            return None;
        }
        Some(DisplayServices {
            get: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32, *mut f32) -> i32>(
                get,
            ),
            set: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32, f32) -> i32>(set),
        })
    })
}

/// Return all currently online display IDs using two-phase `CGGetOnlineDisplayList`.
pub(crate) fn online_displays() -> Result<Vec<u32>, String> {
    let mut count = 0u32;
    // SAFETY: Passing NULL queries the current online display count without writing IDs.
    if unsafe { CGGetOnlineDisplayList(0, ptr::null_mut(), &mut count) } != 0 {
        return Err("Cannot identify online displays".into());
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    let capacity = count.saturating_add(4);
    let mut ids = vec![0u32; capacity as usize];
    let mut actual = 0u32;
    // SAFETY: `ids` has capacity `capacity` writable u32 elements.
    if unsafe { CGGetOnlineDisplayList(capacity, ids.as_mut_ptr(), &mut actual) } != 0
        || actual as usize >= ids.len()
    {
        return Err("Cannot identify online displays".into());
    }
    ids.truncate(actual as usize);
    Ok(ids)
}

fn sanitize_point(x: f64, y: f64) -> Option<(f64, f64)> {
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

#[derive(Clone, Copy, Default)]
pub struct Mac;

pub(super) const PANES: &str = "/System/Library/ExtensionKit/Extensions";
pub(super) const FINDER: &str = "/System/Library/CoreServices/Finder.app";

pub(super) fn app_roots() -> impl Iterator<Item = PathBuf> {
    // The two cryptex paths can name the same location. Keep the stable path for rows.
    let mut seen = HashSet::new();
    [
        "/Applications",
        "/System/Applications",
        "/System/Library/CoreServices/Applications",
        "/System/Cryptexes/App/System/Applications",
        "/System/Volumes/Preboot/Cryptexes/App/System/Applications",
    ]
    .into_iter()
    .map(PathBuf::from)
    .chain(std::env::home_dir().map(|home| home.join("Applications")))
    .filter(move |dir| {
        dir.is_dir() && seen.insert(dir.canonicalize().unwrap_or_else(|_| dir.clone()))
    })
}

fn pane_name(name: &str) -> String {
    // Only split internal identifiers, never a translated display title.
    let name = name.trim();
    let stem = name
        .trim_end_matches("Extension")
        .trim_end_matches("Settings")
        .trim();
    if stem.is_empty() || stem.contains(' ') {
        return if stem.is_empty() { name } else { stem }.to_owned();
    }
    let mut title = String::new();
    let mut lower = false;
    for c in stem.chars() {
        if lower && c.is_ascii_uppercase() {
            title.push(' ');
        }
        title.push(c);
        lower = c.is_ascii_lowercase();
    }
    title
}

// A pane can have a different name from its controls. For example, the
// Battery pane's bundle calls itself Power Preferences on macOS 27.
fn control_titles(data: &NSData, names: &mut Vec<String>) {
    // SAFETY: the optional output format is null. Check each plist type before use.
    let Ok(root) = (unsafe {
        NSPropertyListSerialization::propertyListWithData_options_format_error(
            data,
            NSPropertyListReadOptions::Immutable,
            std::ptr::null_mut(),
        )
    }) else {
        return;
    };
    let Some(groups) = root.downcast_ref::<NSDictionary>() else {
        return;
    };
    for group in groups.allValues().to_vec() {
        let Some(strings) = group
            .downcast_ref::<NSDictionary>()
            .and_then(|d| d.objectForKey(ns_string!("localizableStrings")))
        else {
            continue;
        };
        let Some(entries) = strings.downcast_ref::<NSArray>() else {
            continue;
        };
        for entry in entries.to_vec() {
            if let Some(title) = entry
                .downcast_ref::<NSDictionary>()
                .and_then(|d| d.objectForKey(ns_string!("title")))
                && let Some(title) = title.downcast_ref::<NSString>()
                && !title.is_empty()
            {
                names.push(title.to_string());
            }
        }
    }
}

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
    // Use the user's languages, not just the ones Bip itself ships with.
    let keys = [
        ns_string!("CFBundleDisplayName"),
        ns_string!("CFBundleName"),
    ];
    let languages = NSLocale::preferredLanguages();
    let localized = keys.into_iter().find_map(|key| {
        let value = info.localizedStringForKey_value_table_localizations(
            key,
            None,
            Some(ns_string!("InfoPlist")),
            &languages,
        );
        (&*value != key && !value.is_empty()).then(|| value.to_string())
    });
    let name = if let Some(title) = localized {
        title
    } else {
        let raw = keys
            .into_iter()
            .find_map(|key| {
                let value = info.objectForInfoDictionaryKey(key)?;
                let title = value.downcast_ref::<NSString>()?;
                (!title.is_empty()).then(|| title.to_string())
            })
            .unwrap_or(path.file_stem()?.to_string_lossy().into_owned());
        if settings { pane_name(&raw) } else { raw }
    };
    let mut alternates = vec![];
    let mut add = |s: String| {
        let s = if settings { pane_name(&s) } else { s };
        if !s.is_empty() && s != name && !alternates.contains(&s) {
            alternates.push(s);
        }
    };
    if !settings {
        add(path.file_stem()?.to_string_lossy().into_owned());
    }
    for key in keys {
        if let Some(value) = info.infoDictionary().and_then(|d| d.objectForKey(key))
            && let Some(value) = value.downcast_ref::<NSString>()
        {
            add(value.to_string());
        }
        let english = info.localizedStringForKey_value_table_localizations(
            key,
            None,
            Some(ns_string!("InfoPlist")),
            &NSArray::from_slice(&[ns_string!("en")]),
        );
        if &*english != key {
            add(english.to_string());
        }
    }
    if let Some(names) = info.objectForInfoDictionaryKey(ns_string!("CFBundleAlternateNames"))
        && let Some(names) = names.downcast_ref::<NSArray>()
    {
        for item in names.to_vec() {
            if let Some(s) = item.downcast_ref::<NSString>() {
                add(s.to_string());
            }
        }
    }
    let mut controls = vec![];
    if settings {
        let preferred = NSBundle::preferredLocalizationsFromArray_forPreferences(
            &info.localizations(),
            Some(&languages),
        );
        let english = ns_string!("en");
        let language = preferred.firstObject();
        for locale in language
            .as_deref()
            .filter(|s| *s != english)
            .into_iter()
            .chain([english])
        {
            let Some(files) = info.URLsForResourcesWithExtension_subdirectory_localization(
                Some(ns_string!("searchTerms")),
                None,
                Some(locale),
            ) else {
                continue;
            };
            for url in files.to_vec() {
                if let Some(data) = NSData::dataWithContentsOfURL(&url) {
                    control_titles(&data, &mut controls);
                }
            }
        }
        controls.retain(|s| s != &name);
        controls.sort_unstable();
        controls.dedup();
    }
    (!id.is_empty() && !name.is_empty()).then_some(Bundle {
        id,
        name,
        alternates,
        controls,
        path,
        settings,
    })
}

fn scan(dir: &Path, settings: bool, depth: u8, bundles: &mut Vec<Bundle>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name().as_encoded_bytes().starts_with(b".")
            || entry
                .metadata()
                .is_ok_and(|m| m.st_flags() & libc::UF_HIDDEN != 0)
        {
            continue;
        }
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(if settings { "appex" } else { "app" }))
        {
            // Developer tools are separate launchable apps, unlike arbitrary nested helpers.
            if !settings && depth < 2 {
                for subdir in ["Contents/Applications", "Contents/Developer/Applications"] {
                    scan(&path.join(subdir), false, 2, bundles);
                }
            }
            bundles.extend(bundle(path, settings));
        } else if !settings && depth == 0 && entry.file_type().is_ok_and(|f| f.is_dir()) {
            scan(&path, false, 1, bundles);
        }
    }
}

impl Desktop for Mac {
    fn hostname(&self) -> String {
        // NSProcessInfo.hostName waits for reverse DNS on every interface.
        // The hosts/ layer uses the kernel's local name, just like `hostname`.
        let mut bytes = [0u8; 256];
        // SAFETY: gethostname writes at most the supplied buffer length.
        if unsafe { libc::gethostname(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 {
            return String::new();
        }
        std::ffi::CStr::from_bytes_until_nul(&bytes)
            .ok()
            .and_then(|s| s.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    }

    fn bundles(&self) -> Vec<Bundle> {
        autoreleasepool(|_| {
            let mut entries = Vec::new();
            for dir in app_roots() {
                scan(&dir, false, 0, &mut entries);
            }
            entries.extend(bundle(FINDER.into(), false));
            scan(Path::new(PANES), true, 0, &mut entries);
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
        let result = open
            .arg("--")
            .arg(target)
            .output()
            .map_err(|e| e.to_string())?;
        if result.status.success() {
            Ok(())
        } else {
            Err("macOS could not open this item".into())
        }
    }

    fn reduce_transparency(&self) -> bool {
        NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
    }

    fn pointer_location(&self) -> Option<(f64, f64)> {
        // SAFETY: CGEventCreate(NULL) returns a newly created event populated with
        // the current global cursor location in Quartz top-left display coordinates
        // (matching `nsh/desktop`'s `displays()`), or NULL when no window server is
        // reachable. Release the event immediately after reading its coordinates.
        unsafe {
            let event = CGEventCreate(std::ptr::null());
            if event.is_null() {
                return None;
            }
            let pt = CGEventGetLocation(event);
            CFRelease(event);
            sanitize_point(pt.x, pt.y)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{NSData, control_titles, pane_name};

    #[test]
    fn search_uses_control_titles_but_not_comments_or_unrelated_index_words() {
        let mut names = vec!["Pane".to_owned()];
        control_titles(&NSData::with_bytes(b"not a plist"), &mut names);
        control_titles(
            &NSData::with_bytes(
                br#"{ group = { localizableStrings = (
            { title = "Text replacements"; index = "general, edit"; },
            { comments = "not a title"; }, { title = ("unexpected"); },
            { title = "Dictation"; }
        ); }; }"#,
            ),
            &mut names,
        );
        assert_eq!(names, ["Pane", "Text replacements", "Dictation"]);
    }

    #[test]
    fn pane_fallback_separates_internal_words_and_preserves_titles() {
        assert_eq!(pane_name("LockScreenSettingsExtension"), "Lock Screen");
        assert_eq!(pane_name("AppleIDSettings"), "Apple ID");
        assert_eq!(pane_name("Privacy & Security"), "Privacy & Security");
        assert_eq!(pane_name("Settings"), "Settings");
    }

    #[test]
    fn sanitize_point_accepts_finite_coords_and_rejects_non_finite() {
        use super::sanitize_point;
        assert_eq!(sanitize_point(0.0, 0.0), Some((0.0, 0.0)));
        assert_eq!(sanitize_point(-1440.5, 900.25), Some((-1440.5, 900.25)));
        assert_eq!(sanitize_point(f64::NAN, 10.0), None);
        assert_eq!(sanitize_point(10.0, f64::INFINITY), None);
        assert_eq!(sanitize_point(f64::NEG_INFINITY, 0.0), None);
    }
}
