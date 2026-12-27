//! Windows WASAPI Volume Mixer (master output + per-app `ISimpleAudioVolume`),
//! Headphone disconnect protection (`IMMNotificationClient`), and WinRT SMTC Now Playing.

use super::{
    apps, focus, processes,
    win_util::{ComGuard, pwstr_to_string_and_free, wide, with_mta},
};
use crate::audio::{Endpoint, Output, Outputs, Process as AudioProcess, Speakers, Stream};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::c_void,
    path::Path,
    ptr,
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        mpsc::{self, SyncSender},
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
        Foundation::{PROPERTYKEY, S_OK},
        Media::Audio::{
            AudioSessionState, AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE,
            DEVICE_STATE_ACTIVE, EDataFlow, ERole, EndpointFormFactor, Headphones, Headset,
            IAudioClient, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
            IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
            ISimpleAudioVolume, LineLevel, MMDeviceEnumerator, PKEY_AudioEndpoint_FormFactor,
            Speakers as FormSpeakers, eCommunications, eConsole, eMultimedia, eRender,
            Endpoints::IAudioEndpointVolume,
        },
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ},
            Threading::GetCurrentProcessId,
        },
    },
    core::{GUID, HRESULT, Interface, PCWSTR},
};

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

fn device_id_string(device: &IMMDevice) -> Result<String, String> {
    let raw =
        unsafe { device.GetId() }.map_err(|e| format!("Could not read audio device id: {e}"))?;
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

fn device_sample_rate(device: &IMMDevice) -> f64 {
    let Ok(client): Result<IAudioClient, _> = (unsafe { device.Activate(CLSCTX_ALL, None) }) else {
        return 48_000.0;
    };
    let Ok(fmt_ptr) = (unsafe { client.GetMixFormat() }) else {
        return 48_000.0;
    };
    if fmt_ptr.is_null() {
        return 48_000.0;
    }
    // SAFETY: `fmt_ptr` is a valid CoTaskMem-allocated `WAVEFORMATEX`; copy value before freeing.
    let wf = unsafe { *fmt_ptr };
    unsafe { CoTaskMemFree(Some(fmt_ptr.cast::<c_void>())) };
    let rate = wf.nSamplesPerSec;
    if rate > 0 {
        f64::from(rate)
    } else {
        48_000.0
    }
}

pub(crate) fn outputs() -> Result<Outputs, String> {
    with_mta(|| {
        let en = enumerator()?;
        let default_dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }.ok();
        let default_str = default_dev.as_ref().and_then(|d| device_id_string(d).ok());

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
            let rate = device_sample_rate(&dev);
            devices.push(Output {
                id: id_for_endpoint(&ep_id),
                name,
                bluetooth,
                rate,
                mixable: true,
            });
        }

        let selected = default_str
            .as_deref()
            .map(id_for_endpoint)
            .filter(|id| devices.iter().any(|d| d.id == *id));
        let (volume, muted, can_set_volume, can_mute) =
            match default_dev.as_ref().and_then(read_endpoint_volume) {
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
    })
}

fn open_device_by_id(en: &IMMDeviceEnumerator, id: u32) -> Result<IMMDevice, String> {
    let ep_str = endpoint_for_id(id).ok_or("Audio output unavailable")?;
    let w = wide(&ep_str);
    unsafe { en.GetDevice(PCWSTR(w.as_ptr())) }.map_err(|_| "Audio output unavailable".into())
}

pub(crate) fn set_volume(id: u32, percent: u16) -> Result<(), String> {
    if percent > 100 {
        return Err("Master volume must be 0–100%".into());
    }
    with_mta(|| {
        let en = enumerator()?;
        let dev = open_device_by_id(&en, id)?;
        let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None) }
            .map_err(|e| format!("Master volume unavailable: {e}"))?;
        unsafe { vol.SetMasterVolumeLevelScalar(f32::from(percent) / 100.0, ptr::null()) }
            .map_err(|e| format!("Could not set master volume: {e}"))
    })
}

pub(crate) fn set_muted(id: u32, muted: bool) -> Result<(), String> {
    with_mta(|| {
        let en = enumerator()?;
        let dev = open_device_by_id(&en, id)?;
        let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None) }
            .map_err(|e| format!("Master mute unavailable: {e}"))?;
        unsafe { vol.SetMute(muted, ptr::null()) }
            .map_err(|e| format!("Could not set master mute: {e}"))
    })
}

