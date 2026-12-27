//! Windows WASAPI Volume Mixer (master output + per-app `ISimpleAudioVolume`),
//! Headphone disconnect protection, and WinRT SMTC Now Playing.

use super::{apps, focus, processes};
use crate::audio::{Endpoint, Output, Outputs, Process as AudioProcess, Speakers, Stream};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::c_void,
    path::Path,
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::Duration,
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    },
    Win32::{
        Devices::FunctionDiscovery::{PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName},
        Foundation::{PROPERTYKEY, S_FALSE, S_OK},
        Media::Audio::{
            AudioSessionState, AudioSessionStateActive, AudioSessionStateExpired,
            DEVICE_STATE_ACTIVE, ERole, EndpointFormFactor, Headphones, Headset,
            IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
            ISimpleAudioVolume, LineLevel, MMDeviceEnumerator, PKEY_AudioEndpoint_FormFactor,
            Speakers as FormSpeakers, eCommunications, eConsole, eMultimedia, eRender,
            Endpoints::IAudioEndpointVolume,
        },
        System::{
            Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                CoUninitialize, STGM_READ,
            },
            Threading::GetCurrentProcessId,
        },
    },
    core::{GUID, HRESULT, Interface, PCWSTR, PWSTR},
};

struct ComGuard(bool);

impl ComGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_OK / S_FALSE need matching CoUninitialize; RPC_E_CHANGED_MODE means thread is already STA.
        Self(hr == S_OK || hr == S_FALSE)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

// Stable mapping between WASAPI endpoint ID strings and non-zero u32 IDs for the mixer UI.
struct DeviceIds {
    to_id: HashMap<String, u32>,
    to_str: HashMap<u32, String>,
}

fn device_ids() -> &'static Mutex<DeviceIds> {
    static IDS: OnceLock<Mutex<DeviceIds>> = OnceLock::new();
    IDS.get_or_init(|| {
        Mutex::new(DeviceIds {
            to_id: HashMap::new(),
            to_str: HashMap::new(),
        })
    })
}

fn id_for_endpoint(endpoint: &str) -> u32 {
    let mut map = device_ids().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&existing) = map.to_id.get(endpoint) {
        return existing;
    }
    let mut hash: u32 = 2166136261;
    for b in endpoint.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    if hash == 0 {
        hash = 1;
    }
    while map.to_str.contains_key(&hash) {
        hash = hash.wrapping_add(1).max(1);
    }
    map.to_id.insert(endpoint.to_owned(), hash);
    map.to_str.insert(hash, endpoint.to_owned());
    hash
}

fn endpoint_for_id(id: u32) -> Option<String> {
    device_ids()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .to_str
        .get(&id)
        .cloned()
}

fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(|e| format!("WASAPI enumerator unavailable: {e}"))
}

fn pwstr_to_string_and_free(ptr: PWSTR) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let text = unsafe { ptr.to_string().ok() };
    unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
    text
}

fn device_id_string(device: &IMMDevice) -> Result<String, String> {
    let raw = unsafe { device.GetId() }.map_err(|e| format!("Could not read audio device id: {e}"))?;
    pwstr_to_string_and_free(raw).ok_or_else(|| "Empty audio device id".into())
}

fn prop_string(device: &IMMDevice, key: &PROPERTYKEY) -> Option<String> {
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    let val = unsafe { store.GetValue(key) }.ok()?;
    let text = val.to_string();
    (!text.is_empty()).then_some(text)
}

fn prop_u32(device: &IMMDevice, key: &PROPERTYKEY) -> Option<u32> {
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    let val = unsafe { store.GetValue(key) }.ok()?;
    u32::try_from(&val).ok()
}

fn is_bluetooth_device(device: &IMMDevice, friendly: &str) -> bool {
    if let Some(enumerator_name) = prop_string(device, &PKEY_Device_EnumeratorName) {
        let upper = enumerator_name.to_ascii_uppercase();
        if upper.contains("BTH") {
            return true;
        }
    }
    let lower = friendly.to_ascii_lowercase();
    lower.contains("bluetooth") || lower.contains("hands-free")
}

fn read_endpoint_volume(device: &IMMDevice) -> Option<(f32, bool)> {
    let vol: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }.ok()?;
    let level = unsafe { vol.GetMasterVolumeLevelScalar() }.ok()?;
    let muted = unsafe { vol.GetMute() }.ok()?.as_bool();
    Some((level.clamp(0.0, 1.0), muted))
}

