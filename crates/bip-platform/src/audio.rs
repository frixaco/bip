//! Reading the HAL catalog never requests a permission or starts audio I/O.
#[cfg(target_os = "macos")]
mod dsp;
#[cfg(target_os = "macos")]
mod hal;
mod headphones;
#[cfg(target_os = "macos")]
mod processes;
#[cfg(target_os = "macos")]
mod tap;

#[cfg(target_os = "macos")]
use crate::Mac;
#[cfg(target_os = "macos")]
use hal::{Address, DEFAULT, MUTE, SYSTEM, global, input, output};
pub use headphones::{Endpoint, HeadphoneAudio, Speakers};
#[cfg(target_os = "macos")]
use objc2::{available, rc::autoreleasepool};

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub id: u32,
    pub name: String,
    pub bluetooth: bool,
    pub rate: f64,
    pub mixable: bool,
}

pub struct Outputs {
    pub devices: Vec<Output>,
    pub selected: Option<u32>,
    pub volume: Option<u16>,
    pub can_set_volume: bool,
    pub muted: Option<bool>,
    pub can_mute: bool,
}

impl Outputs {
    pub fn current(&self) -> Option<&Output> {
        self.devices.iter().find(|d| Some(d.id) == self.selected)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    /// PID and launch time, never a persistent preference or an app's name.
    pub id: String,
    pub pid: i32,
    pub name: String,
    pub bundle: String,
    pub playing: bool,
    pub objects: Vec<u32>,
    pub mixable: bool,
}

pub trait Stream: Send {
    fn set_volume(&self, percent: u16);
    fn healthy(&mut self) -> bool;
}

pub trait Audio: Send + Sync + 'static {
    fn outputs(&self) -> Result<Outputs, String>;
    fn set_output(&self, id: u32) -> Result<(), String>;
    fn set_volume(&self, id: u32, percent: u16) -> Result<(), String>;
    fn set_muted(&self, id: u32, muted: bool) -> Result<(), String>;
    fn processes(&self) -> Result<Vec<Process>, String>;
    fn alive(&self, app: &Process) -> bool;
    /// Preflight only. Never infer a grant from a successfully created tap.
    fn recording_allowed(&self) -> Result<(), String>;
    fn start(
        &self,
        app: &Process,
        device: &Output,
        percent: u16,
    ) -> Result<Box<dyn Stream>, String>;
    fn max_app_volume(&self) -> u16 {
        200
    }
    fn bluetooth_mixable(&self) -> bool {
        false
    }
}

#[cfg(target_os = "macos")]
fn device(id: u32) -> Option<Output> {
    // SAFETY: CoreAudio scalar selectors return UInt32 / Float64 values.
    if id == 0
        || unsafe { global(b"livn").read::<u32>(id) }.ok()? == 0
        || unsafe { output(b"dflt").read::<u32>(id) }.ok()? == 0
    {
        return None;
    }
    let streams = output(b"stm#").ids(id).ok()?;
    if streams.is_empty() {
        return None;
    }
    let transport = unsafe { global(b"tran").read::<u32>(id) }
        .unwrap_or_default()
        .to_be_bytes();
    let rate = unsafe { global(b"nsrt").read::<f64>(id) }.unwrap_or_default();
    // Do not guess which input belongs to a microphone on a duplex endpoint.
    let mixable = matches!(
        &transport,
        b"bltn" | b"blue" | b"blea" | b"usb " | b"hdmi" | b"dprt"
    ) && input(b"stm#").ids(id).is_ok_and(|inputs| inputs.is_empty())
        && streams.len() == 1
        && tap::stereo(streams[0], rate);
    Some(Output {
        id,
        name: global(b"lnam").string(id)?,
        rate,
        mixable,
        bluetooth: matches!(&transport, b"blue" | b"blea"),
    })
}

#[cfg(target_os = "macos")]
fn current(id: u32) -> Result<(), String> {
    // SAFETY: kAudioHardwarePropertyDefaultOutputDevice is an AudioDeviceID (u32).
    if id != 0 && unsafe { DEFAULT.read::<u32>(SYSTEM) }? == id {
        Ok(())
    } else {
        Err("The audio output changed. Refresh the mixer.".into())
    }
}

