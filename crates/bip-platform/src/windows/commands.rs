//! Windows script runner (`.ps1`/`.cmd`/`.bat`/`.exe`/extensionless), `bip.exec` runner,
//! Windows system actions, Recycle Bin trash, file actions, and exchange rate downloads.

use super::{
    apps::{self, top_level_windows},
    focus,
    win_util::{CREATE_NO_WINDOW, RegKey, wide},
};
use crate::{
    Bundle,
    commands::{ExecOutput, ExecSpec, Script},
};
use std::{
    collections::{HashSet, VecDeque},
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    mem::size_of,
    os::windows::{fs::MetadataExt, io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};
use windows::{
    ApplicationModel::DataTransfer::{DataPackage, DataRequestedEventArgs, DataTransferManager},
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, NTSTATUS, WPARAM},
        Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
        System::{
            Environment::ExpandEnvironmentStringsW,
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            Power::SetSuspendState,
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD,
                REG_EXPAND_SZ, REG_SZ, RegSetValueExW,
            },
            Shutdown::{EWX_LOGOFF, ExitWindowsEx, LockWorkStation, SHTDN_REASON_MINOR_OTHER},
        },
        UI::{
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
                VK_VOLUME_MUTE,
            },
            Shell::{
                FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
                SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
                SHFILEOPSTRUCTW, SHFileOperationW, ShellExecuteW,
            },
            WindowsAndMessaging::{
                GetForegroundWindow, HWND_BROADCAST, PostMessageW, SMTO_ABORTIFHUNG, SW_MINIMIZE,
                SW_SHOWNORMAL, SendMessageTimeoutW, ShowWindow, WM_CLOSE, WM_SETTINGCHANGE,
            },
        },
    },
    core::{PCSTR, PCWSTR},
};

const CREATE_SUSPENDED: u32 = 0x0000_0004;
const TAIL_BYTES: usize = 64 * 1024;
const MAX_EXEC_STDOUT_BYTES: usize = 1024 * 1024;
const MAX_EXEC_STDERR_BYTES: usize = 256 * 1024;
const MAX_COPY_DEPTH: usize = 32;
const MAX_DUPLICATE_ATTEMPTS: usize = 10_000;
const MAX_SHEBANG_BYTES: u64 = 4096;

/// Anonymous Win32 Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
/// Assigned to every spawned child BEFORE its main thread resumes (`CREATE_SUSPENDED`),
/// guaranteeing atomic cleanup of the entire process tree (including `.cmd` shim grandchildren
/// like `cmd.exe` → `node.exe` → `codex.exe`) on early match, timeout, drop, or host crash.
struct ProcessJob(HANDLE);

impl ProcessJob {
    fn new() -> io::Result<Self> {
        let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
            .map_err(|e| io::Error::other(format!("CreateJobObjectW failed: {e}")))?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let res = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(e) = res {
            let _ = unsafe { CloseHandle(handle) };
            return Err(io::Error::other(format!(
                "SetInformationJobObject failed: {e}"
            )));
        }
        Ok(Self(handle))
    }

    fn assign(&self, child: &Child) -> io::Result<()> {
        let proc_handle = HANDLE(child.as_raw_handle());
        unsafe { AssignProcessToJobObject(self.0, proc_handle) }
            .map_err(|e| io::Error::other(format!("AssignProcessToJobObject failed: {e}")))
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

type NtResumeProcessFn = unsafe extern "system" fn(HANDLE) -> NTSTATUS;

/// Resume a suspended child process directly via `ntdll!NtResumeProcess` using its process
/// handle (O(1) syscall instead of an OS-wide `TH32CS_SNAPTHREAD` enumeration).
fn resume_process_handle(handle: HANDLE) -> bool {
    static RESUME_FN: OnceLock<Option<NtResumeProcessFn>> = OnceLock::new();
    let func = *RESUME_FN.get_or_init(|| {
        let dll = wide("ntdll.dll");
        // SAFETY: `ntdll.dll` is always loaded in every Windows process.
        let hmod = unsafe { GetModuleHandleW(PCWSTR(dll.as_ptr())) }.ok()?;
        let proc = unsafe { GetProcAddress(hmod, PCSTR(c"NtResumeProcess".as_ptr().cast())) }?;
        // SAFETY: `NtResumeProcess` has ABI `extern "system" fn(HANDLE) -> NTSTATUS`.
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, NtResumeProcessFn>(proc)
        })
    });
    let Some(f) = func else {
        return false;
    };
    unsafe { f(handle) }.is_ok()
}

