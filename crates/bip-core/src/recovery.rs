//! Run once per process, before opening the kernel or loading extensions.
//! Only the copy started by the enabled agent owns crash state or exit hooks.
use bip_platform::login::{Launch, Login, LoginStatus};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    fs, io, panic,
    path::{Path, PathBuf},
    process,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const STARTUP: Duration = Duration::from_secs(20);
const WINDOW: u64 = 10 * 60;
const LIMIT: usize = 5;

pub enum Startup {
    Run(Option<Recovery>),
    /// Successful handoff or crash-loop cutoff. Exit 0 without opening the UI.
    Exit,
}

pub struct Recovery {
    pub extensions_off: bool,
    pub last_error: Option<String>,
    state: Arc<Mutex<State>>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(skip)]
    path: PathBuf,
    // A settled run can still crash. Only a requested exit clears `running`.
    running: bool,
    starts: u8,
    restarts: Vec<u64>,
    error: Option<String>,
}

thread_local! { static SHELL: Cell<bool> = const { Cell::new(false) }; }

/// Call synchronously on the shell engine itself, not in an async bridge worker.
pub fn shell_thread() {
    SHELL.set(true);
}

pub fn start(platform: &impl Login, data: &Path) -> Result<Startup, String> {
    match platform.launch()? {
        Launch::Ordinary => return Ok(Startup::Run(None)),
        Launch::HandedOff => return Ok(Startup::Exit),
        Launch::Agent => (),
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let Some(recovery) = Recovery::open(data, now.as_secs()).map_err(|e| e.to_string())? else {
        platform.notify_crash_limit();
        return Ok(Startup::Exit);
    };
    recovery.arm(platform)?;
    Ok(Startup::Run(Some(recovery)))
}

/// Only from the signed app's login switch. SMAppService may terminate us
/// during unregister, so commit the clean state first and undo it on failure.
pub fn set_enabled(
    platform: &impl Login,
    recovery: Option<&Recovery>,
    enabled: bool,
) -> Result<LoginStatus, String> {
    let Some(recovery) = recovery.filter(|_| !enabled) else {
        return platform.set_login_enabled(enabled);
    };
    let mut state = recovery.state.lock().unwrap_or_else(|e| e.into_inner());
    let before = state.clone();
    state.finish().map_err(|e| e.to_string())?;
    platform.expect_exit(true);
    let result = platform.set_login_enabled(false);
    if result.is_err() {
        platform.expect_exit(false);
        *state = before;
        state.save().map_err(|e| e.to_string())?;
    }
    result
}

impl Recovery {
    fn open(data: &Path, now: u64) -> io::Result<Option<Self>> {
        let path = data.join("recovery.json");
        let mut state: State = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(state) => state,
                Err(e) => {
                    eprintln!("Recovery: ignoring corrupt recovery.json ({e})");
                    let _ = fs::remove_file(&path);
                    State::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e),
        };
        state.path = path;
        state.restarts.retain(|&at| at <= now && now - at < WINDOW);
        if state.running {
            state.restarts.push(now);
            state
                .error
                .get_or_insert_with(|| "Bip exited unexpectedly.".into());
            if state.restarts.len() >= LIMIT {
                // Retain the last failure for the next manual reopen. The
                // cutoff itself must not count as another failed launch.
                state.restarts.clear();
                state.finish()?;
                return Ok(None);
            }
        }
        let extensions_off = state.starts >= 2 || (!state.running && state.error.is_some());
        let last_error = state.error.take();
        state.running = true;
        state.starts = state.starts.saturating_add(1);
        fs::create_dir_all(data)?;
        state.save()?;
        Ok(Some(Self {
            extensions_off,
            last_error,
            state: Arc::new(Mutex::new(state)),
        }))
    }

    fn arm(&self, platform: &impl Login) -> Result<(), String> {
        platform.guard_exit()?;
        let previous = panic::take_hook();
        let state = self.state.clone();
        panic::set_hook(Box::new(move |info| {
            if SHELL.get() {
                // Never wait on a lock held by the panicking thread, or save
                // arbitrary panic payloads (which may contain private data).
                if let Ok(mut state) = state.try_lock() {
                    state.error = Some("The shell engine panicked.".into());
                    let _ = state.save();
                }
                process::exit(1);
            }
            previous(info);
        }));
        let state = self.state.clone();
        thread::Builder::new()
            .name("bip startup".into())
            .spawn(move || {
                thread::sleep(STARTUP);
                let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
                if state.running
                    && let Err(e) = state.settled()
                {
                    eprintln!("Could not clear Bip's start marker: {e}");
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Only immediately before an explicitly requested quit, restart or update.
    /// Dropping the kernel or reloading a view is not evidence of a clean quit.
    pub fn quit(&self, platform: &impl Login) -> Result<(), String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .finish()
            .map_err(|e| e.to_string())?;
        platform.expect_exit(true);
        Ok(())
    }
}

impl State {
    fn settled(&mut self) -> io::Result<()> {
        self.starts = 0;
        self.save()
    }

    fn finish(&mut self) -> io::Result<()> {
        self.running = false;
        self.settled()
    }

    fn save(&self) -> io::Result<()> {
        // A crash during a write must leave a complete previous marker.
        let bytes = serde_json::to_vec(self)?;
        crate::store::write_atomic(&self.path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bip_platform::Native;
    use std::process::Command;
    use tempfile::tempdir;

    fn open(data: &Path, now: u64) -> Recovery {
        Recovery::open(data, now).unwrap().unwrap()
    }

    #[test]
    fn ordinary_launch_does_not_touch_crash_state() {
        let dir = tempdir().unwrap();
        assert!(matches!(start(&Native, dir.path()), Ok(Startup::Run(None))));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn corrupt_recovery_json_recovers_fresh_state() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("recovery.json"), b"{not valid json").unwrap();
        let recovered = Recovery::open(dir.path(), 100).unwrap().unwrap();
        assert!(!recovered.extensions_off);
        assert!(recovered.last_error.is_none());
    }

    #[test]
    fn two_early_crashes_disable_extensions_but_settling_only_clears_the_streak() {
        let dir = tempdir().unwrap();
        let data = dir.path();
        assert!(!open(data, 0).extensions_off);
        assert!(!open(data, 3).extensions_off);
        let third = open(data, 6);
        assert!(third.extensions_off);
        third.state.lock().unwrap().settled().unwrap();
        let next = open(data, 31);
        assert!(!next.extensions_off);
        assert_eq!(next.state.lock().unwrap().restarts, [3, 6, 31]);
        next.state.lock().unwrap().finish().unwrap();
        let clean = open(data, 32);
        assert!(clean.last_error.is_none());
        assert_eq!(clean.state.lock().unwrap().restarts, [3, 6, 31]);
    }

    #[test]
    fn fifth_restart_in_the_rolling_window_stops_once_and_reopen_shows_the_last_error() {
        let dir = tempdir().unwrap();
        let data = dir.path();
        for t in [0, 1, 10, 20, 30, 601] {
            open(data, t).state.lock().unwrap().settled().unwrap();
        }
        // The first restart at 1 has expired. 10, 20, 30, 601, 602 are in range.
        assert!(Recovery::open(data, 602).unwrap().is_none());
        let reopen = open(data, 603);
        assert!(reopen.extensions_off);
        assert!(reopen.last_error.is_some());
        assert!(reopen.state.lock().unwrap().restarts.is_empty());
        reopen.state.lock().unwrap().finish().unwrap();
        assert!(!open(data, 604).extensions_off);
    }

    #[test]
    fn exit_status_and_shell_panics_are_process_scoped() {
        // Install the real panic/atexit hooks only in disposable subprocesses.
        if let Ok(case) = std::env::var("BIP_TEST_EXIT") {
            let run = open(Path::new(&std::env::var_os("BIP_TEST_STATE").unwrap()), 0);
            run.arm(&Native).unwrap();
            shell_thread();
            match case.as_str() {
                "unexpected" => process::exit(0),
                "shell" => panic!("shell"),
                "extension" => assert!(thread::spawn(|| panic!("extension")).join().is_err()),
                "quit" => (),
                _ => unreachable!(),
            }
            run.quit(&Native).unwrap();
            process::exit(0);
        }
        let cases: &[(&str, i32)] = if cfg!(unix) {
            &[
                ("unexpected", 1),
                ("shell", 1),
                ("extension", 0),
                ("quit", 0),
            ]
        } else {
            // M5-12: Windows ExitProcess bypasses atexit; shell panic/extension/quit still run.
            &[("shell", 1), ("extension", 0), ("quit", 0)]
        };
        for &(case, code) in cases {
            let dir = tempdir().unwrap();
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "recovery::tests::exit_status_and_shell_panics_are_process_scoped",
                ])
                .env("BIP_TEST_EXIT", case)
                .env("BIP_TEST_STATE", dir.path())
                .output()
                .unwrap();
            assert_eq!(child.status.code(), Some(code), "{case}: {child:?}");
            let next = open(dir.path(), 1);
            assert_eq!(next.last_error.is_some(), code == 1, "{case}");
            if case == "shell" {
                assert_eq!(
                    next.last_error.as_deref(),
                    Some("The shell engine panicked.")
                );
            }
        }
    }
}