// Undocumented Windows COM interface `IPolicyConfig` (ABI-frozen since Vista/Win7,
// used across Windows 10/11 to switch the default audio render endpoint).
const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xF8679F50_850A_41CF_9C72_430F290290C8);

#[repr(C)]
struct PolicyConfigVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _unused: [usize; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
}

#[repr(C)]
struct PolicyConfigObj {
    vtbl: *const PolicyConfigVtbl,
}

/// RAII wrapper ensuring `IPolicyConfig::Release` is always invoked even on error or unwind.
struct PolicyConfigGuard(*mut PolicyConfigObj);

impl PolicyConfigGuard {
    unsafe fn set_default_endpoint(&self, endpoint: PCWSTR, role: ERole) -> HRESULT {
        let vtbl = unsafe { &*(*self.0).vtbl };
        unsafe { (vtbl.set_default_endpoint)(self.0.cast::<c_void>(), endpoint, role) }
    }
}

impl Drop for PolicyConfigGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was acquired via `QueryInterface(IID_POLICY_CONFIG)` and owned exclusively.
            unsafe {
                let vtbl = &*(*self.0).vtbl;
                (vtbl.release)(self.0.cast::<c_void>());
            }
        }
    }
}

pub(crate) fn set_output(id: u32) -> Result<(), String> {
    let ep_str = endpoint_for_id(id).ok_or("Audio output unavailable")?;
    with_mta(move || {
        let w = wide(&ep_str);
        unsafe {
            let mut raw: *mut c_void = ptr::null_mut();
            let hr = CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL).and_then(
                |unk: windows::core::IUnknown| {
                    let hr = (unk.vtable().QueryInterface)(
                        unk.as_raw(),
                        &IID_POLICY_CONFIG,
                        &mut raw,
                    );
                    hr.ok()
                },
            );
            if hr.is_err() || raw.is_null() {
                return Err("Could not switch Windows audio output device".into());
            }
            let guard = PolicyConfigGuard(raw as *mut PolicyConfigObj);
            let mut result = Ok(());
            for role in [eConsole, eMultimedia, eCommunications] {
                let set_hr = guard.set_default_endpoint(PCWSTR(w.as_ptr()), role);
                if set_hr.is_err() {
                    result = Err(format!("Could not set default audio output ({set_hr})"));
                }
            }
            result
        }
    })
}

fn process_identity(pid: u32) -> Option<String> {
    let start = processes::process_start_time(pid)?;
    Some(format!("{pid}:{start}"))
}

fn friendly_app_name(pid: u32, session_display: Option<String>) -> (String, String) {
    let exe_path = focus::process_image_path(pid);
    let bundle = exe_path
        .as_deref()
        .and_then(|p| Path::new(p).file_stem())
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
    with_mta(|| {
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
    })
}

pub(crate) fn alive(app: &AudioProcess) -> bool {
    if app.pid <= 0 {
        return false;
    }
    process_identity(app.pid as u32).as_deref() == Some(app.id.as_str())
}

fn apply_session_volume(endpoint_id: &str, pid: u32, percent: u16) -> Result<bool, String> {
    let endpoint_owned = endpoint_id.to_owned();
    with_mta(move || {
        let en = enumerator()?;
        let w = wide(&endpoint_owned);
        let dev = unsafe { en.GetDevice(PCWSTR(w.as_ptr())) }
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
            unsafe { vol.SetMute(muted, ptr::null()) }
                .map_err(|e| format!("Could not mute app audio session: {e}"))?;
            if !muted {
                unsafe { vol.SetMasterVolume(scalar, ptr::null()) }
                    .map_err(|e| format!("Could not set app audio volume: {e}"))?;
            }
            matched = true;
        }
        Ok(matched)
    })
}

struct WasapiStream {
    endpoint_id: String,
    pid: u32,
    identity: String,
}

impl Stream for WasapiStream {
    fn set_volume(&self, percent: u16) {
        if process_identity(self.pid).as_deref() == Some(self.identity.as_str()) {
            let _ = apply_session_volume(&self.endpoint_id, self.pid, percent);
        }
    }