// HAL accepts some writes asynchronously. The bridge takes a fresh snapshot
// immediately afterwards, so wait for readback rather than echoing the request.
#[cfg(target_os = "macos")]
fn confirm(mut observed: impl FnMut() -> bool) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    while !observed() {
        if start.elapsed() >= Duration::from_millis(500) {
            return Err("Core Audio hasn't confirmed this change. Refresh the mixer.".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn volume(id: u32) -> Option<(Address, u16)> {
    // VirtualMainVolume preserves balance on devices with only channel controls.
    [output(b"vmvc"), output(b"volm")]
        .into_iter()
        .filter_map(|prop| {
            // SAFETY: volume scalar selectors return Float32.
            let level = unsafe { prop.read::<f32>(id) }.ok()?;
            (0.0..=1.0)
                .contains(&level)
                .then_some((prop, (level * 100.0).round() as u16))
        })
        .max_by_key(|(prop, _)| prop.writable(id))
}

#[cfg(target_os = "macos")]
impl Audio for Mac {
    fn outputs(&self) -> Result<Outputs, String> {
        autoreleasepool(|_| {
            let devices: Vec<_> = global(b"dev#")
                .ids(SYSTEM)?
                .into_iter()
                .filter_map(device)
                .collect();
            // SAFETY: default output and mute selectors return UInt32.
            let selected = unsafe { DEFAULT.read::<u32>(SYSTEM) }
                .ok()
                .filter(|id| devices.iter().any(|d| d.id == *id));
            let slider = selected.and_then(volume);
            let muted = selected
                .and_then(|id| unsafe { MUTE.read::<u32>(id) }.ok())
                .map(|n| n != 0);
            Ok(Outputs {
                devices,
                selected,
                muted,
                volume: slider.map(|(_, n)| n),
                can_set_volume: slider
                    .zip(selected)
                    .is_some_and(|((prop, _), id)| prop.writable(id)),
                can_mute: muted.is_some() && selected.is_some_and(|id| MUTE.writable(id)),
            })
        })
    }

    fn set_output(&self, id: u32) -> Result<(), String> {
        if !self.outputs()?.devices.iter().any(|d| d.id == id) {
            return Err("Audio output unavailable".into());
        }
        DEFAULT.write(SYSTEM, id)?;
        confirm(|| unsafe { DEFAULT.read::<u32>(SYSTEM) } == Ok(id))
    }

    fn set_volume(&self, id: u32, percent: u16) -> Result<(), String> {
        if percent > 100 {
            return Err("Master volume must be 0–100%".into());
        }
        current(id)?;
        let (prop, previous) = volume(id).ok_or("No master volume on this output")?;
        prop.write(id, f32::from(percent) / 100.0)?;
        // Hardware may quantize the level; expose its actual value in the snapshot.
        confirm(|| {
            volume(id).is_some_and(|(_, n)| {
                n == percent || n.abs_diff(percent) < previous.abs_diff(percent)
            })
        })
    }

    fn set_muted(&self, id: u32, muted: bool) -> Result<(), String> {
        current(id)?;
        // SAFETY: kAudioDevicePropertyMute is a UInt32.
        unsafe { MUTE.read::<u32>(id) }?;
        MUTE.write(id, u32::from(muted))?;
        confirm(|| unsafe { MUTE.read::<u32>(id) }.is_ok_and(|n| (n != 0) == muted))
    }

    fn processes(&self) -> Result<Vec<Process>, String> {
        autoreleasepool(|_| processes::list())
    }

    fn alive(&self, app: &Process) -> bool {
        processes::identity(app.pid).as_ref() == Some(&app.id)
    }

    fn recording_allowed(&self) -> Result<(), String> {
        if !available!(macos = 14.4) {
            return Err("App volume requires macOS 14.4 or later".into());
        }
        autoreleasepool(|_| tap::preflight())
    }

    fn start(
        &self,
        app: &Process,
        device: &Output,
        percent: u16,
    ) -> Result<Box<dyn Stream>, String> {
        self.recording_allowed()?;
        if !app.mixable
            || !app.playing
            || !device.mixable
            || percent > 200
            || app.objects.is_empty()
            || !self.processes()?.contains(app)
            || self.outputs()?.current() != Some(device)
        {
            return Err("App or audio output unavailable for mixing".into());
        }
        autoreleasepool(|_| tap::start(app, device, percent))
    }
}
