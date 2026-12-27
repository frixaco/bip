//! Windows Keep Awake (`PowerCreateRequest` + `GetSystemPowerStatus` + `EnumDisplayMonitors`)
//! and Closed-Lid power-plan control via native `powrprof` APIs (locale-independent) with crash-safe journal.

use super::{apps, win_util::wide};
use crate::{lid::LidSession, power::Conditions};
use std::{
    ffi::c_void,
    fs,
    mem::size_of,
    path::{Path, PathBuf},
    ptr,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HLOCAL, LPARAM, LocalFree, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
        System::{
            Power::{
                GetSystemPowerStatus, PowerClearRequest, PowerCreateRequest, PowerGetActiveScheme,
                PowerReadACValueIndex, PowerReadDCValueIndex, PowerRequestDisplayRequired,
                PowerRequestSystemRequired, PowerSetActiveScheme, PowerSetRequest,
                PowerWriteACValueIndex, PowerWriteDCValueIndex, SYSTEM_POWER_STATUS,
            },
            StationsAndDesktops::{
                CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
                OpenInputDesktop, UOI_NAME,
            },
            SystemServices::{
                GUID_LIDCLOSE_ACTION, GUID_SYSTEM_BUTTON_SUBGROUP, GUID_VIDEO_POWERDOWN_TIMEOUT,
                GUID_VIDEO_SUBGROUP, POWER_REQUEST_CONTEXT_VERSION,
            },
            Threading::{
                POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
            },
        },
        UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput,
        },
    },
    core::{BOOL, GUID, PWSTR},
};

const LID_JOURNAL_FILE: &str = "lid-restore.json";

/// Active Win32 PowerRequest handle. Safe to drop on any thread (unlike `SetThreadExecutionState`).
struct AwakeHandle {
    handle: isize,
    display: bool,
}

unsafe impl Send for AwakeHandle {}

impl Drop for AwakeHandle {
    fn drop(&mut self) {
        let handle = HANDLE(self.handle as *mut c_void);
        if handle.is_invalid() {
            return;
        }
        unsafe {
            if self.display {
                let _ = PowerClearRequest(handle, PowerRequestDisplayRequired);
            }
            let _ = PowerClearRequest(handle, PowerRequestSystemRequired);
            let _ = CloseHandle(handle);
        }
    }
}

pub(crate) fn assert_awake(display: bool) -> Result<Box<dyn Send>, String> {
    let mut reason = wide("Bip Keep Awake");
    let ctx = REASON_CONTEXT {
        Version: POWER_REQUEST_CONTEXT_VERSION,
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        Reason: REASON_CONTEXT_0 {
            SimpleReasonString: PWSTR(reason.as_mut_ptr()),
        },
    };
    let handle = unsafe { PowerCreateRequest(&ctx) }
        .map_err(|e| format!("Could not create Windows power request: {e}"))?;
    if handle.is_invalid() {
        return Err("Could not create Windows power request".into());
    }
    if let Err(e) = unsafe { PowerSetRequest(handle, PowerRequestSystemRequired) } {
        let _ = unsafe { CloseHandle(handle) };
        return Err(format!("Could not set system awake request: {e}"));
    }
    if display {
        if let Err(e) = unsafe { PowerSetRequest(handle, PowerRequestDisplayRequired) } {
            let _ = unsafe { PowerClearRequest(handle, PowerRequestSystemRequired) };
            let _ = unsafe { CloseHandle(handle) };
            return Err(format!("Could not set display awake request: {e}"));
        }
    }
    Ok(Box::new(AwakeHandle {
        handle: handle.0 as isize,
        display,
    }))
}

fn monitor_count() -> usize {
    unsafe extern "system" fn count_cb(
        _: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let count = unsafe { &mut *(data.0 as *mut usize) };
        *count += 1;
        BOOL(1)
    }
    let mut count: usize = 0;
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(count_cb),
            LPARAM((&mut count as *mut usize) as isize),
        )
    };
    count
}

fn session_locked() -> bool {
    let desktop = unsafe {
        OpenInputDesktop(
            Default::default(),
            false,
            DESKTOP_ACCESS_FLAGS(DESKTOP_READOBJECTS.0),
        )
    };
    let Ok(hdesk) = desktop else {
        // When Windows shows the secure Winlogon lock desktop, OpenInputDesktop returns ACCESS_DENIED.
        return true;
    };
    let mut buf = [0u16; 64];
    let mut needed = 0u32;
    let ok = unsafe {
        GetUserObjectInformationW(
            HANDLE(hdesk.0),
            UOI_NAME,
            Some(buf.as_mut_ptr().cast()),
            (buf.len() * size_of::<u16>()) as u32,
            Some(&mut needed),
        )
    };
    let _ = unsafe { CloseDesktop(hdesk) };
    if ok.is_err() {
        return false;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let name = String::from_utf16_lossy(&buf[..len]);
    !name.eq_ignore_ascii_case("Default")
}

fn battery_status() -> (bool, Option<u8>) {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return (true, None);
    }
    let on_power = status.ACLineStatus != 0;
    let no_battery = (status.BatteryFlag & 128) != 0 || status.BatteryLifePercent == 255;
    let battery = (!no_battery).then_some(status.BatteryLifePercent.min(100));
    (on_power, battery)
}