/// Spawn `cmd` suspended, bind it to a kill-on-close Win32 Job Object before instruction 0
/// executes, and then resume it. Never silently falls back to running without a Job Object.
fn spawn_in_job(cmd: &mut Command) -> io::Result<(Child, ProcessJob)> {
    cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    let mut child = cmd.spawn()?;
    let job = match ProcessJob::new().and_then(|j| {
        j.assign(&child)?;
        Ok(j)
    }) {
        Ok(job) => job,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
    };
    if !resume_process_handle(HANDLE(child.as_raw_handle())) {
        job.terminate();
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::other("Could not resume suspended child process"));
    }
    Ok((child, job))
}

fn powershell_exe() -> &'static str {
    static PWSH: OnceLock<bool> = OnceLock::new();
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

/// Safely quote/validate a single argument for `cmd.exe /D /S /C`.
/// Rejects control chars (`\r`, `\n`, `\0`) and characters that cannot be safely neutralized
/// inside `cmd.exe` batch command lines (`"`, `%`).
fn escape_cmd_arg(arg: &str) -> Result<String, String> {
    if arg.contains(['\r', '\n', '\0']) {
        return Err("Batch argument contains forbidden control character".into());
    }
    if arg.contains(['"', '%']) {
        return Err("Batch argument contains unsupported quote or '%' character".into());
    }
    if arg.is_empty() {
        return Ok("\"\"".into());
    }
    let needs_quote = arg.ends_with('\\')
        || arg.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '&' | '|' | '<' | '>' | '^' | '!' | '(' | ')' | ';' | ',' | '='
                )
        });
    if !needs_quote {
        return Ok(arg.to_owned());
    }
    // Inside double quotes in `cmd.exe`, `&|<>^()!;=,` and spaces are all literal.
    // Double any trailing backslashes so `CommandLineToArgvW` doesn't escape the closing quote.
    let trailing_bs = arg.chars().rev().take_while(|&c| c == '\\').count();
    let mut out = String::with_capacity(arg.len() + trailing_bs + 2);
    out.push('"');
    out.push_str(arg);
    for _ in 0..trailing_bs {
        out.push('\\');
    }
    out.push('"');
    Ok(out)
}

/// Build an injection-safe `cmd.exe /D /S /C` command line for a `.cmd` or `.bat` script using
/// `CommandExt::raw_arg`.
fn build_cmd_batch_command(script: &Path, args: &[String]) -> Result<Command, String> {
    let script_str = script.to_string_lossy();
    if script_str.is_empty() || script_str.contains(['"', '%', '\r', '\n', '\0']) {
        return Err("Batch script path contains unsupported characters".into());
    }
    let mut inner = String::with_capacity(script_str.len() + 32);
    inner.push('"');
    inner.push_str(&script_str);
    inner.push('"');
    for arg in args {
        let escaped = escape_cmd_arg(arg)?;
        inner.push(' ');
        inner.push_str(&escaped);
    }
    let mut cmd = Command::new("cmd.exe");
    // `/D` disables AutoRun registry commands; `/S /C "..."` strips exactly the outer quote pair.
    cmd.args(["/D", "/S", "/C"])
        .raw_arg(format!("\"{inner}\""));
    Ok(cmd)
}

