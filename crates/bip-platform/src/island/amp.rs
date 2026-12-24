//! One read-only Amp feed per process. The stop pipe wakes both an idle
//! stream (including a partial line) and the delay between connections.
use crate::Mac;
use block2::RcBlock;
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSOperationQueue, NSString};
use std::{
    env,
    ffi::{CStr, CString},
    io::{self, PipeReader, PipeWriter, Read},
    os::fd::AsRawFd,
    ptr,
    sync::{Mutex, OnceLock},
    thread,
};

pub trait Agents {
    /// `None` means a connection ended, not that any thread finished.
    fn watch_amp(
        &self,
        enabled: bool,
        update: impl Fn(Option<&[u8]>) + Send + Sync + 'static,
    ) -> Result<(), String>;
    fn agent_sound(&self, waiting: bool);
}

static WATCH: Mutex<Option<(PipeWriter, thread::JoinHandle<()>)>> = Mutex::new(None);

extern "C" fn stop() {
    if let Ok(mut watch) = WATCH.lock()
        && let Some((writer, worker)) = watch.take()
    {
        drop(writer);
        let _ = worker.join();
    }
}

impl Agents for Mac {
    fn watch_amp(
        &self,
        enabled: bool,
        update: impl Fn(Option<&[u8]>) + Send + Sync + 'static,
    ) -> Result<(), String> {
        if !enabled {
            stop();
            return Ok(());
        }
        let mut watch = WATCH.lock().map_err(|_| "Amp monitor unavailable")?;
        if watch.is_some() {
            return Ok(());
        }
        // Statics don't run destructors on normal application exit.
        static CLEANUP: OnceLock<bool> = OnceLock::new();
        // SAFETY: stop has C linkage and lives for the rest of the process.
        if !CLEANUP.get_or_init(|| unsafe { libc::atexit(stop) == 0 }) {
            return Err("Cannot register Amp cleanup".into());
        }
        let (cancel, writer) = io::pipe().map_err(|e| e.to_string())?;
        let worker = thread::Builder::new()
            .name("bip-amp".into())
            .spawn(move || {
                let args = [c"top", c"--stream-jsonl", c"--log-file", c"/dev/null"];
                while ready(&cancel, None, 0) {
                    if let Ok((mut output, _child)) = spawn("amp", &args) {
                        stream(&cancel, &mut output, |line| update(Some(line)));
                    }
                    update(None);
                    if !ready(&cancel, None, 10_000) {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        *watch = Some((writer, worker));
        Ok(())
    }

    fn agent_sound(&self, waiting: bool) {
        // SAFETY: NSSound's named instances are nullable. All AppKit access
        // happens on the main queue, with no thread data passed to the block.
        unsafe {
            NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(move || {
                let name = NSString::from_str(if waiting { "Glass" } else { "Pop" });
                let sound: Option<Retained<AnyObject>> =
                    msg_send![class!(NSSound), soundNamed: &*name];
                if let Some(sound) = sound {
                    let _: () = msg_send![&*sound, setVolume: 0.6f32];
                    let _: bool = msg_send![&*sound, play];
                }
            }));
        }
    }
}

fn ready(cancel: &PipeReader, output: Option<&PipeReader>, timeout: i32) -> bool {
    let mut fds = [Some(cancel), output].map(|fd| libc::pollfd {
        fd: fd.map_or(-1, AsRawFd::as_raw_fd),
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        // SAFETY: both pipe readers remain borrowed through poll. Closing
        // the only cancellation writer sets POLLHUP, even without input.
        if unsafe { libc::poll(fds.as_mut_ptr(), 1 + u32::from(output.is_some()), timeout) } >= 0 {
            return fds[0].revents == 0;
        }
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return false;
        }
    }
}

fn stream(cancel: &PipeReader, output: &mut PipeReader, mut emit: impl FnMut(&[u8])) {
    let mut buf = [0; 8192];
    let mut line = Vec::new();
    while ready(cancel, Some(output), -1) {
        let count = match output.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        for part in buf[..count].split_inclusive(|&c| c == b'\n') {
            if line.len() + part.len() > 1024 * 1024 {
                return;
            }
            line.extend_from_slice(part);
            if part.ends_with(b"\n") {
                emit(&line);
                line.clear();
            }
        }
    }
}

struct Child(libc::pid_t);

impl Drop for Child {
    fn drop(&mut self) {
        // SAFETY: only this guard can reap the isolated group leader. Stop
        // the entire group, including a wrapper's worker, before reaping.
        unsafe {
            libc::killpg(self.0, libc::SIGKILL);
            while libc::waitpid(self.0, ptr::null_mut(), 0) < 0
                && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
            {}
        }
    }
}

fn check(code: i32) -> io::Result<()> {
    match code {
        0 => Ok(()),
        e => Err(io::Error::from_raw_os_error(e)),
    }
}

fn spawn(tool: &str, args: &[&CStr]) -> io::Result<(PipeReader, Child)> {
    let mut paths: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = env::home_dir() {
        paths.extend([home.join(".local/bin"), home.join(".bun/bin")]);
    }
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(Into::into));
    let exe = paths
        .iter()
        .map(|p| p.join(tool))
        .find(|p| p.is_file())
        .ok_or(io::ErrorKind::NotFound)?;
    let exe = CString::new(exe.as_os_str().as_encoded_bytes())?;
    let argv: Vec<_> = std::iter::once(exe.as_c_str())
        .chain(args.iter().copied())
        .map(|s| s.as_ptr().cast_mut())
        .chain([ptr::null_mut()])
        .collect();
    let path = env::join_paths(paths).map_err(io::Error::other)?;
    let mut vars = vec![CString::new(format!("PATH={}", path.to_string_lossy()))?];
    for key in ["HOME", "USER", "TMPDIR", "LANG"] {
        if let Ok(value) = env::var(key) {
            vars.push(CString::new(format!("{key}={value}"))?);
        }
    }
    let envp: Vec<_> = vars
        .iter()
        .map(|s| s.as_ptr().cast_mut())
        .chain([ptr::null_mut()])
        .collect();
    let (output, writer) = io::pipe()?;
    let (mut attr, mut files, mut pid) = (ptr::null_mut(), ptr::null_mut(), 0);
    // SAFETY: as in the widget probes, use Darwin's spawn SPI to shed Bip's
    // permissions. Both C vectors and the writer outlive the synchronous call.
    unsafe {
        check(libc::posix_spawnattr_init(&mut attr))?;
        if let Err(e) = check(libc::posix_spawn_file_actions_init(&mut files)) {
            libc::posix_spawnattr_destroy(&mut attr);
            return Err(e);
        }
        let result = (|| {
            let flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT | libc::POSIX_SPAWN_SETPGROUP;
            check(libc::posix_spawnattr_setflags(&mut attr, flags as i16))?;
            check(libc::posix_spawnattr_setpgroup(&mut attr, 0))?;
            check(libc::posix_spawn_file_actions_addchdir_np(
                &mut files,
                c"/".as_ptr(),
            ))?;
            for (fd, mode) in [(0, libc::O_RDONLY), (2, libc::O_WRONLY)] {
                check(libc::posix_spawn_file_actions_addopen(
                    &mut files,
                    fd,
                    c"/dev/null".as_ptr(),
                    mode,
                    0,
                ))?;
            }
            check(libc::posix_spawn_file_actions_adddup2(
                &mut files,
                writer.as_raw_fd(),
                1,
            ))?;
            type Disclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, i32) -> i32;
            let symbol = libc::dlsym(
                libc::RTLD_DEFAULT,
                c"responsibility_spawnattrs_setdisclaim".as_ptr(),
            );
            if symbol.is_null() {
                return Err(io::ErrorKind::Unsupported.into());
            }
            let disclaim = std::mem::transmute::<*mut libc::c_void, Disclaim>(symbol);
            check(disclaim(&mut attr, 1))?;
            check(libc::posix_spawn(
                &mut pid,
                exe.as_ptr(),
                &files,
                &attr,
                argv.as_ptr(),
                envp.as_ptr(),
            ))
        })();
        libc::posix_spawn_file_actions_destroy(&mut files);
        libc::posix_spawnattr_destroy(&mut attr);
        result?;
    }
    Ok((output, Child(pid)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, sync::mpsc, time::Duration};

    #[test]
    fn stopping_reaps_the_fixture_producer() {
        let (mut output, child) = spawn("/usr/bin/yes", &[c"{\"threads\":[]}"]).unwrap();
        let pid = child.0;
        let mut buf = [0; 15];
        output.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"{\"threads\":[]}\n");
        drop(child);
        // SAFETY: WNOHANG never blocks and a null status discards the result.
        assert_eq!(
            unsafe { libc::waitpid(pid, ptr::null_mut(), libc::WNOHANG) },
            -1
        );
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    }

    #[test]
    fn streams_complete_lines_and_stops_even_mid_record() {
        let (cancel, stop) = io::pipe().unwrap();
        let (mut output, mut input) = io::pipe().unwrap();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            stream(&cancel, &mut output, |line| {
                tx.send(line.to_owned()).unwrap()
            })
        });
        input.write_all(b"{\"threads\":").unwrap();
        input.write_all(b"[]}\n[]\n{\"incomplete\":").unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(2));
        assert_eq!(next().unwrap(), b"{\"threads\":[]}\n");
        assert_eq!(next().unwrap(), b"[]\n");
        drop(stop);
        assert_eq!(next(), Err(mpsc::RecvTimeoutError::Disconnected));
        worker.join().unwrap();
    }
}
