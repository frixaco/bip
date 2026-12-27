//! Windows application discovery (`Shell:AppsFolder`), Windows Settings (`ms-settings:`),
//! icon extraction (`IShellItemImageFactory`), running-app matching, and app lifecycle actions.

use super::{
    focus,
    win_util::{OwnedHandle, pwstr_to_string_and_free, wide, with_sta},
};
use crate::{Bundle, util::base64_encode};
use notify::{EventKind, RecursiveMode, Watcher};
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::c_void,
    path::{Path, PathBuf},
    ptr,
    sync::{OnceLock, RwLock},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HWND, LPARAM, PROPERTYKEY, SIZE},
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
            GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
        },
        Storage::Packaging::Appx::GetApplicationUserModelId,
        System::{
            LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW},
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_TERMINATE, TerminateProcess,
            },
        },
        UI::{
            Shell::{
                BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2,
                IShellItemImageFactory, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
                SHGetKnownFolderItem, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
                SIGDN_PARENTRELATIVEPARSING, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, ShellExecuteW,
            },
            WindowsAndMessaging::{
                ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GWL_EXSTYLE, GetForegroundWindow,
                GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId,
                GW_OWNER, IsIconic, IsWindowVisible, PostMessageW, SW_MINIMIZE, SW_RESTORE,
                SW_SHOWNORMAL, SetForegroundWindow, ShowWindow, WM_CLOSE, WS_EX_TOOLWINDOW,
            },
        },
    },
    core::{BOOL, GUID, HRESULT, Interface, PCSTR, PCWSTR, PWSTR},
};

// Standard Win32 Shell Property Keys (propkey.h).
const PKEY_APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
    pid: 5,
};
const PKEY_LINK_TARGET_PARSING_PATH: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25),
    pid: 2,
};

#[derive(Clone)]
struct CachedApp {
    bundle: Bundle,
    exe_lower: Option<String>,
    exe_stem_lower: Option<String>,
}

static APP_CACHE: OnceLock<RwLock<Vec<CachedApp>>> = OnceLock::new();

fn cache() -> &'static RwLock<Vec<CachedApp>> {
    APP_CACHE.get_or_init(|| RwLock::new(Vec::new()))
}

const WINDOWS_SETTINGS_PANES: &[(&str, &str, &[&str])] = &[
    ("ms-settings:display", "Display Settings", &["Resolution", "Brightness", "Night Light", "Scale", "HDR", "Multiple Displays", "Refresh Rate"]),
    ("ms-settings:sound", "Sound Settings", &["Volume", "Audio Output", "Microphone", "Input", "Speakers", "Headphones", "Volume Mixer"]),
    ("ms-settings:bluetooth", "Bluetooth & Devices", &["Bluetooth", "Printers", "Mouse", "Touchpad", "Keyboard", "USB", "Cameras"]),
    ("ms-settings:network-wifi", "Wi-Fi Settings", &["Wi-Fi", "Wireless", "Network", "Internet"]),
    ("ms-settings:network-status", "Network & Internet", &["Ethernet", "VPN", "Proxy", "Mobile Hotspot", "Airplane Mode"]),
    ("ms-settings:personalization", "Personalization", &["Background", "Wallpaper", "Colors", "Dark Mode", "Light Mode", "Themes", "Taskbar", "Lock Screen", "Fonts"]),
    ("ms-settings:appsfeatures", "Installed Apps", &["Apps", "Uninstall", "Programs", "Features"]),
    ("ms-settings:startupapps", "Startup Apps", &["Startup", "Login Items", "Autostart"]),
    ("ms-settings:powersleep", "Power & Battery", &["Power", "Battery", "Sleep", "Screen Timeout", "Lid", "Energy Saver"]),
    ("ms-settings:storagesense", "Storage Settings", &["Disk Space", "Storage", "Cleanup", "Temporary Files"]),
    ("ms-settings:notifications", "Notifications", &["Do Not Disturb", "Focus", "Alerts"]),
    ("ms-settings:clipboard", "Clipboard Settings", &["Clipboard History", "Sync"]),
    ("ms-settings:privacy", "Privacy & Security", &["Security", "Windows Security", "Permissions", "Camera", "Microphone", "Location"]),
    ("ms-settings:windowsupdate", "Windows Update", &["Updates", "Check for Updates", "Restart"]),
    ("ms-settings:dateandtime", "Time & Language", &["Date", "Time", "Time Zone", "Language", "Region", "Typing", "Keyboard"]),
    ("ms-settings:easeofaccess-display", "Accessibility", &["High Contrast", "Transparency", "Text Size", "Magnifier", "Narrator", "Color Filters"]),
    ("ms-settings:accounts", "Accounts", &["Sign-in Options", "Windows Hello", "Passkeys", "Profile"]),
    ("ms-settings:gaming-gamemode", "Gaming", &["Game Mode", "Captures", "Game Bar"]),
    ("ms-settings:about", "About This PC", &["System Info", "Device Name", "Specs", "Windows Version"]),
];