pub(crate) fn outputs() -> Result<Outputs, String> {
    let _com = ComGuard::init();
    let en = enumerator()?;
    let default_dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }.ok();
    let default_str = default_dev
        .as_ref()
        .and_then(|d| device_id_string(d).ok());

    let collection = unsafe { en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }
        .map_err(|e| format!("Could not list audio outputs: {e}"))?;
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    let mut devices = Vec::with_capacity(count as usize);
    for i in 0..count {
        let Ok(dev) = (unsafe { collection.Item(i) }) else {
            continue;
        };
        let Ok(ep_id) = device_id_string(&dev) else {
            continue;
        };
        let name = prop_string(&dev, &PKEY_Device_FriendlyName)
            .unwrap_or_else(|| "Audio Output".to_owned());
        let bluetooth = is_bluetooth_device(&dev, &name);
        devices.push(Output {
            id: id_for_endpoint(&ep_id),
            name,
            bluetooth,
            rate: 48_000.0,
            mixable: true,
        });
    }

    let selected = default_str
        .as_deref()
        .map(id_for_endpoint)
        .filter(|id| devices.iter().any(|d| d.id == *id));
    let (volume, muted, can_set_volume, can_mute) = match default_dev
        .as_ref()
        .and_then(read_endpoint_volume)
    {
        Some((level, is_muted)) => (
            Some((level * 100.0).round() as u16),
            Some(is_muted),
            true,
            true,
        ),
        None => (None, None, false, false),
    };

    Ok(Outputs {
        devices,
        selected,
        volume,
        can_set_volume,
        muted,
        can_mute,
    })
}

fn open_device_by_id(en: &IMMDeviceEnumerator, id: u32) -> Result<IMMDevice, String> {
    let ep_str = endpoint_for_id(id).ok_or("Audio output unavailable")?;
    let wide = focus::wide(&ep_str);
    unsafe { en.GetDevice(PCWSTR(wide.as_ptr())) }
        .map_err(|_| "Audio output unavailable".into())
}

pub(crate) fn set_volume(id: u32, percent: u16) -> Result<(), String> {
    if percent > 100 {
        return Err("Master volume must be 0–100%".into());
    }
    let _com = ComGuard::init();
    let en = enumerator()?;
    let dev = open_device_by_id(&en, id)?;
    let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("Master volume unavailable: {e}"))?;
    unsafe { vol.SetMasterVolumeLevelScalar(f32::from(percent) / 100.0, ptr::null()) }
        .map_err(|e| format!("Could not set master volume: {e}"))
}

pub(crate) fn set_muted(id: u32, muted: bool) -> Result<(), String> {
    let _com = ComGuard::init();
    let en = enumerator()?;
    let dev = open_device_by_id(&en, id)?;
    let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("Master mute unavailable: {e}"))?;
    unsafe { vol.SetMute(muted, ptr::null()) }
        .map_err(|e| format!("Could not set master mute: {e}"))
}

// Undocumented Windows COM interface `IPolicyConfig` (used across Windows 10/11
// to switch the default audio render endpoint).
const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xF8679F50_850A_41CF_9C72_430F290290C8);

#[repr(C)]
struct PolicyConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _unused: [usize; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
}

#[repr(C)]
struct PolicyConfigObj {
    vtbl: *const PolicyConfigVtbl,
}

pub(crate) fn set_output(id: u32) -> Result<(), String> {
    let ep_str = endpoint_for_id(id).ok_or("Audio output unavailable")?;
    let _com = ComGuard::init();
    let wide = focus::wide(&ep_str);
    unsafe {
        let mut raw: *mut c_void = ptr::null_mut();
        let hr = windows::Win32::System::Com::CoCreateInstance(
            &CLSID_POLICY_CONFIG_CLIENT,
            None,
            CLSCTX_ALL,
        )
        .and_then(|unk: windows::core::IUnknown| {
            let hr = (unk.vtable().QueryInterface)(
                unk.as_raw(),
                &IID_POLICY_CONFIG,
                &mut raw,
            );
            hr.ok()
        });
        if hr.is_err() || raw.is_null() {
            return Err("Could not switch Windows audio output device".into());
        }
        let obj = raw as *mut PolicyConfigObj;
        let vtbl = &*(*obj).vtbl;
        let mut result = Ok(());
        for role in [eConsole, eMultimedia, eCommunications] {
            let set_hr = (vtbl.set_default_endpoint)(raw, PCWSTR(wide.as_ptr()), role);
            if set_hr.is_err() {
                result = Err(format!("Could not set default audio output ({set_hr})"));
            }
        }
        (vtbl.release)(raw);
        result
    }
}

