//! Windows foreground window tracking, pointer display coordinates, transparency, and locale/region helpers.

use std::{
    sync::atomic::{AtomicIsize, Ordering},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HWND, POINT},
        Globalization::{GetLocaleInfoEx, LOCALE_SINTLSYMBOL},
        Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint},
        System::{
            Registry::{HKEY_CURRENT_USER, KEY_READ, REG_DWORD, RegCloseKey, RegOpenKeyExW, RegQueryValueExW},
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
            Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation},
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                ASFW_ANY, AllowSetForegroundWindow, GetCursorPos, GetForegroundWindow,
                GetWindowThreadProcessId, IsIconic, IsWindow, SW_RESTORE, SetForegroundWindow,
                ShowWindow,
            },
        },
    },
    core::{PCWSTR, PWSTR},
};

/// Last observed top-level foreground HWND belonging to another process (never Bip itself).
static LAST_EXTERNAL_HWND: AtomicIsize = AtomicIsize::new(0);

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Snapshot the current foreground window if it belongs to another process.
pub(crate) fn remember_foreground() {
    // SAFETY: GetForegroundWindow has no preconditions.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return;
    }
    let mut pid = 0u32;
    // SAFETY: hwnd is non-null; pid pointer is valid.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    let self_pid = unsafe { GetCurrentProcessId() };
    if pid != 0 && pid != self_pid {
        LAST_EXTERNAL_HWND.store(hwnd.0 as isize, Ordering::Release);
    }
}

/// Return the remembered external foreground window, if still valid.
pub(crate) fn last_foreground() -> Option<HWND> {
    let raw = LAST_EXTERNAL_HWND.load(Ordering::Acquire);
    if raw == 0 {
        return None;
    }
    let hwnd = HWND(raw as *mut std::ffi::c_void);
    // SAFETY: IsWindow safely validates any HWND value.
    if unsafe { IsWindow(Some(hwnd)).as_bool() } {
        Some(hwnd)
    } else {
        None
    }
}

/// Restore keyboard focus to the last non-Bip window (needed on Windows because
/// a focusable popup window takes the foreground unlike macOS non-activating NSPanel).
pub(crate) fn restore_foreground() -> bool {
    let Some(hwnd) = last_foreground() else {
        return false;
    };
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let ok = SetForegroundWindow(hwnd).as_bool();
        if ok {
            std::thread::sleep(Duration::from_millis(25));
        }
        ok
    }
}

/// Return the executable filename (lowercase) of the foreground process, or `None`.
pub(crate) fn frontmost_process_name() -> Option<String> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }
    process_image_path(pid).and_then(|p| {
        std::path::Path::new(&p)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
    })
}

pub(crate) fn process_image_path(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
    };
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
    ok.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

/// Global cursor coordinates in logical DIPs matching NSH `displays()` coordinates.
pub(crate) fn pointer_location() -> Option<(f64, f64)> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.ok()?;
    let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    if !monitor.is_invalid() {
        let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    }
    let scale_x = if dpi_x > 0 { dpi_x as f64 / 96.0 } else { 1.0 };
    let scale_y = if dpi_y > 0 { dpi_y as f64 / 96.0 } else { 1.0 };
    Some((pt.x as f64 / scale_x, pt.y as f64 / scale_y))
}

/// True when Windows Transparency Effects are disabled or High Contrast is enabled.
pub(crate) fn reduce_transparency() -> bool {
    let read_dword = |subkey: &str, name: &str| -> Option<u32> {
        let sk = wide(subkey);
        let vn = wide(name);
        let mut hkey = Default::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), Some(0), KEY_READ, &mut hkey) }
            .is_err()
        {
            return None;
        }
        let mut data: u32 = 0;
        let mut size = size_of::<u32>() as u32;
        let mut kind = REG_DWORD;
        let ok = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(vn.as_ptr()),
                None,
                Some(&mut kind),
                Some((&mut data as *mut u32).cast()),
                Some(&mut size),
            )
        }
        .is_ok();
        let _ = unsafe { RegCloseKey(hkey) };
        ok.then_some(data)
    };

    if read_dword(r"Control Panel\Accessibility\HighContrast", "Flags").is_some_and(|f| (f & 1) != 0) {
        return true;
    }
    read_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    ) == Some(0)
}

/// User's regional ISO-4217 currency code (e.g. `"USD"`, `"EUR"`, `"GBP"`).
pub(crate) fn locale_currency() -> String {
    let mut buf = [0u16; 16];
    let len = unsafe {
        GetLocaleInfoEx(
            PCWSTR::null(), // LOCALE_NAME_USER_DEFAULT
            LOCALE_SINTLSYMBOL,
            Some(&mut buf),
        )
    };
    if len > 1 {
        let code = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
        let trimmed = code.trim();
        if trimmed.len() == 3 && trimmed.bytes().all(|b| b.is_ascii_alphabetic()) {
            return trimmed.to_ascii_uppercase();
        }
    }
    "USD".into()
}

