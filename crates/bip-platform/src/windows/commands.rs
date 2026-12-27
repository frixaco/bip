//! Windows script runner (`.ps1`/`.cmd`/`.bat`/`.exe`/extensionless), `bip.exec` runner,
//! Windows system actions, Recycle Bin trash, file actions, and exchange rate downloads.

use super::{
    apps::{self, top_level_windows},
    focus::wide,
};
use crate::{
    Bundle,
    commands::{ExecOutput, ExecSpec, Script},
};
use std::{
    collections::{HashSet, VecDeque},
    env, fs,
    io::{self, Read, Write},
    mem::size_of,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            Environment::ExpandEnvironmentStringsW,
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            Power::SetSuspendState,
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD,
                RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
            },
            Shutdown::{EWX_LOGOFF, ExitWindowsEx, LockWorkStation, SHTDN_REASON_MINOR_OTHER},
            Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
        },
        UI::{
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
                VK_VOLUME_MUTE,
            },
            Shell::{
                FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
                SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
                SHFILEOPSTRUCTW, SHFileOperationW,
            },
            WindowsAndMessaging::{
                GetForegroundWindow, HWND_BROADCAST, PostMessageW, SMTO_ABORTIFHUNG, SW_MINIMIZE,
                SendMessageTimeoutW, ShowWindow, WM_CLOSE, WM_SETTINGCHANGE,
            },
        },
    },
    core::PCWSTR,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_SUSPENDED: u32 = 0x0000_0004;
const TAIL_BYTES: usize = 64 * 1024;

/// Anonymous Win32 Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
/// Assigned to every spawned child BEFORE its main thread resumes (`CREATE_SUSPENDED`),
/// guaranteeing atomic cleanup of the entire process tree (including `.cmd` shim grandchildren
/// like `cmd.exe` → `node.exe` → `codex.exe`) on early match, timeout, drop, or host crash.
struct ProcessJob(HANDLE);

impl ProcessJob {
    fn new() -> Option<Self> {
        let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .is_ok();
        if !ok {
            let _ = unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self(handle))
    }

    fn assign(&self, child: &Child) -> bool {
        let proc_handle = HANDLE(child.as_raw_handle());
        unsafe { AssignProcessToJobObject(self.0, proc_handle) }.is_ok()
    }

    fn terminate(&self) {
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for ProcessJob {
    fn drop(&mut self) {
        self.terminate();
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn resume_process_threads(pid: u32) -> bool {
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return false;
    };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut resumed = false;
    if unsafe { Thread32First(snap, &mut entry) }.is_ok() {
        loop {
            if entry.th32OwnerProcessID == pid
                && let Ok(thread) =
                    unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) }
            {
                let prev = unsafe { ResumeThread(thread) };
                let _ = unsafe { CloseHandle(thread) };
                if prev != u32::MAX {
                    resumed = true;
                }
            }
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            if unsafe { Thread32Next(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snap) };
    resumed
}

/// Spawn `cmd` suspended, bind it to a kill-on-close Win32 Job Object before instruction 0
/// executes, and then resume its main thread.
fn spawn_in_job(cmd: &mut Command) -> io::Result<(Child, Option<ProcessJob>)> {
    cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    let mut child = cmd.spawn()?;
    let job = ProcessJob::new().filter(|j| j.assign(&child));
    if !resume_process_threads(child.id()) {
        if let Some(ref j) = job {
            j.terminate();
        }
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::other("Could not resume suspended child process"));
    }
    Ok((child, job))
}

fn powershell_exe() -> &'static str {
    static PWSH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let has_pwsh = *PWSH.get_or_init(|| {
        Command::new("pwsh.exe")
            .arg("--version")
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    });
    if has_pwsh {
        "pwsh.exe"
    } else {
        "powershell.exe"
    }
}

fn build_script_command(path: &Path, args: &[String]) -> Result<Command, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    let mut cmd = match ext.as_deref() {
        Some("ps1") => {
            let mut c = Command::new(powershell_exe());
            c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(path)
                .args(args);
            c
        }
        Some("cmd" | "bat") => {
            let mut c = Command::new("cmd.exe");
            c.args(["/D", "/C"]).arg(path).args(args);
            c
        }
        Some("exe") => {
            let mut c = Command::new(path);
            c.args(args);
            c
        }
        _ => {
            // Check for a shebang (`#!...`) or run as a PowerShell script block without shell interpolation.
            let first_line = fs::read_to_string(path)
                .ok()
                .and_then(|s| s.lines().next().map(str::to_owned));
            if let Some(line) = first_line.as_deref().and_then(|l| l.strip_prefix("#!")) {
                let parts: Vec<&str> = line.trim().split_whitespace().collect();
                let interp = match parts.as_slice() {
                    ["/usr/bin/env", prog, ..] => *prog,
                    [prog, ..] => Path::new(prog)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(prog),
                    [] => powershell_exe(),
                };
                let mut c = Command::new(interp);
                c.arg(path).args(args);
                c
            } else {
                // Extensionless command created by Bip Settings → Hotkeys → + Command.
                // Pass path & args through private env vars so neither pwsh 7 nor Windows PowerShell 5.1
                // ever shell-interpolates user arguments.
                let mut c = Command::new(powershell_exe());
                c.env("_BIP_SCRIPT_PATH", path)
                    .env("_BIP_ARGC", args.len().to_string());
                for (idx, arg) in args.iter().enumerate() {
                    c.env(format!("_BIP_ARG_{idx}"), arg);
                }
                c.args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    "$__p = $env:_BIP_SCRIPT_PATH; Remove-Item Env:_BIP_SCRIPT_PATH; \
                     $__n = [int]$env:_BIP_ARGC; Remove-Item Env:_BIP_ARGC; \
                     $__a = @(); for ($__i = 0; $__i -lt $__n; $__i++) { \
                       $__a += (Get-Item \"Env:_BIP_ARG_$__i\").Value; \
                       Remove-Item \"Env:_BIP_ARG_$__i\" \
                     }; \
                     & ([ScriptBlock]::Create((Get-Content -LiteralPath $__p -Raw))) @__a",
                ]);
                c
            }
        }
    };
    cmd.creation_flags(CREATE_NO_WINDOW);
    Ok(cmd)
}

