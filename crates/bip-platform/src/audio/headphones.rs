use std::sync::mpsc::SyncSender;

#[derive(Clone, Debug, PartialEq)]
pub struct Speakers {
    pub uid: String,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Endpoint {
    Headphones,
    Speakers(Speakers),
    Other,
}

pub trait HeadphoneAudio: Send + Sync + 'static {
    fn listen(&self, changed: SyncSender<()>) -> Result<Box<dyn Send>, String>;
    fn endpoint(&self) -> Result<Endpoint, String>;
    /// Change only mute, and only on an exact match for the previous state.
    fn set_speaker_mute(&self, expected: &Speakers, mute: bool) -> Result<(), String>;
    fn pause(&self) -> Result<(), String>;
    fn confirm_quiet(&self) -> Result<(), String>;
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Endpoint, HeadphoneAudio, Speakers};
    use crate::{
        Mac,
        audio::{Address, DEFAULT, MUTE, SYSTEM, confirm, current, global, hal::check, output},
        widgets::Widgets,
    };
    use block2::RcBlock;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;
    use std::{ffi::c_void, ptr, sync::mpsc::SyncSender, thread, time::Duration};

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectAddPropertyListenerBlock(
        id: u32,
        address: &Address,
        queue: *const c_void,
        block: *const c_void,
    ) -> i32;
    fn AudioObjectRemovePropertyListenerBlock(
        id: u32,
        address: &Address,
        queue: *const c_void,
        block: *const c_void,
    ) -> i32;
}

struct Listener(RcBlock<dyn Fn(u32, *const c_void)>);
// SAFETY: the block captures only a SyncSender. HAL copies it on registration;
// removal with the identical block and queue is allowed from any thread.
unsafe impl Send for Listener {}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe {
            AudioObjectRemovePropertyListenerBlock(
                SYSTEM,
                &DEFAULT,
                ptr::null(),
                RcBlock::as_ptr(&self.0).cast(),
            );
        }
    }
}

fn uncontested() -> Result<(), String> {
    autoreleasepool(|_| {
        for id in ["com.vorssaint.utils", "com.vorssaint.utils.dev"] {
            let id = NSString::from_str(id);
            if NSRunningApplication::runningApplicationsWithBundleIdentifier(&id).count() != 0 {
                return Err("Quit Vorssaint before using headphone disconnect protection".into());
            }
        }
        Ok(())
    })
}

fn endpoint(id: u32) -> Result<Endpoint, String> {
    let streams = output(b"stm#").ids(id)?;
    let [stream] = streams.as_slice() else {
        return Ok(Endpoint::Other);
    };
    // A Bluetooth transport or a device name alone does not identify headphones.
    // SAFETY: CoreAudio terminal/transport/mute/volume selectors return UInt32 / Float32.
    match &unsafe { global(b"term").read::<u32>(*stream) }?.to_be_bytes() {
        b"hdph" => Ok(Endpoint::Headphones),
        b"spkr" if unsafe { global(b"tran").read::<u32>(id) }?.to_be_bytes() == *b"bltn" => {
            let uid = global(b"uid ")
                .string(id)
                .filter(|s| !s.is_empty())
                .ok_or("Unknown speaker identity")?;
            let volume = unsafe { output(b"vmvc").read::<f32>(id) }
                .or_else(|_| unsafe { output(b"volm").read::<f32>(id) })?;
            if !(0.0..=1.0).contains(&volume) || !MUTE.writable(id) {
                return Err("Cannot safely mute this output".into());
            }
            Ok(Endpoint::Speakers(Speakers {
                uid,
                volume,
                muted: unsafe { MUTE.read::<u32>(id) }? != 0,
            }))
        }
        _ => Ok(Endpoint::Other),
    }
}

fn playing() -> Result<bool, String> {
    Mac.media()?["playing"]
        .as_bool()
        .ok_or_else(|| "Playback state unavailable".into())
}

impl HeadphoneAudio for Mac {
    fn listen(&self, changed: SyncSender<()>) -> Result<Box<dyn Send>, String> {
        uncontested()?;
        let block = RcBlock::new(move |_: u32, _: *const c_void| {
            let _ = changed.try_send(());
        });
        check(
            unsafe {
                AudioObjectAddPropertyListenerBlock(
                    SYSTEM,
                    &DEFAULT,
                    ptr::null(),
                    RcBlock::as_ptr(&block).cast(),
                )
            },
            "watch output",
        )?;
        Ok(Box::new(Listener(block)))
    }

    fn endpoint(&self) -> Result<Endpoint, String> {
        // SAFETY: kAudioHardwarePropertyDefaultOutputDevice returns AudioDeviceID (u32).
        let id = unsafe { DEFAULT.read::<u32>(SYSTEM) }?;
        let result = endpoint(id)?;
        current(id)?;
        Ok(result)
    }

    fn set_speaker_mute(&self, expected: &Speakers, mute: bool) -> Result<(), String> {
        uncontested()?;
        // SAFETY: kAudioHardwarePropertyDefaultOutputDevice returns AudioDeviceID (u32).
        let id = unsafe { DEFAULT.read::<u32>(SYSTEM) }?;
        if !matches!(endpoint(id)?, Endpoint::Speakers(s) if s == *expected) {
            return Err("Speaker output or level changed".into());
        }
        current(id)?;
        MUTE.write(id, u32::from(mute))?;
        let after = Speakers {
            muted: mute,
            ..expected.clone()
        };
        confirm(|| matches!(self.endpoint(), Ok(Endpoint::Speakers(s)) if s == after))
    }

    fn pause(&self) -> Result<(), String> {
        if playing()? {
            uncontested()?;
            self.control("pause")?;
        }
        Ok(())
    }

    fn confirm_quiet(&self) -> Result<(), String> {
        thread::sleep(Duration::from_millis(200));
        if playing()? {
            return Err("The player is still playing".into());
        }
        // The mixer's filtered app list can omit helpers, Bip's own replay and
        // unreadable clients. None of those omissions proves the output is idle.
        let clients = global(b"prs#").ids(SYSTEM)?;
        if clients.is_empty() {
            return Err("Cannot confirm that audio stopped".into());
        }
        for client in clients {
            // SAFETY: kAudioProcessPropertyIsRunningOutput returns UInt32.
            if unsafe { global(b"piro").read::<u32>(client) }? != 0 {
                return Err("Audio is still active".into());
            }
        }
        Ok(())
    }
}
}
