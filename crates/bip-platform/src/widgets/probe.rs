use libc::{
    posix_spawn_file_actions_addchdir_np as chdir, posix_spawn_file_actions_adddup2 as dup2,
    posix_spawn_file_actions_addopen as open,
};
use std::{
    env,
    ffi::CString,
    io::{self, BufRead, BufReader, PipeReader, PipeWriter, Read},
    os::fd::AsRawFd,
    ptr,
    time::{Duration, Instant},
};

// All requests are fixed, together smaller than PIPE_BUF. Bound response
// bytes and the entire exchange, not just the delay between complete lines.
pub(super) fn start(
    tool: &str,
    args: &[&str],
    seconds: u64,
) -> Result<(PipeWriter, impl BufRead), String> {
    let (input, output) = spawn(tool, args, Instant::now() + Duration::from_secs(seconds))
        .map_err(|_| format!("Could not start {tool}"))?;
    Ok((input, BufReader::new(output.take(5 * 1024 * 1024))))
}

struct Output {
    pid: libc::pid_t,
    pipe: PipeReader,
    deadline: Instant,
}

impl Read for Output {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let ms = self
                .deadline
                .saturating_duration_since(Instant::now())
                .as_millis();
            if ms == 0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let mut fd = libc::pollfd {
                fd: self.pipe.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: One live descriptor, read only here. Never block on an incomplete line.
            match unsafe { libc::poll(&mut fd, 1, ms.min(i32::MAX as u128) as i32) } {
                -1 => {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(err);
                }
                0 => return Err(io::ErrorKind::TimedOut.into()),
                _ => match self.pipe.read(buf) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    other => return other,
                },
            }
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: We own this unreaped group leader. Stop wrappers and their
        // workers even on timeout, malformed output or early protocol errors.
        unsafe {
            libc::killpg(self.pid, libc::SIGKILL);
            while libc::waitpid(self.pid, ptr::null_mut(), 0) == -1
                && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
            {}
        }
    }
}

fn check(code: i32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code))
    }
}

fn spawn(tool: &str, args: &[&str], deadline: Instant) -> io::Result<(PipeWriter, Output)> {
    let vars = crate::shell_env::merged(&serde_json::Value::Null).unwrap_or_default();
    let mut paths: Vec<_> = vars
        .get(std::ffi::OsStr::new("PATH"))
        .map(env::split_paths)
        .into_iter()
        .flatten()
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
    let mut argv = vec![CString::new(exe.as_os_str().as_encoded_bytes())?];
    for arg in args {
        argv.push(CString::new(*arg)?);
    }
    let path = env::join_paths(paths).map_err(|_| io::ErrorKind::InvalidInput)?;
    let mut envp = vec![CString::new(format!("PATH={}", path.to_string_lossy()))?];
    for key in ["HOME", "TMPDIR", "USER", "LANG"] {
        if let Some(value) = vars.get(std::ffi::OsStr::new(key)) {
            envp.push(CString::new(format!("{key}={}", value.to_string_lossy()))?);
        }
    }
    let pointers = |strings: &[CString]| {
        strings
            .iter()
            .map(|s| s.as_ptr().cast_mut())
            .chain([ptr::null_mut()])
            .collect::<Vec<_>>()
    };
    let (args, vars) = (pointers(&argv), pointers(&envp));
    let (stdin, input) = io::pipe()?;
    let (pipe, stdout) = io::pipe()?;
    let mut attr = ptr::null_mut();
    let mut files = ptr::null_mut();
    let mut pid = 0;
    // SAFETY: Darwin spawn takes initialized opaque handles by address and
    // borrows the nul-terminated vectors and pipe ends only during the call.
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
            check(chdir(&mut files, c"/".as_ptr()))?;
            check(dup2(&mut files, stdin.as_raw_fd(), 0))?;
            check(dup2(&mut files, stdout.as_raw_fd(), 1))?;
            check(open(
                &mut files,
                2,
                c"/dev/null".as_ptr(),
                libc::O_WRONLY,
                0,
            ))?;
            // Private libSystem SPI: don't give these tools bip's TCC grants.
            // Per docs/DESIGN.md, fail open with a notice if macOS removes the SPI.
            if let Some(set) = crate::commands::disclaim() {
                check(set(&mut attr, 1))?;
            } else {
                eprintln!("macOS cannot isolate {tool} from bip's permissions");
            }
            check(libc::posix_spawn(
                &mut pid,
                args[0],
                &files,
                &attr,
                args.as_ptr(),
                vars.as_ptr(),
            ))
        })();
        libc::posix_spawn_file_actions_destroy(&mut files);
        libc::posix_spawnattr_destroy(&mut attr);
        result?;
    }
    Ok((
        input,
        Output {
            pid,
            pipe,
            deadline,
        },
    ))
}