fn settings_bundles() -> Vec<Bundle> {
    WINDOWS_SETTINGS_PANES
        .iter()
        .map(|(uri, name, controls)| Bundle {
            id: (*uri).to_owned(),
            name: (*name).to_owned(),
            alternates: vec!["Windows Settings".into(), "Settings".into()],
            controls: controls.iter().map(|c| (*c).to_owned()).collect(),
            path: PathBuf::from(uri),
            settings: true,
        })
        .collect()
}

fn read_shell_str(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    let raw = unsafe { item.GetString(key) }.ok()?;
    pwstr_to_string_and_free(raw).filter(|s| !s.trim().is_empty())
}

fn read_display_name(item: &IShellItem, sigdn: windows::Win32::UI::Shell::SIGDN) -> Option<String> {
    let raw = unsafe { item.GetDisplayName(sigdn) }.ok()?;
    pwstr_to_string_and_free(raw).filter(|s| !s.trim().is_empty())
}

fn is_non_app_entry(name: &str, id: &str, exe: Option<&str>) -> bool {
    let check_ext = |raw: &str| {
        let lower = raw.to_ascii_lowercase();
        [".chm", ".hlp", ".url", ".pdf", ".txt", ".html", ".htm", ".rtf", ".md", ".doc", ".docx"]
            .iter()
            .any(|ext| lower.ends_with(ext))
    };
    if check_ext(id) || exe.is_some_and(check_ext) {
        return true;
    }
    if let Some(path) = exe {
        let fname = Path::new(path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if fname.starts_with("unins") || fname.contains("uninstall") {
            return true;
        }
    }
    let lower_name = name.to_ascii_lowercase();
    lower_name.starts_with("uninstall ")
        || lower_name.ends_with(" help")
        || lower_name.ends_with(" readme")
        || lower_name.ends_with(" documentation")
        || lower_name.ends_with(" release notes")
        || lower_name.ends_with(" manual")
        || lower_name.ends_with(" website")
}

/// Enumerate all classic Win32 and packaged MSIX/Store apps from `Shell:AppsFolder`
/// plus curated Windows Settings (`ms-settings:`) panes.
pub(crate) fn bundles() -> Vec<Bundle> {
    let apps = with_sta(|| {
        let mut apps = Vec::new();
        let mut seen_ids = HashSet::new();
        let mut seen_names = HashSet::new();

        if let Ok(folder) =
            unsafe { SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) }
            && let Ok(enumerator) =
                unsafe { folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) }
        {
            loop {
                let mut slot = [None; 1];
                let mut fetched = 0u32;
                let hr = unsafe { enumerator.Next(&mut slot, Some(&mut fetched)) };
                if hr.is_err() || fetched == 0 {
                    break;
                }
                let Some(item) = slot[0].take() else {
                    break;
                };
                let Some(name) = read_display_name(&item, SIGDN_NORMALDISPLAY) else {
                    continue;
                };
                let item2 = item.cast::<IShellItem2>().ok();
                let aumid = item2
                    .as_ref()
                    .and_then(|i| read_shell_str(i, &PKEY_APP_USER_MODEL_ID))
                    .or_else(|| read_display_name(&item, SIGDN_PARENTRELATIVEPARSING))
                    .or_else(|| read_display_name(&item, SIGDN_DESKTOPABSOLUTEPARSING));
                let Some(id) = aumid else {
                    continue;
                };
                if id.is_empty() || !seen_ids.insert(id.to_ascii_lowercase()) {
                    continue;
                }
                let exe = item2
                    .as_ref()
                    .and_then(|i| read_shell_str(i, &PKEY_LINK_TARGET_PARSING_PATH))
                    .filter(|p| !p.trim().is_empty());

                if is_non_app_entry(&name, &id, exe.as_deref()) {
                    continue;
                }

                let exe_lower = exe.as_ref().map(|p| p.to_ascii_lowercase());
                let exe_stem_lower = exe
                    .as_ref()
                    .and_then(|p| Path::new(p).file_stem().and_then(|s| s.to_str()))
                    .map(|s| s.to_ascii_lowercase());
                let mut alternates = Vec::new();
                if let Some(ref stem) = exe_stem_lower
                    && !stem.eq_ignore_ascii_case(&name)
                {
                    alternates.push(stem.clone());
                }

                let name_key = name.to_ascii_lowercase();
                if !seen_names.insert(name_key) {
                    continue;
                }

                let target_path = PathBuf::from(format!(r"shell:AppsFolder\{id}"));
                let bundle = Bundle {
                    id: id.clone(),
                    name,
                    alternates,
                    controls: Vec::new(),
                    path: target_path,
                    settings: false,
                };
                apps.push(CachedApp {
                    bundle,
                    exe_lower,
                    exe_stem_lower,
                });
            }
        }
        apps
    });

    *cache().write().unwrap_or_else(|e| e.into_inner()) = apps.clone();
    let mut out: Vec<Bundle> = apps.into_iter().map(|a| a.bundle).collect();
    out.extend(settings_bundles());
    out
}

