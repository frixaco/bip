//! Load the user's login-shell environment once at startup on a background thread
//! so packaged macOS apps launched by launchd inherit the user's PATH and tools
//! without ever delaying socket or UI startup.
//!
//! Callers on worker threads (`bip.exec` and scripts) wait on the in-flight `warm()`
//! via a `Condvar` so the very first poll at launch never races against `launchd`'s
//! minimal `/usr/bin:/bin` PATH, and standard Unix/Homebrew/package-manager paths are
//! appended as lowest-priority fallbacks if the login shell times out or is non-POSIX.

use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    io,
};
#[cfg(any(unix, test))]
use std::{collections::HashSet, path::PathBuf};
#[cfg(unix)]
use std::{
    fs,
    io::Read,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt, io::AsRawFd, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    sync::{Condvar, Mutex, OnceLock},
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

#[cfg(unix)]
struct LoginEnvState {
    started: bool,
    done: bool,
    vars: Option<BTreeMap<OsString, OsString>>,
}

#[cfg(unix)]
static LOGIN_ENV: OnceLock<(Mutex<LoginEnvState>, Condvar)> = OnceLock::new();

#[cfg(unix)]
fn login_env_cell() -> &'static (Mutex<LoginEnvState>, Condvar) {
    LOGIN_ENV.get_or_init(|| {
        (
            Mutex::new(LoginEnvState {
                started: false,
                done: false,
                vars: None,
            }),
            Condvar::new(),
        )
    })
}

/// Start reading the login shell environment once in the background.
/// Never blocks the caller, and is a no-op under unit tests.
pub fn warm() {
    #[cfg(unix)]
    {
        if cfg!(test) {
            return;
        }
        let (lock, cvar) = login_env_cell();
        let mut guard = lock.lock().unwrap();
        if guard.started {
            return;
        }
        guard.started = true;
        drop(guard);

        let spawned = thread::Builder::new()
            .name("bip-login-env".into())
            .spawn(move || {
                let shell = login_shell();
                let captured = shell_invocation(Path::new(&shell))
                    .and_then(|(flags, script)| capture_with_script(&shell, flags, script, CAPTURE_TIMEOUT));
                let (lock, cvar) = login_env_cell();
                let mut guard = lock.lock().unwrap();
                guard.vars = captured;
                guard.done = true;
                cvar.notify_all();
            });
        if spawned.is_err() {
            let mut guard = lock.lock().unwrap();
            guard.done = true;
            cvar.notify_all();
        }
    }
}

#[cfg(unix)]
fn wait_login_env() -> Option<BTreeMap<OsString, OsString>> {
    let (lock, cvar) = login_env_cell();
    let mut guard = lock.lock().unwrap();
    if !guard.started {
        return None;
    }
    let deadline = Instant::now() + CAPTURE_TIMEOUT + Duration::from_millis(250);
    while !guard.done {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let (next, res) = cvar.wait_timeout(guard, remaining).unwrap();
        guard = next;
        if res.timed_out() {
            break;
        }
    }
    guard.vars.clone()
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
const POSIX_ENV_SCRIPT: &str =
    r#"printf '\0BIP_ENV_START\0'; /usr/bin/env -0; printf '\0BIP_ENV_END\0'"#;

#[cfg(unix)]
const TCSH_ENV_SCRIPT: &str =
    r#"/usr/bin/printf '\0BIP_ENV_START\0'; /usr/bin/env -0; /usr/bin/printf '\0BIP_ENV_END\0'"#;

/// Choose compatible flags and script for the user's configured login shell.
/// Non-POSIX shells with incompatible flag/script syntax (such as Nushell) return `None`
/// so startup falls back cleanly to inherited env + cached Unix fallback paths.
#[cfg(unix)]
fn shell_invocation(shell: &Path) -> Option<(&'static [&'static str], &'static str)> {
    let name = shell.file_name()?.to_str()?;
    match name {
        "zsh" | "bash" | "ksh" | "mksh" => Some((&["-ilc"], POSIX_ENV_SCRIPT)),
        "sh" | "dash" | "ash" => Some((&["-lc"], POSIX_ENV_SCRIPT)),
        "fish" => Some((&["-l", "-c"], POSIX_ENV_SCRIPT)),
        "tcsh" | "csh" => Some((&["-c"], TCSH_ENV_SCRIPT)),
        _ => None,
    }
}

#[cfg(all(unix, test))]
fn capture(
    shell: &OsStr,
    flags: &[&str],
    timeout: Duration,
) -> Option<BTreeMap<OsString, OsString>> {
    capture_with_script(shell, flags, POSIX_ENV_SCRIPT, timeout)
}

#[cfg(unix)]
fn capture_with_script(
    shell: &OsStr,
    flags: &[&str],
    script: &str,
    timeout: Duration,
) -> Option<BTreeMap<OsString, OsString>> {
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

#[cfg(unix)]
fn unix_fallback_paths() -> &'static [PathBuf] {
    static PATHS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    PATHS.get_or_init(|| {
        let mut dirs = Vec::new();
        let mut push_file_lines = |path: &Path| {
            if let Ok(text) = fs::read_to_string(path) {
                for line in text.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with('#') {
                        let p = PathBuf::from(trimmed);
                        if p.is_dir() {
                            dirs.push(p);
                        }
                    }
                }
            }
        };
        push_file_lines(Path::new("/etc/paths"));
        if let Ok(entries) = fs::read_dir("/etc/paths.d") {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect();
            files.sort();
            for file in files {
                push_file_lines(&file);
            }
        }
        for sys in ["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin"] {
            let p = PathBuf::from(sys);
            if p.is_dir() {
                dirs.push(p);
            }
        }
        if let Some(home) = env::home_dir() {
            for rel in [
                ".local/bin",
                ".bun/bin",
                ".cargo/bin",
                ".local/share/mise/shims",
                ".volta/bin",
            ] {
                let p = home.join(rel);
                if p.is_dir() {
                    dirs.push(p);
                }
            }
        }
        dirs
    })
}