pub(crate) fn observe(watched_apps: &[String]) -> Result<Conditions, String> {
    let (on_power, battery) = battery_status();
    let external = monitor_count() > 1;
    let app_running = if watched_apps.is_empty() {
        false
    } else {
        let running = apps::running();
        watched_apps.iter().any(|target| {
            let needle = target.trim().to_ascii_lowercase();
            if needle.is_empty() {
                return false;
            }
            running.iter().any(|b| {
                b.id.to_ascii_lowercase() == needle
                    || b.name.to_ascii_lowercase() == needle
                    || b.path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case(&needle))
                    || b.path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case(&needle))
            })
        })
    };
    Ok(Conditions {
        on_power,
        battery,
        external,
        app_running,
        locked: session_locked(),
        lid_closed: false,
        thermal: 0,
        competing: false,
    })
}

pub(crate) fn move_pointer() -> Result<(), String> {
    let inputs = [
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 1,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: -1,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent != inputs.len() as u32 {
        return Err("Windows rejected the pointer nudge".into());
    }
    Ok(())
}

// ── Native locale-independent `powrprof` power-plan helpers ─────────────────

fn format_guid(guid: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7],
    )
}

fn parse_guid(raw: &str) -> Result<GUID, String> {
    let trimmed = raw.trim().trim_matches(['{', '}']);
    GUID::try_from(trimmed).map_err(|_| format!("Invalid Windows power scheme GUID: {raw}"))
}

fn active_power_scheme() -> Result<GUID, String> {
    let mut ptr: *mut GUID = ptr::null_mut();
    let err = unsafe { PowerGetActiveScheme(None, &mut ptr) };
    if err != ERROR_SUCCESS || ptr.is_null() {
        return Err(format!(
            "Could not read active Windows power scheme ({:?})",
            err
        ));
    }
    // SAFETY: `PowerGetActiveScheme` allocates a valid `GUID` via `LocalAlloc`.
    let guid = unsafe { *ptr };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(ptr.cast::<c_void>())));
    }
    Ok(guid)
}

fn read_ac_dc_value_indices(
    scheme: &GUID,
    subgroup: &GUID,
    setting: &GUID,
) -> (Option<u32>, Option<u32>) {
    let mut ac_val = 0u32;
    let ac = if unsafe {
        PowerReadACValueIndex(
            None,
            Some(scheme as *const GUID),
            Some(subgroup as *const GUID),
            Some(setting as *const GUID),
            &mut ac_val,
        )
    } == ERROR_SUCCESS
    {
        Some(ac_val)
    } else {
        None
    };

    let mut dc_val = 0u32;
    let dc = if unsafe {
        PowerReadDCValueIndex(
            None,
            Some(scheme as *const GUID),
            Some(subgroup as *const GUID),
            Some(setting as *const GUID),
            &mut dc_val,
        )
    } == ERROR_SUCCESS.0
    {
        Some(dc_val)
    } else {
        None
    };

    (ac, dc)
}

fn format_display_warning(ac: Option<u32>, dc: Option<u32>, has_battery: bool) -> Option<String> {
    let ac_never = ac == Some(0);
    let dc_never = has_battery && dc == Some(0);
    let source = match (dc_never, ac_never) {
        (true, true) => "on battery or when plugged in",
        (true, false) => "on battery",
        (false, true) => "when plugged in",
        (false, false) => return None,
    };
    Some(format!(
        "Windows never turns the screen off {source}. Set a time in Power & Battery settings."
    ))
}

pub(crate) fn display_warning() -> Option<String> {
    let scheme = active_power_scheme().ok()?;
    let (ac, dc) =
        read_ac_dc_value_indices(&scheme, &GUID_VIDEO_SUBGROUP, &GUID_VIDEO_POWERDOWN_TIMEOUT);
    let (_, battery) = battery_status();
    format_display_warning(ac, dc, battery.is_some())
}

fn query_lid_state() -> Result<(GUID, u32, u32), String> {
    let scheme = active_power_scheme()?;
    let (Some(ac), Some(dc)) =
        read_ac_dc_value_indices(&scheme, &GUID_SYSTEM_BUTTON_SUBGROUP, &GUID_LIDCLOSE_ACTION)
    else {
        return Err("This PC has no configurable lid-close power action".into());
    };
    Ok((scheme, ac, dc))
}

