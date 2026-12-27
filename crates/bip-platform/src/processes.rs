//! Local IPC and on-demand discovery of user processes. No background polling.
#[cfg(target_os = "macos")]
use crate::{Desktop, Mac};
#[cfg(target_os = "macos")]
use objc2_foundation::NSString;
#[cfg(unix)]
use std::{
    fs::{self, DirBuilder, File, OpenOptions, Permissions},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        io::AsRawFd,
        net::{UnixListener, UnixStream},
    },
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
#[cfg(target_os = "macos")]
use std::{mem::MaybeUninit, process::Command, ptr::null};
#[cfg(not(target_os = "windows"))]
use std::io::ErrorKind;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
    time::Duration,
};

/// Cross-platform local IPC stream (Unix domain socket on Unix, named pipe on Windows).
#[derive(Debug)]
pub struct LocalStream {
    #[cfg(unix)]
    inner: UnixStream,
    #[cfg(target_os = "windows")]
    inner: crate::windows::ipc::PipeStream,
    #[cfg(not(any(unix, target_os = "windows")))]
    _private: (),
}

impl LocalStream {
    #[cfg(unix)]
    pub(crate) fn from_unix(inner: UnixStream) -> Self {
        Self { inner }
    }

    #[cfg(target_os = "windows")]
    pub(crate) fn from_windows(inner: crate::windows::ipc::PipeStream) -> Self {
        Self { inner }
    }

    pub fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        #[cfg(any(unix, target_os = "windows"))]
        {
            self.inner.set_read_timeout(dur)
        }
        #[cfg(not(any(unix, target_os = "windows")))]
        {
            let _ = dur;
            Err(io::Error::new(
                ErrorKind::Unsupported,
                "Local IPC stream is not implemented on this platform yet",
            ))
        }
    }

    pub fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        #[cfg(any(unix, target_os = "windows"))]
        {
            self.inner.set_write_timeout(dur)
        }
        #[cfg(not(any(unix, target_os = "windows")))]
        {
            let _ = dur;
            Err(io::Error::new(
                ErrorKind::Unsupported,
                "Local IPC stream is not implemented on this platform yet",
            ))
        }
    }

    pub fn peer_closed(&mut self) -> bool {
        #[cfg(unix)]
        {
            let fd = self.inner.as_raw_fd();
            let mut byte = 0u8;
            loop {
                // SAFETY: `fd` is owned by `self.inner`; `byte` is a 1-byte writable buffer.
                // MSG_PEEK never removes queued bytes from the receive buffer.
                let rc = unsafe {
                    libc::recv(
                        fd,
                        (&raw mut byte).cast(),
                        1,
                        libc::MSG_PEEK | libc::MSG_DONTWAIT,
                    )
                };
                if rc == 0 {
                    return true;
                }
                if rc > 0 {
                    // Unread data is buffered; check for peer hangup/error non-destructively.
                    let mut pfd = libc::pollfd {
                        fd,
                        events: 0,
                        revents: 0,
                    };
                    // SAFETY: single valid fd polled with 0ms timeout.
                    let prc = unsafe { libc::poll(&mut pfd, 1, 0) };
                    return prc > 0
                        && (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0;
                }
                let err = io::Error::last_os_error();
                if err.kind() == ErrorKind::Interrupted {
                    continue;
                }
                return err.kind() != ErrorKind::WouldBlock;
            }
        }
        #[cfg(target_os = "windows")]
        {
            self.inner.peer_closed()
        }
        #[cfg(not(any(unix, target_os = "windows")))]
        {
            true
        }
    }
}

impl Read for LocalStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        #[cfg(any(unix, target_os = "windows"))]
        {
            self.inner.read(buf)
        }
        #[cfg(not(any(unix, target_os = "windows")))]
        {
            let _ = buf;
            Err(io::Error::new(
                ErrorKind::Unsupported,
                "Local IPC stream is not implemented on this platform yet",
            ))
        }
    }
}