    fn healthy(&mut self) -> bool {
        process_identity(self.pid).as_deref() == Some(self.identity.as_str())
    }
}

impl Drop for WasapiStream {
    fn drop(&mut self) {
        // Restore unity volume & unmute only if the exact same process instance is still alive,
        // preventing recycled PIDs from being blasted to 100%.
        if self.healthy() {
            let _ = apply_session_volume(&self.endpoint_id, self.pid, 100);
        }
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

// ── Headphone Disconnect Protection (IMMNotificationClient) ─────────────────

#[windows_core::implement(IMMNotificationClient)]
struct EndpointNotifier {
    changed: SyncSender<()>,
}

impl IMMNotificationClient_Impl for EndpointNotifier_Impl {
    fn OnDeviceStateChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _dwnewstate: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        let _ = self.changed.try_send(());
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _pwstrdefaultdeviceid: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eRender && (role == eConsole || role == eMultimedia) {
            let _ = self.changed.try_send(());
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

struct NotificationGuard {
    shutdown: Arc<(Mutex<bool>, Condvar)>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for NotificationGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shutdown;
        {
            let mut stopped = lock.lock().unwrap_or_else(|e| e.into_inner());
            *stopped = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

pub(crate) fn listen_headphones(changed: SyncSender<()>) -> Result<Box<dyn Send>, String> {
    let shutdown = Arc::new((Mutex::new(false), Condvar::new()));
    let worker_shutdown = shutdown.clone();
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

    let worker = thread::Builder::new()
        .name("win-headphones".into())
        .spawn(move || {
            let _com = match ComGuard::mta() {
                Ok(g) => g,
                Err(hr) => {
                    let _ = ready_tx.send(Err(format!("COM MTA init failed: {hr}")));
                    return;
                }
            };
            let en = match enumerator() {
                Ok(e) => e,
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                    return;
                }
            };
            let client: IMMNotificationClient = EndpointNotifier { changed }.into();
            if let Err(err) = unsafe { en.RegisterEndpointNotificationCallback(&client) } {
                let _ = ready_tx.send(Err(format!(
                    "Could not register WASAPI endpoint notifications: {err}"
                )));
                return;
            }
            let _ = ready_tx.send(Ok(()));

            let (lock, cvar) = &*worker_shutdown;
            let mut stopped = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*stopped {
                stopped = cvar.wait(stopped).unwrap_or_else(|e| e.into_inner());
            }

            let _ = unsafe { en.UnregisterEndpointNotificationCallback(&client) };
        })
        .map_err(|e| e.to_string())?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(Box::new(NotificationGuard {
            shutdown,
            worker: Some(worker),
        })),
        Ok(Err(err)) => {
            let _ = worker.join();
            Err(err)
        }
        Err(_) => {
            let _ = worker.join();
            Err("Headphone listener thread exited unexpectedly".into())
        }
    }
}

fn classify_device(dev: &IMMDevice) -> Result<Endpoint, String> {
    let form = prop_u32(dev, &PKEY_AudioEndpoint_FormFactor).map(|v| EndpointFormFactor(v as i32));
    match form {
        Some(f) if f == Headphones || f == Headset => Ok(Endpoint::Headphones),
        Some(f) if f == FormSpeakers || f == LineLevel => {
            let uid = device_id_string(dev)?;
            let (volume, muted) =
                read_endpoint_volume(dev).ok_or("Cannot safely mute this output")?;
            Ok(Endpoint::Speakers(Speakers { uid, volume, muted }))
        }
        _ => Ok(Endpoint::Other),
    }
}

pub(crate) fn endpoint() -> Result<Endpoint, String> {
    with_mta(|| {
        let en = enumerator()?;
        let dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|_| "No default audio output".to_owned())?;
        classify_device(&dev)
    })
}

/// Atomically verify and mute/unmute the same `IMMDevice` handle (eliminating TOCTOU races).
pub(crate) fn set_speaker_mute(expected: &Speakers, mute: bool) -> Result<(), String> {
    let expected = expected.clone();
    with_mta(move || {
        let en = enumerator()?;
        let dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|_| "No default audio output".to_owned())?;
        let current = classify_device(&dev)?;
        if current != Endpoint::Speakers(expected) {
            return Err("Speaker output or level changed".into());
        }
        let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None) }
            .map_err(|e| format!("Speaker mute unavailable: {e}"))?;
        unsafe { vol.SetMute(mute, ptr::null()) }
            .map_err(|e| format!("Could not change speaker mute: {e}"))
    })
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

// ── WinRT SMTC Now Playing (always executed on an MTA apartment) ────────────

pub(crate) fn media() -> Result<Value, String> {
    with_mta(|| {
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
    })
}

pub(crate) fn control(action: &str) -> Result<(), String> {
    if !matches!(action, "play" | "pause" | "next" | "previous" | "open") {
        return Err("Unknown media action".into());
    }
    let action_owned = action.to_owned();
    let open_aumid = with_mta(move || -> Result<Option<String>, String> {
        let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .map_err(|_| "Now Playing is unavailable".to_owned())?
            .join()
            .map_err(|_| "Now Playing is unavailable".to_owned())?;
        let session = mgr
            .GetCurrentSession()
            .map_err(|_| "No current player".to_owned())?;
        if action_owned == "open" {
            let aumid = session
                .SourceAppUserModelId()
                .map(|s| s.to_string())
                .unwrap_or_default();
            if aumid.is_empty() {
                return Err("Player app unavailable".into());
            }
            return Ok(Some(aumid));
        }
        let accepted = match action_owned.as_str() {
            "play" => session.TryPlayAsync().and_then(|op| op.join()).unwrap_or(false),
            "pause" => session
                .TryPauseAsync()
                .and_then(|op| op.join())
                .unwrap_or(false),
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
            Ok(None)
        } else {
            Err("The player did not accept the command".into())
        }
    })?;
    if let Some(aumid) = open_aumid {
        return apps::open_target(&format!(r"shell:AppsFolder\{aumid}"), false);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_id_mapping_is_stable_and_nonzero() {
        let ep = "{0.0.0.00000000}.{test-endpoint-id}";
        let id1 = id_for_endpoint(ep);
        let id2 = id_for_endpoint(ep);
        assert_ne!(id1, 0);
        assert_eq!(id1, id2);
        assert_eq!(endpoint_for_id(id1).as_deref(), Some(ep));
    }

    #[test]
    fn validates_volume_bounds_and_unknown_media_actions() {
        assert!(set_volume(1, 101).is_err());
        assert!(control("rewind-invalid").is_err());
        let dummy_proc = AudioProcess {
            id: "0:0".into(),
            pid: 0,
            name: "test".into(),
            bundle: "test".into(),
            playing: false,
            objects: vec![],
            mixable: true,
        };
        let dummy_out = Output {
            id: 1,
            name: "Speakers".into(),
            bluetooth: false,
            rate: 48_000.0,
            mixable: true,
        };
        assert!(start(&dummy_proc, &dummy_out, 101).is_err());
        assert!(start(&dummy_proc, &dummy_out, 50).is_err());
    }

    #[test]
    fn enumerates_wasapi_outputs_sessions_and_endpoint_notifications() {
        let out = outputs().expect("WASAPI outputs()");
        if let Some(sel) = out.selected {
            assert!(out.devices.iter().any(|d| d.id == sel));
            assert!(out.volume.is_some_and(|v| v <= 100));
        }
        for dev in &out.devices {
            assert!(dev.rate > 0.0 && dev.rate.is_finite());
        }
        let procs = processes_list().expect("WASAPI processes_list()");
        for proc in &procs {
            assert!(!proc.id.is_empty());
            assert!(proc.pid > 0);
        }
        match endpoint() {
            Ok(Endpoint::Speakers(s)) => {
                assert!(!s.uid.is_empty());
                assert!(s.volume.is_finite() && (0.0..=1.0).contains(&s.volume));
            }
            Ok(Endpoint::Headphones | Endpoint::Other) => {}
            Err(msg) => assert!(!msg.is_empty()),
        }
        // Verify IMMNotificationClient registration and clean shutdown/join on drop.
        let (tx, _rx) = mpsc::sync_channel(4);
        let guard = listen_headphones(tx).expect("register IMMNotificationClient");
        drop(guard);
    }
}
