//! Windows foreground window tracking, mixed-DPI pointer display coordinates, transparency,
//! and locale/region helpers.

use super::win_util::{OwnedHandle, RegKey};
use std::{
    collections::VecDeque,
    mem::size_of,
    sync::atomic::{AtomicIsize, Ordering},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Globalization::{GetLocaleInfoEx, LOCALE_SINTLSYMBOL},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MonitorFromPoint,
        },
        System::{
            Registry::{HKEY_CURRENT_USER, KEY_READ},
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
                GetWindowThreadProcessId, IsIconic, IsWindow, MONITORINFOF_PRIMARY, SW_RESTORE,
                SetForegroundWindow, ShowWindow,
            },
        },
    },
    core::{BOOL, PCWSTR, PWSTR},
};

/// Last observed top-level foreground HWND belonging to another process (never Bip itself).
static LAST_EXTERNAL_HWND: AtomicIsize = AtomicIsize::new(0);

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

/// Return the executable stem (lowercase, without `.exe`) of the foreground process, matching
/// `WINDOWS_DEFAULT_CLIPBOARD_IGNORE_APPS` (e.g. `"1password"`, `"bitwarden"`).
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
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
    })
}

pub(crate) fn process_image_path(pid: u32) -> Option<String> {
    let handle =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle.raw(),
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

#[derive(Clone, Copy, Debug)]
struct MonitorGeom {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    scale_x: f64,
    scale_y: f64,
    primary: bool,
}

impl MonitorGeom {
    fn logical_width(&self) -> f64 {
        f64::from(self.right - self.left) / self.scale_x
    }

    fn logical_height(&self) -> f64 {
        f64::from(self.bottom - self.top) / self.scale_y
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    fn dist_sq(&self, x: i32, y: i32) -> i64 {
        let dx = if x < self.left {
            i64::from(self.left - x)
        } else if x >= self.right {
            i64::from(x - self.right + 1)
        } else {
            0
        };
        let dy = if y < self.top {
            i64::from(self.top - y)
        } else if y >= self.bottom {
            i64::from(y - self.bottom + 1)
        } else {
            0
        };
        dx * dx + dy * dy
    }
}

/// Convert a physical virtual-screen cursor coordinate `(x, y)` into consistent mixed-DPI
/// logical DIP coordinates relative to each monitor's logical origin:
/// `monitor_origin_logical + (phys - monitor_origin_phys) / monitor_scale`.
fn physical_to_logical_point(pt: (i32, i32), monitors: &[MonitorGeom]) -> (f64, f64) {
    if monitors.is_empty() {
        return (f64::from(pt.0), f64::from(pt.1));
    }

    let primary_idx = monitors
        .iter()
        .position(|m| m.primary)
        .or_else(|| monitors.iter().position(|m| m.left == 0 && m.top == 0))
        .unwrap_or(0);
    let primary = monitors[primary_idx];

    let mut origins: Vec<Option<(f64, f64)>> = vec![None; monitors.len()];
    origins[primary_idx] = Some((0.0, 0.0));
    let mut queue = VecDeque::new();
    queue.push_back(primary_idx);

    while let Some(i) = queue.pop_front() {
        let base = monitors[i];
        let (bx, by) = origins[i].unwrap();
        let bw = base.logical_width();
        let bh = base.logical_height();

        for j in 0..monitors.len() {
            if origins[j].is_some() {
                continue;
            }
            let m = monitors[j];
            let mw = m.logical_width();
            let mh = m.logical_height();
            let horiz_overlap = m.left < base.right && m.right > base.left;
            let vert_overlap = m.top < base.bottom && m.bottom > base.top;

            let placed = if m.left == base.right && vert_overlap {
                Some((bx + bw, by + f64::from(m.top - base.top) / base.scale_y))
            } else if m.right == base.left && vert_overlap {
                Some((bx - mw, by + f64::from(m.top - base.top) / base.scale_y))
            } else if m.top == base.bottom && horiz_overlap {
                Some((bx + f64::from(m.left - base.left) / base.scale_x, by + bh))
            } else if m.bottom == base.top && horiz_overlap {
                Some((bx + f64::from(m.left - base.left) / base.scale_x, by - mh))
            } else {
                None
            };

            if let Some(origin) = placed {
                origins[j] = Some(origin);
                queue.push_back(j);
            }
        }
    }

    let target_idx = monitors
        .iter()
        .position(|m| m.contains(pt.0, pt.1))
        .unwrap_or_else(|| {
            monitors
                .iter()
                .enumerate()
                .min_by_key(|(_, m)| m.dist_sq(pt.0, pt.1))
                .map(|(idx, _)| idx)
                .unwrap_or(0)
        });
    let mon = monitors[target_idx];
    let (origin_x, origin_y) = origins[target_idx].unwrap_or_else(|| {
        (
            f64::from(mon.left) / primary.scale_x,
            f64::from(mon.top) / primary.scale_y,
        )
    });

    (
        origin_x + f64::from(pt.0 - mon.left) / mon.scale_x,
        origin_y + f64::from(pt.1 - mon.top) / mon.scale_y,
    )
}

fn enumerate_monitors() -> Vec<MonitorGeom> {
    unsafe extern "system" fn cb(
        hmon: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<MonitorGeom>) };
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
            let scale_x = if dpi_x > 0 { f64::from(dpi_x) / 96.0 } else { 1.0 };
            let scale_y = if dpi_y > 0 { f64::from(dpi_y) / 96.0 } else { 1.0 };
            out.push(MonitorGeom {
                left: mi.rcMonitor.left,
                top: mi.rcMonitor.top,
                right: mi.rcMonitor.right,
                bottom: mi.rcMonitor.bottom,
                scale_x,
                scale_y,
                primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
            });
        }
        BOOL(1)
    }

    let mut monitors = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(cb),
            LPARAM((&mut monitors as *mut Vec<MonitorGeom>) as isize),
        )
    };
    monitors
}