fn read_reg_path(root: HKEY, subkey: &str) -> Option<String> {
    let subkey_w = wide(subkey);
    let name_w = wide("Path");
    let mut hkey = Default::default();
    if unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), Some(0), KEY_READ, &mut hkey) }
        .is_err()
    {
        return None;
    }
    let mut size = 0u32;
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        )
    }
    .is_ok();
    if !ok || size < 2 {
        let _ = unsafe { RegCloseKey(hkey) };
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    }
    .is_ok();
    let _ = unsafe { RegCloseKey(hkey) };
    if !ok {
        return None;
    }
    let u16s: Vec<u16> = buf[..(size as usize & !1)]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&w| w != 0)
        .collect();
    if u16s.is_empty() {
        return None;
    }
    let raw = String::from_utf16_lossy(&u16s);
    Some(expand_env_strings(&raw))
}

fn expand_env_strings(input: &str) -> String {
    if !input.contains('%') {
        return input.to_owned();
    }
    let src = wide(input);
    let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), None) };
    if needed == 0 {
        return input.to_owned();
    }
    let mut out = vec![0u16; needed as usize];
    let written = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut out)) };
    if written == 0 {
        return input.to_owned();
    }
    let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    String::from_utf16_lossy(&out[..end])
}

/// Build an up-to-date Windows `PATH` combining `[env]` overrides, the inherited process `PATH`,
/// fresh User & Machine `PATH` entries from the Registry (with `%VAR%` expanded), and Bip's `bin\`.
/// This ensures tools like `codex`, `agy`, `amp`, and `claude` are always found even when Bip was
/// launched by an installer, Start at Login, or Explorer before a tool was installed.
fn fresh_windows_path(overrides: &serde_json::Value) -> String {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut push_path_list = |list: &str| {
        for raw in list.split(';') {
            let cleaned = raw.trim().trim_matches('"').trim();
            if cleaned.is_empty() {
                continue;
            }
            let key = cleaned.trim_end_matches('\\').to_ascii_lowercase();
            if seen.insert(key) {
                entries.push(cleaned.to_owned());
            }
        }
    };

    if let Some(map) = overrides.as_object() {
        for (k, v) in map {
            if k.eq_ignore_ascii_case("PATH")
                && let Some(val) = v.as_str()
            {
                push_path_list(&expand_env_strings(val));
            }
        }
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let bin = dir.join("bin");
        if bin.is_dir() {
            push_path_list(&bin.to_string_lossy());
        }
    }
    if let Some(proc_path) = env::var_os("PATH") {
        push_path_list(&proc_path.to_string_lossy());
    }
    if let Some(user_path) = read_reg_path(HKEY_CURRENT_USER, "Environment") {
        push_path_list(&user_path);
    }
    if let Some(machine_path) = read_reg_path(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
    ) {
        push_path_list(&machine_path);
    }
    // Lowest-priority standard package-manager shim directories (never overrides user's PATH).
    for template in [
        r"%APPDATA%\npm",
        r"%LOCALAPPDATA%\pnpm",
        r"%USERPROFILE%\.bun\bin",
        r"%LOCALAPPDATA%\mise\shims",
        r"%USERPROFILE%\.cargo\bin",
        r"%USERPROFILE%\scoop\shims",
        r"%LOCALAPPDATA%\Volta\bin",
        r"%LOCALAPPDATA%\Microsoft\WindowsApps",
    ] {
        let expanded = expand_env_strings(template);
        if !expanded.contains('%') && Path::new(&expanded).is_dir() {
            push_path_list(&expanded);
        }
    }
    entries.join(";")
}

