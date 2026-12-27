//! Private user-scoped Windows Named Pipe transport for `LocalSocket` / `LocalStream`.

use crate::processes::{LocalStream, SocketServer};
use std::{
    ffi::c_void,
    io::{self, ErrorKind, Read, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND,
            ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
            ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE,
            GetLastError, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
            OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe, WaitNamedPipeW,
            },
            Threading::{
                CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, SetEvent,
                WaitForMultipleObjects, WaitForSingleObject,
            },
        },
    },
    core::{PCWSTR, PWSTR},
};

const BUFFER_SIZE: u32 = 64 * 1024;
const DEFAULT_TIMEOUT_MS: u64 = 5_000;
const INFINITE_TIMEOUT: u64 = u64::MAX;

#[derive(Debug)]
struct OwnedHandle(HANDLE);

// SAFETY: Win32 pipe and event handles are kernel objects safe to move/use across threads.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: this handle is exclusively owned by OwnedHandle.
            unsafe {
                let _ = CancelIoEx(self.0, None);
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct SecurityDescriptor {
    raw: PSECURITY_DESCRIPTOR,
}

impl SecurityDescriptor {
    /// Build a protected DACL granting full access exclusively to the current user SID.
    fn current_user_only() -> io::Result<Self> {
        let mut token = HANDLE::default();
        // SAFETY: current process handle is valid for TOKEN_QUERY.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
            .map_err(win_to_io)?;
        let _token = OwnedHandle(token);

        let mut needed = 0u32;
        // SAFETY: querying required buffer size for TokenUser.
        let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
        if needed == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u8; needed as usize];
        // SAFETY: `buf` is at least `needed` bytes and writable.
        unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                needed,
                &mut needed,
            )
        }
        .map_err(win_to_io)?;

        // SAFETY: TokenUser starts with TOKEN_USER inside `buf`.
        let user = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) };
        let mut sid_ptr = PWSTR::null();
        // SAFETY: `user.User.Sid` is valid for the lifetime of `buf`.
        unsafe { ConvertSidToStringSidW(user.User.Sid, &mut sid_ptr) }.map_err(win_to_io)?;
        let sid_str = unsafe {
            let s = sid_ptr.to_string().map_err(io::Error::other);
            let _ = LocalFree(Some(HLOCAL(sid_ptr.0.cast::<c_void>())));
            s?
        };

        // Protected DACL: grant Generic All only to the current user SID.
        let sddl = wide(&format!("D:P(A;;GA;;;{sid_str})"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `sddl` is null-terminated UTF-16 and `sd` is freed in Drop.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        }
        .map_err(win_to_io)?;

        Ok(Self { raw: sd })
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.raw.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.raw.0.is_null() {
            // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.raw.0)));
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn win_to_io(err: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(err.code().0)
}

fn normalize_data_path(data: &Path) -> String {
    // Canonicalize the longest existing prefix so connect() before listen() derives the same name.
    let mut existing = data.to_path_buf();
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(|n| n.to_os_string()) else {
            break;
        };
        tail.push(name);
        if !existing.pop() {
            break;
        }
    }
    let mut resolved = existing.canonicalize().unwrap_or(existing);
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    let raw = resolved.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

pub(crate) fn pipe_name(data: &Path) -> Vec<u16> {
    let normalized = normalize_data_path(data);
    let digest = super::sha256(normalized.as_bytes());
    let mut name = String::from(r"\\.\pipe\bip-");
    for byte in &digest[..16] {
        use std::fmt::Write as _;
        let _ = write!(&mut name, "{byte:02x}");
    }
    wide(&name)
}

fn create_event() -> io::Result<OwnedHandle> {
    // SAFETY: manual-reset, initially non-signaled, unnamed event.
    let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(win_to_io)?;
    Ok(OwnedHandle(handle))
}

fn create_pipe_instance(name: &[u16], sd: &SecurityDescriptor, first: bool) -> io::Result<OwnedHandle> {
    let mut sa = sd.attributes();
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: `name` is null-terminated UTF-16 and `sa` points to a valid security descriptor.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            open_mode,
            pipe_mode,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER_SIZE,
            BUFFER_SIZE,
            DEFAULT_TIMEOUT_MS as u32,
            Some(&mut sa as *mut SECURITY_ATTRIBUTES as *const SECURITY_ATTRIBUTES),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            return Err(io::Error::new(
                ErrorKind::AddrInUse,
                "Another Bip instance is already listening on this profile",
            ));
        }
        return Err(io::Error::from_raw_os_error(err.0 as i32));
    }
    Ok(OwnedHandle(handle))
}