type IlCreateFromPathWFn = unsafe extern "system" fn(PCWSTR) -> *mut c_void;
type IlFreeFn = unsafe extern "system" fn(*mut c_void);
type ShOpenFolderAndSelectItemsFn =
    unsafe extern "system" fn(*const c_void, u32, *const *const c_void, u32) -> HRESULT;

struct ShellRevealFns {
    il_create_from_path_w: IlCreateFromPathWFn,
    il_free: IlFreeFn,
    sh_open_folder_and_select_items: ShOpenFolderAndSelectItemsFn,
}

fn shell_reveal_fns() -> Option<&'static ShellRevealFns> {
    static FNS: OnceLock<Option<ShellRevealFns>> = OnceLock::new();
    FNS.get_or_init(|| {
        let dll = wide("shell32.dll");
        let hmod = unsafe { GetModuleHandleW(PCWSTR(dll.as_ptr())) }
            .or_else(|_| unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())) })
            .ok()?;
        let p_create =
            unsafe { GetProcAddress(hmod, PCSTR(c"ILCreateFromPathW".as_ptr().cast())) }?;
        let p_free = unsafe { GetProcAddress(hmod, PCSTR(c"ILFree".as_ptr().cast())) }?;
        let p_open = unsafe {
            GetProcAddress(
                hmod,
                PCSTR(c"SHOpenFolderAndSelectItems".as_ptr().cast()),
            )
        }?;
        // SAFETY: all three exports from `shell32.dll` match their documented Win32 ABIs.
        unsafe {
            Some(ShellRevealFns {
                il_create_from_path_w: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    IlCreateFromPathWFn,
                >(p_create),
                il_free: std::mem::transmute::<unsafe extern "system" fn() -> isize, IlFreeFn>(
                    p_free,
                ),
                sh_open_folder_and_select_items: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    ShOpenFolderAndSelectItemsFn,
                >(p_open),
            })
        }
    })
    .as_ref()
}

struct PidlGuard {
    pidl: *mut c_void,
    free: IlFreeFn,
}