/// Returns true for regular files, symlinks, and MSIX / Microsoft Store App Execution Aliases
/// (`IO_REPARSE_TAG_APPEXECLINK` 0-byte reparse points in `WindowsApps` where `Path::is_file()`
/// fails with `ERROR_CANT_ACCESS_FILE` even though `CreateProcess` executes them directly).
fn is_executable_entry(path: &Path) -> bool {
    if path.is_file() {
        return true;
    }
    fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir())
}

/// Resolve a bare program name (e.g. `"codex"`, `"agy"`) against `search_path`, returning the exact
/// executable, MSIX alias, batch, or `.ps1` shim path so `exec_program` never depends on stale
/// inherited `PATH` or `cmd.exe` `PATH` search quirks.
fn resolve_windows_program(program: &str, search_path: &str) -> Option<PathBuf> {
    let direct = Path::new(program);
    if program.contains('\\') || program.contains('/') {
        return is_executable_entry(direct).then(|| direct.to_path_buf());
    }
    let has_ext = direct.extension().is_some();
    let mut exts: Vec<String> = env::var("PATHEXT")
        .ok()
        .map(|v| {
            v.split(';')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| s.starts_with('.'))
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| vec![".com".into(), ".exe".into(), ".bat".into(), ".cmd".into()]);
    if !exts.iter().any(|e| e == ".ps1") {
        exts.push(".ps1".into());
    }

    for dir_str in search_path.split(';') {
        let dir_str = dir_str.trim().trim_matches('"');
        if dir_str.is_empty() {
            continue;
        }
        let dir = Path::new(dir_str);
        if has_ext {
            let candidate = dir.join(program);
            if is_executable_entry(&candidate) {
                return Some(candidate);
            }
            continue;
        }
        for ext in &exts {
            let candidate = dir.join(format!("{program}{ext}"));
            if is_executable_entry(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn apply_env(cmd: &mut Command, env_obj: &serde_json::Value, fresh_path: &str) {
    if !fresh_path.is_empty() {
        cmd.env("PATH", fresh_path);
    }
    if let Some(map) = env_obj.as_object() {
        for (k, v) in map {
            if k.eq_ignore_ascii_case("PATH") {
                continue;
            }
            if let Some(val) = v.as_str() {
                cmd.env(k, val);
            }
        }
    }
}

/// Run a script command on Windows with streaming output, bounded tail, and timeout.
pub(crate) fn run_script(
    script: Script<'_>,
    output: &mut dyn FnMut(&[u8]),
) -> Result<String, String> {
    let fresh_path = fresh_windows_path(script.env);
    let mut cmd = build_script_command(script.path, script.args)?;
    apply_env(&mut cmd, script.env, &fresh_path);
    if let Some(cwd) = script.cwd {
        cmd.current_dir(cwd);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let (mut child, job) =
        spawn_in_job(&mut cmd).map_err(|e| format!("Could not start script: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();

    let spawn_reader = |pipe: Option<Box<dyn Read + Send>>, sender: mpsc::Sender<Vec<u8>>| {
        thread::spawn(move || {
            if let Some(mut reader) = pipe {
                let mut buf = [0u8; 4096];
                while let Ok(n) = reader.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    if sender.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        })
    };
    let t_out = spawn_reader(stdout.map(|s| Box::new(s) as Box<dyn Read + Send>), tx.clone());
    let t_err = spawn_reader(stderr.map(|s| Box::new(s) as Box<dyn Read + Send>), tx);

    let deadline = Instant::now() + script.timeout;
    let mut tail = VecDeque::new();
    loop {
        while let Ok(chunk) = rx.try_recv() {
            output(&chunk);
            tail.extend(&chunk);
            if tail.len() > TAIL_BYTES {
                let excess = tail.len() - TAIL_BYTES;
                tail.drain(..excess);
            }
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            drop(job);
            let _ = t_out.join();
            let _ = t_err.join();
            while let Ok(chunk) = rx.try_recv() {
                output(&chunk);
                tail.extend(&chunk);
                if tail.len() > TAIL_BYTES {
                    let excess = tail.len() - TAIL_BYTES;
                    tail.drain(..excess);
                }
            }
            let text = String::from_utf8_lossy(tail.make_contiguous())
                .trim_end()
                .to_owned();
            if status.success() {
                return Ok(text);
            }
            let code = status.code().unwrap_or(1);
            return if text.is_empty() {
                Err(format!("Command exited with status {code}"))
            } else {
                Err(text)
            };
        }
        if Instant::now() >= deadline {
            if let Some(ref j) = job {
                j.terminate();
            }
            let _ = child.kill();
            let _ = child.wait();
            drop(job);
            let _ = t_out.join();
            let _ = t_err.join();
            return Err("Script timed out".into());
        }
        thread::sleep(Duration::from_millis(15));
    }
}

/// Run an external program for `@bip/api` `bip.exec` (`codex`, `agy`, `amp`, etc.).
pub(crate) fn exec_program(spec: ExecSpec<'_>) -> Result<ExecOutput, String> {
    let fresh_path = fresh_windows_path(spec.env);
    let resolved = resolve_windows_program(spec.program, &fresh_path);
    let resolved_ext = resolved
        .as_deref()
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    let is_batch = matches!(resolved_ext.as_deref(), Some("cmd" | "bat"));
    let is_ps1 = matches!(resolved_ext.as_deref(), Some("ps1"));

    let mut cmd = if is_batch {
        let mut c = Command::new("cmd.exe");
        c.args(["/D", "/C"])
            .arg(resolved.as_deref().unwrap())
            .args(spec.args);
        c
    } else if is_ps1 {
        let mut c = Command::new(powershell_exe());
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(resolved.as_deref().unwrap())
            .args(spec.args);
        c
    } else if let Some(ref exe_path) = resolved {
        let mut c = Command::new(exe_path);
        c.args(spec.args);
        c
    } else {
        let mut c = Command::new(spec.program);
        c.args(spec.args);
        c
    };
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    apply_env(&mut cmd, spec.env, &fresh_path);

    let (mut child, job) = match spawn_in_job(&mut cmd) {
        Ok(pair) => pair,
        Err(first_err) if !is_batch && !is_ps1 => {
            // Fallback through `cmd.exe /D /C` for shell built-ins or unindexed shims.
            let mut fallback = Command::new("cmd.exe");
            fallback
                .args(["/D", "/C", spec.program])
                .args(spec.args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .stdin(if spec.stdin.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                });
            apply_env(&mut fallback, spec.env, &fresh_path);
            spawn_in_job(&mut fallback)
                .map_err(|_| format!("Could not start {}: {first_err}", spec.program))?
        }
        Err(first_err) => {
            return Err(format!("Could not start {}: {first_err}", spec.program));
        }
    };

    let (stdin_done_tx, stdin_done_rx) = if spec.until_stdout.is_some() {
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };
    let t_in = if let (Some(input), Some(mut stdin)) = (spec.stdin, child.stdin.take()) {
        let bytes = input.to_vec();
        Some(thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
            let _ = stdin.flush();
            // Keep stdin open while waiting for an interactive server response (e.g. `codex app-server`);
            // closing stdin immediately sends EOF and makes JSON-RPC servers exit before replying.
            if let Some(rx) = stdin_done_rx {
                let _ = rx.recv();
            }
        }))
    } else {
        drop(stdin_done_rx);
        None
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let needle = spec.until_stdout.filter(|m| !m.is_empty()).map(str::to_owned);
    let (found_tx, found_rx) = mpsc::sync_channel::<()>(1);

    let t_out = thread::spawn(move || {
        let mut collected = Vec::new();
        if let Some(mut reader) = stdout_pipe {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if collected.len() < 1024 * 1024 {
                    collected.extend_from_slice(&buf[..n]);
                }
                if let Some(ref marker) = needle
                    && let Some(last_nl) = collected.iter().rposition(|&b| b == b'\n')
                    && String::from_utf8_lossy(&collected[..=last_nl]).contains(marker.as_str())
                {
                    let _ = found_tx.try_send(());
                    break;
                }
            }
        }
        String::from_utf8_lossy(&collected).into_owned()
    });
    let t_err = thread::spawn(move || {
        let mut collected = Vec::new();
        if let Some(mut reader) = stderr_pipe {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if collected.len() < 256 * 1024 {
                    collected.extend_from_slice(&buf[..n]);
                }
            }
        }
        String::from_utf8_lossy(&collected).into_owned()
    });

    let deadline = Instant::now() + spec.timeout;
    let mut status_code = 0i32;
    let mut early_matched = false;
    loop {
        if found_rx.try_recv().is_ok() {
            early_matched = true;
            drop(stdin_done_tx);
            if let Some(ref j) = job {
                j.terminate();
            }
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            drop(stdin_done_tx);
            status_code = status.code().unwrap_or(1);
            break;
        }
        if Instant::now() >= deadline {
            drop(stdin_done_tx);
            if let Some(ref j) = job {
                j.terminate();
            }
            let _ = child.kill();
            let _ = child.wait();
            drop(job);
            if let Some(handle) = t_in {
                let _ = handle.join();
            }
            let _ = t_out.join();
            let _ = t_err.join();
            return Err("Command timed out".into());
        }
        thread::sleep(Duration::from_millis(15));
    }

    // Closing the Job Object atomically terminates any remaining grandchildren (e.g. from `.cmd`
    // shims) so inherited stdout/stderr pipes reach EOF immediately and joins never stall.
    drop(job);
    if let Some(handle) = t_in {
        let _ = handle.join();
    }
    let stdout = t_out.join().unwrap_or_default();
    let stderr = t_err.join().unwrap_or_default();
    Ok(ExecOutput {
        status: if early_matched { 0 } else { status_code },
        stdout,
        stderr,
    })
}

/// Execute a Windows system action (`lock`, `sleep`, `restart`, `shut-down`, `log-out`,
/// `toggle-appearance`, `toggle-bluetooth`, `mute`, `hide-others`, `eject`, `empty-trash`, `quit-all`).
pub(crate) fn system_action(id: &str) -> Result<(), String> {
    match id {
        "lock" => unsafe { LockWorkStation() }.map_err(|e| e.to_string()),
        "sleep" => {
            if unsafe { SetSuspendState(false, false, false) } {
                Ok(())
            } else {
                Err("Windows could not enter sleep mode".into())
            }
        }
        "restart" => {
            let status = Command::new("shutdown.exe")
                .args(["/r", "/t", "0"])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                Ok(())
            } else {
                Err("Windows could not restart".into())
            }
        }
        "shut-down" => {
            let status = Command::new("shutdown.exe")
                .args(["/s", "/t", "0"])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                Ok(())
            } else {
                Err("Windows could not shut down".into())
            }
        }
        "log-out" => unsafe { ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_MINOR_OTHER) }
            .map_err(|e| e.to_string()),
        "toggle-appearance" => toggle_windows_theme(),
        "toggle-bluetooth" => apps::open_target("ms-settings:bluetooth", false),
        "mute" => {
            let inputs = [
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_VOLUME_MUTE,
                            ..Default::default()
                        },
                    },
                },
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_VOLUME_MUTE,
                            dwFlags: KEYEVENTF_KEYUP,
                            ..Default::default()
                        },
                    },
                },
            ];
            let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
            if sent == 2 {
                Ok(())
            } else {
                Err("Could not toggle mute".into())
            }
        }
        "hide-others" => {
            let fg = unsafe { GetForegroundWindow() };
            for win in top_level_windows(true) {
                if win.hwnd != fg {
                    unsafe {
                        let _ = ShowWindow(win.hwnd, SW_MINIMIZE);
                    }
                }
            }
            Ok(())
        }
        "eject" => apps::open_target("ms-settings:storagesense", false),
        "empty-trash" => unsafe {
            SHEmptyRecycleBinW(
                None,
                PCWSTR::null(),
                SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
            )
        }
        .map_err(|e| e.to_string()),
        "quit-all" => {
            for win in top_level_windows(true) {
                unsafe {
                    let _ = PostMessageW(Some(win.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            Ok(())
        }
        _ => Err("Unknown system action".into()),
    }
}

fn toggle_windows_theme() -> Result<(), String> {
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let apps_key = wide("AppsUseLightTheme");
    let sys_key = wide("SystemUsesLightTheme");
    let mut hkey = Default::default();
    unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ | KEY_WRITE,
            &mut hkey,
        )
    }
    .ok()
    .map_err(|e| e.to_string())?;

    let mut current: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let mut kind = REG_DWORD;
    let _ = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(apps_key.as_ptr()),
            None,
            Some(&mut kind),
            Some((&mut current as *mut u32).cast()),
            Some(&mut size),
        )
    };
    let next: u32 = if current == 0 { 1 } else { 0 };
    let bytes = next.to_le_bytes();
    let res1 = unsafe { RegSetValueExW(hkey, PCWSTR(apps_key.as_ptr()), Some(0), REG_DWORD, Some(&bytes)) };
    let res2 = unsafe { RegSetValueExW(hkey, PCWSTR(sys_key.as_ptr()), Some(0), REG_DWORD, Some(&bytes)) };
    let _ = unsafe { RegCloseKey(hkey) };
    res1.ok().map_err(|e| e.to_string())?;
    res2.ok().map_err(|e| e.to_string())?;

    // Notify shell and apps of the theme change.
    let param = wide("ImmersiveColorSet");
    let mut _res = 0usize;
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(param.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            500,
            Some(&mut _res),
        );
    }
    Ok(())
}

