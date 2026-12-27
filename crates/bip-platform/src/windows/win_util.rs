//! Shared Win32 RAII helpers, UTF-16 encoding, COM apartment guards, Registry wrappers,
//! and aligned current-user SID queries.

use std::{
    ffi::{OsStr, c_void},
    io,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    thread,
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, HANDLE, HLOCAL, LocalFree, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WIN32_ERROR,
        },
        Security::{
            Authorization::ConvertSidToStringSidW, EqualSid, GetTokenInformation, PSID,
            TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
            Registry::{
                HKEY, REG_DWORD, REG_SAM_FLAGS, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW,
                RegQueryValueExW,
            },
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    },
    core::{HRESULT, PCWSTR, PWSTR},
};

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Encode a UTF-8 Rust string as null-terminated UTF-16 for Win32 `W` APIs.
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Encode an `OsStr` losslessly as null-terminated UTF-16 for Win32 filesystem APIs.
pub(crate) fn wide_os(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Convert a `windows::core::Error` into `std::io::Error`.
pub(crate) fn win_to_io(err: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(err.code().0)
}

/// Convert a COM-allocated `PWSTR` to `Option<String>` and free it with `CoTaskMemFree`.
pub(crate) fn pwstr_to_string_and_free(ptr: PWSTR) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: caller passes a valid CoTaskMem-allocated null-terminated UTF-16 buffer.
    let text = unsafe { ptr.to_string().ok() };
    // SAFETY: `ptr` was allocated by COM (`CoTaskMemAlloc`) and is freed exactly once here.
    unsafe { CoTaskMemFree(Some(ptr.0.cast::<c_void>())) };
    text
}

/// Exclusively owned Win32 kernel `HANDLE` closed automatically on drop.
#[derive(Debug)]
pub(crate) struct OwnedHandle(pub HANDLE);

// SAFETY: Win32 kernel handles (pipes, events, tokens, files, processes) are safe to move/share.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    pub(crate) fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: this handle is exclusively owned by `OwnedHandle`.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Exclusively owned Win32 registry key handle (`HKEY`) closed automatically on drop.
pub(crate) struct RegKey(pub HKEY);

