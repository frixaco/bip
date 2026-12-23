use super::Change;
use std::{ffi::c_void, ptr};

pub(super) fn supported() -> bool {
    Output::current().is_some() || brightness(None).is_some()
}

pub(super) fn apply(change: Change) -> Option<(&'static str, f32, bool)> {
    let (level, muted) = match change {
        Change::Brightness(delta) => return Some(("brightness", brightness(Some(delta))?, false)),
        Change::Mute => Output::current()?.toggle()?,
        Change::Volume(delta) => Output::current()?.step(delta)?,
    };
    Some(("volume", level, muted))
}

fn level(n: f32) -> Option<f32> {
    (0.0..=1.0).contains(&n).then_some(n)
}

fn step(n: f32, delta: f32) -> f32 {
    (n + delta).clamp(0.0, 1.0)
}

// Unlike the mixer's whole-percent API, keep the HAL scalar's full precision
// for 1/64 steps. Don't enumerate devices or sleep waiting for HAL on the tap.
#[repr(C)]
#[derive(Clone, Copy)]
struct Property(u32, u32, u32);

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        id: u32,
        address: &Property,
        n: u32,
        q: *const c_void,
        size: &mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectIsPropertySettable(id: u32, address: &Property, writable: &mut u8) -> i32;
    fn AudioObjectSetPropertyData(
        id: u32,
        address: &Property,
        n: u32,
        q: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> i32;
}

const DEFAULT: Property = Property(
    u32::from_be_bytes(*b"dOut"),
    u32::from_be_bytes(*b"glob"),
    0,
);
const MUTE: Property = output(b"mute");

const fn output(selector: &[u8; 4]) -> Property {
    Property(
        u32::from_be_bytes(*selector),
        u32::from_be_bytes(*b"outp"),
        0,
    )
}

impl Property {
    fn read(self, id: u32) -> Option<u32> {
        let (mut data, mut size) = (0u32, 4);
        // SAFETY: each property here is exactly one UInt32 or Float32.
        let status = unsafe {
            AudioObjectGetPropertyData(id, &self, 0, ptr::null(), &mut size, (&raw mut data).cast())
        };
        (status == 0 && size == 4).then_some(data)
    }

    fn writable(self, id: u32) -> bool {
        let mut yes = 0;
        unsafe { AudioObjectIsPropertySettable(id, &self, &mut yes) == 0 && yes != 0 }
    }

    fn write(self, id: u32, bits: u32) -> Option<()> {
        if !self.writable(id) || DEFAULT.read(1)? != id {
            return None;
        }
        // SAFETY: same four-byte scalar ABI as read. An accepted write can
        // complete asynchronously; don't pass it on for a second adjustment.
        let status = unsafe {
            AudioObjectSetPropertyData(id, &self, 0, ptr::null(), 4, (&raw const bits).cast())
        };
        (status == 0).then_some(())
    }
}

struct Output {
    id: u32,
    volume: Property,
    level: f32,
    muted: bool,
}

impl Output {
    fn current() -> Option<Self> {
        let id = DEFAULT.read(1).filter(|id| *id != 0)?;
        let muted = MUTE.read(id).filter(|n| *n <= 1)? != 0;
        if muted && !MUTE.writable(id) {
            return None;
        }
        // VirtualMainVolume preserves balance on channel-only outputs.
        [output(b"vmvc"), output(b"volm")]
            .into_iter()
            .find_map(|volume| {
                let level = level(f32::from_bits(volume.read(id)?))?;
                volume.writable(id).then_some(Self {
                    id,
                    volume,
                    level,
                    muted,
                })
            })
    }

    fn toggle(&self) -> Option<(f32, bool)> {
        MUTE.write(self.id, u32::from(!self.muted))?;
        Some((self.level, !self.muted))
    }

    fn step(&self, delta: f32) -> Option<(f32, bool)> {
        let next = step(self.level, delta);
        self.volume.write(self.id, next.to_bits())?;
        // Set the new level *before* unmuting. On failure only roll back our
        // own write if the same output is still selected, unchanged and muted.
        if self.muted && self.toggle().is_none() {
            if MUTE.read(self.id) == Some(1) && self.volume.read(self.id) == Some(next.to_bits()) {
                self.volume.write(self.id, self.level.to_bits())?;
            }
            return None;
        }
        Some((next, false))
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetActiveDisplayList(max: u32, ids: *mut u32, count: &mut u32) -> i32;
    fn CGDisplayIsBuiltin(id: u32) -> u32;
    fn CGDisplayIsAsleep(id: u32) -> u32;
}

fn brightness(delta: Option<f32>) -> Option<f32> {
    let mut displays = [0; 16];
    let mut count = 0;
    // SAFETY: inspect only the returned IDs. Never guess an external monitor
    // from the main display when the lid is closed.
    let id = unsafe {
        if CGGetActiveDisplayList(displays.len() as u32, displays.as_mut_ptr(), &mut count) != 0 {
            return None;
        }
        let mut built_in = displays
            .get(..count as usize)?
            .iter()
            .copied()
            .filter(|&id| id != 0 && CGDisplayIsBuiltin(id) != 0 && CGDisplayIsAsleep(id) == 0);
        let id = built_in.next()?;
        if built_in.next().is_some() {
            return None;
        }
        id
    };
    // SAFETY: DisplayServices uses CGDirectDisplayID, Float32 and integer
    // status codes. Keep the library open through both calls. A missing SPI
    // only gives brightness back to macOS, not the unrelated volume keys.
    unsafe {
        let path = c"/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices";
        let lib = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if lib.is_null() {
            return None;
        }
        let result = (|| {
            let read = libc::dlsym(lib, c"DisplayServicesGetBrightness".as_ptr());
            let write = libc::dlsym(lib, c"DisplayServicesSetBrightness".as_ptr());
            if read.is_null() || write.is_null() {
                return None;
            }
            let get: unsafe extern "C" fn(u32, *mut f32) -> i32 = std::mem::transmute(read);
            let set: unsafe extern "C" fn(u32, f32) -> i32 = std::mem::transmute(write);
            let mut n = f32::NAN;
            if get(id, &mut n) != 0 {
                return None;
            }
            let current = level(n)?;
            let Some(delta) = delta else {
                return Some(current);
            };
            let next = step(current, delta);
            (set(id, next) == 0).then_some(next)
        })();
        libc::dlclose(lib);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_invalid_hardware_values_and_saturate_steps_without_percent_rounding() {
        for n in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            assert_eq!(level(n), None);
        }
        for count in [16, 64] {
            let delta = 1.0 / count as f32;
            let mut n = level(0.0).unwrap();
            for i in 1..=count {
                n = step(n, delta);
                assert_eq!(n, i as f32 / count as f32);
            }
            assert_eq!(level(n), Some(1.0));
            assert_eq!(step(0.99, delta), 1.0);
            assert_eq!(step(0.01, -delta), 0.0);
        }
    }
}
