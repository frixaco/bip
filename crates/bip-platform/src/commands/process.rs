use super::{Commands, Mac, Script};
use std::{
    collections::{BTreeMap, VecDeque},
    env,
    ffi::{CString, OsStr, c_char},
    io::{self, PipeReader, Read},
    os::{fd::AsRawFd, unix::process::ExitStatusExt},
    process::ExitStatus,
    ptr,
    time::{Duration, Instant},
};

type Disclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, i32) -> i32;

pub(super) fn disclaim() -> Option<Disclaim> {
    // SAFETY: the private libSystem function takes the address of the spawn
    // attribute handle, like posix_spawnattr_setflags. Never call a null symbol.
    unsafe {
        let name = c"responsibility_spawnattrs_setdisclaim";
        let symbol = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        (!symbol.is_null()).then(|| std::mem::transmute::<*mut libc::c_void, Disclaim>(symbol))
    }
}

fn checked(code: i32) -> io::Result<()> {
    match code {
        0 => Ok(()),
        n => Err(io::Error::from_raw_os_error(n)),
    }
}

fn pointers(strings: &[CString]) -> Vec<*mut c_char> {
    strings
        .iter()
        .map(|s| s.as_ptr().cast_mut())
        .chain([ptr::null_mut()])
        .collect()
}

fn environment(overrides: &serde_json::Value) -> io::Result<Vec<CString>> {
    let mut vars: BTreeMap<_, _> = env::vars_os().collect();
    for (name, value) in overrides.as_object().into_iter().flatten() {
        if name.is_empty() || name.contains('=') {
            return Err(io::Error::other("Invalid [env] variable name"));
        }
        let value = value.as_str().ok_or(io::ErrorKind::InvalidInput)?;
        vars.insert(name.into(), value.into());
    }
    let exe = env::current_exe()?;
    if let Some(dir) = exe.parent().filter(|p| p.ends_with("Contents/MacOS")) {
        let helper = dir.with_file_name("Helpers");
        let paths = vars
            .get(OsStr::new("PATH"))
            .into_iter()
            .flat_map(env::split_paths);
        let path = env::join_paths([helper].into_iter().chain(paths)).map_err(io::Error::other)?;
        vars.insert("PATH".into(), path);
    }
    vars.into_iter()
        .map(|(mut key, value)| {
            key.push("=");
            key.push(value);
            Ok(CString::new(key.as_encoded_bytes())?)
        })
        .collect()
}

fn spawn(script: &Script<'_>, stdout: i32, stderr: i32) -> io::Result<Child> {
    let args = std::iter::once(script.path.as_os_str().as_encoded_bytes())
        .chain(script.args.iter().map(String::as_bytes))
        .map(CString::new)
        .collect::<Result<Vec<_>, _>>()?;
    let env = environment(script.env)?;
    let argv = pointers(&args);
    let envp = pointers(&env);
    // A file can change during approval persistence. Recheck after that I/O,
    // before giving the spawn any of the parent's permissions.
    if let Some(approved) = script.approved {
        let mut current = Vec::new();
        Mac.executable(script.path)?
            .take(approved.len() as u64 + 1)
            .read_to_end(&mut current)?;
        if current != approved {
            return Err(io::Error::other("Script changed; try again"));
        }
    }
    let mut attr = ptr::null_mut();
    let mut files = ptr::null_mut();
    let mut pid = 0;
    // SAFETY: all strings, both null-terminated pointer arrays, and the pipe
    // writers live through spawn. Destroy only successfully initialized handles.
    unsafe {
        checked(libc::posix_spawnattr_init(&mut attr))?;
        if let Err(error) = checked(libc::posix_spawn_file_actions_init(&mut files)) {
            libc::posix_spawnattr_destroy(&mut attr);
            return Err(error);
        }
        let result = (|| {
            let flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT | libc::POSIX_SPAWN_SETPGROUP;
            checked(libc::posix_spawnattr_setflags(&mut attr, flags as i16))?;
            checked(libc::posix_spawnattr_setpgroup(&mut attr, 0))?;
            if script.approved.is_none() {
                let set = disclaim()
                    .ok_or_else(|| io::Error::other("Cannot disavow bip's permissions"))?;
                checked(set(&mut attr, 1))?;
            }
            checked(libc::posix_spawn_file_actions_addopen(
                &mut files,
                0,
                c"/dev/null".as_ptr(),
                libc::O_RDONLY,
                0,
            ))?;
            checked(libc::posix_spawn_file_actions_adddup2(
                &mut files, stdout, 1,
            ))?;
            checked(libc::posix_spawn_file_actions_adddup2(
                &mut files, stderr, 2,
            ))?;
            checked(libc::posix_spawn(
                &mut pid,
                argv[0],
                &files,
                &attr,
                argv.as_ptr(),
                envp.as_ptr(),
            ))?;
            Ok(Child(pid))
        })();
        libc::posix_spawn_file_actions_destroy(&mut files);
        libc::posix_spawnattr_destroy(&mut attr);
        result
    }
}