fn process_identity(pid: u32) -> Option<String> {
    let start = processes::process_start_time(pid)?;
    Some(format!("{pid}:{start}"))
}

fn friendly_app_name(pid: u32, session_display: Option<String>) -> (String, String) {
    let exe_path = focus::process_image_path(pid);
    let bundle = exe_path
        .as_deref()
        .and_then(|p| Path::new(p).file_name())
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| format!("pid-{pid}"));
    let clean_display = session_display
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && !s.starts_with('@') && !s.contains("%SystemRoot%"));
    let name = clean_display.unwrap_or_else(|| {
        exe_path
            .as_deref()
            .and_then(|p| Path::new(p).file_stem())
            .and_then(|s| s.to_str())
            .map(|stem| {
                let mut chars = stem.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                    None => stem.to_owned(),
                }
            })
            .unwrap_or_else(|| format!("Process {pid}"))
    });
    (name, bundle)
}

pub(crate) fn processes_list() -> Result<Vec<AudioProcess>, String> {
    let _com = ComGuard::init();
    let en = enumerator()?;
    let Ok(dev) = (unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }) else {
        return Ok(Vec::new());
    };
    let mgr: IAudioSessionManager2 = unsafe { dev.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("WASAPI session manager unavailable: {e}"))?;
    let session_enum = unsafe { mgr.GetSessionEnumerator() }
        .map_err(|e| format!("Could not list audio sessions: {e}"))?;
    let count = unsafe { session_enum.GetCount() }.unwrap_or(0);
    let self_pid = unsafe { GetCurrentProcessId() };

    let mut by_pid: BTreeMap<u32, AudioProcess> = BTreeMap::new();
    for i in 0..count {
        let Ok(ctrl) = (unsafe { session_enum.GetSession(i) }) else {
            continue;
        };
        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
            continue;
        };
        if unsafe { ctrl2.IsSystemSoundsSession() } == S_OK {
            continue;
        }
        let Ok(pid) = (unsafe { ctrl2.GetProcessId() }) else {
            continue;
        };
        if pid == 0 || pid == self_pid {
            continue;
        }
        let state = unsafe { ctrl.GetState() }.unwrap_or(AudioSessionState(0));
        if state == AudioSessionStateExpired {
            continue;
        }
        let playing = state == AudioSessionStateActive;
        if let Some(existing) = by_pid.get_mut(&pid) {
            existing.playing |= playing;
            continue;
        }
        let Some(id) = process_identity(pid) else {
            continue;
        };
        let display = unsafe { ctrl.GetDisplayName() }
            .ok()
            .and_then(pwstr_to_string_and_free);
        let (name, bundle) = friendly_app_name(pid, display);
        by_pid.insert(
            pid,
            AudioProcess {
                id,
                pid: pid as i32,
                name,
                bundle,
                playing,
                objects: vec![pid],
                mixable: true,
            },
        );
    }
    let mut rows: Vec<AudioProcess> = by_pid.into_values().collect();
    rows.sort_by(|a, b| {
        b.playing
            .cmp(&a.playing)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    Ok(rows)
}

pub(crate) fn alive(app: &AudioProcess) -> bool {
    if app.pid <= 0 {
        return false;
    }
    process_identity(app.pid as u32).as_deref() == Some(app.id.as_str())
}

fn apply_session_volume(endpoint_id: &str, pid: u32, percent: u16) -> Result<bool, String> {
    let _com = ComGuard::init();
    let en = enumerator()?;
    let wide = focus::wide(endpoint_id);
    let dev = unsafe { en.GetDevice(PCWSTR(wide.as_ptr())) }
        .map_err(|_| "Audio output unavailable".to_owned())?;
    let mgr: IAudioSessionManager2 = unsafe { dev.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("WASAPI session manager unavailable: {e}"))?;
    let session_enum = unsafe { mgr.GetSessionEnumerator() }
        .map_err(|e| format!("Could not list audio sessions: {e}"))?;
    let count = unsafe { session_enum.GetCount() }.unwrap_or(0);
    let clamped = percent.min(100);
    let scalar = f32::from(clamped) / 100.0;
    let muted = clamped == 0;
    let mut matched = false;
    for i in 0..count {
        let Ok(ctrl) = (unsafe { session_enum.GetSession(i) }) else {
            continue;
        };
        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
            continue;
        };
        if unsafe { ctrl2.GetProcessId() }.ok() != Some(pid) {
            continue;
        }
        let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() else {
            continue;
        };
        let _ = unsafe { vol.SetMute(muted, ptr::null()) };
        if !muted {
            let _ = unsafe { vol.SetMasterVolume(scalar, ptr::null()) };
        }
        matched = true;
    }
    Ok(matched)
}

