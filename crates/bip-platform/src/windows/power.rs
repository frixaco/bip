//! Windows Keep Awake (`PowerCreateRequest` + `GetSystemPowerStatus` + `EnumDisplayMonitors`)
//! and Closed-Lid power-plan control (`powercfg` `SUB_BUTTONS LIDACTION` with crash-safe journal).

use super::{apps, focus::wide};
use crate::{
    lid::LidSession,
    power::Conditions,
};
use std::{
    ffi::c_void,
    fs,
    mem::size_of,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
        System::{
            Power::{
                GetSystemPowerStatus, PowerClearRequest, PowerCreateRequest,
                PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetRequest,
                SYSTEM_POWER_STATUS,
            },
            StationsAndDesktops::{
                CloseDesktop, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop,
                UOI_NAME,
            },
            SystemServices::POWER_REQUEST_CONTEXT_VERSION,
            Threading::{
                POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
            },
        },
        UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput,
        },
    },
    core::{BOOL, PWSTR},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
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
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn count_cb(
        _: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let counter = unsafe { &*(data.0 as *const AtomicUsize) };
        counter.fetch_add(1, Ordering::Relaxed);
        BOOL(1)
    }
    COUNT.store(0, Ordering::Relaxed);
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(count_cb),
            LPARAM(&raw const COUNT as isize),
        )
    };
    COUNT.load(Ordering::Relaxed)
}

fn session_locked() -> bool {
    let desktop = unsafe {
        OpenInputDesktop(
            Default::default(),
            false,
            windows::Win32::System::StationsAndDesktops::DESKTOP_ACCESS_FLAGS(DESKTOP_READOBJECTS.0),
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

fn powercfg(args: &[&str]) -> Result<String, String> {
    let out = Command::new("powercfg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Could not run powercfg: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("powercfg exited with {}", out.status)
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn parse_scheme_guid(text: &str) -> Option<String> {
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once("GUID:") {
            let guid = rest.split_whitespace().next()?;
            if guid.len() >= 32
                && guid
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || c == '-')
            {
                return Some(guid.to_owned());
            }
        }
    }
    None
}

fn parse_power_indices(text: &str) -> (Option<u32>, Option<u32>) {
    let mut ac = None;
    let mut dc = None;
    for line in text.lines().map(str::trim) {
        if let Some(hex) = line.strip_prefix("Current AC Power Setting Index:") {
            ac = u32::from_str_radix(hex.trim().trim_start_matches("0x"), 16).ok();
        } else if let Some(hex) = line.strip_prefix("Current DC Power Setting Index:") {
            dc = u32::from_str_radix(hex.trim().trim_start_matches("0x"), 16).ok();
        }
    }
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
    let out = powercfg(&["/query", "SCHEME_CURRENT", "SUB_VIDEO", "VIDEOIDLE"]).ok()?;
    let (ac, dc) = parse_power_indices(&out);
    let (_, battery) = battery_status();
    format_display_warning(ac, dc, battery.is_some())
}

fn query_lid_state() -> Result<(String, u32, u32), String> {
    let scheme_out = powercfg(&["/getactivescheme"])?;
    let scheme = parse_scheme_guid(&scheme_out)
        .ok_or_else(|| "Could not read active Windows power scheme".to_owned())?;
    let lid_out = powercfg(&["/query", &scheme, "SUB_BUTTONS", "LIDACTION"])?;
    let (Some(ac), Some(dc)) = parse_power_indices(&lid_out) else {
        return Err("This PC has no configurable lid-close power action".into());
    };
    Ok((scheme, ac, dc))
}

fn set_lid_action(scheme: &str, ac: u32, dc: u32) -> Result<(), String> {
    let ac_s = ac.to_string();
    let dc_s = dc.to_string();
    powercfg(&["/setacvalueindex", scheme, "SUB_BUTTONS", "LIDACTION", &ac_s])?;
    powercfg(&["/setdcvalueindex", scheme, "SUB_BUTTONS", "LIDACTION", &dc_s])?;
    powercfg(&["/setactive", scheme])?;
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
    let (scheme, ac, dc): (String, u32, u32) =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid lid journal: {e}"))?;
    set_lid_action(&scheme, ac, dc)?;
    let _ = fs::remove_file(&path);
    Ok(true)
}

struct WindowsLidSession {
    journal: PathBuf,
    scheme: String,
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
    let journal = data.join(LID_JOURNAL_FILE);
    let payload = serde_json::to_string(&(&scheme, ac, dc)).map_err(|e| e.to_string())?;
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
    fn parses_powercfg_scheme_and_display_warnings() {
        let sample = "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)\n\
            Current AC Power Setting Index: 0x00000000\n\
            Current DC Power Setting Index: 0x000000b4\n";
        assert_eq!(
            parse_scheme_guid(sample).as_deref(),
            Some("381b4222-f694-41f0-9685-ff5bb260df2e")
        );
        assert_eq!(parse_power_indices(sample), (Some(0), Some(180)));
        assert_eq!(
            format_display_warning(Some(0), Some(180), true).as_deref(),
            Some("Windows never turns the screen off when plugged in. Set a time in Power & Battery settings.")
        );
        assert_eq!(
            format_display_warning(Some(300), Some(0), false),
            None
        );
        assert!(
            format_display_warning(Some(0), Some(0), true)
                .unwrap()
                .contains("on battery or when plugged in")
        );
    }

    #[test]
    fn creates_and_releases_real_windows_power_request() {
        let _system = assert_awake(false).expect("system power request");
        let _both = assert_awake(true).expect("system+display power request");
        let cond = observe(&[]).expect("observe conditions");
        assert!(cond.battery.is_none_or(|b| b <= 100));
    }
}
