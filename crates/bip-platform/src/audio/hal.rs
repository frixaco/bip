//! CoreAudio/AudioHardware{,Base}.h. Property selectors are big-endian fourccs.
use objc2::rc::Retained;
use objc2_foundation::NSString;
use std::{ffi::c_void, ptr};

pub const SYSTEM: u32 = 1;
pub const DEFAULT: Address = global(b"dOut");
pub const MUTE: Address = output(b"mute");

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

pub const fn global(name: &[u8; 4]) -> Address {
    Address {
        selector: u32::from_be_bytes(*name),
        scope: u32::from_be_bytes(*b"glob"),
        element: 0,
    }
}

pub const fn output(name: &[u8; 4]) -> Address {
    Address {
        scope: u32::from_be_bytes(*b"outp"),
        ..global(name)
    }
}

pub const fn input(name: &[u8; 4]) -> Address {
    Address {
        scope: u32::from_be_bytes(*b"inpt"),
        ..global(name)
    }
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        id: u32,
        address: &Address,
        n: u32,
        q: *const c_void,
        size: &mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        id: u32,
        address: &Address,
        n: u32,
        q: *const c_void,
        size: &mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectIsPropertySettable(id: u32, address: &Address, writable: &mut u8) -> i32;
    fn AudioObjectSetPropertyData(
        id: u32,
        address: &Address,
        n: u32,
        q: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> i32;
}

pub fn check(status: i32, op: &str) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("Core Audio {op} failed ({status})"))
    }
}

impl Address {
    /// # Safety
    /// Callers must pass a `T` whose exact byte layout and all bit patterns match the
    /// CoreAudio HAL property identified by `self`.
    pub unsafe fn read<T: Copy + Default>(self, id: u32) -> Result<T, String> {
        let mut value = T::default();
        // SAFETY: caller upholds property ABI match for `T`.
        unsafe { self.read_into(id, &mut value)? };
        Ok(value)
    }

    /// # Safety
    /// Callers must pass a `T` whose exact byte layout and all bit patterns match the
    /// CoreAudio HAL property identified by `self`.
    pub unsafe fn read_into<T: Copy>(self, id: u32, value: &mut T) -> Result<(), String> {
        let mut size = size_of::<T>() as u32;
        let data = ptr::from_mut(value).cast();
        check(
            unsafe { AudioObjectGetPropertyData(id, &self, 0, ptr::null(), &mut size, data) },
            "read",
        )?;
        if size as usize != size_of::<T>() {
            return Err("Unexpected audio property size".into());
        }
        Ok(())
    }

    pub fn ids(self, id: u32) -> Result<Vec<u32>, String> {
        let mut size = 0;
        check(
            unsafe { AudioObjectGetPropertyDataSize(id, &self, 0, ptr::null(), &mut size) },
            "list size",
        )?;
        if size == 0 {
            return Ok(Vec::new());
        }
        if size % 4 != 0 {
            return Err("Invalid audio object list".into());
        }
        let mut ids = vec![0; size as usize / 4];
        let data = ids.as_mut_ptr().cast();
        check(
            unsafe { AudioObjectGetPropertyData(id, &self, 0, ptr::null(), &mut size, data) },
            "list",
        )?;
        if size % 4 != 0 || size as usize / 4 > ids.len() {
            return Err("Invalid audio object count".into());
        }
        ids.truncate(size as usize / 4);
        Ok(ids)
    }

    pub fn string(self, id: u32) -> Option<String> {
        // These CFString properties return +1 references. NSString is toll-free bridged.
        // SAFETY: string selectors return one CFStringRef pointer.
        let value: *mut NSString = unsafe { self.read(id) }.ok()?;
        unsafe { Retained::from_raw(value) }.map(|s| s.to_string())
    }

    pub fn writable(self, id: u32) -> bool {
        let mut flag = 0;
        unsafe { AudioObjectIsPropertySettable(id, &self, &mut flag) == 0 && flag != 0 }
    }

    pub fn write<T>(self, id: u32, value: T) -> Result<(), String> {
        if !self.writable(id) {
            return Err("This output does not support that control".into());
        }
        let data = ptr::from_ref(&value).cast();
        check(
            unsafe {
                AudioObjectSetPropertyData(id, &self, 0, ptr::null(), size_of::<T>() as u32, data)
            },
            "write",
        )
    }
}
