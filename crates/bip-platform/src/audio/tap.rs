use super::{
    Output, Process, Stream, current,
    dsp::{Limiter, gain},
    hal::{check, global, input, output},
};
use block2::RcBlock;
use objc2::{
    available, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSNumber, NSString, ns_string};
use std::{
    cell::UnsafeCell,
    ffi::c_void,
    mem::transmute,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU16, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// The public mic and screen preflights are for *different* grants. Missing
/// private symbols, unknown decisions and unpackaged runs all fail closed.
pub fn preflight() -> Result<(), String> {
    let bundle = NSBundle::mainBundle();
    if !bundle.bundlePath().to_string().ends_with(".app")
        || bundle
            .objectForInfoDictionaryKey(ns_string!("NSAudioCaptureUsageDescription"))
            .and_then(|s| s.downcast::<NSString>().ok())
            .is_none_or(|s| s.is_empty())
    {
        return Err("App volume requires a packaged build with an audio capture purpose".into());
    }
    let path = c"/System/Library/PrivateFrameworks/TCC.framework/TCC";
    let decision = unsafe {
        let handle = libc::dlopen(path.as_ptr(), libc::RTLD_LOCAL | libc::RTLD_LAZY);
        if handle.is_null() {
            return Err("Cannot verify System Audio Recording".into());
        }
        let function = libc::dlsym(handle, c"TCCAccessPreflight".as_ptr());
        let key = libc::dlsym(handle, c"kTCCServiceAudioCapture".as_ptr()).cast::<*const c_void>();
        let result = if function.is_null() || key.is_null() || (*key).is_null() {
            None
        } else {
            let check: unsafe extern "C" fn(*const c_void, *const c_void) -> i32 =
                transmute(function);
            Some(check(*key, ptr::null()))
        };
        libc::dlclose(handle);
        result
    };
    match decision {
        Some(0) => Ok(()),
        _ => Err("System Audio Recording is not confirmed for this build".into()),
    }
}

// AudioStreamBasicDescription, AudioBufferList and AudioHardwareIOProcStreamUsage.
// This path intentionally rejects anything other than one interleaved stereo stream.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Format {
    rate: f64,
    kind: u32,
    flags: u32,
    packet: u32,
    frames: u32,
    stride: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

fn is_stereo_format(f: Format, rate: f64) -> bool {
    (8_000.0..=384_000.0).contains(&rate)
        && f.rate == rate
        && f.kind.to_be_bytes() == *b"lpcm"
        && f.flags & 0x23 == 1
        && f.stride == 8
        && f.channels == 2
        && f.bits == 32
}

pub fn stereo(stream: u32, rate: f64) -> bool {
    // SAFETY: kAudioStreamPropertyVirtualFormat returns an AudioStreamBasicDescription (Format).
    unsafe { global(b"sfmt").read::<Format>(stream) }.is_ok_and(|f| is_stereo_format(f, rate))
}

#[repr(C)]
struct Buffer {
    channels: u32,
    bytes: u32,
    data: *mut [f32; 2],
}
#[repr(C)]
struct List {
    count: u32,
    buffer: Buffer,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Usage {
    proc: usize,
    count: u32,
    enabled: u32,
}

#[derive(Default)]
struct Controls {
    volume: AtomicU16,
    signal: AtomicBool,
    callback_seen: AtomicBool,
    invalid: AtomicBool,
}

// HAL supplies one zeroed output buffer and invokes the IO block synchronously
// for this device. No HAL queries, allocations or waiting on the I/O thread.
unsafe fn render(
    input: *const List,
    output: *mut List,
    controls: &Controls,
    limiter: &mut Limiter,
) -> bool {
    if input.is_null() || output.is_null() {
        return false;
    }
    if unsafe { (*input).count != 1 || (*output).count != 1 } {
        return false;
    }
    let (src, dst) = unsafe { (&(*input).buffer, &(*output).buffer) };
    if src.data.is_null()
        || dst.data.is_null()
        || src.channels != 2
        || dst.channels != 2
        || src.bytes == 0
        || src.bytes != dst.bytes
        || src.bytes % 8 != 0
    {
        return false;
    }
    let gain = gain(controls.volume.load(Relaxed));
    let mut signal = false;
    for i in 0..(src.bytes as usize / 8) {
        let frame = unsafe { src.data.add(i).read_unaligned() };
        if !frame
            .iter()
            .all(|v| v.is_finite() && v.abs() < f32::MAX / 4.0)
        {
            return false;
        }
        signal |= frame != [0.0; 2];
        unsafe { dst.data.add(i).write_unaligned(limiter.frame(frame, gain)) };
    }
    if signal {
        controls.signal.store(true, Relaxed);
    }
    controls.callback_seen.store(true, Relaxed);
    true
}

unsafe extern "C" {
    fn AudioHardwareCreateAggregateDevice(description: *const c_void, id: &mut u32) -> i32;
    fn AudioHardwareDestroyAggregateDevice(id: u32) -> i32;
    fn AudioDeviceCreateIOProcIDWithBlock(
        proc: &mut usize,
        device: u32,
        queue: *const c_void,
        block: *const c_void,
    ) -> i32;
    fn AudioDeviceDestroyIOProcID(id: u32, proc: usize) -> i32;
    fn AudioDeviceStart(id: u32, proc: usize) -> i32;
    fn AudioDeviceStop(id: u32, proc: usize) -> i32;
}

struct Tap {
    tap: u32,
    destroy: unsafe extern "C" fn(u32) -> i32,
    device: u32,
    proc: usize,
    controls: Arc<Controls>,
    last_callback: Instant,
}

impl Drop for Tap {
    fn drop(&mut self) {
        // Always attempt every teardown step, including after partial construction.
        // HAL owns a copy of the block (including its Arc) until deregistration.
        // If stopping fails, a lingering reader must not keep applying a mute.
        self.controls.volume.store(100, Relaxed);
        unsafe {
            if self.proc != 0 {
                AudioDeviceStop(self.device, self.proc);
                AudioDeviceDestroyIOProcID(self.device, self.proc);
            }
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            if self.tap != 0 {
                (self.destroy)(self.tap);
            }
        }
    }
}

impl Stream for Tap {
    fn set_volume(&self, percent: u16) {
        self.controls.volume.store(percent, Relaxed);
    }
    fn healthy(&mut self) -> bool {
        // Normal playback silence (quiet passages or paused media) still receives
        // CoreAudio IO callbacks; only mark unhealthy if callbacks stop arriving
        // or the callback reported an invalid layout/sample/reentry/panic.
        if self.controls.callback_seen.swap(false, Relaxed) {
            self.last_callback = Instant::now();
        }
        !self.controls.invalid.load(Relaxed)
            && self.last_callback.elapsed() < Duration::from_secs(2)
    }
}

pub fn start(app: &Process, device: &Output, percent: u16) -> Result<Box<dyn Stream>, String> {
    let create = unsafe {
        libc::dlsym(
            libc::RTLD_DEFAULT,
            c"AudioHardwareCreateProcessTap".as_ptr(),
        )
    };
    let destroy = unsafe {
        libc::dlsym(
            libc::RTLD_DEFAULT,
            c"AudioHardwareDestroyProcessTap".as_ptr(),
        )
    };
    if create.is_null() || destroy.is_null() {
        return Err("Process taps unavailable".into());
    }
    let create: unsafe extern "C" fn(*const AnyObject, &mut u32) -> i32 =
        unsafe { transmute(create) };
    let destroy: unsafe extern "C" fn(u32) -> i32 = unsafe { transmute(destroy) };
    let mut route = Tap {
        tap: 0,
        destroy,
        device: 0,
        proc: 0,
        controls: Arc::default(),
        last_callback: Instant::now(),
    };
    route.set_volume(percent);
    let class = AnyClass::get(c"CATapDescription").ok_or("Process taps unavailable")?;
    let ids = NSArray::from_retained_slice(
        &app.objects
            .iter()
            .copied()
            .map(NSNumber::new_u32)
            .collect::<Vec<_>>(),
    );
    let description: Retained<AnyObject> = unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class, alloc];
        let desc: Option<Retained<AnyObject>> =
            msg_send![alloc, initStereoMixdownOfProcesses: &*ids];
        let desc = desc.ok_or("Could not create process tap description")?;
        let _: () = msg_send![&*desc, setPrivate: true];
        // CATapMutedWhenTapped: the original plays until our reader actually starts.
        let _: () = msg_send![&*desc, setMuteBehavior: 2isize];
        if available!(macos = 26.0) {
            let _: () = msg_send![&*desc, setProcessRestoreEnabled: false];
        }
        desc
    };
    preflight()?;
    check(
        unsafe { create(&*description, &mut route.tap) },
        "create process tap",
    )?;
    let uid = global(b"tuid").string(route.tap).ok_or("Tap has no UID")?;
    let hardware = global(b"uid ")
        .string(device.id)
        .ok_or("Output has no UID")?;
    let sub = NSDictionary::<NSString, AnyObject>::from_slices(
        &[ns_string!("uid"), ns_string!("channels-in")],
        &[&NSString::from_str(&hardware), &NSNumber::new_u32(0)],
    );
    let tap = NSDictionary::<NSString, AnyObject>::from_slices(
        &[ns_string!("uid"), ns_string!("drift")],
        &[&NSString::from_str(&uid), &NSNumber::new_u32(1)],
    );
    let config = NSDictionary::<NSString, AnyObject>::from_slices(
        &[
            ns_string!("name"),
            ns_string!("uid"),
            ns_string!("private"),
            ns_string!("master"),
            ns_string!("subdevices"),
            ns_string!("taps"),
        ],
        &[
            ns_string!("Bip"),
            &NSString::from_str(&format!("bip-{uid}")),
            &NSNumber::new_u32(1),
            &NSString::from_str(&hardware),
            &NSArray::from_slice(&[&*sub]),
            &NSArray::from_slice(&[&*tap]),
        ],
    );
    check(
        unsafe {
            AudioHardwareCreateAggregateDevice(ptr::from_ref(&*config).cast(), &mut route.device)
        },
        "create private output",
    )?;
    let id = route.device;
    if global(b"atap").ids(id)?.len() != 1
        || ![input(b"stm#"), output(b"stm#")].into_iter().all(|p| {
            p.ids(id)
                .is_ok_and(|s| s.len() == 1 && stereo(s[0], device.rate))
        })
    {
        return Err("Cannot isolate one stereo tap and one stereo output".into());
    }

    let controls = Arc::clone(&route.controls);
    let limiter = UnsafeCell::new(Limiter::new(device.rate));
    let busy = AtomicBool::new(false);
    let block = RcBlock::new(
        move |_: *const c_void,
              src: *const c_void,
              _: *const c_void,
              dst: *mut c_void,
              _: *const c_void| {
            // Never unwind across CoreAudio's C++ IO thread frame.
            let ok = catch_unwind(AssertUnwindSafe(|| {
                // Reject reentry rather than waiting or aliasing the limiter during a device change.
                if busy.swap(true, std::sync::atomic::Ordering::Acquire) {
                    controls.invalid.store(true, Relaxed);
                    return;
                }
                let rendered = unsafe { render(src.cast(), dst.cast(), &controls, &mut *limiter.get()) };
                busy.store(false, std::sync::atomic::Ordering::Release);
                if !rendered {
                    controls.invalid.store(true, Relaxed);
                }
            }));
            if ok.is_err() {
                busy.store(false, std::sync::atomic::Ordering::Release);
                controls.invalid.store(true, Relaxed);
            }
        },
    );
    check(
        unsafe {
            AudioDeviceCreateIOProcIDWithBlock(
                &mut route.proc,
                id,
                ptr::null(),
                RcBlock::as_ptr(&block).cast(),
            )
        },
        "register replay",
    )?;
    if route.proc == 0 {
        return Err("No audio replay callback".into());
    }
    let mut usage = Usage {
        proc: route.proc,
        count: 1,
        enabled: 1,
    };
    input(b"suse").write(id, usage)?;
    usage.enabled = 0;
    // SAFETY: kAudioDevicePropertyIOProcStreamUsage uses AudioHardwareIOProcStreamUsage (Usage).
    unsafe { input(b"suse").read_into(id, &mut usage) }?;
    if usage.count != 1 || usage.enabled == 0 || !input(b"stm#").ids(device.id)?.is_empty() {
        return Err("Cannot verify tap-only input".into());
    }
    current(device.id)?;
    preflight()?;
    check(unsafe { AudioDeviceStart(id, route.proc) }, "start replay")?;
    // HAL success alone is not evidence that the tap delivers samples. Require
    // nonzero input, even for a request to mute, before reporting an active mix.
    let started = Instant::now();
    while !route.controls.signal.load(Relaxed) {
        if route.controls.invalid.load(Relaxed) || started.elapsed() >= Duration::from_millis(1200)
        {
            return Err("No valid audio from the tap; stopped replay".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    current(device.id)?;
    preflight()?;
    route.last_callback = Instant::now();
    Ok(Box::new(route))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_rejects_changed_layout_and_tracks_source_even_when_muted() {
        let mut input = [[0.02, -0.02]; 300];
        let mut output = [[0.0, 0.0]; 300];
        let list = |data: *mut [f32; 2]| List {
            count: 1,
            buffer: Buffer {
                channels: 2,
                bytes: 2400,
                data,
            },
        };
        let src = list(input.as_mut_ptr());
        let mut dst = list(output.as_mut_ptr());
        let controls = Controls::default();
        let mut limiter = Limiter::new(48_000.0);
        controls.volume.store(50, Relaxed);
        assert!(unsafe { render(&src, &mut dst, &controls, &mut limiter) });
        assert!(controls.callback_seen.load(Relaxed));
        assert_eq!(output[299], [0.005, -0.005]);
        controls.volume.store(0, Relaxed);
        controls.signal.store(false, Relaxed);
        assert!(unsafe { render(&src, &mut dst, &controls, &mut limiter) });
        assert!(controls.signal.load(Relaxed));
        assert!(output.iter().all(|frame| *frame == [0.0; 2]));
        dst.buffer.channels = 1;
        assert!(!unsafe { render(&src, &mut dst, &controls, &mut limiter) });
        dst.buffer.channels = 2;
        dst.buffer.bytes -= 8;
        assert!(!unsafe { render(&src, &mut dst, &controls, &mut limiter) });
    }

    #[test]
    fn silent_playback_keeps_callback_alive_and_non_finite_samples_fail() {
        let mut silent = [[0.0, 0.0]; 16];
        let mut output = [[0.0, 0.0]; 16];
        let make_list = |data: *mut [f32; 2]| List {
            count: 1,
            buffer: Buffer {
                channels: 2,
                bytes: (16 * 8) as u32,
                data,
            },
        };
        let src = make_list(silent.as_mut_ptr());
        let mut dst = make_list(output.as_mut_ptr());
        let controls = Controls::default();
        let mut limiter = Limiter::new(48_000.0);
        controls.volume.store(80, Relaxed);
        assert!(unsafe { render(&src, &mut dst, &controls, &mut limiter) });
        assert!(!controls.signal.load(Relaxed));
        assert!(controls.callback_seen.load(Relaxed));

        // Non-finite samples (NaN / Inf) must be rejected immediately.
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            silent[0] = [bad, 0.0];
            assert!(!unsafe { render(&src, &mut dst, &controls, &mut limiter) });
        }
    }

    #[test]
    fn stereo_format_checks_rate_pcm_flags_and_geometry() {
        let valid = Format {
            rate: 48_000.0,
            kind: u32::from_be_bytes(*b"lpcm"),
            flags: 0x09, // float + packed (non-interleaved bit 0x20 clear, big-endian 0x02 clear)
            packet: 8,
            frames: 1,
            stride: 8,
            channels: 2,
            bits: 32,
            reserved: 0,
        };
        assert!(is_stereo_format(valid, 48_000.0));
        assert!(!is_stereo_format(valid, 44_100.0));
        assert!(!is_stereo_format(Format { rate: 4_000.0, ..valid }, 4_000.0));
        assert!(!is_stereo_format(Format { flags: 0x29, ..valid }, 48_000.0)); // non-interleaved
        assert!(!is_stereo_format(Format { flags: 0x03, ..valid }, 48_000.0)); // big-endian
        assert!(!is_stereo_format(Format { channels: 1, ..valid }, 48_000.0));
        assert!(!is_stereo_format(Format { bits: 16, ..valid }, 48_000.0));
        assert!(!is_stereo_format(Format { stride: 4, ..valid }, 48_000.0));
    }
}