impl Drop for PidlGuard {
    fn drop(&mut self) {
        if !self.pidl.is_null() {
            // SAFETY: `self.pidl` was allocated by `ILCreateFromPathW`.
            unsafe { (self.free)(self.pidl) };
        }
    }
}

/// Reveal `target` in File Explorer using `SHOpenFolderAndSelectItems` (avoiding `explorer.exe /select`
/// quote mangling), falling back to opening the parent folder if PIDL creation fails.
fn reveal_in_explorer(target: &str) -> Result<(), String> {
    let target_owned = target.to_owned();
    with_sta(move || {
        if let Some(fns) = shell_reveal_fns() {
            let wpath = wide(&target_owned);
            let pidl = unsafe { (fns.il_create_from_path_w)(PCWSTR(wpath.as_ptr())) };
            if !pidl.is_null() {
                let _guard = PidlGuard {
                    pidl,
                    free: fns.il_free,
                };
                // Passing cidl = 0 and apidl = NULL with a full item PIDL opens the parent folder
                // and selects the item directly.
                let hr = unsafe {
                    (fns.sh_open_folder_and_select_items)(pidl.cast_const(), 0, ptr::null(), 0)
                };
                if hr.is_ok() {
                    return Ok(());
                }
            }
        }
        // Fallback: open parent directory via ShellExecuteW without shell command-line quoting.
        let fallback = Path::new(&target_owned)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(target_owned);
        shell_execute_open(&fallback)
    })
}

fn shell_execute_open(target: &str) -> Result<(), String> {
    let verb = wide("open");
    if target.starts_with("shell:AppsFolder\\") || target.starts_with("shell:AppsFolder/") {
        let explorer = wide("explorer.exe");
        let params = wide(target);
        let rc = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb.as_ptr()),
                PCWSTR(explorer.as_ptr()),
                PCWSTR(params.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc.0 as isize) > 32 {
            return Ok(());
        }
        return Err(format!("Windows could not launch {target}"));
    }
    let file = wide(target);
    let rc = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (rc.0 as isize) > 32 {
        Ok(())
    } else {
        Err(format!("Windows could not open {target}"))
    }
}

/// Launch a file, URL, `ms-settings:` URI, or `shell:AppsFolder\<AUMID>` target cleanly via Shell APIs.
pub(crate) fn open_target(target: &str, reveal: bool) -> Result<(), String> {
    if reveal {
        return reveal_in_explorer(target);
    }
    let owned = target.to_owned();
    with_sta(move || shell_execute_open(&owned))
}