/// Map the Windows dynamic time zone key name to an IANA time zone identifier.
pub(crate) fn iana_timezone() -> String {
    let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
    let _ = unsafe { GetDynamicTimeZoneInformation(&mut info) };
    let key_len = info
        .TimeZoneKeyName
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.TimeZoneKeyName.len());
    let key = String::from_utf16_lossy(&info.TimeZoneKeyName[..key_len]);
    windows_tz_to_iana(key.trim()).unwrap_or("UTC").to_owned()
}

pub(crate) fn windows_tz_to_iana(win_name: &str) -> Option<&'static str> {
    match win_name {
        "UTC" | "Coordinated Universal Time" => Some("UTC"),
        "GMT Standard Time" => Some("Europe/London"),
        "Greenwich Standard Time" => Some("Atlantic/Reykjavik"),
        "W. Europe Standard Time" => Some("Europe/Berlin"),
        "Central Europe Standard Time" => Some("Europe/Budapest"),
        "Romance Standard Time" => Some("Europe/Paris"),
        "Central European Standard Time" => Some("Europe/Warsaw"),
        "GTB Standard Time" => Some("Europe/Bucharest"),
        "FLE Standard Time" => Some("Europe/Kiev"),
        "E. Europe Standard Time" => Some("Europe/Chisinau"),
        "Turkey Standard Time" => Some("Europe/Istanbul"),
        "Russian Standard Time" => Some("Europe/Moscow"),
        "Israel Standard Time" => Some("Asia/Jerusalem"),
        "Arab Standard Time" => Some("Asia/Riyadh"),
        "Arabian Standard Time" => Some("Asia/Dubai"),
        "West Asia Standard Time" => Some("Asia/Tashkent"),
        "Pakistan Standard Time" => Some("Asia/Karachi"),
        "India Standard Time" => Some("Asia/Kolkata"),
        "Central Asia Standard Time" => Some("Asia/Almaty"),
        "Bangladesh Standard Time" => Some("Asia/Dhaka"),
        "SE Asia Standard Time" => Some("Asia/Bangkok"),
        "China Standard Time" => Some("Asia/Shanghai"),
        "Singapore Standard Time" => Some("Asia/Singapore"),
        "Taipei Standard Time" => Some("Asia/Taipei"),
        "Korea Standard Time" => Some("Asia/Seoul"),
        "Tokyo Standard Time" => Some("Asia/Tokyo"),
        "W. Australia Standard Time" => Some("Australia/Perth"),
        "AUS Central Standard Time" => Some("Australia/Darwin"),
        "Cen. Australia Standard Time" => Some("Australia/Adelaide"),
        "E. Australia Standard Time" => Some("Australia/Brisbane"),
        "AUS Eastern Standard Time" => Some("Australia/Sydney"),
        "New Zealand Standard Time" => Some("Pacific/Auckland"),
        "Pacific Standard Time" => Some("America/Los_Angeles"),
        "Mountain Standard Time" => Some("America/Denver"),
        "US Mountain Standard Time" => Some("America/Phoenix"),
        "Central Standard Time" => Some("America/Chicago"),
        "Eastern Standard Time" => Some("America/New_York"),
        "US Eastern Standard Time" => Some("America/Indianapolis"),
        "Atlantic Standard Time" => Some("America/Halifax"),
        "Newfoundland Standard Time" => Some("America/St_Johns"),
        "Alaskan Standard Time" => Some("America/Anchorage"),
        "Hawaiian Standard Time" => Some("Pacific/Honolulu"),
        "SA Pacific Standard Time" => Some("America/Bogota"),
        "E. South America Standard Time" => Some("America/Sao_Paulo"),
        "Argentina Standard Time" => Some("America/Buenos_Aires"),
        "SA Eastern Standard Time" => Some("America/Cayenne"),
        "Central Standard Time (Mexico)" => Some("America/Mexico_City"),
        "South Africa Standard Time" => Some("Africa/Johannesburg"),
        "Egypt Standard Time" => Some("Africa/Cairo"),
        "E. Africa Standard Time" => Some("Africa/Nairobi"),
        "W. Central Africa Standard Time" => Some("Africa/Lagos"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_windows_timezones_and_reads_locale_currency() {
        assert_eq!(windows_tz_to_iana("Pacific Standard Time"), Some("America/Los_Angeles"));
        assert_eq!(windows_tz_to_iana("West Asia Standard Time"), Some("Asia/Tashkent"));
        assert_eq!(windows_tz_to_iana("Tokyo Standard Time"), Some("Asia/Tokyo"));
        let tz = iana_timezone();
        assert!(!tz.is_empty());
        let cur = locale_currency();
        assert_eq!(cur.len(), 3);
    }
}