impl Write for LocalStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(any(unix, target_os = "windows"))]
        {
            self.inner.write(buf)
        }
        #[cfg(not(any(unix, target_os = "windows")))]
        {
            let _ = buf;
            Err(io::Error::new(
                ErrorKind::Unsupported,
                "Local IPC stream is not implemented on this platform yet",
            ))
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        #[cfg(any(unix, target_os = "windows"))]
        {
            self.inner.flush()
        }
        #[cfg(not(any(unix, target_os = "windows")))]
        {
            Ok(())
        }
    }
}

pub trait LocalSocket {
    fn data_dir(&self) -> Result<PathBuf, String>;
    fn listen(
        &self,
        data: &Path,
        accept: impl Fn(LocalStream) + Send + 'static,
    ) -> io::Result<SocketServer>;
    fn connect(&self, data: &Path) -> io::Result<LocalStream>;
}

#[must_use = "keep the socket alive for the lifetime of the kernel"]
pub struct SocketServer {
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(unix)]
    _lock: File,
    #[cfg(unix)]
    stopped: Arc<AtomicBool>,
    #[cfg(unix)]
    worker: Option<thread::JoinHandle<()>>,
    #[cfg(target_os = "windows")]
    _inner: crate::windows::ipc::PipeServer,
}

#[cfg(target_os = "windows")]
impl SocketServer {
    pub(crate) fn from_windows(inner: crate::windows::ipc::PipeServer) -> Self {
        Self { _inner: inner }
    }
}

#[cfg(unix)]
impl Drop for SocketServer {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // Wake the blocking accept without a timer when the kernel is idle.
        let woke = UnixStream::connect(&self.path).is_ok();
        if let Some(worker) = self.worker.take()
            && (woke || worker.is_finished())
        {
            let _ = worker.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(unix)]
fn uid() -> u32 {
    // SAFETY: geteuid has no arguments or preconditions.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
fn socket_path(data: &Path, create: bool) -> io::Result<PathBuf> {
    let dir = data.join("run");
    if create {
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    }
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != uid() || meta.mode() & 0o777 != 0o700 {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "Expected a private Bip run directory (0700)",
        ));
    }
    Ok(dir.join("bip.sock"))
}