fn set_lid_action(scheme: &GUID, ac: u32, dc: u32) -> Result<(), String> {
    let err_ac = unsafe {
        PowerWriteACValueIndex(
            None,
            scheme as *const GUID,
            Some(&GUID_SYSTEM_BUTTON_SUBGROUP as *const GUID),
            Some(&GUID_LIDCLOSE_ACTION as *const GUID),
            ac,
        )
    };
    if err_ac != ERROR_SUCCESS {
        return Err(format!(
            "Could not update AC lid-close power setting ({:?})",
            err_ac
        ));
    }
    let err_dc = unsafe {
        PowerWriteDCValueIndex(
            None,
            scheme as *const GUID,
            Some(&GUID_SYSTEM_BUTTON_SUBGROUP as *const GUID),
            Some(&GUID_LIDCLOSE_ACTION as *const GUID),
            dc,
        )
    };
    if err_dc != ERROR_SUCCESS.0 {
        return Err(format!(
            "Could not update DC lid-close power setting ({err_dc})"
        ));
    }
    let err_apply = unsafe { PowerSetActiveScheme(None, Some(scheme as *const GUID)) };
    if err_apply != ERROR_SUCCESS {
        return Err(format!(
            "Could not apply active Windows power scheme ({:?})",
            err_apply
        ));
    }
    Ok(())
}

pub(crate) fn lid_ready() -> bool {
    query_lid_state().is_ok()
}

pub(crate) fn setup_lid() -> Result<(), String> {
    query_lid_state().map(|_| ())
}

pub(crate) fn recover_lid(data: &Path) -> Result<bool, String> {
    let path = data.join(LID_JOURNAL_FILE);
    if !path.exists() {
        return Ok(false);
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("Could not read lid journal: {e}"))?;
    let (scheme_str, ac, dc): (String, u32, u32) =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid lid journal: {e}"))?;
    let scheme = parse_guid(&scheme_str)?;
    set_lid_action(&scheme, ac, dc)?;
    let _ = fs::remove_file(&path);
    Ok(true)
}

struct WindowsLidSession {
    journal: PathBuf,
    scheme: GUID,
    ac: u32,
    dc: u32,
    restored: bool,
}

impl LidSession for WindowsLidSession {
    fn update(&mut self, _closed: bool, _external: bool, _darken: bool) -> Result<(), String> {
        Ok(())
    }

    fn restore(&mut self) -> Result<(), String> {
        if self.restored {
            return Ok(());
        }
        set_lid_action(&self.scheme, self.ac, self.dc)?;
        let _ = fs::remove_file(&self.journal);
        self.restored = true;
        Ok(())
    }
}

impl Drop for WindowsLidSession {
    fn drop(&mut self) {
        if !self.restored {
            let _ = self.restore();
        }
    }
}

pub(crate) fn enable_lid(data: &Path) -> Result<Box<dyn LidSession>, String> {
    let (scheme, ac, dc) = query_lid_state()?;
    let scheme_str = format_guid(&scheme);
    let journal = data.join(LID_JOURNAL_FILE);
    let payload = serde_json::to_string(&(&scheme_str, ac, dc)).map_err(|e| e.to_string())?;
    if let Some(parent) = journal.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&journal, payload).map_err(|e| format!("Could not save lid restore state: {e}"))?;
    if let Err(err) = set_lid_action(&scheme, 0, 0) {
        let _ = set_lid_action(&scheme, ac, dc);
        let _ = fs::remove_file(&journal);
        return Err(err);
    }
    Ok(Box::new(WindowsLidSession {
        journal,
        scheme,
        ac,
        dc,
        restored: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_power_scheme_guids_and_formats_display_warnings() {
        let sample = "381b4222-f694-41f0-9685-ff5bb260df2e";
        let guid = parse_guid(sample).expect("parse GUID");
        assert_eq!(format_guid(&guid), sample);
        assert_eq!(parse_guid(&format!("{{{sample}}}")).unwrap(), guid);
        assert!(parse_guid("not-a-guid").is_err());

        assert_eq!(
            format_display_warning(Some(0), Some(180), true).as_deref(),
            Some(
                "Windows never turns the screen off when plugged in. Set a time in Power & Battery settings."
            )
        );
        assert_eq!(format_display_warning(Some(300), Some(0), false), None);
        assert!(
            format_display_warning(Some(0), Some(0), true)
                .unwrap()
                .contains("on battery or when plugged in")
        );
    }

    #[test]
    fn creates_and_releases_real_windows_power_request_and_reads_active_scheme() {
        let _system = assert_awake(false).expect("system power request");
        let _both = assert_awake(true).expect("system+display power request");
        let cond = observe(&[]).expect("observe conditions");
        assert!(cond.battery.is_none_or(|b| b <= 100));
        let scheme = active_power_scheme().expect("active Windows power scheme");
        assert_eq!(format_guid(&scheme).len(), 36);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(recover_lid(dir.path()).unwrap(), false);
    }
}