impl RegKey {
    pub(crate) fn open(
        root: HKEY,
        subkey: &str,
        access: REG_SAM_FLAGS,
    ) -> Result<Self, WIN32_ERROR> {
        let sk = wide(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `sk` is null-terminated UTF-16 and `hkey` is writable.
        let err = unsafe { RegOpenKeyExW(root, PCWSTR(sk.as_ptr()), Some(0), access, &mut hkey) };
        if err.is_ok() {
            Ok(Self(hkey))
        } else {
            Err(err)
        }
    }

    pub(crate) fn raw(&self) -> HKEY {
        self.0
    }

    pub(crate) fn read_dword(&self, name: &str) -> Option<u32> {
        let vn = wide(name);
        let mut data: u32 = 0;
        let mut size = size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE(0);
        // SAFETY: `self.0` is an open registry key, `vn` is null-terminated, `data` is 4 bytes.
        let err = unsafe {
            RegQueryValueExW(
                self.0,
                PCWSTR(vn.as_ptr()),
                None,
                Some(&mut kind),
                Some((&mut data as *mut u32).cast::<u8>()),
                Some(&mut size),
            )
        };
        (err.is_ok() && kind == REG_DWORD && size == size_of::<u32>() as u32).then_some(data)
    }

    pub(crate) fn read_string(
        &self,
        name: &str,
        allowed_types: &[REG_VALUE_TYPE],
    ) -> Option<(REG_VALUE_TYPE, String)> {
        let vn = wide(name);
        let mut size = 0u32;
        let mut kind = REG_VALUE_TYPE(0);
        // SAFETY: querying value type and byte length first.
        let err = unsafe {
            RegQueryValueExW(
                self.0,
                PCWSTR(vn.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut size),
            )
        };
        if !err.is_ok() || size < 2 || !allowed_types.contains(&kind) {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        // SAFETY: `buf` has capacity `size` bytes.
        let err = unsafe {
            RegQueryValueExW(
                self.0,
                PCWSTR(vn.as_ptr()),
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
        };
        if !err.is_ok() || !allowed_types.contains(&kind) {
            return None;
        }
        let valid_len = (size as usize).min(buf.len()) & !1;
        let u16s: Vec<u16> = buf[..valid_len]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&w| w != 0)
            .collect();
        Some((kind, String::from_utf16_lossy(&u16s)))
    }
}

impl Drop for RegKey {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: this key is exclusively owned by `RegKey`.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

/// RAII COM apartment guard matching `CoInitializeEx` with `CoUninitialize`.
pub(crate) struct ComGuard(bool);

impl ComGuard {
    /// Strictly initialize Single-Threaded Apartment (STA) for Win32 Shell APIs.
    /// Returns `Err(RPC_E_CHANGED_MODE)` if this thread is already initialized as MTA.
    pub(crate) fn sta() -> Result<Self, HRESULT> {
        // SAFETY: initializes COM on the current thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self(true))
        } else {
            Err(hr)
        }
    }

    /// Strictly initialize Multi-Threaded Apartment (MTA) for WASAPI / WinRT async calls.
    /// Returns `Err(RPC_E_CHANGED_MODE)` if this thread is already initialized as STA.
    pub(crate) fn mta() -> Result<Self, HRESULT> {
        // SAFETY: initializes COM on the current thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self(true))
        } else {
            Err(hr)
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches a prior S_OK/S_FALSE CoInitializeEx on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Execute `f` guaranteed to be on a COM STA thread (running inline when the current thread
/// is uninitialized or already STA, or on a short-lived STA helper thread if the caller is MTA).
pub(crate) fn with_sta<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    match ComGuard::sta() {
        Ok(_guard) => f(),
        Err(hr) if hr == RPC_E_CHANGED_MODE => thread::scope(|scope| {
            scope
                .spawn(move || {
                    let _guard = ComGuard::sta();
                    f()
                })
                .join()
                .expect("STA COM worker thread panicked")
        }),
        Err(_) => f(),
    }
}

/// Execute `f` guaranteed to be on a COM MTA thread (running inline when the current thread
/// is uninitialized or already MTA, or on a short-lived MTA helper thread if the caller is STA,
/// preventing WinRT `.join()` deadlocks on STA UI threads).
pub(crate) fn with_mta<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    match ComGuard::mta() {
        Ok(_guard) => f(),
        Err(hr) if hr == RPC_E_CHANGED_MODE => thread::scope(|scope| {
            scope
                .spawn(move || {
                    let _guard = ComGuard::mta();
                    f()
                })
                .join()
                .expect("MTA COM worker thread panicked")
        }),
        Err(_) => f(),
    }
}

/// Query `TokenUser` for a process handle into an align-8 `Vec<u64>` buffer
/// (avoiding align-1 `Vec<u8>` → align-8 `TOKEN_USER` undefined behavior).
pub(crate) fn token_user_buffer(process: HANDLE) -> io::Result<Vec<u64>> {
    let mut token = HANDLE::default();
    // SAFETY: `process` is a valid handle with `PROCESS_QUERY_LIMITED_INFORMATION` or `GetCurrentProcess()`.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.map_err(win_to_io)?;
    let token = OwnedHandle(token);

    let mut needed = 0u32;
    // SAFETY: first call probes the required byte size for `TokenUser`.
    let _ = unsafe { GetTokenInformation(token.raw(), TokenUser, None, 0, &mut needed) };
    if (needed as usize) < size_of::<TOKEN_USER>() {
        return Err(io::Error::last_os_error());
    }
    let words = (needed as usize).div_ceil(size_of::<u64>());
    let mut buf = vec![0u64; words];
    let byte_len = (words * size_of::<u64>()) as u32;
    // SAFETY: `buf` is 8-byte aligned and holds at least `needed` writable bytes.
    unsafe {
        GetTokenInformation(
            token.raw(),
            TokenUser,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            byte_len,
            &mut needed,
        )
    }
    .map_err(win_to_io)?;
    if (needed as usize) < size_of::<TOKEN_USER>() {
        return Err(io::Error::other("Truncated TOKEN_USER buffer"));
    }
    Ok(buf)
}

/// Extract the `PSID` pointing inside an align-8 `TokenUser` buffer returned by [`token_user_buffer`].
/// The returned `PSID` is valid only for the lifetime of `buf`.
pub(crate) fn sid_from_token_user_buf(buf: &[u64]) -> PSID {
    assert!(
        std::mem::size_of_val(buf) >= size_of::<TOKEN_USER>(),
        "TokenUser buffer smaller than TOKEN_USER"
    );
    // SAFETY: `buf` is align-8 (`u64`), >= `size_of::<TOKEN_USER>()`, and initialized by `GetTokenInformation(TokenUser)`.
    unsafe { (*(buf.as_ptr().cast::<TOKEN_USER>())).User.Sid }
}

/// Query the current process's `TokenUser` into an align-8 buffer.
pub(crate) fn current_user_sid_buf() -> io::Result<Vec<u64>> {
    // SAFETY: `GetCurrentProcess()` returns a valid pseudo-handle.
    token_user_buffer(unsafe { GetCurrentProcess() })
}

/// Format a valid `PSID` into its canonical SDDL string (e.g. `"S-1-5-21-..."`).
pub(crate) fn sid_to_string(sid: PSID) -> io::Result<String> {
    let mut sid_ptr = PWSTR::null();
    // SAFETY: `sid` is a valid SID pointer; `sid_ptr` is freed via `LocalFree` below.
    unsafe { ConvertSidToStringSidW(sid, &mut sid_ptr) }.map_err(win_to_io)?;
    // SAFETY: `sid_ptr` was allocated by `ConvertSidToStringSidW`.
    unsafe {
        let res = sid_ptr.to_string().map_err(io::Error::other);
        let _ = LocalFree(Some(HLOCAL(sid_ptr.0.cast::<c_void>())));
        res
    }
}

/// Return the current user's SID string (e.g. `"S-1-5-21-..."`) using an align-8 `TokenUser` buffer.
pub(crate) fn current_user_sid_string() -> io::Result<String> {
    let buf = current_user_sid_buf()?;
    sid_to_string(sid_from_token_user_buf(&buf))
}

/// Return `true` iff `pid` belongs to the same user SID as `current_sid`.
pub(crate) fn is_current_user_process(pid: u32, current_sid: PSID) -> bool {
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let handle = OwnedHandle(handle);
    let Ok(buf) = token_user_buffer(handle.raw()) else {
        return false;
    };
    let proc_sid = sid_from_token_user_buf(&buf);
    // SAFETY: both SIDs are valid for the duration of this call.
    unsafe { EqualSid(proc_sid, current_sid) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_user_sid_string_is_valid_sddl() {
        let sid = current_user_sid_string().expect("current user SID");
        assert!(sid.starts_with("S-1-"), "unexpected SID format: {sid}");
        let buf = current_user_sid_buf().expect("current user SID buf");
        assert!(is_current_user_process(
            std::process::id(),
            sid_from_token_user_buf(&buf)
        ));
    }

    #[test]
    fn wide_encodes_null_terminated_utf16() {
        assert_eq!(wide("Ab"), vec![b'A' as u16, b'b' as u16, 0]);
        assert_eq!(wide(""), vec![0]);
    }
}