#[derive(Debug)]
pub(crate) struct PipeStream {
    handle: OwnedHandle,
    read_timeout_ms: AtomicU64,
    write_timeout_ms: AtomicU64,
}

impl PipeStream {
    fn new(handle: OwnedHandle, read_timeout: Option<Duration>, write_timeout: Option<Duration>) -> Self {
        Self {
            handle,
            read_timeout_ms: AtomicU64::new(duration_to_ms(read_timeout)),
            write_timeout_ms: AtomicU64::new(duration_to_ms(write_timeout)),
        }
    }

    pub(crate) fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        self.read_timeout_ms.store(duration_to_ms(dur), Ordering::Release);
        Ok(())
    }

    pub(crate) fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        self.write_timeout_ms.store(duration_to_ms(dur), Ordering::Release);
        Ok(())
    }

    pub(crate) fn peer_closed(&mut self) -> bool {
        let mut scratch = [0u8; 256];
        for _ in 0..64 {
            let mut avail = 0u32;
            // SAFETY: valid pipe handle; only checking readable byte count and pipe health.
            let ok = unsafe {
                PeekNamedPipe(
                    self.handle.raw(),
                    None,
                    0,
                    None,
                    Some(&mut avail),
                    None,
                )
            };
            if ok.is_err() {
                return true;
            }
            if avail == 0 {
                return false;
            }
            let want = (avail as usize).min(scratch.len());
            match self.read_with_timeout(&mut scratch[..want], 100) {
                Ok(0) | Err(_) => return true,
                Ok(_) => continue,
            }
        }
        false
    }

    fn read_with_timeout(&mut self, buf: &mut [u8], timeout_ms: u64) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let event = create_event()?;
        let mut overlapped = OVERLAPPED {
            hEvent: event.raw(),
            ..Default::default()
        };
        let mut read = 0u32;
        // SAFETY: `buf` and `overlapped` remain alive until the I/O finishes or is cancelled.
        let res = unsafe {
            ReadFile(
                self.handle.raw(),
                Some(buf),
                Some(&mut read),
                Some(&mut overlapped),
            )
        };
        match res {
            Ok(()) => Ok(read as usize),
            Err(_) => {
                let err = unsafe { GetLastError() };
                if err == ERROR_BROKEN_PIPE || err == ERROR_PIPE_NOT_CONNECTED {
                    return Ok(0);
                }
                if err != ERROR_IO_PENDING {
                    return Err(io::Error::from_raw_os_error(err.0 as i32));
                }
                let wait = wait_timeout_ms(timeout_ms);
                // SAFETY: `event` is valid.
                let status = unsafe { WaitForSingleObject(event.raw(), wait) };
                if status == WAIT_TIMEOUT {
                    unsafe {
                        let _ = CancelIoEx(self.handle.raw(), Some(&overlapped));
                        let _ = GetOverlappedResult(self.handle.raw(), &overlapped, &mut read, true);
                    }
                    return Err(io::Error::new(ErrorKind::TimedOut, "Pipe read timed out"));
                }
                if status != WAIT_OBJECT_0 {
                    unsafe {
                        let _ = CancelIoEx(self.handle.raw(), Some(&overlapped));
                        let _ = GetOverlappedResult(self.handle.raw(), &overlapped, &mut read, true);
                    }
                    return Err(io::Error::last_os_error());
                }
                // SAFETY: overlapped I/O signaled completion.
                match unsafe { GetOverlappedResult(self.handle.raw(), &overlapped, &mut read, false) } {
                    Ok(()) => Ok(read as usize),
                    Err(_) => {
                        let last = unsafe { GetLastError() };
                        if last == ERROR_BROKEN_PIPE || last == ERROR_PIPE_NOT_CONNECTED {
                            Ok(0)
                        } else {
                            Err(io::Error::from_raw_os_error(last.0 as i32))
                        }
                    }
                }
            }
        }
    }

    fn write_with_timeout(&mut self, buf: &[u8], timeout_ms: u64) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let event = create_event()?;
        let mut overlapped = OVERLAPPED {
            hEvent: event.raw(),
            ..Default::default()
        };
        let mut written = 0u32;
        // SAFETY: `buf` and `overlapped` remain alive until I/O finishes or is cancelled.
        let res = unsafe {
            WriteFile(
                self.handle.raw(),
                Some(buf),
                Some(&mut written),
                Some(&mut overlapped),
            )
        };
        match res {
            Ok(()) => Ok(written as usize),
            Err(_) => {
                let err = unsafe { GetLastError() };
                if err == ERROR_BROKEN_PIPE || err == ERROR_NO_DATA || err == ERROR_PIPE_NOT_CONNECTED {
                    return Err(io::Error::new(ErrorKind::BrokenPipe, "Pipe closed by peer"));
                }
                if err != ERROR_IO_PENDING {
                    return Err(io::Error::from_raw_os_error(err.0 as i32));
                }
                let wait = wait_timeout_ms(timeout_ms);
                let status = unsafe { WaitForSingleObject(event.raw(), wait) };
                if status == WAIT_TIMEOUT {
                    unsafe {
                        let _ = CancelIoEx(self.handle.raw(), Some(&overlapped));
                        let _ = GetOverlappedResult(self.handle.raw(), &overlapped, &mut written, true);
                    }
                    return Err(io::Error::new(ErrorKind::TimedOut, "Pipe write timed out"));
                }
                if status != WAIT_OBJECT_0 {
                    unsafe {
                        let _ = CancelIoEx(self.handle.raw(), Some(&overlapped));
                        let _ = GetOverlappedResult(self.handle.raw(), &overlapped, &mut written, true);
                    }
                    return Err(io::Error::last_os_error());
                }
                match unsafe {
                    GetOverlappedResult(self.handle.raw(), &overlapped, &mut written, false)
                } {
                    Ok(()) => Ok(written as usize),
                    Err(_) => {
                        let last = unsafe { GetLastError() };
                        if last == ERROR_BROKEN_PIPE
                            || last == ERROR_NO_DATA
                            || last == ERROR_PIPE_NOT_CONNECTED
                        {
                            Err(io::Error::new(ErrorKind::BrokenPipe, "Pipe closed by peer"))
                        } else {
                            Err(io::Error::from_raw_os_error(last.0 as i32))
                        }
                    }
                }
            }
        }
    }
}