/// Extract a 64x64 PNG data URI icon for any shell item (`shell:AppsFolder\...`, `.exe`, file, or folder).
pub(crate) fn icon_data_uri(path: &Path) -> Option<String> {
    let raw = path.to_str()?.to_owned();
    if raw.starts_with("ms-settings:") {
        return None;
    }
    let png = with_sta(move || {
        let wpath = wide(&raw);
        let item: IShellItem =
            unsafe { SHCreateItemFromParsingName(PCWSTR(wpath.as_ptr()), None) }.ok()?;
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let hbitmap: HBITMAP = unsafe {
            factory.GetImage(
                SIZE { cx: 64, cy: 64 },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
        }
        .ok()?;
        let png_bytes = hbitmap_to_png(hbitmap);
        unsafe {
            let _ = DeleteObject(hbitmap.into());
        }
        png_bytes
    })?;
    Some(format!("data:image/png;base64,{}", base64_encode(&png)))
}

/// Convert 32-bit BGRA pixels from `IShellItemImageFactory` (premultiplied ARGB / PARGB or opaque XRGB)
/// into straight-alpha RGBA for PNG encoding, eliminating dark alpha halos.
pub(crate) fn bgra_to_straight_rgba(pixels: &mut [u8]) {
    let mut has_alpha = false;
    let mut is_premultiplied = true;
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2); // BGRA -> RGBA
        let a = px[3];
        if a != 0 {
            has_alpha = true;
        }
        if px[0] > a || px[1] > a || px[2] > a {
            is_premultiplied = false;
        }
    }
    if !has_alpha {
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
    } else if is_premultiplied {
        for px in pixels.chunks_exact_mut(4) {
            let a = u32::from(px[3]);
            if a == 0 {
                px[0] = 0;
                px[1] = 0;
                px[2] = 0;
            } else if a < 255 {
                px[0] = ((u32::from(px[0]) * 255 + a / 2) / a).min(255) as u8;
                px[1] = ((u32::from(px[1]) * 255 + a / 2) / a).min(255) as u8;
                px[2] = ((u32::from(px[2]) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

pub(crate) fn hbitmap_to_png(hbitmap: HBITMAP) -> Option<Vec<u8>> {
    let mut bm = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            hbitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast()),
        )
    };
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return None;
    }
    let width = bm.bmWidth as u32;
    let height = bm.bmHeight as u32;
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bm.bmWidth,
            biHeight: -bm.bmHeight, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let byte_len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    let mut pixels = vec![0u8; byte_len];
    let hdc = unsafe { GetDC(None) };
    if hdc.is_invalid() {
        return None;
    }
    let lines = unsafe {
        GetDIBits(
            hdc,
            hbitmap,
            0,
            height,
            Some(pixels.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    unsafe {
        let _ = ReleaseDC(None, hdc);
    }
    if lines == 0 {
        return None;
    }
    bgra_to_straight_rgba(&mut pixels);
    encode_rgba_png(width, height, &pixels)
}

pub(crate) fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

#[derive(Clone)]
pub(crate) struct TopWindow {
    pub hwnd: HWND,
    pub pid: u32,
    pub exe_path: String,
    pub exe_stem: String,
    pub aumid: Option<String>,
}

/// Query the real packaged Application User Model ID (AUMID) of a running process, if any.
fn process_aumid(pid: u32) -> Option<String> {
    let handle =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut len = 0u32;
    let err = unsafe { GetApplicationUserModelId(handle.raw(), &mut len, None) };
    if err != ERROR_INSUFFICIENT_BUFFER || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let err = unsafe {
        GetApplicationUserModelId(handle.raw(), &mut len, Some(PWSTR(buf.as_mut_ptr())))
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]);
    (!s.is_empty()).then_some(s)
}

/// Enumerate visible user top-level windows (excluding tool windows and Bip itself).
pub(crate) fn top_level_windows(exclude_self: bool) -> Vec<TopWindow> {
    struct State {
        self_pid: u32,
        exclude_self: bool,
        list: Vec<(HWND, u32)>,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam.0 as *mut State) };
        if !unsafe { IsWindowVisible(hwnd).as_bool() } {
            return BOOL(1);
        }
        let owner = unsafe { GetWindow(hwnd, GW_OWNER) };
        if owner.is_ok_and(|h| !h.0.is_null()) {
            return BOOL(1);
        }
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        if unsafe { GetWindowTextLengthW(hwnd) } == 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 || (state.exclude_self && pid == state.self_pid) {
            return BOOL(1);
        }
        state.list.push((hwnd, pid));
        BOOL(1)
    }

    let mut state = State {
        self_pid: unsafe { GetCurrentProcessId() },
        exclude_self,
        list: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM((&mut state as *mut State) as isize));
    }
    let mut info_by_pid: HashMap<u32, Option<(String, String, Option<String>)>> = HashMap::new();
    let mut out = Vec::new();
    for (hwnd, pid) in state.list {
        let entry = info_by_pid.entry(pid).or_insert_with(|| {
            let path = focus::process_image_path(pid)?;
            let stem = Path::new(&path)
                .file_stem()
                .and_then(|s| s.to_str())?
                .to_ascii_lowercase();
            let aumid = process_aumid(pid);
            Some((path, stem, aumid))
        });
        if let Some((exe_path, exe_stem, aumid)) = entry {
            out.push(TopWindow {
                hwnd,
                pid,
                exe_path: exe_path.clone(),
                exe_stem: exe_stem.clone(),
                aumid: aumid.clone(),
            });
        }
    }
    out
}