struct WasapiStream {
    endpoint_id: String,
    pid: u32,
    identity: String,
}

impl Stream for WasapiStream {
    fn set_volume(&self, percent: u16) {
        let _ = apply_session_volume(&self.endpoint_id, self.pid, percent);
    }

    fn healthy(&mut self) -> bool {
        process_identity(self.pid).as_deref() == Some(self.identity.as_str())
    }
}

impl Drop for WasapiStream {
    fn drop(&mut self) {
        // Restore unity volume & unmute when the mixer route is reset or dropped.
        let _ = apply_session_volume(&self.endpoint_id, self.pid, 100);
    }
}

pub(crate) fn start(
    app: &AudioProcess,
    device: &Output,
    percent: u16,
) -> Result<Box<dyn Stream>, String> {
    if percent > 100 {
        return Err("App volume on Windows is 0–100%".into());
    }
    if app.pid <= 0 {
        return Err("App audio session unavailable".into());
    }
    let endpoint_id = endpoint_for_id(device.id).ok_or("Audio output unavailable")?;
    let pid = app.pid as u32;
    let matched = apply_session_volume(&endpoint_id, pid, percent)?;
    if !matched {
        return Err("No active audio session found for this app".into());
    }
    Ok(Box::new(WasapiStream {
        endpoint_id,
        pid,
        identity: app.id.clone(),
    }))
}

// ── Headphone Disconnect Protection (M5-26) ─────────────────────────────────

struct PollGuard(Arc<AtomicBool>);

impl Drop for PollGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn default_endpoint_id() -> Option<String> {
    let _com = ComGuard::init();
    let en = enumerator().ok()?;
    let dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }.ok()?;
    device_id_string(&dev).ok()
}

pub(crate) fn listen_headphones(changed: SyncSender<()>) -> Result<Box<dyn Send>, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    thread::Builder::new()
        .name("win-headphones".into())
        .spawn(move || {
            let mut last = default_endpoint_id();
            while !flag.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(300));
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                let next = default_endpoint_id();
                if next != last {
                    last = next;
                    let _ = changed.try_send(());
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Box::new(PollGuard(stop)))
}

pub(crate) fn endpoint() -> Result<Endpoint, String> {
    let _com = ComGuard::init();
    let en = enumerator()?;
    let dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(|_| "No default audio output".to_owned())?;
    let form = prop_u32(&dev, &PKEY_AudioEndpoint_FormFactor).map(|v| EndpointFormFactor(v as i32));
    match form {
        Some(f) if f == Headphones || f == Headset => Ok(Endpoint::Headphones),
        Some(f) if f == FormSpeakers || f == LineLevel => {
            let uid = device_id_string(&dev)?;
            let (volume, muted) =
                read_endpoint_volume(&dev).ok_or("Cannot safely mute this output")?;
            Ok(Endpoint::Speakers(Speakers { uid, volume, muted }))
        }
        _ => Ok(Endpoint::Other),
    }
}

pub(crate) fn set_speaker_mute(expected: &Speakers, mute: bool) -> Result<(), String> {
    let current = endpoint()?;
    if current != Endpoint::Speakers(expected.clone()) {
        return Err("Speaker output or level changed".into());
    }
    let _com = ComGuard::init();
    let en = enumerator()?;
    let dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(|_| "No default audio output".to_owned())?;
    let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("Speaker mute unavailable: {e}"))?;
    unsafe { vol.SetMute(mute, ptr::null()) }
        .map_err(|e| format!("Could not change speaker mute: {e}"))
}

