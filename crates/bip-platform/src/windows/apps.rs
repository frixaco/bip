//! Windows application discovery (`Shell:AppsFolder`), Windows Settings (`ms-settings:`),
//! icon extraction (`IShellItemImageFactory`), running-app matching, and app lifecycle actions.

use super::focus::{self, wide};
use crate::Bundle;
use notify::{EventKind, RecursiveMode, Watcher};
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{OnceLock, RwLock},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, PROPERTYKEY, SIZE},
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
            GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
        },
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
            },
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_TERMINATE, TerminateProcess,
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
    core::{BOOL, GUID, Interface, PCWSTR},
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

struct ComGuard(bool);

impl ComGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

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

fn read_shell_str(item: &IShellItem2, key: &windows::Win32::Foundation::PROPERTYKEY) -> Option<String> {
    let raw = unsafe { item.GetString(key) }.ok()?;
    let text = unsafe { raw.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(raw.0.cast::<c_void>())) };
    text.filter(|s| !s.trim().is_empty())
}

fn read_display_name(item: &IShellItem, sigdn: windows::Win32::UI::Shell::SIGDN) -> Option<String> {
    let raw = unsafe { item.GetDisplayName(sigdn) }.ok()?;
    let text = unsafe { raw.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(raw.0.cast::<c_void>())) };
    text.filter(|s| !s.trim().is_empty())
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
    let _com = ComGuard::init();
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

            // Filter non-application documentation, help files, web shortcuts, and uninstallers
            // that installers drop into Start Menu / Shell:AppsFolder.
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

            // Deduplicate identical display names across 32/64-bit or user/machine Start Menu folders.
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

    *cache().write().unwrap() = apps.clone();
    let mut out: Vec<Bundle> = apps.into_iter().map(|a| a.bundle).collect();
    out.extend(settings_bundles());
    out
}

/// Launch a file, URL, `ms-settings:` URI, or `shell:AppsFolder\<AUMID>` target cleanly via ShellExecuteW.
pub(crate) fn open_target(target: &str, reveal: bool) -> Result<(), String> {
    if reveal {
        let arg = format!("/select,\"{}\"", target.replace('"', ""));
        let status = std::process::Command::new("explorer.exe")
            .arg(arg)
            .spawn()
            .map_err(|e| e.to_string())?;
        let _ = status;
        return Ok(());
    }
    let _com = ComGuard::init();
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

/// Extract a 64x64 PNG data URI icon for any shell item (`shell:AppsFolder\...`, `.exe`, file, or folder).
pub(crate) fn icon_data_uri(path: &Path) -> Option<String> {
    let raw = path.to_str()?;
    if raw.starts_with("ms-settings:") {
        return None;
    }
    let _com = ComGuard::init();
    let wpath = wide(raw);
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
    let png = png_bytes?;
    Some(format!("data:image/png;base64,{}", base64_encode(&png)))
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
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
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
    // Convert BGRA -> RGBA.
    let mut has_alpha = false;
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
        if px[3] != 0 {
            has_alpha = true;
        }
    }
    if !has_alpha {
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }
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

pub(crate) fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[derive(Clone)]
pub(crate) struct TopWindow {
    pub hwnd: HWND,
    pub pid: u32,
    pub exe_path: String,
    pub exe_stem: String,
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
    let mut exe_by_pid: HashMap<u32, Option<(String, String)>> = HashMap::new();
    let mut out = Vec::new();
    for (hwnd, pid) in state.list {
        let entry = exe_by_pid.entry(pid).or_insert_with(|| {
            let path = focus::process_image_path(pid)?;
            let stem = Path::new(&path)
                .file_stem()
                .and_then(|s| s.to_str())?
                .to_ascii_lowercase();
            Some((path, stem))
        });
        if let Some((exe_path, exe_stem)) = entry {
            out.push(TopWindow {
                hwnd,
                pid,
                exe_path: exe_path.clone(),
                exe_stem: exe_stem.clone(),
            });
        }
    }
    out
}

fn matches_app_id(win: &TopWindow, id: &str, cached: &[CachedApp]) -> bool {
    let id_lower = id.to_ascii_lowercase();
    let win_lower = win.exe_path.to_ascii_lowercase();
    if win_lower == id_lower || win.exe_stem == id_lower {
        return true;
    }
    if let Some(app) = cached
        .iter()
        .find(|a| a.bundle.id.eq_ignore_ascii_case(id))
    {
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
    // Packaged AUMID often contains package name prefix or exe stem after '!'.
    if let Some((_, app_part)) = id_lower.split_once('!')
        && !app_part.is_empty()
        && win.exe_stem.contains(app_part)
    {
        return true;
    }
    false
}

/// Return currently running apps matching discovered bundles (or fallback exe bundles).
pub(crate) fn running() -> Vec<Bundle> {
    let windows = top_level_windows(true);
    let cached = cache().read().unwrap().clone();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for win in &windows {
        let win_lower = win.exe_path.to_ascii_lowercase();
        if let Some(app) = cached.iter().find(|a| {
            a.exe_lower.as_deref() == Some(win_lower.as_str())
                || a.exe_stem_lower.as_deref() == Some(win.exe_stem.as_str())
        }) {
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
                id: win.exe_path.clone(),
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
    let cached = cache().read().unwrap().clone();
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
                    let _ = PostMessageW(Some(w.hwnd), WM_CLOSE, Default::default(), Default::default());
                }
            }
            Ok(())
        }
        "force-quit" => {
            let pids: HashSet<u32> = matching.iter().map(|w| w.pid).collect();
            for pid in pids {
                if let Ok(handle) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
                    let _ = unsafe { TerminateProcess(handle, 1) };
                    let _ = unsafe { CloseHandle(handle) };
                }
            }
            Ok(())
        }
        "restart-app" => {
            for w in &matching {
                unsafe {
                    let _ = PostMessageW(Some(w.hwnd), WM_CLOSE, Default::default(), Default::default());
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
pub(crate) fn watch_apps(changed: impl Fn() + Send + Sync + 'static) -> Result<Box<dyn Send>, String> {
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
        let notepad = Path::new(r"C:\Windows\System32\notepad.exe");
        if notepad.exists() {
            let uri = icon_data_uri(notepad).expect("expected PNG data URI for notepad.exe");
            assert!(uri.starts_with("data:image/png;base64,"));
            assert!(uri.len() > 100);
        }
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }
}