fn read_first_line_bounded(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut reader = BufReader::new(file.take(MAX_SHEBANG_BYTES));
    let mut line = String::new();
    let n = reader.read_line(&mut line).ok()?;
    if n == 0 {
        return None;
    }
    Some(line.trim_end_matches(['\r', '\n']).to_owned())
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
        Some("cmd" | "bat") => build_cmd_batch_command(path, args)?,
        Some("exe") => {
            let mut c = Command::new(path);
            c.args(args);
            c
        }
        _ => {
            // Check only the first 4 KiB for a shebang (`#!...`) instead of loading the full file.
            let first_line = read_first_line_bounded(path);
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
    let key = RegKey::open(root, subkey, KEY_READ).ok()?;
    let (_, raw) = key.read_string("Path", &[REG_SZ, REG_EXPAND_SZ])?;
    if raw.is_empty() {
        return None;
    }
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

fn is_bare_program_name(program: &str) -> bool {
    !program.is_empty()
        && program != "."
        && program != ".."
        && !program.contains(['\\', '/', ':', '\0'])
}

/// Resolve a bare program name (e.g. `"codex"`, `"agy"`) against `search_path`, returning the exact
/// executable, MSIX alias, batch, or `.ps1` shim path. Rejects path traversal (`\`, `/`, `:`).
fn resolve_windows_program(program: &str, search_path: &str) -> Option<PathBuf> {
    if !is_bare_program_name(program) {
        return None;
    }
    let direct = Path::new(program);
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

/// Rolling-tail stdout collector with O(N) incremental per-line `until_stdout` scanning.
/// Never drops matches after 1 MiB of earlier stdout and never rescans from byte 0.
struct StdoutCollector {
    cap: usize,
    tail: VecDeque<u8>,
    line_buf: Vec<u8>,
    marker: Option<String>,
}

impl StdoutCollector {
    fn new(cap: usize, marker: Option<String>) -> Self {
        Self {
            cap: cap.max(1),
            tail: VecDeque::new(),
            line_buf: Vec::new(),
            marker: marker.filter(|m| !m.is_empty()),
        }
    }

    /// Append a chunk of stdout bytes. Returns `true` as soon as a complete `\n`-terminated
    /// line contains `marker`.
    fn push(&mut self, chunk: &[u8]) -> bool {
        if chunk.len() >= self.cap {
            self.tail.clear();
            self.tail
                .extend(&chunk[chunk.len() - self.cap..]);
        } else {
            let total = self.tail.len() + chunk.len();
            if total > self.cap {
                self.tail.drain(..(total - self.cap));
            }
            self.tail.extend(chunk);
        }

        let Some(marker) = self.marker.as_deref() else {
            return false;
        };

        let mut start = 0usize;
        while let Some(rel_nl) = chunk[start..].iter().position(|&b| b == b'\n') {
            let end = start + rel_nl + 1;
            let piece = &chunk[start..end];
            if self.line_buf.is_empty() {
                if String::from_utf8_lossy(piece).contains(marker) {
                    return true;
                }
            } else {
                Self::append_line_buf(&mut self.line_buf, self.cap, piece);
                let matched = String::from_utf8_lossy(&self.line_buf).contains(marker);
                self.line_buf.clear();
                if matched {
                    return true;
                }
            }
            start = end;
        }
        if start < chunk.len() {
            Self::append_line_buf(&mut self.line_buf, self.cap, &chunk[start..]);
        }
        false
    }

    fn append_line_buf(line_buf: &mut Vec<u8>, cap: usize, bytes: &[u8]) {
        if bytes.len() >= cap {
            line_buf.clear();
            line_buf.extend_from_slice(&bytes[bytes.len() - cap..]);
        } else {
            let total = line_buf.len() + bytes.len();
            if total > cap {
                line_buf.drain(..(total - cap));
            }
            line_buf.extend_from_slice(bytes);
        }
    }

    fn into_string(mut self) -> String {
        String::from_utf8_lossy(self.tail.make_contiguous()).into_owned()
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
    // Silent launchers own their lifetime, including any apps they start.
    if script.silent {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not start script: {e}"))?;
        return Ok(String::new());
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
            job.terminate();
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
    if !is_bare_program_name(spec.program) {
        return Err(format!(
            "Program name must not contain path separators: {}",
            spec.program
        ));
    }
    let fresh_path = fresh_windows_path(spec.env);
    let resolved = resolve_windows_program(spec.program, &fresh_path)
        .ok_or_else(|| format!("Could not find program {}", spec.program))?;
    let resolved_ext = resolved
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    let is_batch = matches!(resolved_ext.as_deref(), Some("cmd" | "bat"));
    let is_ps1 = matches!(resolved_ext.as_deref(), Some("ps1"));

    let mut cmd = if is_batch {
        build_cmd_batch_command(&resolved, spec.args)?
    } else if is_ps1 {
        let mut c = Command::new(powershell_exe());
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&resolved)
            .args(spec.args);
        c
    } else {
        let mut c = Command::new(&resolved);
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

    let (mut child, job) =
        spawn_in_job(&mut cmd).map_err(|e| format!("Could not start {}: {e}", spec.program))?;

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
        let mut collector = StdoutCollector::new(MAX_EXEC_STDOUT_BYTES, needle);
        if let Some(mut reader) = stdout_pipe {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if collector.push(&buf[..n]) {
                    let _ = found_tx.try_send(());
                    break;
                }
            }
        }
        collector.into_string()
    });
    let t_err = thread::spawn(move || {
        let mut collected = Vec::new();
        if let Some(mut reader) = stderr_pipe {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if collected.len() < MAX_EXEC_STDERR_BYTES {
                    let take = n.min(MAX_EXEC_STDERR_BYTES - collected.len());
                    collected.extend_from_slice(&buf[..take]);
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
            job.terminate();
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
            job.terminate();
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
            // Preserve the user's last active external window, not Bip's own launcher window.
            let keep = focus::last_foreground().unwrap_or_else(|| unsafe { GetForegroundWindow() });
            for win in top_level_windows(true) {
                if win.hwnd != keep {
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
    let key = RegKey::open(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        KEY_READ | KEY_WRITE,
    )
    .map_err(|e| windows::core::Error::from(e).to_string())?;

    let current = key.read_dword("AppsUseLightTheme").unwrap_or(0);
    let next: u32 = if current == 0 { 1 } else { 0 };
    let bytes = next.to_le_bytes();
    let apps_key = wide("AppsUseLightTheme");
    let sys_key = wide("SystemUsesLightTheme");
    unsafe {
        RegSetValueExW(
            key.raw(),
            PCWSTR(apps_key.as_ptr()),
            Some(0),
            REG_DWORD,
            Some(&bytes),
        )
    }
    .ok()
    .map_err(|e| e.to_string())?;
    unsafe {
        RegSetValueExW(
            key.raw(),
            PCWSTR(sys_key.as_ptr()),
            Some(0),
            REG_DWORD,
            Some(&bytes),
        )
    }
    .ok()
    .map_err(|e| e.to_string())?;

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

/// Move a file or folder to the Windows Recycle Bin after verifying its NTFS identity hasn't changed.
pub(crate) fn trash(path: &Path, expected: (u64, u64)) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink()
        || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
    {
        return Err("Refusing to recycle a symbolic link or reparse point".into());
    }
    if super::file_identity(path)? != expected {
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
        Err(format!(
            "Windows could not move item to Recycle Bin (code {rc})"
        ))
    }
}

fn share_package(path: &Path) -> windows::core::Result<DataPackage> {
    use windows::{
        Storage::{IStorageItem, StorageFile, StorageFolder},
        core::{HSTRING, Interface},
    };
    use windows_collections::IIterable;

    let name = HSTRING::from(path.as_os_str());
    let item: IStorageItem = if path.is_dir() {
        StorageFolder::GetFolderFromPathAsync(&name)?.join()?.cast()?
    } else {
        StorageFile::GetFileFromPathAsync(&name)?.join()?.cast()?
    };
    let data = DataPackage::new()?;
    data.Properties()?.SetTitle(&item.Name()?)?;
    data.SetStorageItemsReadOnly(&IIterable::<IStorageItem>::from(vec![Some(item)]))?;
    Ok(data)
}

fn share(path: &Path) -> windows::core::Result<()> {
    use std::sync::Arc;
    use windows::{
        Foundation::TypedEventHandler,
        Win32::{
            Foundation::E_FAIL,
            UI::{
                Shell::IDataTransferManagerInterop, WindowsAndMessaging::GetWindowThreadProcessId,
            },
        },
        core::{AgileReference, Error, factory},
    };

    // DataRequested is per window. Overlapping handlers could supply the wrong file.
    static SHARING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SHARING
        .try_lock()
        .map_err(|_| Error::new(E_FAIL, "Share is busy"))?;
    let package = Arc::new(AgileReference::new(&share_package(path)?)?);
    let interop = factory::<DataTransferManager, IDataTransferManagerInterop>()?;
    // Never attach a socket request to another application's window.
    let hwnd = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid != std::process::id() {
        return Err(Error::new(E_FAIL, "Focus Bip before sharing"));
    }
    let manager: DataTransferManager = unsafe { interop.GetForWindow(hwnd) }?;
    let (tx, rx) = mpsc::channel();
    // A failed unsubscribe must not leave this item available to later requests.
    let pending = Arc::downgrade(&package);
    let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
        move |_, args| {
            let Some(package) = pending.upgrade() else {
                return Ok(());
            };
            let result = (|| args.ok()?.Request()?.SetData(&package.resolve()?))();
            let _ = tx.send(result.clone());
            result
        },
    );
    let token = manager.DataRequested(&handler)?;
    // Windows can accept the call without requesting data if the window loses focus.
    // Wait on the command worker only until handoff, never for the user's choice.
    let result = unsafe { interop.ShowShareUIForWindow(hwnd) }.and_then(|_| {
        rx.recv_timeout(Duration::from_secs(5)).map_err(|_| {
            Error::new(
                E_FAIL,
                "Windows did not request the item. Run Bip without administrator privileges and retry.",
            )
        })?
    });
    drop(package);
    manager.RemoveDataRequested(token)?;
    result
}

pub(crate) fn file_action(action: &str, path: &Path) -> Result<(), String> {
    match action {
        "share" => super::win_util::with_mta(|| share(path)).map_err(|e| e.to_string()),
        "duplicate" => {
            let parent = path.parent().ok_or("Missing parent folder")?;
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or("Invalid file name")?;
            let ext = path.extension().and_then(|s| s.to_str());
            let mut dest = None;
            for n in 1..=MAX_DUPLICATE_ATTEMPTS {
                let candidate_name = match (n, ext) {
                    (1, Some(e)) => format!("{stem} copy.{e}"),
                    (1, None) => format!("{stem} copy"),
                    (k, Some(e)) => format!("{stem} copy {k}.{e}"),
                    (k, None) => format!("{stem} copy {k}"),
                };
                let candidate = parent.join(candidate_name);
                if !candidate.exists() {
                    dest = Some(candidate);
                    break;
                }
            }
            let dest = dest.ok_or("Too many duplicate copies in folder")?;
            let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink()
                || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
            {
                return Err("Refusing to duplicate a symbolic link or junction".into());
            }
            if meta.is_dir() {
                copy_dir_recursive_bounded(path, &dest, 0).map_err(|e| e.to_string())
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
            // Prefer Windows Terminal (`wt.exe`) only when `dir` cannot trigger `;` command-splitting.
            let dir_str = dir.to_string_lossy();
            if !dir_str.contains(';')
                && !dir_str.chars().any(char::is_control)
                && Command::new("wt.exe")
                    .args(["-d", &dir_str])
                    .spawn()
                    .is_ok()
            {
                return Ok(());
            }
            // Fall back to PowerShell with `.current_dir(dir)` — never interpolate `dir` into `-Command`!
            Command::new(powershell_exe())
                .arg("-NoExit")
                .current_dir(dir)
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
                ShellExecuteW(
                    None,
                    PCWSTR(verb.as_ptr()),
                    PCWSTR(file.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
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

fn copy_dir_recursive_bounded(src: &Path, dst: &Path, depth: usize) -> io::Result<()> {
    if depth >= MAX_COPY_DEPTH {
        return Err(io::Error::other("Folder nesting depth exceeds copy limit"));
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let entry_path = entry.path();
        let meta = fs::symlink_metadata(&entry_path)?;
        if meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
        {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive_bounded(&entry_path, &target, depth + 1)?;
        } else if meta.is_file() {
            fs::copy(&entry_path, target)?;
        }
    }
    Ok(())
}

pub(crate) fn open_with_apps(_path: &Path) -> Result<Vec<Bundle>, String> {
    let mut apps = Vec::new();
    let notepad = PathBuf::from(expand_env_strings(r"%SystemRoot%\System32\notepad.exe"));
    if notepad.exists() {
        apps.push(Bundle {
            id: "notepad".into(),
            name: "Notepad".into(),
            alternates: vec![],
            controls: vec![],
            path: notepad,
            settings: false,
        });
    }
    let search_path = fresh_windows_path(&serde_json::Value::Null);
    if let Some(code_path) = resolve_windows_program("code", &search_path) {
        apps.push(Bundle {
            id: "code".into(),
            name: "Visual Studio Code".into(),
            alternates: vec![],
            controls: vec![],
            path: code_path,
            settings: false,
        });
    }
    let explorer = PathBuf::from(expand_env_strings(r"%SystemRoot%\explorer.exe"));
    if explorer.exists() {
        apps.push(Bundle {
            id: "explorer".into(),
            name: "File Explorer".into(),
            alternates: vec![],
            controls: vec![],
            path: explorer,
            settings: false,
        });
    }
    Ok(apps)
}

pub(crate) fn open_with(path: &Path, app: &Bundle) -> Result<(), String> {
    let ext = app
        .path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    let mut cmd = if matches!(ext.as_deref(), Some("cmd" | "bat")) {
        build_cmd_batch_command(&app.path, &[path.to_string_lossy().into_owned()])?
    } else {
        let mut c = Command::new(&app.path);
        c.arg(path);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Download an HTTPS exchange-rate JSON payload using Windows' built-in `curl.exe`.
/// Returns `Ok(None)` only on HTTP 404 (unpublished date).
pub(crate) fn download_https(url: &str) -> Result<Option<Vec<u8>>, String> {
    let out = Command::new("curl.exe")
        .args([
            "-q",
            "--globoff",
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
    fn escapes_and_validates_cmd_batch_arguments() {
        assert_eq!(escape_cmd_arg("one").unwrap(), "one");
        assert_eq!(escape_cmd_arg("--json").unwrap(), "--json");
        assert_eq!(escape_cmd_arg("").unwrap(), "\"\"");
        assert_eq!(escape_cmd_arg("hello world").unwrap(), "\"hello world\"");
        assert_eq!(escape_cmd_arg("a&calc").unwrap(), "\"a&calc\"");
        assert_eq!(escape_cmd_arg("a|b>c^d").unwrap(), "\"a|b>c^d\"");
        assert_eq!(escape_cmd_arg(r"dir\").unwrap(), "\"dir\\\\\"");
        assert!(escape_cmd_arg("a\ncalc").is_err());
        assert!(escape_cmd_arg("a\rcalc").is_err());
        assert!(escape_cmd_arg("a\0b").is_err());
        assert!(escape_cmd_arg("a\"&calc").is_err());
        assert!(escape_cmd_arg("%PATH%").is_err());
    }

    #[test]
    fn resolve_windows_program_rejects_path_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool.exe");
        fs::write(&exe, b"").unwrap();
        let search = dir.path().to_string_lossy().into_owned();

        assert_eq!(resolve_windows_program("tool", &search), Some(exe.clone()));
        assert_eq!(resolve_windows_program(&exe.to_string_lossy(), &search), None);
        assert_eq!(resolve_windows_program(r"..\tool.exe", &search), None);
        assert_eq!(resolve_windows_program("../tool.exe", &search), None);
        assert_eq!(resolve_windows_program("C:tool.exe", &search), None);
        assert_eq!(resolve_windows_program("", &search), None);

        let err = exec_program(ExecSpec {
            program: r"C:\Windows\System32\cmd.exe",
            args: &[],
            env: &serde_json::json!({}),
            stdin: None,
            until_stdout: None,
            inherit_permissions: false,
            timeout: Duration::from_secs(2),
        })
        .unwrap_err();
        assert!(err.contains("path separators"), "unexpected error: {err}");
    }

    #[test]
    fn stdout_collector_matches_across_chunks_and_past_rolling_cap() {
        // Split marker across two chunks and only match once newline arrives.
        let mut c = StdoutCollector::new(128, Some("\"rateLimits\"".into()));
        assert!(!c.push(b"{\"id\":1,\"result\":{\"rate"));
        assert!(!c.push(b"Limits\":{\"ok\":true}}"));
        assert!(c.push(b"\n"));
        let out = c.into_string();
        assert!(out.contains("\"rateLimits\""));

        // Match still fires after > cap bytes of earlier noise!
        let mut c2 = StdoutCollector::new(64, Some("TARGET".into()));
        for _ in 0..20 {
            assert!(!c2.push(b"0123456789abcdef\n"));
        }
        assert!(c2.push(b"found TARGET here\n"));
        let out2 = c2.into_string();
        assert!(out2.len() <= 64);
        assert!(out2.contains("TARGET"));
    }

    #[test]
    fn executes_ps1_cmd_and_extensionless_scripts_with_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let ps1 = dir.path().join("hello.ps1");
        fs::write(&ps1, "param($a, $b)\nWrite-Output \"${a}:${b}\"\n").unwrap();
        let mut streamed = Vec::new();
        let out = run_script(
            Script {
                path: &ps1,
                silent: false,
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
                silent: false,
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
                silent: false,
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
    fn silent_script_leaves_detached_child_running() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("launch.ps1");
        fs::write(&script, r#"Start-Process -WindowStyle Hidden -FilePath powershell.exe -ArgumentList '-NoProfile -Command "Start-Sleep -Milliseconds 300; Set-Content launched.txt ready"'"#).unwrap();
        run_script(
            Script {
                path: &script,
                silent: true,
                args: &[],
                env: &serde_json::Value::Null,
                cwd: Some(dir.path()),
                approved: None,
                timeout: Duration::from_secs(10),
            },
            &mut |_| {},
        ).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dir.path().join("launched.txt").exists() {
            assert!(Instant::now() < deadline, "launched child did not survive the script");
            thread::sleep(Duration::from_millis(25));
        }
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
    fn share_supplies_one_storage_item_with_its_original_name() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("résumé 2.txt");
        fs::write(&file, "hello").unwrap();
        super::super::win_util::with_mta(|| {
            for path in [file.as_path(), dir.path()] {
                let view = share_package(path).unwrap().GetView().unwrap();
                let items = view.GetStorageItemsAsync().unwrap().join().unwrap();
                assert_eq!(items.Size().unwrap(), 1);
                // WinRT expands short names in the temporary directory path.
                let shared = items.GetAt(0).unwrap().Path().unwrap().to_os_string();
                assert_eq!(fs::canonicalize(shared).unwrap(), path.canonicalize().unwrap());
                assert_eq!(
                    view.Properties().unwrap().Title().unwrap().to_os_string(),
                    path.file_name().unwrap()
                );
            }
            fs::remove_file(&file).unwrap();
            assert!(share_package(&file).is_err());
        });
    }

    #[test]
    fn duplicate_file_action_copies_safely() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("note.txt");
        fs::write(&src, "hello").unwrap();
        file_action("duplicate", &src).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("note copy.txt")).unwrap(),
            "hello"
        );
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

        let path = fresh_windows_path(&serde_json::json!({ "PATH": search }));
        assert!(path.to_ascii_lowercase().contains(&search.to_ascii_lowercase()));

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
    }

    #[test]
    fn job_object_kills_cmd_shim_grandchildren_immediately_on_until_stdout() {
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
