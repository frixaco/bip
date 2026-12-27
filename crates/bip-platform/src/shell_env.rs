//! Load the user's login-shell environment once at startup on a background thread
//! so packaged macOS apps launched by launchd inherit the user's PATH and tools
//! without ever delaying socket or UI startup.

use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    io,
    sync::OnceLock,
};
#[cfg(unix)]
use std::{
    io::Read,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt, io::AsRawFd, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[cfg(unix)]
const START_MARKER: &[u8] = b"\0BIP_ENV_START\0";
#[cfg(unix)]
const END_MARKER: &[u8] = b"\0BIP_ENV_END\0";
#[cfg(unix)]
const MAX_ENV_BYTES: usize = 256 * 1024;
#[cfg(unix)]
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(5);

static LOGIN_ENV: OnceLock<BTreeMap<OsString, OsString>> = OnceLock::new();
#[cfg(unix)]
static STARTED: OnceLock<()> = OnceLock::new();

/// Start reading the login shell environment once in the background.
/// Never blocks the caller, and is a no-op under unit tests.
pub fn warm() {
    #[cfg(unix)]
    {
        if cfg!(test) {
            return;
        }
        STARTED.get_or_init(|| {
            let _ = thread::Builder::new()
                .name("bip-login-env".into())
                .spawn(|| {
                    let shell = login_shell();
                    if let Some(vars) = capture(&shell, &["-ilc"], CAPTURE_TIMEOUT) {
                        let _ = LOGIN_ENV.set(vars);
                    }
                });
        });
    }
}

#[cfg(unix)]
fn login_shell() -> OsString {
    env::var_os("SHELL")
        .filter(|path| {
            let p = Path::new(path);
            p.is_absolute()
                && p.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| OsString::from("/bin/zsh"))
}

#[cfg(unix)]
fn parse_env_block(bytes: &[u8]) -> Option<BTreeMap<OsString, OsString>> {
    let start = bytes
        .windows(START_MARKER.len())
        .position(|w| w == START_MARKER)?
        + START_MARKER.len();
    let rest = &bytes[start..];
    let end = rest.windows(END_MARKER.len()).position(|w| w == END_MARKER)?;
    let mut vars = BTreeMap::new();
    for entry in rest[..end].split(|&b| b == 0) {
        if entry.is_empty() {
            continue;
        }
        let Some(eq) = entry.iter().position(|&b| b == b'=') else {
            continue;
        };
        if eq == 0 {
            continue;
        }
        let key = OsStr::from_bytes(&entry[..eq]).to_os_string();
        let value = OsStr::from_bytes(&entry[eq + 1..]).to_os_string();
        vars.insert(key, value);
    }
    (!vars.is_empty()).then_some(vars)
}

#[cfg(unix)]
fn capture(
    shell: &OsStr,
    flags: &[&str],
    timeout: Duration,
) -> Option<BTreeMap<OsString, OsString>> {
    let script = r#"printf '\0BIP_ENV_START\0'; /usr/bin/env -0; printf '\0BIP_ENV_END\0'"#;
    let mut cmd = Command::new(shell);
    cmd.args(flags)
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: setpgid(0, 0) puts the shell in its own process group so a
    // timeout kill terminates the shell and every child it spawned.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().ok()?;
    let pid = child.id() as libc::pid_t;
    let mut stdout = child.stdout.take()?;
    // SAFETY: fresh pipe fd owned by this function.
    if unsafe { libc::fcntl(stdout.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
        unsafe { libc::kill(-pid, libc::SIGKILL) };
        let _ = child.wait();
        return None;
    }

    let deadline = Instant::now() + timeout;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let timed_out = loop {
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let room = MAX_ENV_BYTES.saturating_sub(buf.len());
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                    if room == 0 {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if buf.len() >= MAX_ENV_BYTES {
            break false;
        }
        if child.try_wait().ok().flatten().is_some() {
            // Drain any remaining bytes after exit.
            while let Ok(n) = stdout.read(&mut chunk) {
                if n == 0 || buf.len() >= MAX_ENV_BYTES {
                    break;
                }
                let room = MAX_ENV_BYTES.saturating_sub(buf.len());
                buf.extend_from_slice(&chunk[..n.min(room)]);
            }
            break false;
        }
        if Instant::now() >= deadline {
            break true;
        }
        thread::sleep(Duration::from_millis(15));
    };

    if timed_out || buf.len() >= MAX_ENV_BYTES {
        // SAFETY: pid leads its own process group created via setpgid(0, 0).
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
    let _ = child.wait();
    if timed_out {
        return None;
    }
    parse_env_block(&buf)
}

/// Merge inherited env, captured login-shell env (if ready), config `[env]` overrides,
/// and prepend `Contents/Helpers` to `PATH` when running inside a packaged `.app`.
pub fn merged(overrides: &serde_json::Value) -> io::Result<BTreeMap<OsString, OsString>> {
    let mut vars: BTreeMap<_, _> = env::vars_os().collect();
    if let Some(shell_vars) = LOGIN_ENV.get() {
        for (k, v) in shell_vars {
            vars.insert(k.clone(), v.clone());
        }
    }
    apply_overrides(&mut vars, overrides)?;
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent().filter(|p| p.ends_with("Contents/MacOS"))
    {
        let helper = dir.with_file_name("Helpers");
        let paths = vars
            .get(OsStr::new("PATH"))
            .into_iter()
            .flat_map(env::split_paths);
        let path = env::join_paths([helper].into_iter().chain(paths)).map_err(io::Error::other)?;
        vars.insert("PATH".into(), path);
    }
    Ok(vars)
}

fn apply_overrides(
    vars: &mut BTreeMap<OsString, OsString>,
    overrides: &serde_json::Value,
) -> io::Result<()> {
    for (name, value) in overrides.as_object().into_iter().flatten() {
        if name.is_empty() || name.contains('=') {
            return Err(io::Error::other("Invalid [env] variable name"));
        }
        let value = value.as_str().ok_or(io::ErrorKind::InvalidInput)?;
        vars.insert(name.into(), value.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(unix)]
    #[test]
    fn parses_env_block_ignoring_shell_banners_and_keeping_multiline_values() {
        let raw = b"Welcome to zsh!\n\0BIP_ENV_START\0PATH=/opt/homebrew/bin:/usr/bin\0MULTI=line1\nline2\0EMPTY=\0\0BIP_ENV_END\0bye\n";
        let vars = parse_env_block(raw).unwrap();
        assert_eq!(vars[OsStr::new("PATH")], "/opt/homebrew/bin:/usr/bin");
        assert_eq!(vars[OsStr::new("MULTI")], "line1\nline2");
        assert_eq!(vars[OsStr::new("EMPTY")], "");
        assert!(parse_env_block(b"no markers here").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn captures_real_shell_env_and_kills_hanging_shell_within_timeout() {
        let vars = capture(OsStr::new("/bin/sh"), &["-c"], Duration::from_secs(2)).unwrap();
        assert!(vars.contains_key(OsStr::new("PATH")));

        // Verify a hanging profile times out cleanly instead of blocking forever.
        let start = Instant::now();
        let hanging = capture(
            OsStr::new("/bin/sh"),
            &["-c", "sleep 30;"],
            Duration::from_millis(120),
        );
        assert!(hanging.is_none());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn overrides_replace_base_values_and_reject_invalid_names() {
        let mut vars = BTreeMap::new();
        vars.insert("FOO".into(), "shell".into());
        apply_overrides(&mut vars, &json!({"FOO": "override", "BAR": "new"})).unwrap();
        assert_eq!(vars[OsStr::new("FOO")], "override");
        assert_eq!(vars[OsStr::new("BAR")], "new");
        assert!(apply_overrides(&mut vars, &json!({"BAD=NAME": "1"})).is_err());
        assert!(apply_overrides(&mut vars, &json!({"": "1"})).is_err());
    }
}
