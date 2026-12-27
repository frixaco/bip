use super::{Commands, ExecOutput, ExecSpec, Script};
use crate::Mac;
use crate::shell_env;
use std::{
    collections::{BTreeMap, VecDeque},
    env,
    ffi::{CString, OsStr, OsString, c_char},
    io::{self, PipeReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::PermissionsExt, process::ExitStatusExt},
    },
    path::PathBuf,
    process::ExitStatus,
    ptr,
    time::{Duration, Instant},
};

type Disclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, i32) -> i32;
type AddChdir = unsafe extern "C" fn(*mut libc::posix_spawn_file_actions_t, *const c_char) -> i32;

pub(super) fn disclaim() -> Option<Disclaim> {
    // SAFETY: the private libSystem function takes the address of the spawn
    // attribute handle, like posix_spawnattr_setflags. Never call a null symbol.
    unsafe {
        let name = c"responsibility_spawnattrs_setdisclaim";
        let symbol = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        (!symbol.is_null()).then(|| std::mem::transmute::<*mut libc::c_void, Disclaim>(symbol))
    }
}

fn add_chdir() -> Option<AddChdir> {
    // SAFETY: macOS 10.15+ libSystem exports posix_spawn_file_actions_addchdir_np.
    unsafe {
        let name = c"posix_spawn_file_actions_addchdir_np";
        let symbol = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        (!symbol.is_null()).then(|| std::mem::transmute::<*mut libc::c_void, AddChdir>(symbol))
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

fn env_cstrings(vars: &BTreeMap<OsString, OsString>) -> io::Result<Vec<CString>> {
    vars.iter()
        .map(|(key, value)| {
            let mut entry = key.clone();
            entry.push("=");
            entry.push(value);
            Ok(CString::new(entry.as_encoded_bytes())?)
        })
        .collect()
}

fn environment(overrides: &serde_json::Value) -> io::Result<Vec<CString>> {
    env_cstrings(&shell_env::merged(overrides)?)
}

fn resolve_program(program: &str, vars: &BTreeMap<OsString, OsString>) -> io::Result<PathBuf> {
    if program.is_empty() || program.contains('/') || program.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Program must be a command name without path separators",
        ));
    }
    let path_var = vars
        .get(OsStr::new("PATH"))
        .cloned()
        .unwrap_or_else(|| OsString::from("/usr/bin:/bin"));
    for dir in env::split_paths(&path_var) {
        if !dir.is_absolute() {
            continue;
        }
        let candidate = dir.join(program);
        if candidate
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("Program not found on PATH: {program}"),
    ))
}

