pub trait Translation {
    /// Run on a worker with the application's main queue active. Input stays on the device.
    fn translate(&self, text: &str, language: &str) -> Result<String, String>;
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Translation;
    use crate::Mac;
    use std::{
        ffi::{CStr, CString, c_char},
        sync::mpsc::{Sender, channel},
        time::Duration,
    };

    type Reply = Sender<Result<String, String>>;

    unsafe extern "C" {
        fn bip_translate(
            text: *const c_char,
            language: *const c_char,
            context: usize,
            reply: unsafe extern "C" fn(usize, bool, *const c_char),
        );
    }

    unsafe extern "C" fn complete(context: usize, success: bool, result: *const c_char) {
        // Never unwind across Swift's C callback boundary.
        let _ = std::panic::catch_unwind(|| {
            if context == 0 {
                return;
            }
            // SAFETY: Swift calls once, lending a UTF-8 string for the call. The sender
            // stays owned by the callback even if the receiver has already timed out.
            let reply = unsafe { Box::from_raw(context as *mut Reply) };
            if result.is_null() {
                let _ = reply.send(Err("Translation returned an empty result".into()));
                return;
            }
            let value = unsafe { CStr::from_ptr(result) }
                .to_string_lossy()
                .into_owned();
            let _ = reply.send(if success { Ok(value) } else { Err(value) });
        });
    }

    impl Translation for Mac {
        fn translate(&self, text: &str, language: &str) -> Result<String, String> {
            let text = CString::new(text).map_err(|_| "Invalid text")?;
            let language = CString::new(language).map_err(|_| "Invalid language")?;
            let (tx, rx) = channel::<Result<String, String>>();
            let context = Box::into_raw(Box::new(tx)) as usize;
            // SAFETY: The bridge copies both strings before returning and passes
            // the opaque sender back to complete exactly once.
            unsafe { bip_translate(text.as_ptr(), language.as_ptr(), context, complete) };
            rx.recv_timeout(Duration::from_secs(10))
                .map_err(|_| "Translation timed out")?
        }
    }
}