/// Global cursor coordinates in logical DIPs matching NSH `displays()` coordinates,
/// accurate across mixed-DPI multi-monitor layouts.
pub(crate) fn pointer_location() -> Option<(f64, f64)> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.ok()?;
    let monitors = enumerate_monitors();
    if !monitors.is_empty() {
        return Some(physical_to_logical_point((pt.x, pt.y), &monitors));
    }
    let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    if !monitor.is_invalid() {
        let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    }
    let scale_x = if dpi_x > 0 { f64::from(dpi_x) / 96.0 } else { 1.0 };
    let scale_y = if dpi_y > 0 { f64::from(dpi_y) / 96.0 } else { 1.0 };
    Some((f64::from(pt.x) / scale_x, f64::from(pt.y) / scale_y))
}

/// True when Windows Transparency Effects are disabled or High Contrast is enabled.
pub(crate) fn reduce_transparency() -> bool {
    if let Ok(key) = RegKey::open(
        HKEY_CURRENT_USER,
        r"Control Panel\Accessibility\HighContrast",
        KEY_READ,
    ) && key.read_dword("Flags").is_some_and(|f| (f & 1) != 0)
    {
        return true;
    }
    RegKey::open(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        KEY_READ,
    )
    .ok()
    .and_then(|k| k.read_dword("EnableTransparency"))
        == Some(0)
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

/// Complete CLDR Windows-to-IANA default (`territory="001"`) time zone mapping.
pub(crate) fn windows_tz_to_iana(win_name: &str) -> Option<&'static str> {
    match win_name {
        // UTC & fixed offsets
        "Dateline Standard Time" => Some("Etc/GMT+12"),
        "UTC-11" => Some("Etc/GMT+11"),
        "UTC-09" => Some("Etc/GMT+9"),
        "UTC-08" => Some("Etc/GMT+8"),
        "UTC-02" => Some("Etc/GMT+2"),
        "UTC" | "Coordinated Universal Time" => Some("UTC"),
        "UTC+12" => Some("Etc/GMT-12"),
        "UTC+13" => Some("Etc/GMT-13"),

        // Americas
        "Aleutian Standard Time" => Some("America/Adak"),
        "Hawaiian Standard Time" => Some("Pacific/Honolulu"),
        "Marquesas Standard Time" => Some("Pacific/Marquesas"),
        "Alaskan Standard Time" => Some("America/Anchorage"),
        "Pacific Standard Time (Mexico)" => Some("America/Tijuana"),
        "Pacific Standard Time" => Some("America/Los_Angeles"),
        "US Mountain Standard Time" => Some("America/Phoenix"),
        "Mountain Standard Time (Mexico)" => Some("America/Mazatlan"),
        "Mountain Standard Time" => Some("America/Denver"),
        "Yukon Standard Time" => Some("America/Whitehorse"),
        "Central America Standard Time" => Some("America/Guatemala"),
        "Central Standard Time" => Some("America/Chicago"),
        "Easter Island Standard Time" => Some("Pacific/Easter"),
        "Central Standard Time (Mexico)" => Some("America/Mexico_City"),
        "Canada Central Standard Time" => Some("America/Regina"),
        "SA Pacific Standard Time" => Some("America/Bogota"),
        "Eastern Standard Time (Mexico)" => Some("America/Cancun"),
        "Eastern Standard Time" => Some("America/New_York"),
        "Haiti Standard Time" => Some("America/Port-au-Prince"),
        "Cuba Standard Time" => Some("America/Havana"),
        "US Eastern Standard Time" => Some("America/Indianapolis"),
        "Turks And Caicos Standard Time" => Some("America/Grand_Turk"),
        "Paraguay Standard Time" => Some("America/Asuncion"),
        "Atlantic Standard Time" => Some("America/Halifax"),
        "Venezuela Standard Time" => Some("America/Caracas"),
        "Central Brazilian Standard Time" => Some("America/Cuiaba"),
        "SA Western Standard Time" => Some("America/La_Paz"),
        "Pacific SA Standard Time" => Some("America/Santiago"),
        "Newfoundland Standard Time" => Some("America/St_Johns"),
        "Tocantins Standard Time" => Some("America/Araguaina"),
        "E. South America Standard Time" => Some("America/Sao_Paulo"),
        "SA Eastern Standard Time" => Some("America/Cayenne"),
        "Argentina Standard Time" => Some("America/Buenos_Aires"),
        "Greenland Standard Time" => Some("America/Godthab"),
        "Montevideo Standard Time" => Some("America/Montevideo"),
        "Magallanes Standard Time" => Some("America/Punta_Arenas"),
        "Saint Pierre Standard Time" => Some("America/Miquelon"),
        "Bahia Standard Time" => Some("America/Bahia"),
        "Mid-Atlantic Standard Time" => Some("Etc/GMT+2"),
        "Azores Standard Time" => Some("Atlantic/Azores"),
        "Cape Verde Standard Time" => Some("Atlantic/Cape_Verde"),

        // Europe & Atlantic
        "GMT Standard Time" => Some("Europe/London"),
        "Greenwich Standard Time" => Some("Atlantic/Reykjavik"),
        "W. Europe Standard Time" => Some("Europe/Berlin"),
        "Central Europe Standard Time" => Some("Europe/Budapest"),
        "Romance Standard Time" => Some("Europe/Paris"),
        "Central European Standard Time" => Some("Europe/Warsaw"),
        "GTB Standard Time" => Some("Europe/Bucharest"),
        "FLE Standard Time" => Some("Europe/Kiev"),
        "E. Europe Standard Time" => Some("Europe/Chisinau"),
        "Kaliningrad Standard Time" => Some("Europe/Kaliningrad"),
        "Turkey Standard Time" => Some("Europe/Istanbul"),
        "Belarus Standard Time" => Some("Europe/Minsk"),
        "Russian Standard Time" => Some("Europe/Moscow"),
        "Astrakhan Standard Time" => Some("Europe/Astrakhan"),
        "Russia Time Zone 3" => Some("Europe/Samara"),
        "Saratov Standard Time" => Some("Europe/Saratov"),
        "Volgograd Standard Time" => Some("Europe/Volgograd"),

        // Africa
        "Sao Tome Standard Time" => Some("Africa/Sao_Tome"),
        "Morocco Standard Time" => Some("Africa/Casablanca"),
        "W. Central Africa Standard Time" => Some("Africa/Lagos"),
        "Egypt Standard Time" => Some("Africa/Cairo"),
        "Libya Standard Time" => Some("Africa/Tripoli"),
        "Namibia Standard Time" => Some("Africa/Windhoek"),
        "South Africa Standard Time" => Some("Africa/Johannesburg"),
        "Sudan Standard Time" => Some("Africa/Khartoum"),
        "South Sudan Standard Time" => Some("Africa/Juba"),
        "E. Africa Standard Time" => Some("Africa/Nairobi"),
        "Mauritius Standard Time" => Some("Indian/Mauritius"),

        // Middle East & Asia
        "Jordan Standard Time" => Some("Asia/Amman"),
        "Middle East Standard Time" => Some("Asia/Beirut"),
        "Syria Standard Time" => Some("Asia/Damascus"),
        "West Bank Standard Time" => Some("Asia/Hebron"),
        "Israel Standard Time" => Some("Asia/Jerusalem"),
        "Arabic Standard Time" => Some("Asia/Baghdad"),
        "Arab Standard Time" => Some("Asia/Riyadh"),
        "Iran Standard Time" => Some("Asia/Tehran"),
        "Arabian Standard Time" => Some("Asia/Dubai"),
        "Azerbaijan Standard Time" => Some("Asia/Baku"),
        "Caucasus Standard Time" => Some("Asia/Yerevan"),
        "Georgian Standard Time" => Some("Asia/Tbilisi"),
        "Afghanistan Standard Time" => Some("Asia/Kabul"),
        "West Asia Standard Time" => Some("Asia/Tashkent"),
        "Ekaterinburg Standard Time" => Some("Asia/Yekaterinburg"),
        "Pakistan Standard Time" => Some("Asia/Karachi"),
        "Qyzylorda Standard Time" => Some("Asia/Qyzylorda"),
        "India Standard Time" => Some("Asia/Kolkata"),
        "Sri Lanka Standard Time" => Some("Asia/Colombo"),
        "Nepal Standard Time" => Some("Asia/Katmandu"),
        "Central Asia Standard Time" => Some("Asia/Almaty"),
        "Bangladesh Standard Time" => Some("Asia/Dhaka"),
        "Omsk Standard Time" => Some("Asia/Omsk"),
        "Myanmar Standard Time" => Some("Asia/Rangoon"),
        "SE Asia Standard Time" => Some("Asia/Bangkok"),
        "Altai Standard Time" => Some("Asia/Barnaul"),
        "W. Mongolia Standard Time" => Some("Asia/Hovd"),
        "North Asia Standard Time" => Some("Asia/Krasnoyarsk"),
        "N. Central Asia Standard Time" => Some("Asia/Novosibirsk"),
        "Tomsk Standard Time" => Some("Asia/Tomsk"),
        "China Standard Time" => Some("Asia/Shanghai"),
        "North Asia East Standard Time" => Some("Asia/Irkutsk"),
        "Singapore Standard Time" => Some("Asia/Singapore"),
        "Taipei Standard Time" => Some("Asia/Taipei"),
        "Ulaanbaatar Standard Time" => Some("Asia/Ulaanbaatar"),
        "Transbaikal Standard Time" => Some("Asia/Chita"),
        "Tokyo Standard Time" => Some("Asia/Tokyo"),
        "North Korea Standard Time" => Some("Asia/Pyongyang"),
        "Korea Standard Time" => Some("Asia/Seoul"),
        "Yakutsk Standard Time" => Some("Asia/Yakutsk"),
        "Vladivostok Standard Time" => Some("Asia/Vladivostok"),
        "Sakhalin Standard Time" => Some("Asia/Sakhalin"),
        "Magadan Standard Time" => Some("Asia/Magadan"),
        "Russia Time Zone 10" => Some("Asia/Srednekolymsk"),
        "Russia Time Zone 11" => Some("Asia/Kamchatka"),

        // Australia & Pacific
        "W. Australia Standard Time" => Some("Australia/Perth"),
        "Aus Central W. Standard Time" => Some("Australia/Eucla"),
        "AUS Central Standard Time" => Some("Australia/Darwin"),
        "Cen. Australia Standard Time" => Some("Australia/Adelaide"),
        "E. Australia Standard Time" => Some("Australia/Brisbane"),
        "AUS Eastern Standard Time" => Some("Australia/Sydney"),
        "West Pacific Standard Time" => Some("Pacific/Port_Moresby"),
        "Tasmania Standard Time" => Some("Australia/Hobart"),
        "Lord Howe Standard Time" => Some("Australia/Lord_Howe"),
        "Bougainville Standard Time" => Some("Pacific/Bougainville"),
        "Norfolk Standard Time" => Some("Pacific/Norfolk"),
        "Central Pacific Standard Time" => Some("Pacific/Guadalcanal"),
        "New Zealand Standard Time" => Some("Pacific/Auckland"),
        "Fiji Standard Time" => Some("Pacific/Fiji"),
        "Chatham Islands Standard Time" => Some("Pacific/Chatham"),
        "Tonga Standard Time" => Some("Pacific/Tongatapu"),
        "Samoa Standard Time" => Some("Pacific/Apia"),
        "Line Islands Standard Time" => Some("Pacific/Kiritimati"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_cldr_windows_timezones_and_reads_locale_currency() {
        assert_eq!(
            windows_tz_to_iana("Pacific Standard Time"),
            Some("America/Los_Angeles")
        );
        assert_eq!(
            windows_tz_to_iana("West Asia Standard Time"),
            Some("Asia/Tashkent")
        );
        assert_eq!(windows_tz_to_iana("Tokyo Standard Time"), Some("Asia/Tokyo"));
        assert_eq!(
            windows_tz_to_iana("Nepal Standard Time"),
            Some("Asia/Katmandu")
        );
        assert_eq!(
            windows_tz_to_iana("Chatham Islands Standard Time"),
            Some("Pacific/Chatham")
        );
        assert_eq!(
            windows_tz_to_iana("Morocco Standard Time"),
            Some("Africa/Casablanca")
        );
        assert_eq!(windows_tz_to_iana("Unknown Fake Zone"), None);

        let tz = iana_timezone();
        assert!(!tz.is_empty());
        let cur = locale_currency();
        assert_eq!(cur.len(), 3);
    }

    #[test]
    fn mixed_dpi_pointer_location_computes_consistent_logical_coordinates() {
        // Primary 100% [0..1920 x 0..1080] + Right 200% [1920..5760 x 0..2160]
        let mons = [
            MonitorGeom {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
                scale_x: 1.0,
                scale_y: 1.0,
                primary: true,
            },
            MonitorGeom {
                left: 1920,
                top: 0,
                right: 5760,
                bottom: 2160,
                scale_x: 2.0,
                scale_y: 2.0,
                primary: false,
            },
        ];
        // Center of right 200% monitor: physical (3840, 1080) -> logical (1920 + 1920/2, 1080/2) = (2880, 540).
        // Old buggy code divided global coords by 2.0 -> (1920, 540) or for (2880, 1080) -> (1440, 540) on Monitor 1!
        assert_eq!(physical_to_logical_point((2880, 1080), &mons), (2400.0, 540.0));
        assert_eq!(physical_to_logical_point((960, 540), &mons), (960.0, 540.0));

        // Primary 200% [0..3840 x 0..2160] + Right 100% [3840..5760 x 0..1080]
        let mons2 = [
            MonitorGeom {
                left: 0,
                top: 0,
                right: 3840,
                bottom: 2160,
                scale_x: 2.0,
                scale_y: 2.0,
                primary: true,
            },
            MonitorGeom {
                left: 3840,
                top: 0,
                right: 5760,
                bottom: 1080,
                scale_x: 1.0,
                scale_y: 1.0,
                primary: false,
            },
        ];
        assert_eq!(
            physical_to_logical_point((4800, 540), &mons2),
            (2880.0, 540.0)
        );

        // Left 200% [-3840..0 x 0..2160] + Primary 100% [0..1920 x 0..1080]
        let mons3 = [
            MonitorGeom {
                left: -3840,
                top: 0,
                right: 0,
                bottom: 2160,
                scale_x: 2.0,
                scale_y: 2.0,
                primary: false,
            },
            MonitorGeom {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
                scale_x: 1.0,
                scale_y: 1.0,
                primary: true,
            },
        ];
        // Center of left 200% monitor: physical (-1920, 1080) -> logical (-1920 + 1920/2, 540) = (-960, 540).
        assert_eq!(
            physical_to_logical_point((-1920, 1080), &mons3),
            (-960.0, 540.0)
        );
    }
}