/// Append `fallbacks` to `existing` `PATH` without duplicating or overriding existing order.
#[cfg(any(unix, test))]
pub(crate) fn merge_fallback_paths(
    existing: Option<&OsStr>,
    fallbacks: &[PathBuf],
) -> io::Result<OsString> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |p: PathBuf| {
        if p.as_os_str().is_empty() {
            return;
        }
        if seen.insert(p.clone()) {
            result.push(p);
        }
    };
    if let Some(raw) = existing {
        for dir in env::split_paths(raw) {
            push(dir);
        }
    }
    for dir in fallbacks {
        push(dir.clone());
    }
    env::join_paths(result).map_err(io::Error::other)
}

fn strip_bip_internal_vars(vars: &mut BTreeMap<OsString, OsString>) {
    vars.retain(|k, _| !k.to_string_lossy().starts_with("BIP_"));
}

/// Merge inherited env, captured login-shell env (waiting for in-flight `warm()` if needed),
/// config `[env]` overrides, standard Unix fallback paths, and `Contents/Helpers` on `PATH`
/// when running inside a packaged `.app`.
pub fn merged(overrides: &serde_json::Value) -> io::Result<BTreeMap<OsString, OsString>> {
    let mut vars: BTreeMap<_, _> = env::vars_os().collect();
    #[cfg(unix)]
    if let Some(shell_vars) = wait_login_env() {
        for (k, v) in shell_vars {
            vars.insert(k, v);
        }
    }
    // Never leak Bip's own internal runtime env vars (BIP_DATA_DIR, BIP_CONFIG_DIR,
    // BIP_LAUNCH_AGENT, etc.) into child commands unless explicitly set in `[env]`.
    strip_bip_internal_vars(&mut vars);
    apply_overrides(&mut vars, overrides)?;
    #[cfg(unix)]
    {
        let fallbacks = unix_fallback_paths();
        if !fallbacks.is_empty() {
            let merged_path = merge_fallback_paths(
                vars.get(OsStr::new("PATH")).map(OsString::as_os_str),
                fallbacks,
            )?;
            vars.insert("PATH".into(), merged_path);
        }
    }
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
            &["-c", "sleep 2;"],
            Duration::from_millis(80),
        );
        assert!(hanging.is_none());
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[cfg(unix)]
    #[test]
    fn shell_invocation_handles_posix_fish_tcsh_and_rejects_incompatible_shells() {
        assert_eq!(shell_invocation(Path::new("/bin/zsh")).unwrap().0, &["-ilc"]);
        assert_eq!(shell_invocation(Path::new("/bin/bash")).unwrap().0, &["-ilc"]);
        assert_eq!(shell_invocation(Path::new("/bin/sh")).unwrap().0, &["-lc"]);
        assert_eq!(
            shell_invocation(Path::new("/opt/homebrew/bin/fish")).unwrap().0,
            &["-l", "-c"]
        );
        assert_eq!(shell_invocation(Path::new("/bin/tcsh")).unwrap().0, &["-c"]);
        assert!(shell_invocation(Path::new("/opt/homebrew/bin/nu")).is_none());
    }

    #[test]
    fn strip_bip_internal_vars_removes_bip_prefixed_keys() {
        let mut vars = BTreeMap::from([
            (OsString::from("PATH"), OsString::from("/usr/bin")),
            (OsString::from("BIP_DATA_DIR"), OsString::from("/tmp/data")),
            (OsString::from("BIP_LAUNCH_AGENT"), OsString::from("1")),
            (OsString::from("MY_BIP_VAR"), OsString::from("keep")),
        ]);
        strip_bip_internal_vars(&mut vars);
        assert!(vars.contains_key(OsStr::new("PATH")));
        assert!(vars.contains_key(OsStr::new("MY_BIP_VAR")));
        assert!(!vars.contains_key(OsStr::new("BIP_DATA_DIR")));
        assert!(!vars.contains_key(OsStr::new("BIP_LAUNCH_AGENT")));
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

    #[test]
    fn merge_fallback_paths_preserves_order_and_deduplicates() {
        let existing = env::join_paths([PathBuf::from("/custom/bin"), PathBuf::from("/usr/bin")]).unwrap();
        let merged = merge_fallback_paths(
            Some(&existing),
            &[PathBuf::from("/usr/bin"), PathBuf::from("/opt/homebrew/bin")],
        )
        .unwrap();
        let parts: Vec<PathBuf> = env::split_paths(&merged).collect();
        assert_eq!(
            parts,
            vec![
                PathBuf::from("/custom/bin"),
                PathBuf::from("/usr/bin"),
                PathBuf::from("/opt/homebrew/bin"),
            ]
        );
    }
}