pub(crate) fn pause_media() -> Result<(), String> {
    if let Ok(info) = media()
        && info.get("playing").and_then(Value::as_bool) == Some(true)
    {
        control("pause")?;
    }
    Ok(())
}

pub(crate) fn confirm_quiet() -> Result<(), String> {
    thread::sleep(Duration::from_millis(200));
    if let Ok(info) = media()
        && info.get("playing").and_then(Value::as_bool) == Some(true)
    {
        return Err("The player is still playing".into());
    }
    let active = processes_list()?.into_iter().any(|p| p.playing);
    if active {
        return Err("Audio is still active".into());
    }
    Ok(())
}

// ── WinRT SMTC Now Playing (M5-26) ──────────────────────────────────────────

pub(crate) fn media() -> Result<Value, String> {
    let _com = ComGuard::init();
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .map_err(|_| "Now Playing is unavailable".to_owned())?
        .join()
        .map_err(|_| "Now Playing is unavailable".to_owned())?;
    let session = mgr
        .GetCurrentSession()
        .map_err(|_| "No current player".to_owned())?;
    let playback = session
        .GetPlaybackInfo()
        .map_err(|_| "Playback state unavailable".to_owned())?;
    let status = playback
        .PlaybackStatus()
        .map_err(|_| "Playback state unavailable".to_owned())?;
    let playing = status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let props = session
        .TryGetMediaPropertiesAsync()
        .map_err(|_| "Media properties unavailable".to_owned())?
        .join()
        .map_err(|_| "Media properties unavailable".to_owned())?;
    let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
    let app = session
        .SourceAppUserModelId()
        .map(|s| s.to_string())
        .unwrap_or_default();
    Ok(json!({
        "title": title,
        "artist": artist,
        "playing": playing,
        "app": app,
    }))
}

pub(crate) fn control(action: &str) -> Result<(), String> {
    if !matches!(action, "play" | "pause" | "next" | "previous" | "open") {
        return Err("Unknown media action".into());
    }
    let _com = ComGuard::init();
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .map_err(|_| "Now Playing is unavailable".to_owned())?
        .join()
        .map_err(|_| "Now Playing is unavailable".to_owned())?;
    let session = mgr
        .GetCurrentSession()
        .map_err(|_| "No current player".to_owned())?;
    if action == "open" {
        let aumid = session
            .SourceAppUserModelId()
            .map(|s| s.to_string())
            .unwrap_or_default();
        if aumid.is_empty() {
            return Err("Player app unavailable".into());
        }
        return apps::open_target(&format!(r"shell:AppsFolder\{aumid}"), false);
    }
    let accepted = match action {
        "play" => session.TryPlayAsync().and_then(|op| op.join()).unwrap_or(false),
        "pause" => session.TryPauseAsync().and_then(|op| op.join()).unwrap_or(false),
        "next" => session
            .TrySkipNextAsync()
            .and_then(|op| op.join())
            .unwrap_or(false),
        "previous" => session
            .TrySkipPreviousAsync()
            .and_then(|op| op.join())
            .unwrap_or(false),
        _ => false,
    };
    if accepted {
        Ok(())
    } else {
        Err("The player did not accept the command".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_real_wasapi_outputs_and_audio_sessions() {
        let out = outputs().expect("WASAPI outputs()");
        // Even on a headless runner without speakers, outputs() must succeed cleanly.
        if let Some(sel) = out.selected {
            assert!(out.devices.iter().any(|d| d.id == sel));
            assert!(out.volume.is_some_and(|v| v <= 100));
        }
        let procs = processes_list().expect("WASAPI processes_list()");
        for proc in &procs {
            assert!(!proc.id.is_empty());
            assert!(proc.pid > 0);
        }
    }

    #[test]
    fn classifies_endpoint_and_queries_smtc_without_crashing() {
        let _ = endpoint();
        match media() {
            Ok(val) => {
                assert!(val.get("playing").and_then(Value::as_bool).is_some());
                assert!(val.get("title").and_then(Value::as_str).is_some());
            }
            Err(msg) => {
                assert!(!msg.is_empty());
            }
        }
    }
}