/// Move a file or folder to the Windows Recycle Bin after verifying its identity hasn't changed.
pub(crate) fn trash(path: &Path, expected: (u64, u64)) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        return Err("Refusing to recycle a symbolic link".into());
    }
    if (meta.len(), 0) != expected {
        return Err("File changed before moving to the Recycle Bin".into());
    }
    // SHFileOperationW requires a double-null-terminated UTF-16 string.
    let mut from: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain([0u16, 0u16])
        .collect();
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_mut_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        fAnyOperationsAborted: false.into(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc == 0 && !op.fAnyOperationsAborted.as_bool() {
        Ok(())
    } else {
        Err(format!("Windows could not move item to Recycle Bin (code {rc})"))
    }
}

pub(crate) fn file_action(action: &str, path: &Path) -> Result<(), String> {
    match action {
        "duplicate" => {
            let parent = path.parent().ok_or("Missing parent folder")?;
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or("Invalid file name")?;
            let ext = path.extension().and_then(|s| s.to_str());
            let mut n = 1usize;
            let dest = loop {
                let candidate_name = match (n, ext) {
                    (1, Some(e)) => format!("{stem} copy.{e}"),
                    (1, None) => format!("{stem} copy"),
                    (k, Some(e)) => format!("{stem} copy {k}.{e}"),
                    (k, None) => format!("{stem} copy {k}"),
                };
                let candidate = parent.join(candidate_name);
                if !candidate.exists() {
                    break candidate;
                }
                n += 1;
            };
            if path.is_dir() {
                copy_dir_recursive(path, &dest).map_err(|e| e.to_string())
            } else {
                fs::copy(path, &dest).map(|_| ()).map_err(|e| e.to_string())
            }
        }
        "terminal" => {
            let dir = if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            // Prefer Windows Terminal (`wt.exe`), fall back to PowerShell.
            if Command::new("wt.exe")
                .args(["-d", &dir.to_string_lossy()])
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
            Command::new(powershell_exe())
                .args(["-NoExit", "-Command", "Set-Location -LiteralPath $args[0]"])
                .arg(dir)
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        "edit" => apps::open_target(&path.to_string_lossy(), false),
        "copy-file" => super::clipboard::write_files(&[path.to_path_buf()]),
        "paste-file" => {
            super::clipboard::write_files(&[path.to_path_buf()])?;
            super::clipboard::paste()
        }
        "info" => {
            // Show Windows Properties dialog via explorer/shell verb "properties".
            let verb = wide("properties");
            let file = wide(&path.to_string_lossy());
            let rc = unsafe {
                windows::Win32::UI::Shell::ShellExecuteW(
                    None,
                    PCWSTR(verb.as_ptr()),
                    PCWSTR(file.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                )
            };
            if (rc.0 as isize) > 32 {
                Ok(())
            } else {
                Err("Could not open Windows file properties".into())
            }
        }
        _ => Err(format!("Unsupported Windows file action: {action}")),
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub(crate) fn open_with_apps(_path: &Path) -> Result<Vec<Bundle>, String> {
    let mut apps = Vec::new();
    for (id, name, exe) in [
        ("notepad", "Notepad", r"C:\Windows\System32\notepad.exe"),
        ("code", "Visual Studio Code", "code.cmd"),
        ("explorer", "File Explorer", r"C:\Windows\explorer.exe"),
    ] {
        let p = PathBuf::from(exe);
        if p.exists() || id == "code" {
            apps.push(Bundle {
                id: id.into(),
                name: name.into(),
                alternates: vec![],
                controls: vec![],
                path: p,
                settings: false,
            });
        }
    }
    Ok(apps)
}

pub(crate) fn open_with(path: &Path, app: &Bundle) -> Result<(), String> {
    Command::new(&app.path)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Download an HTTPS exchange-rate JSON payload using Windows' built-in `curl.exe`.
/// Returns `Ok(None)` only on HTTP 404 (unpublished date).
pub(crate) fn download_https(url: &str) -> Result<Option<Vec<u8>>, String> {
    let out = Command::new("curl.exe")
        .args([
            "-q",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--connect-timeout",
            "10",
            "--max-time",
            "15",
            "--write-out",
            "%{stderr}%{response_code}",
            url,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Could not run curl.exe: {e}"))?;
    if out.status.success() {
        return Ok(Some(out.stdout));
    }
    let code = String::from_utf8_lossy(&out.stderr);
    if code.trim().ends_with("404") {
        return Ok(None);
    }
    Err("Could not download exchange rates".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executes_ps1_cmd_and_extensionless_scripts_with_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let ps1 = dir.path().join("hello.ps1");
        fs::write(&ps1, "param($a, $b)\nWrite-Output \"${a}:${b}\"\n").unwrap();
        let mut streamed = Vec::new();
        let out = run_script(
            Script {
                path: &ps1,
                args: &["alpha".into(), "beta".into()],
                env: &serde_json::json!({}),
                cwd: Some(dir.path()),
                approved: None,
                timeout: Duration::from_secs(10),
            },
            &mut |chunk| streamed.extend_from_slice(chunk),
        )
        .unwrap();
        assert_eq!(out, "alpha:beta");

        let cmd = dir.path().join("echo.cmd");
        fs::write(&cmd, "@echo off\necho %1-%2\n").unwrap();
        let out_cmd = run_script(
            Script {
                path: &cmd,
                args: &["one".into(), "two".into()],
                env: &serde_json::json!({}),
                cwd: None,
                approved: None,
                timeout: Duration::from_secs(10),
            },
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(out_cmd, "one-two");

        // Extensionless Bip command (created by Settings → Hotkeys → + Command).
        let bare = dir.path().join("bare-cmd");
        fs::write(&bare, "# bip.title = Bare\nWrite-Output \"arg=$env:BIP_TEST_VAR\"\n").unwrap();
        let out_bare = run_script(
            Script {
                path: &bare,
                args: &[],
                env: &serde_json::json!({"BIP_TEST_VAR": "ok123"}),
                cwd: None,
                approved: None,
                timeout: Duration::from_secs(10),
            },
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(out_bare, "arg=ok123");
    }

    #[test]
    fn exec_program_captures_stdout_and_stops_on_until_stdout() {
        let res = exec_program(ExecSpec {
            program: "cmd.exe",
            args: &["/D".into(), "/C".into(), "echo hello-bip".into()],
            env: &serde_json::json!({}),
            stdin: None,
            until_stdout: None,
            inherit_permissions: false,
            timeout: Duration::from_secs(5),
        })
        .unwrap();
        assert_eq!(res.status, 0);
        assert_eq!(res.stdout.trim(), "hello-bip");

        // Interactive server pattern: reads stdin, emits a newline-terminated marker line,
        // then stays alive (like `codex app-server`); `exec_program` must return early on the
        // complete line instead of timing out after 5s.
        let dir = tempfile::tempdir().unwrap();
        let script_path = dir.path().join("mock-rpc.cmd");
        fs::write(
            &script_path,
            concat!(
                "@echo off\r\n",
                "set /p line=\r\n",
                "echo {\"id\":1,\"result\":{\"rateLimits\":{\"ok\":true},\"echo\":\"%line%\"}}\r\n",
                "ping -n 30 127.0.0.1 >nul\r\n",
            ),
        )
        .unwrap();
        let rpc = exec_program(ExecSpec {
            program: "cmd.exe",
            args: &[
                "/D".into(),
                "/C".into(),
                script_path.to_string_lossy().into_owned(),
            ],
            env: &serde_json::json!({}),
            stdin: Some(b"ping-codex\r\n"),
            until_stdout: Some("\"rateLimits\""),
            inherit_permissions: false,
            timeout: Duration::from_secs(5),
        })
        .unwrap();
        assert_eq!(rpc.status, 0);
        assert!(
            rpc.stdout.contains("\"rateLimits\":{\"ok\":true}") && rpc.stdout.contains("ping-codex"),
            "unexpected stdout: {:?}",
            rpc.stdout
        );
    }

    #[test]
    fn duplicate_file_action_copies_safely() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("note.txt");
        fs::write(&src, "hello").unwrap();
        file_action("duplicate", &src).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("note copy.txt")).unwrap(), "hello");
    }

    #[test]
    fn fresh_windows_path_and_program_resolver_find_executables_and_cmd_shims() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("tools");
        fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("mytool.exe");
        let shim = bin.join("myshim.cmd");
        fs::write(&exe, b"").unwrap();
        fs::write(&shim, "@echo off\r\necho from-shim\r\n").unwrap();

        let search = bin.to_string_lossy().into_owned();
        assert_eq!(resolve_windows_program("mytool", &search), Some(exe));
        assert_eq!(resolve_windows_program("myshim", &search), Some(shim));
        assert_eq!(resolve_windows_program("missing-tool-xyz", &search), None);

        // Fresh path includes registry entries and deduplicates overrides cleanly.
        let path = fresh_windows_path(&serde_json::json!({ "PATH": search }));
        assert!(path.to_ascii_lowercase().contains(&search.to_ascii_lowercase()));

        // Executing a .cmd shim via `[env].PATH` override resolves and runs cleanly.
        let out = exec_program(ExecSpec {
            program: "myshim",
            args: &[],
            env: &serde_json::json!({ "PATH": search }),
            stdin: None,
            until_stdout: None,
            inherit_permissions: false,
            timeout: Duration::from_secs(5),
        })
        .unwrap();
        assert_eq!(out.status, 0);
        assert_eq!(out.stdout.trim(), "from-shim");

        // MSIX / Store App Execution Alias detection: if WindowsApps has any .exe alias on this
        // machine, `is_executable_entry` must accept it despite being a 0-byte reparse point.
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            let apps_dir = PathBuf::from(local).join(r"Microsoft\WindowsApps");
            if let Ok(entries) = fs::read_dir(&apps_dir)
                && let Some(alias) = entries
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
            {
                assert!(
                    is_executable_entry(&alias),
                    "expected MSIX App Execution Alias to resolve: {}",
                    alias.display()
                );
            }
        }
    }

    #[test]
    fn job_object_kills_cmd_shim_grandchildren_immediately_on_until_stdout() {
        // Simulate an npm/mise `.cmd` shim spawning a persistent grandchild (`cmd.exe` → `ping.exe`
        // holding stdout & stderr open for 60s). With Win32 Job Objects, `exec_program` must return
        // well under 3 seconds on `until_stdout` AND kill the grandchild so `t_err.join()` never
        // stalls for 60 seconds.
        let dir = tempfile::tempdir().unwrap();
        let shim = dir.path().join("shim-rpc.cmd");
        fs::write(
            &shim,
            concat!(
                "@echo off\r\n",
                "set /p req=\r\n",
                "echo {\"id\":1,\"result\":{\"rateLimits\":{\"ok\":true},\"req\":\"%req%\"}}\r\n",
                "start /b ping -n 60 127.0.0.1 >nul\r\n",
                "ping -n 60 127.0.0.1 >nul\r\n",
            ),
        )
        .unwrap();

        let search = dir.path().to_string_lossy().into_owned();
        let started = Instant::now();
        let res = exec_program(ExecSpec {
            program: "shim-rpc",
            args: &[],
            env: &serde_json::json!({ "PATH": search }),
            stdin: Some(b"hello-job\r\n"),
            until_stdout: Some("\"rateLimits\""),
            inherit_permissions: false,
            timeout: Duration::from_secs(10),
        })
        .unwrap();
        let elapsed = started.elapsed();
        assert_eq!(res.status, 0);
        assert!(res.stdout.contains("\"rateLimits\":{\"ok\":true}"));
        assert!(res.stdout.contains("hello-job"));
        assert!(
            elapsed < Duration::from_secs(4),
            "Job Object failed to terminate .cmd shim grandchild promptly: took {elapsed:?}"
        );
    }
}