fn matches_app_id(win: &TopWindow, id: &str, cached: &[CachedApp]) -> bool {
    if let Some(ref aumid) = win.aumid
        && aumid.eq_ignore_ascii_case(id)
    {
        return true;
    }
    let id_lower = id.to_ascii_lowercase();
    let win_lower = win.exe_path.to_ascii_lowercase();
    if win_lower == id_lower || win.exe_stem == id_lower {
        return true;
    }
    if let Some(app) = cached
        .iter()
        .find(|a| a.bundle.id.eq_ignore_ascii_case(id))
    {
        if let Some(ref aumid) = win.aumid
            && aumid.eq_ignore_ascii_case(&app.bundle.id)
        {
            return true;
        }
        if app.exe_lower.as_deref() == Some(win_lower.as_str()) {
            return true;
        }
        if app.exe_stem_lower.as_deref() == Some(win.exe_stem.as_str()) {
            return true;
        }
        if app.bundle.name.eq_ignore_ascii_case(&win.exe_stem) {
            return true;
        }
    }
    false
}

/// Return currently running apps matching discovered bundles (or fallback exe bundles).
pub(crate) fn running() -> Vec<Bundle> {
    let windows = top_level_windows(true);
    let cached = cache().read().unwrap_or_else(|e| e.into_inner()).clone();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for win in &windows {
        let win_lower = win.exe_path.to_ascii_lowercase();
        let matched = win
            .aumid
            .as_deref()
            .and_then(|aumid| {
                cached
                    .iter()
                    .find(|a| a.bundle.id.eq_ignore_ascii_case(aumid))
            })
            .or_else(|| {
                cached.iter().find(|a| {
                    a.exe_lower.as_deref() == Some(win_lower.as_str())
                        || a.exe_stem_lower.as_deref() == Some(win.exe_stem.as_str())
                })
            });
        if let Some(app) = matched {
            if seen.insert(app.bundle.id.to_ascii_lowercase()) {
                out.push(app.bundle.clone());
            }
        } else if seen.insert(win_lower.clone()) {
            let name = Path::new(&win.exe_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&win.exe_stem)
                .to_owned();
            out.push(Bundle {
                id: win.aumid.clone().unwrap_or_else(|| win.exe_path.clone()),
                name,
                alternates: vec![],
                controls: vec![],
                path: PathBuf::from(&win.exe_path),
                settings: false,
            });
        }
    }
    out
}