#[cfg(unix)]
fn check_socket(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.file_type().is_socket() || meta.uid() != uid() || meta.mode() & 0o777 != 0o600 {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "Not a private Bip socket (0600)",
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn private_stream(stream: UnixStream, timeout: u64) -> io::Result<LocalStream> {
    let (mut user, mut group) = (0, 0);
    // SAFETY: the connected stream owns this fd and both output pointers are writable.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut user, &mut group) } != 0 || user != uid()
    {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "Wrong Bip socket owner",
        ));
    }
    stream.set_read_timeout(Some(Duration::from_secs(timeout)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    Ok(LocalStream::from_unix(stream))
}

#[cfg(target_os = "macos")]
impl LocalSocket for Mac {
    fn data_dir(&self) -> Result<PathBuf, String> {
        if let Some(data) = std::env::var_os("BIP_DATA_DIR").filter(|v| !v.is_empty()) {
            return Ok(data.into());
        }
        Ok(std::env::home_dir()
            .ok_or("Home folder unavailable")?
            .join("Library/Application Support/com.frixaco.bip"))
    }

    fn listen(
        &self,
        data: &Path,
        accept: impl Fn(LocalStream) + Send + 'static,
    ) -> io::Result<SocketServer> {
        let path = socket_path(data, true)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path.with_extension("lock"))?;
        lock.try_lock().map_err(|e| match e {
            fs::TryLockError::WouldBlock => {
                io::Error::new(ErrorKind::AddrInUse, "Bip is already running")
            }
            fs::TryLockError::Error(e) => e,
        })?;
        // Only remove an abandoned socket; never unlink a file, symlink or live listener.
        match check_socket(&path) {
            Ok(()) => match UnixStream::connect(&path) {
                Err(e) if e.kind() == ErrorKind::ConnectionRefused => fs::remove_file(&path)?,
                Err(e) => return Err(e),
                Ok(_) => {
                    return Err(io::Error::new(
                        ErrorKind::AddrInUse,
                        "Bip is already running",
                    ));
                }
            },
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let worker = thread::Builder::new()
            .name("bip socket".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(stream) = stream.and_then(|s| private_stream(s, 5)) {
                        accept(stream);
                    }
                }
            })?;
        Ok(SocketServer {
            path,
            _lock: lock,
            stopped,
            worker: Some(worker),
        })
    }

    fn connect(&self, data: &Path) -> io::Result<LocalStream> {
        let path = socket_path(data, false)?;
        check_socket(&path)?;
        private_stream(UnixStream::connect(path)?, 60)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Process {
    pub id: String,
    pub pid: i32,
    pub name: String,
    pub address: Option<SocketAddr>,
}

pub trait Processes {
    fn processes(&self, names: &[String]) -> Result<Vec<Process>, String>;
    fn open_server(&self, names: &[String], id: &str) -> Result<(), String>;
    fn stop_server(&self, names: &[String], id: &str, force: bool) -> Result<(), String>;
}

fn listeners(output: &str) -> BTreeMap<i32, BTreeSet<SocketAddr>> {
    let mut rows = BTreeMap::<i32, BTreeSet<SocketAddr>>::new();
    let mut pid = None;
    let mut v6 = false;
    for field in output.lines() {
        if let Some(p) = field.strip_prefix('p') {
            pid = p.parse().ok().filter(|p| *p > 1);
            v6 = false;
        } else if let Some(kind) = field.strip_prefix('t') {
            v6 = kind == "IPv6";
        } else if let (Some(pid), Some(name)) = (pid, field.strip_prefix('n')) {
            let Some((host, port)) = name.rsplit_once(':') else {
                continue;
            };
            let Some(port) = port.parse::<u16>().ok().filter(|p| *p != 0) else {
                continue;
            };
            let ip = match host.trim_matches(['[', ']']) {
                "*" if v6 => IpAddr::V6(Ipv6Addr::LOCALHOST),
                "::" => IpAddr::V6(Ipv6Addr::LOCALHOST),
                "*" | "0.0.0.0" => IpAddr::V4(Ipv4Addr::LOCALHOST),
                host => match host.parse::<IpAddr>() {
                    Ok(ip) => ip,
                    Err(_) => continue,
                },
            };
            rows.entry(pid)
                .or_default()
                .insert(SocketAddr::new(ip, port));
        }
    }
    rows
}

#[cfg(target_os = "macos")]
fn executable(path: &Path) -> Option<String> {
    if !path.is_absolute()
        || ["/System", "/Library", "/bin", "/sbin"]
            .iter()
            .any(|dir| path.starts_with(dir))
        || (path.starts_with("/usr") && !path.starts_with("/usr/local"))
        || path.ancestors().any(|dir| {
            dir.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("app"))
        })
    {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    (!name.contains(char::is_control)).then(|| name.to_owned())
}

#[cfg(target_os = "macos")]
fn identity(pid: i32) -> Option<(String, u64)> {
    if pid <= 1 || pid as u32 == std::process::id() {
        return None;
    }
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: both calls get their output buffer's exact capacity. Only read complete results.
    let info = unsafe {
        if libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        ) != size
        {
            return None;
        }
        info.assume_init()
    };
    if info.pbi_uid != uid() || info.pbi_ruid != uid() || info.pbi_svuid != uid() {
        return None;
    }
    let mut path = [0; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    let path = std::str::from_utf8(path.get(..usize::try_from(len).ok()?)?).ok()?;
    Some((
        executable(Path::new(path))?,
        info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
    ))
}

fn collect(
    ports: BTreeMap<i32, BTreeSet<SocketAddr>>,
    names: &[String],
    identify: impl Fn(i32) -> Option<(String, u64)>,
) -> Vec<Process> {
    let mut rows = Vec::new();
    for (pid, addresses) in ports {
        let Some((name, start)) = identify(pid) else {
            continue;
        };
        if addresses.is_empty() && !names.contains(&name) {
            continue;
        }
        let mut add = |address: Option<SocketAddr>| {
            rows.push(Process {
                id: format!(
                    "{pid}-{start}-{}",
                    address.map(|a| a.to_string()).unwrap_or_default()
                ),
                pid,
                name: name.clone(),
                address,
            })
        };
        if addresses.is_empty() {
            add(None);
        }
        for addr in addresses {
            add(Some(addr));
        }
    }
    rows
}

#[cfg(target_os = "macos")]
fn confirm(row: &Process, force: bool) -> bool {
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFUserNotificationDisplayAlert(
            timeout: f64,
            flags: usize,
            icon: *const (),
            sound: *const (),
            localization: *const (),
            header: *const NSString,
            message: *const NSString,
            default: *const NSString,
            alternate: *const NSString,
            other: *const NSString,
            response: *mut usize,
        ) -> i32;
    }
    let action = if force { "Force Stop" } else { "Stop" };
    let header = NSString::from_str(&format!("Bip: {action} {} (PID {})?", row.name, row.pid));
    let cancel = NSString::from_str("Cancel");
    let action = NSString::from_str(action);
    let mut response = 0;
    // SAFETY: NSString bridges to CFString. All references outlive the synchronous dialog.
    // Cancel is the default. Only an explicit alternate response permits the signal.
    let status = unsafe {
        CFUserNotificationDisplayAlert(
            30.,
            2,
            null(),
            null(),
            null(),
            &*header,
            null(),
            &*cancel,
            &*action,
            null(),
            &mut response,
        )
    };
    // CFUserNotificationDisplayAlert encodes the button in the low 2 bits
    // (kCFUserNotificationAlternateResponse == 1).
    status == 0 && (response & 0x3) == 1
}

fn confirmed_pid(
    resolve: impl Fn() -> Result<Process, String>,
    ask: impl FnOnce(&Process) -> bool,
) -> Result<i32, String> {
    let target = resolve()?;
    if !ask(&target) {
        return Err("Stop cancelled".into());
    }
    if resolve()? != target {
        return Err("Process changed during confirmation".into());
    }
    Ok(target.pid)
}

#[cfg(target_os = "macos")]
impl Processes for Mac {
    fn processes(&self, names: &[String]) -> Result<Vec<Process>, String> {
        let user = uid().to_string();
        let result = Command::new("/usr/sbin/lsof")
            .args(["-nP", "-a", "-u", &user, "-iTCP", "-sTCP:LISTEN", "-Fptn"])
            .output()
            .map_err(|e| e.to_string())?;
        // lsof exits with 1 when no sockets match.
        if !result.status.success()
            && !(result.status.code() == Some(1) && result.stderr.is_empty())
        {
            return Err("Could not list listening sockets".into());
        }
        let mut ports = listeners(&String::from_utf8_lossy(&result.stdout));
        if !names.is_empty() {
            let result = Command::new("/bin/ps")
                .args(["-U", &user, "-o", "pid="])
                .output()
                .map_err(|e| e.to_string())?;
            if !result.status.success() {
                return Err("Could not list user processes".into());
            }
            for pid in String::from_utf8_lossy(&result.stdout)
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
            {
                ports.entry(pid).or_default();
            }
        }
        Ok(collect(ports, names, identity))
    }

    fn open_server(&self, names: &[String], id: &str) -> Result<(), String> {
        let address = self
            .processes(names)?
            .into_iter()
            .find(|p| p.id == id)
            .and_then(|p| p.address)
            .ok_or("Server no longer available")?;
        self.open(&format!("http://{address}"), false)
    }

    fn stop_server(&self, names: &[String], id: &str, force: bool) -> Result<(), String> {
        let pid = confirmed_pid(
            || {
                self.processes(names)?
                    .into_iter()
                    .find(|p| p.id == id)
                    .ok_or_else(|| "Process no longer available".into())
            },
            |p| confirm(p, force),
        )?;
        // SAFETY: only a positive, user-owned PID, rechecked by start time after confirmation.
        if unsafe { libc::kill(pid, if force { libc::SIGKILL } else { libc::SIGTERM }) } != 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn unique_listeners_and_opted_in_processes_only() {
        let mut ports = listeners(
            "p42\ntIPv4\nn*:8123\nn127.0.0.1:8123\ntIPv6\nn[::1]:3000\n\
                                   p43\nn*:8080\np44\nnbad-host:1234\nn*:65536\np-1\nn*:80\n",
        );
        ports.entry(45).or_default();
        ports.entry(46).or_default();
        let rows = collect(ports, &["opencode".into()], |pid| {
            let path = match pid {
                42 => "/usr/local/bin/node",
                43 => "/Applications/Example.app/Contents/MacOS/Example",
                45 => "/opt/homebrew/bin/opencode",
                _ => "/opt/homebrew/bin/unlisted",
            };
            Some((executable(Path::new(path))?, 10))
        });
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].address.unwrap().to_string(), "127.0.0.1:8123");
        assert_eq!(rows[1].address.unwrap().to_string(), "[::1]:3000");
        assert_eq!(rows[2].name, "opencode");
        assert!(rows[2].address.is_none());
        for path in [
            "/System/Library/agent",
            "/usr/bin/helper",
            "/tmp/demo.APP/binary",
            "relative",
        ] {
            assert!(executable(Path::new(path)).is_none());
        }
    }

    #[test]
    fn stop_requires_consent_and_an_unchanged_process() {
        let row = |start| {
            collect(listeners("p42\nn*:3000"), &[], |_| {
                Some(("node".into(), start))
            })
            .remove(0)
        };
        assert!(confirmed_pid(|| Ok(row(1)), |_| false).is_err());
        let start = std::cell::Cell::new(1);
        assert!(
            confirmed_pid(
                || Ok(row(start.get())),
                |_| {
                    start.set(2);
                    true
                }
            )
            .is_err()
        );
        assert_eq!(confirmed_pid(|| Ok(row(1)), |_| true), Ok(42));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn local_socket_enforces_private_permissions_rejects_symlinks_and_recovers_stale() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let server = Mac
            .listen(dir.path(), move |mut stream| {
                let mut buf = [0u8; 4];
                if stream.read_exact(&mut buf).is_ok() {
                    let _ = stream.write_all(&buf);
                    let _ = tx.send(buf);
                }
            })
            .unwrap();

        let run_dir = dir.path().join("run");
        let sock_path = run_dir.join("bip.sock");
        assert_eq!(run_dir.symlink_metadata().unwrap().mode() & 0o777, 0o700);
        assert_eq!(sock_path.symlink_metadata().unwrap().mode() & 0o777, 0o600);

        let mut client = Mac.connect(dir.path()).unwrap();
        client.write_all(b"ping").unwrap();
        let mut reply = [0u8; 4];
        client.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"ping");
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), *b"ping");

        // Second listener on the same active socket fails with AddrInUse.
        assert_eq!(
            Mac.listen(dir.path(), |_| {}).err().unwrap().kind(),
            ErrorKind::AddrInUse
        );
        drop(server);
        assert!(!sock_path.exists());

        // Stale socket left on disk with 0600 mode is cleaned up and replaced.
        {
            let stale = UnixListener::bind(&sock_path).unwrap();
            fs::set_permissions(&sock_path, Permissions::from_mode(0o600)).unwrap();
            drop(stale);
        }
        assert!(sock_path.exists());
        let recovered = Mac.listen(dir.path(), |_| {}).unwrap();
        drop(recovered);

        // Symlink in place of socket must be rejected without unlinking.
        let decoy = dir.path().join("decoy");
        fs::write(&decoy, b"keep").unwrap();
        symlink(&decoy, &sock_path).unwrap();
        assert_eq!(
            Mac.listen(dir.path(), |_| {}).err().unwrap().kind(),
            ErrorKind::PermissionDenied
        );
        assert_eq!(
            Mac.connect(dir.path()).err().unwrap().kind(),
            ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&decoy).unwrap(), b"keep");
    }

    #[cfg(unix)]
    #[test]
    fn peer_closed_is_non_destructive_and_detects_eof() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut local = LocalStream::from_unix(a);

        // Open peer with no bytes queued.
        assert!(!local.peer_closed());

        // Unread bytes must not be discarded by peer_closed().
        b.write_all(b"hello world").unwrap();
        assert!(!local.peer_closed());
        let mut buf = [0u8; 11];
        local.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"hello world");

        // Closing peer is detected.
        drop(b);
        assert!(local.peer_closed());
    }
}