fn spawn(script: &Script<'_>, stdout: i32, stderr: i32) -> io::Result<Child> {
    let args = std::iter::once(script.path.as_os_str().as_encoded_bytes())
        .chain(script.args.iter().map(String::as_bytes))
        .map(CString::new)
        .collect::<Result<Vec<_>, _>>()?;
    let env = environment(script.env)?;
    let cwd_cstr = script
        .cwd
        .map(|dir| CString::new(dir.as_os_str().as_encoded_bytes()))
        .transpose()?;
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
            if let Some(ref dir) = cwd_cstr
                && let Some(chdir) = add_chdir()
            {
                checked(chdir(&mut files, dir.as_ptr()))?;
            }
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

pub(super) fn exec(spec: ExecSpec<'_>) -> io::Result<ExecOutput> {
    let vars = shell_env::merged(spec.env)?;
    let executable = resolve_program(spec.program, &vars)?;
    let args = std::iter::once(executable.as_os_str().as_bytes())
        .chain(spec.args.iter().map(String::as_bytes))
        .map(CString::new)
        .collect::<Result<Vec<_>, _>>()?;
    let env = env_cstrings(&vars)?;
    let argv = pointers(&args);
    let envp = pointers(&env);

    let (mut stdout, out_w) = pipe()?;
    let (mut stderr, err_w) = pipe()?;
    let stdin_pipe = if spec.stdin.is_some() {
        Some(io::pipe()?)
    } else {
        None
    };

    let mut attr = ptr::null_mut();
    let mut files = ptr::null_mut();
    let mut pid = 0;
    // SAFETY: all strings, pointer arrays, and pipe descriptors live through posix_spawn.
    let mut child = unsafe {
        checked(libc::posix_spawnattr_init(&mut attr))?;
        if let Err(error) = checked(libc::posix_spawn_file_actions_init(&mut files)) {
            libc::posix_spawnattr_destroy(&mut attr);
            return Err(error);
        }
        let result: io::Result<Child> = (|| {
            let flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT | libc::POSIX_SPAWN_SETPGROUP;
            checked(libc::posix_spawnattr_setflags(&mut attr, flags as i16))?;
            checked(libc::posix_spawnattr_setpgroup(&mut attr, 0))?;
            if !spec.inherit_permissions {
                let set = disclaim()
                    .ok_or_else(|| io::Error::other("Cannot disavow bip's permissions"))?;
                checked(set(&mut attr, 1))?;
            }
            if let Some((ref in_r, _)) = stdin_pipe {
                checked(libc::posix_spawn_file_actions_adddup2(
                    &mut files,
                    in_r.as_raw_fd(),
                    0,
                ))?;
            } else {
                checked(libc::posix_spawn_file_actions_addopen(
                    &mut files,
                    0,
                    c"/dev/null".as_ptr(),
                    libc::O_RDONLY,
                    0,
                ))?;
            }
            checked(libc::posix_spawn_file_actions_adddup2(
                &mut files,
                out_w.as_raw_fd(),
                1,
            ))?;
            checked(libc::posix_spawn_file_actions_adddup2(
                &mut files,
                err_w.as_raw_fd(),
                2,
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
    }?;
    drop((out_w, err_w));
    let (stdin_done_tx, stdin_done_rx) = if spec.until_stdout.is_some() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };
    if let (Some(bytes), Some((in_r, mut in_w))) = (spec.stdin, stdin_pipe) {
        drop(in_r);
        let bytes = bytes.to_vec();
        let _ = std::thread::Builder::new()
            .name("bip-exec-stdin".into())
            .spawn(move || {
                let _ = in_w.write_all(&bytes);
                let _ = in_w.flush();
                if let Some(rx) = stdin_done_rx {
                    let _ = rx.recv();
                }
            });
    } else {
        drop(stdin_done_rx);
    }

    const LIMIT: usize = 1024 * 1024;
    let (mut text, mut errors) = (VecDeque::new(), VecDeque::new());
    let start = Instant::now();
    let mut matched_early = false;
    let status = loop {
        let got = drain(&mut stdout, &mut text, LIMIT, &mut |_| {})?
            | drain(&mut stderr, &mut errors, LIMIT, &mut |_| {})?;
        if let Some(needle) = spec.until_stdout
            && !needle.is_empty()
        {
            let slice = text.make_contiguous();
            if let Some(last_nl) = slice.iter().rposition(|&b| b == b'\n')
                && String::from_utf8_lossy(&slice[..=last_nl]).contains(needle)
            {
                matched_early = true;
                drop(stdin_done_tx);
                break None;
            }
        }
        if let Some(status) = child.wait(libc::WNOHANG)? {
            drop(stdin_done_tx);
            break Some(status);
        }
        if start.elapsed() >= spec.timeout {
            drop(stdin_done_tx);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Program timed out after {:?}", spec.timeout),
            ));
        }
        if !got {
            std::thread::sleep(Duration::from_millis(8));
        }
    };
    if !matched_early {
        for _ in 0..64 {
            let got = drain(&mut stdout, &mut text, LIMIT, &mut |_| {})?
                | drain(&mut stderr, &mut errors, LIMIT, &mut |_| {})?;
            if !got {
                break;
            }
        }
    }
    let exit_code = match status {
        Some(status) => status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)),
        None => 0,
    };
    Ok(ExecOutput {
        status: exit_code,
        stdout: String::from_utf8_lossy(text.make_contiguous()).into_owned(),
        stderr: String::from_utf8_lossy(errors.make_contiguous()).into_owned(),
    })
}