/// Perform `toggle`, `hide`, `quit-app`, `force-quit`, or `restart-app` on a Windows application.
pub(crate) fn app_action(id: &str, action: &str) -> Result<(), String> {
    let cached = cache().read().unwrap_or_else(|e| e.into_inner()).clone();
    let matching: Vec<TopWindow> = top_level_windows(true)
        .into_iter()
        .filter(|w| matches_app_id(w, id, &cached))
        .collect();

    let launch_target = cached
        .iter()
        .find(|a| a.bundle.id.eq_ignore_ascii_case(id))
        .map(|a| a.bundle.path.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            if Path::new(id).is_absolute() {
                id.to_owned()
            } else {
                format!(r"shell:AppsFolder\{id}")
            }
        });

    match action {
        "toggle" => {
            if matching.is_empty() {
                return open_target(&launch_target, false);
            }
            let fg = unsafe { GetForegroundWindow() };
            let is_front = matching.iter().any(|w| w.hwnd == fg);
            if is_front {
                for w in &matching {
                    unsafe {
                        let _ = ShowWindow(w.hwnd, SW_MINIMIZE);
                    }
                }
            } else if let Some(first) = matching.first() {
                unsafe {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    if IsIconic(first.hwnd).as_bool() {
                        let _ = ShowWindow(first.hwnd, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(first.hwnd);
                }
            }
            Ok(())
        }
        "hide" => {
            for w in &matching {
                unsafe {
                    let _ = ShowWindow(w.hwnd, SW_MINIMIZE);
                }
            }
            Ok(())
        }
        "quit-app" => {
            for w in &matching {
                unsafe {
                    let _ = PostMessageW(
                        Some(w.hwnd),
                        WM_CLOSE,
                        Default::default(),
                        Default::default(),
                    );
                }
            }
            Ok(())
        }
        "force-quit" => {
            let pids: HashSet<u32> = matching.iter().map(|w| w.pid).collect();
            for pid in pids {
                if let Ok(handle) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
                    let handle = OwnedHandle(handle);
                    let _ = unsafe { TerminateProcess(handle.raw(), 1) };
                }
            }
            Ok(())
        }
        "restart-app" => {
            for w in &matching {
                unsafe {
                    let _ = PostMessageW(
                        Some(w.hwnd),
                        WM_CLOSE,
                        Default::default(),
                        Default::default(),
                    );
                }
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let still_up = top_level_windows(true)
                    .iter()
                    .any(|w| matches_app_id(w, id, &cached));
                if !still_up {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            open_target(&launch_target, false)
        }
        _ => Err(format!("Unsupported app action: {action}")),
    }
}

/// Watch Windows Start Menu Programs folders so installed/removed apps refresh automatically.
pub(crate) fn watch_apps(
    changed: impl Fn() + Send + Sync + 'static,
) -> Result<Box<dyn Send>, String> {
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res
            && !matches!(ev.kind, EventKind::Access(_))
        {
            changed();
        }
    })
    .map_err(|e| e.to_string())?;

    for env_var in ["APPDATA", "ProgramData"] {
        if let Some(base) = env::var_os(env_var) {
            let dir = PathBuf::from(base)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            if dir.is_dir() {
                let _ = watcher.watch(&dir, RecursiveMode::Recursive);
            }
        }
    }
    Ok(Box::new(watcher))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_installed_windows_apps_and_settings_panes() {
        let all = bundles();
        let apps_count = all.iter().filter(|b| !b.settings).count();
        let settings_count = all.iter().filter(|b| b.settings).count();
        assert!(apps_count > 0, "expected installed Windows apps in Shell:AppsFolder");
        assert_eq!(settings_count, WINDOWS_SETTINGS_PANES.len());
    }

    #[test]
    fn extracts_png_icon_for_real_windows_executable() {
        let exe = env::current_exe().expect("current_exe available");
        assert!(exe.exists(), "expected current test executable to exist");
        let uri = icon_data_uri(&exe).expect("expected PNG data URI for current executable");
        assert!(uri.starts_with("data:image/png;base64,"));
        assert!(uri.len() > 100);
    }

    #[test]
    fn aumid_matching_never_false_matches_app_substring() {
        let whatsapp = TopWindow {
            hwnd: HWND::default(),
            pid: 100,
            exe_path: r"C:\Program Files\WindowsApps\WhatsApp\WhatsApp.exe".into(),
            exe_stem: "whatsapp".into(),
            aumid: Some("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App".into()),
        };
        let calc = TopWindow {
            hwnd: HWND::default(),
            pid: 200,
            exe_path: r"C:\Program Files\WindowsApps\Calc\CalculatorApp.exe".into(),
            exe_stem: "calculatorapp".into(),
            aumid: Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into()),
        };
        let calc_id = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        assert!(!matches_app_id(&whatsapp, calc_id, &[]));
        assert!(matches_app_id(&calc, calc_id, &[]));
    }

    #[test]
    fn unpremultiplies_pargb_alpha_and_handles_opaque_rgb() {
        // 50% translucent white in premultiplied BGRA -> straight RGBA (255, 255, 255, 128).
        let mut pargb = [128u8, 128, 128, 128, 0, 0, 0, 0];
        bgra_to_straight_rgba(&mut pargb);
        assert_eq!(pargb, [255, 255, 255, 128, 0, 0, 0, 0]);

        // All-zero alpha XRGB bitmap -> promoted to opaque 255 alpha with B<->R swapped.
        let mut xrgb = [10u8, 20, 30, 0];
        bgra_to_straight_rgba(&mut xrgb);
        assert_eq!(xrgb, [30, 20, 10, 255]);
    }
}