impl Read for PipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let timeout = self.read_timeout_ms.load(Ordering::Acquire);
        self.read_with_timeout(buf, timeout)
    }
}

impl Write for PipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let timeout = self.write_timeout_ms.load(Ordering::Acquire);
        self.write_with_timeout(buf, timeout)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn duration_to_ms(dur: Option<Duration>) -> u64 {
    match dur {
        None => INFINITE_TIMEOUT,
        Some(d) => d.as_millis().min(u32::MAX as u128 - 1) as u64,
    }
}

fn wait_timeout_ms(ms: u64) -> u32 {
    if ms == INFINITE_TIMEOUT {
        INFINITE
    } else {
        ms.min(u32::MAX as u64 - 1) as u32
    }
}

pub(crate) struct PipeServer {
    stopped: Arc<AtomicBool>,
    stop_event: Arc<OwnedHandle>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // SAFETY: stop_event is a valid manual-reset event handle.
        unsafe {
            let _ = SetEvent(self.stop_event.raw());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn listen(
    data: &Path,
    accept: impl Fn(LocalStream) + Send + 'static,
) -> io::Result<SocketServer> {
    let name = pipe_name(data);
    let sd = SecurityDescriptor::current_user_only()?;
    let first_pipe = create_pipe_instance(&name, &sd, true)?;
    let stop_event = Arc::new(create_event()?);
    let stopped = Arc::new(AtomicBool::new(false));
    let thread_stopped = stopped.clone();
    let thread_stop = stop_event.clone();

    let worker = thread::Builder::new()
        .name("bip-pipe".into())
        .spawn(move || {
            let Ok(sd) = SecurityDescriptor::current_user_only() else {
                return;
            };
            let mut current = Some(first_pipe);
            while !thread_stopped.load(Ordering::Acquire) {
                let pipe = match current.take() {
                    Some(p) => p,
                    None => match create_pipe_instance(&name, &sd, false) {
                        Ok(p) => p,
                        Err(_) => {
                            thread::sleep(Duration::from_millis(25));
                            continue;
                        }
                    },
                };
                let Ok(connect_event) = create_event() else {
                    break;
                };
                let mut overlapped = OVERLAPPED {
                    hEvent: connect_event.raw(),
                    ..Default::default()
                };
                // SAFETY: `pipe` and `overlapped` stay alive until connected or cancelled.
                let connected = match unsafe { ConnectNamedPipe(pipe.raw(), Some(&mut overlapped)) }
                {
                    Ok(()) => true,
                    Err(_) => {
                        let err = unsafe { GetLastError() };
                        if err == ERROR_PIPE_CONNECTED {
                            true
                        } else if err == ERROR_IO_PENDING {
                            let handles = [connect_event.raw(), thread_stop.raw()];
                            let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                            if wait == WAIT_OBJECT_0 {
                                let mut dummy = 0u32;
                                unsafe {
                                    GetOverlappedResult(pipe.raw(), &overlapped, &mut dummy, false)
                                }
                                .is_ok()
                            } else {
                                // Stop signaled (WAIT_OBJECT_0 + 1) or wait failed.
                                let mut dummy = 0u32;
                                unsafe {
                                    let _ = CancelIoEx(pipe.raw(), Some(&overlapped));
                                    let _ = GetOverlappedResult(
                                        pipe.raw(),
                                        &overlapped,
                                        &mut dummy,
                                        true,
                                    );
                                }
                                break;
                            }
                        } else if err == ERROR_OPERATION_ABORTED {
                            break;
                        } else {
                            false
                        }
                    }
                };
                if thread_stopped.load(Ordering::Acquire) {
                    break;
                }
                if connected {
                    // Create the next listening instance immediately so concurrent clients never hit NOT_FOUND.
                    current = create_pipe_instance(&name, &sd, false).ok();
                    let timeout = Duration::from_millis(DEFAULT_TIMEOUT_MS);
                    let stream = LocalStream::from_windows(PipeStream::new(
                        pipe,
                        Some(timeout),
                        Some(timeout),
                    ));
                    accept(stream);
                }
            }
        })?;

    Ok(SocketServer::from_windows(PipeServer {
        stopped,
        stop_event,
        worker: Some(worker),
    }))
}

pub(crate) fn connect(data: &Path) -> io::Result<LocalStream> {
    let name = pipe_name(data);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        // SAFETY: `name` is null-terminated UTF-16.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        };
        match handle {
            Ok(h) if !h.is_invalid() => {
                let timeout = Duration::from_millis(DEFAULT_TIMEOUT_MS);
                return Ok(LocalStream::from_windows(PipeStream::new(
                    OwnedHandle(h),
                    Some(timeout),
                    Some(timeout),
                )));
            }
            Ok(_) => return Err(io::Error::new(ErrorKind::NotFound, "Bip is not running")),
            Err(_) => {
                let err = unsafe { GetLastError() };
                if err == ERROR_FILE_NOT_FOUND {
                    return Err(io::Error::new(ErrorKind::NotFound, "Bip is not running"));
                }
                if err == ERROR_PIPE_BUSY {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return Err(io::Error::new(ErrorKind::TimedOut, "Bip pipe busy"));
                    }
                    let wait_ms = remaining.as_millis().min(250) as u32;
                    // SAFETY: `name` is null-terminated UTF-16.
                    let _ = unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), wait_ms) };
                    continue;
                }
                return Err(io::Error::from_raw_os_error(err.0 as i32));
            }
        }
    }
}