struct Child(libc::pid_t);

impl Child {
    fn wait(&mut self, flags: i32) -> io::Result<Option<ExitStatus>> {
        let mut status = 0;
        loop {
            // SAFETY: the PID belongs to the child we spawned; status is writable.
            let result = unsafe { libc::waitpid(self.0, &mut status, flags) };
            if result == 0 {
                return Ok(None);
            }
            if result > 0 {
                self.0 = 0;
                return Ok(Some(ExitStatus::from_raw(status)));
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                self.0 = 0;
                return Err(error);
            }
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.0 > 0 {
            // SAFETY: this unreaped child leads its own group. Timeouts and
            // early errors stop the script and its helpers, never bip's group.
            unsafe { libc::kill(-self.0, libc::SIGKILL) };
            let _ = self.wait(0);
        }
    }
}

fn pipe() -> io::Result<(PipeReader, io::PipeWriter)> {
    let (read, write) = io::pipe()?;
    // SAFETY: this fresh pipe's read end is valid and owned by us.
    if unsafe { libc::fcntl(read.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((read, write))
}

fn drain(
    reader: &mut PipeReader,
    tail: &mut VecDeque<u8>,
    limit: usize,
    output: &mut dyn FnMut(&[u8]),
) -> io::Result<bool> {
    let mut buf = [0; 8192];
    match reader.read(&mut buf) {
        Ok(n) if n > 0 => {
            output(&buf[..n]);
            tail.extend(&buf[..n]);
            tail.drain(..tail.len().saturating_sub(limit));
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

pub(super) fn run(script: Script<'_>, output: &mut dyn FnMut(&[u8])) -> io::Result<String> {
    let (mut stdout, out) = pipe()?;
    let (mut stderr, err) = pipe()?;
    let mut child = spawn(&script, out.as_raw_fd(), err.as_raw_fd())?;
    drop((out, err));
    let timeout = script.timeout;
    let (mut text, mut errors) = (VecDeque::new(), VecDeque::new());
    let start = Instant::now();
    let mut read = || -> io::Result<bool> {
        Ok(drain(&mut stdout, &mut text, 256 * 1024, output)?
            | drain(&mut stderr, &mut errors, 8192, &mut |_| {})?)
    };
    let status = loop {
        if let Some(status) = child.wait(libc::WNOHANG)? {
            break status;
        }
        if start.elapsed() >= timeout {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Script timed out after {timeout:?}"),
            ));
        }
        if !read()? {
            std::thread::sleep(Duration::from_millis(8));
        }
    };
    // Drain buffered bytes but never wait for a background descendant to exit.
    for _ in 0..64 {
        if !read()? {
            break;
        }
    }
    if !status.success() {
        let error = String::from_utf8_lossy(errors.make_contiguous());
        return Err(io::Error::other(format!(
            "Script failed ({status}) {}",
            error.trim()
        )));
    }
    Ok(String::from_utf8_lossy(text.make_contiguous()).into_owned())
}
