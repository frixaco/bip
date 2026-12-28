//! OS login agent & crash-restart integration. Registration is opt-in;
//! never repair or re-enable a missing or revoked registration on startup.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoginStatus {
    Unavailable,
    NotRegistered,
    Enabled,
    RequiresApproval,
    NotFound,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Launch {
    Ordinary,
    HandedOff,
    Agent,
}

pub trait Login {
    fn login_status(&self) -> LoginStatus;
    /// Only from the user's explicit action. Unregistering kills the running agent.
    fn set_login_enabled(&self, enabled: bool) -> Result<LoginStatus, String>;
    /// Preflight on a worker before attaching the shell. May wait for an old owner.
    fn launch(&self) -> Result<Launch, String>;
    fn notify_crash_limit(&self);
    fn guard_exit(&self) -> Result<(), String>;
    fn expect_exit(&self, expected: bool);
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Launch, Login, LoginStatus};
    use crate::{Mac, island::IslandDisplay, processes::LocalSocket};
    use block2::{Block, RcBlock};
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_foundation::{NSBundle, NSError, NSOperationQueue, NSString, ns_string};
    use std::{
        env,
        ffi::{CString, c_char, c_void},
        fs::{self, File},
        io::{self, ErrorKind},
        os::unix::fs::OpenOptionsExt,
        path::{Path, PathBuf},
        process::{self, Command},
        ptr,
        sync::{
            Mutex, OnceLock,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}
    #[link(name = "UserNotifications", kind = "framework")]
    unsafe extern "C" {}

    unsafe extern "C" {
        fn bip_track_pointer();
        fn dispatch_get_global_queue(priority: isize, flags: usize) -> *mut c_void;
        fn notify_register_dispatch(
            name: *const c_char,
            token: *mut i32,
            queue: *mut c_void,
            handler: &Block<dyn Fn(i32)>,
        ) -> u32;
        fn notify_post(name: *const c_char) -> u32;
        fn notify_cancel(token: i32) -> u32;
    }

    const ID: &str = "com.frixaco.bip";

fn service() -> Option<Retained<AnyObject>> {
    let plist = format!("{ID}.agent.plist");
    static PACKAGED: OnceLock<bool> = OnceLock::new();
    if !*PACKAGED.get_or_init(|| {
        // Neither NSH tests/development nor the CLI may manage a login item.
        if !Mac.interactive()
            || env::var_os("BIP_DATA_DIR").is_some()
            || env::var_os("BIP_CONFIG_DIR").is_some()
        {
            return false;
        }
        let bundle = NSBundle::mainBundle();
        let path = PathBuf::from(bundle.bundlePath().to_string());
        path.extension().is_some_and(|ext| ext == "app")
            && bundle
                .bundleIdentifier()
                .is_some_and(|id| id.to_string() == ID)
            && bundle.executablePath().is_some_and(|exe| {
                let expected = PathBuf::from(exe.to_string());
                let expected = fs::canonicalize(&expected).unwrap_or(expected);
                env::current_exe()
                    .map(|p| fs::canonicalize(&p).unwrap_or(p))
                    .is_ok_and(|current| current == expected)
            })
            && path
                .join("Contents/Library/LaunchAgents")
                .join(&plist)
                .is_file()
            && Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict"])
                .arg(path)
                .output()
                .is_ok_and(|out| out.status.success())
    }) {
        return None;
    }
    // SAFETY: SMAppService.h takes an NSString naming the embedded plist.
    unsafe {
        msg_send![class!(SMAppService), agentServiceWithPlistName: &*NSString::from_str(&plist)]
    }
}

fn status(service: &AnyObject) -> LoginStatus {
    // SAFETY: SMAppServiceStatus is an NSInteger. Fail closed on new statuses.
    match unsafe { msg_send![service, status] } {
        0isize => LoginStatus::NotRegistered,
        1 => LoginStatus::Enabled,
        2 => LoginStatus::RequiresApproval,
        _ => LoginStatus::NotFound,
    }
}

fn route(
    status: LoginStatus,
    agent: bool,
    start: impl FnOnce() -> Result<(), String>,
) -> Result<Launch, String> {
    if status != LoginStatus::Enabled {
        return Ok(Launch::Ordinary);
    }
    if agent {
        return Ok(Launch::Agent);
    }
    start()?;
    Ok(Launch::HandedOff)
}

fn kickstart() -> Result<i32, String> {
    // -p returns the actual job PID. Never use -k or signal another process.
    let target = format!("gui/{}/{ID}.agent", unsafe { libc::geteuid() });
    let out = Command::new("/bin/launchctl")
        .args(["kickstart", "-p", &target])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "Could not start Bip's login agent: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .map_err(|_| "Could not identify Bip's login agent".into())
}

fn same_package(pid: i32) -> bool {
    // Use the kernel's path for both processes. current_exe can retain a
    // symlink or a different spelling of the executable path.
    fn executable(pid: i32) -> Option<Vec<u8>> {
        let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: proc_pidpath gets the buffer's exact capacity, and returns 0 on failure.
        let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
        if len <= 0 {
            return None;
        }
        path.truncate(len as usize);
        Some(path)
    }
    let own = process::id() as i32;
    pid > 1 && pid != own && executable(pid).is_some_and(|path| Some(path) == executable(own))
}

fn handoff_name() -> CString {
    CString::new(format!("{ID}.handoff.{}", unsafe { libc::geteuid() })).unwrap()
}

// Only an ordinary owner waiting for its own agent can relinquish the kernel.
// Serialize with registration and revocation, including callbacks already queued.
static WAITING: Mutex<Option<i32>> = Mutex::new(None);

fn can_yield(
    waiting: Option<i32>,
    token: i32,
    status: impl Fn() -> LoginStatus,
    ready: impl FnOnce() -> bool,
) -> bool {
    waiting == Some(token)
        && status() == LoginStatus::Enabled
        && ready()
        && status() == LoginStatus::Enabled
}

fn watch(waiting: &mut Option<i32>, enabled: bool) -> Result<(), String> {
    if !enabled {
        if let Some(token) = waiting.take() {
            // SAFETY: token came from a successful notify_register_dispatch.
            unsafe { notify_cancel(token) };
        }
    } else if waiting.is_none() {
        let handler = RcBlock::new(|token: i32| {
            // Darwin notifications are only hints. Verify current consent and
            // the live job's executable; don't trust a sender-supplied PID.
            let Ok(waiting) = WAITING.try_lock() else {
                return;
            };
            if can_yield(
                *waiting,
                token,
                || Mac.login_status(),
                || kickstart().is_ok_and(same_package),
            ) {
                drop(waiting);
                Mac.expect_exit(true);
                // Request orderly AppKit teardown on the main thread first; fall back
                // to process::exit(0) after a brief grace window if no run loop is active.
                unsafe {
                    NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(|| {
                        let app: Option<Retained<AnyObject>> =
                            msg_send![class!(NSApplication), sharedApplication];
                        if let Some(app) = app {
                            let _: () = msg_send![&*app, terminate: ptr::null::<AnyObject>()];
                        }
                        process::exit(0);
                    }));
                }
                thread::sleep(Duration::from_millis(500));
                process::exit(0);
            }
        });
        let mut token = 0;
        // SAFETY: notify copies the block and delivers on a global worker queue.
        let result = unsafe {
            notify_register_dispatch(
                handoff_name().as_ptr(),
                &mut token,
                dispatch_get_global_queue(0, 0),
                &handler,
            )
        };
        if result != 0 {
            return Err("Could not listen for Bip's login agent".into());
        }
        *waiting = Some(token);
    }
    Ok(())
}

// The socket lock is acquired too late (after hotkeys). Reserve the packaged
// kernel before crash accounting and retain the reservation until process exit.
fn reserve(data: &Path, mut retry: impl FnMut() -> bool) -> io::Result<Option<File>> {
    fs::create_dir_all(data)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(data.join("launch.lock"))?;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(fs::TryLockError::Error(e)) => return Err(e),
            Err(fs::TryLockError::WouldBlock) if retry() => (),
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
        }
    }
}

static LAUNCH: OnceLock<Result<(Launch, Option<File>), String>> = OnceLock::new();

fn preflight() -> Result<(Launch, Option<File>), String> {
    let status = Mac.login_status();
    // The marker comes only from the plist. Inherited environments alone
    // are not sufficient to identify a launchd-owned process.
    let agent = env::var_os("BIP_LAUNCH_AGENT").is_some_and(|v| v == "1")
        && unsafe { libc::getppid() } == 1;
    let launch = route(status, agent, || kickstart().map(|_| ()))?;
    if launch != Launch::HandedOff && Mac.interactive() {
        // SAFETY: The Swift bridge schedules AppKit setup on the main queue once per process.
        unsafe { bip_track_pointer() };
    }
    if status == LoginStatus::Unavailable || launch == Launch::HandedOff {
        return Ok((launch, None));
    }
    let data = Mac.data_dir()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut requested = false;
    let lock = reserve(&data, || {
        if !agent || Instant::now() >= deadline {
            return false;
        }
        // RunAtLoad races registerAndReturnError, and may instead happen
        // much later on approval. Retry only while the owner is still alive.
        if Mac.login_status() == LoginStatus::Enabled {
            // SAFETY: notify_post takes a NUL-terminated name for this call only.
            unsafe { notify_post(handoff_name().as_ptr()) };
            requested = true;
        }
        thread::sleep(Duration::from_millis(100));
        true
    })
    .map_err(|e| e.to_string())?;
    if lock.is_none() {
        return Ok((Launch::HandedOff, None));
    }
    // The old socket can close after launch.lock. Never replace a development
    // copy sharing this profile, or assume a bad socket path is vacant.
    loop {
        match Mac.connect(&data) {
            Ok(_) if requested && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(100))
            }
            Ok(_) => return Ok((Launch::HandedOff, None)),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                break;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    if agent {
        // Consent can change in either direction while registration completes.
        return if Mac.login_status() == LoginStatus::Enabled {
            Ok((Launch::Agent, lock))
        } else {
            Ok((Launch::HandedOff, None))
        };
    }
    if status == LoginStatus::RequiresApproval {
        watch(&mut WAITING.lock().unwrap(), true)?;
    }
    Ok((launch, lock))
}

static EXPECTED: AtomicBool = AtomicBool::new(false);

extern "C" fn check_exit() {
    if !EXPECTED.load(Ordering::Acquire) {
        // SAFETY: exit() is already running. Do not recurse through atexit.
        unsafe { libc::_exit(1) }
    }
}

impl Login for Mac {
    fn login_status(&self) -> LoginStatus {
        service()
            .as_deref()
            .map_or(LoginStatus::Unavailable, status)
    }

    fn set_login_enabled(&self, enabled: bool) -> Result<LoginStatus, String> {
        let service = service().ok_or("Use the signed Bip package to change login settings")?;
        let mut waiting = WAITING.lock().unwrap();
        let before = status(&service);
        let ordinary = matches!(LAUNCH.get(), Some(Ok((Launch::Ordinary, Some(_)))));
        if ordinary && enabled {
            watch(&mut waiting, true)?;
        }
        // SAFETY: both SMAppService methods return BOOL with an NSError** out parameter.
        // SMAppServiceStatusNotFound is the normal pre-registration status on macOS before
        // the first registerAndReturnError: call.
        let result: Result<(), Retained<NSError>> = unsafe {
            match (before, enabled) {
                (LoginStatus::NotRegistered | LoginStatus::NotFound, true) => {
                    msg_send![&*service, registerAndReturnError: _]
                }
                (LoginStatus::Enabled | LoginStatus::RequiresApproval, false) => {
                    msg_send![&*service, unregisterAndReturnError: _]
                }
                _ => Ok(()),
            }
        };
        let current = status(&service);
        // A failed request may still leave a registration pending approval.
        if (!enabled && result.is_ok())
            || !matches!(
                current,
                LoginStatus::Enabled | LoginStatus::RequiresApproval
            )
        {
            watch(&mut waiting, false)?;
        }
        result.map_err(|e| e.localizedDescription().to_string())?;
        // If registration outlasted the first RunAtLoad attempt, let launchd
        // retry. The ordinary copy still exits only on the agent's request.
        if ordinary && enabled && current == LoginStatus::Enabled {
            kickstart()?;
        }
        Ok(current)
    }

    fn launch(&self) -> Result<Launch, String> {
        LAUNCH
            .get_or_init(preflight)
            .as_ref()
            .map(|(launch, _)| *launch)
            .map_err(Clone::clone)
    }

    fn guard_exit(&self) -> Result<(), String> {
        // SAFETY: static callback and flag live for the process lifetime.
        if unsafe { libc::atexit(check_exit) } != 0 {
            return Err("Could not guard unexpected exits".into());
        }
        Ok(())
    }

    fn expect_exit(&self, expected: bool) {
        EXPECTED.store(expected, Ordering::Release);
    }

    fn notify_crash_limit(&self) {
        if self.login_status() != LoginStatus::Enabled {
            return;
        }
        // SAFETY: UNUserNotificationCenter copies both completion blocks. Wait
        // briefly for submission on a worker before exit, never ask for access.
        unsafe {
            let center: Retained<AnyObject> =
                msg_send![class!(UNUserNotificationCenter), currentNotificationCenter];
            let (tx, rx) = mpsc::channel();
            let settings = RcBlock::new(move |settings: &AnyObject| {
                let auth: isize = msg_send![settings, authorizationStatus];
                let _ = tx.send(auth);
            });
            let _: () =
                msg_send![&*center, getNotificationSettingsWithCompletionHandler: &*settings];
            if !matches!(rx.recv_timeout(Duration::from_secs(1)), Ok(2 | 3)) {
                return;
            }
            let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
            let _: () =
                msg_send![&*content, setTitle: ns_string!("Bip stopped after five crashes")];
            let _: () = msg_send![&*content, setBody: ns_string!("Open Bip to review the last error with extensions off.")];
            let request: Retained<AnyObject> = msg_send![class!(UNNotificationRequest),
                requestWithIdentifier: ns_string!("bip.crash-limit"), content: &*content, trigger: ptr::null::<AnyObject>()];
            let (tx, rx) = mpsc::channel();
            let done = RcBlock::new(move |_: *mut NSError| {
                let _ = tx.send(());
            });
            let _: () = msg_send![&*center, addNotificationRequest: &*request, withCompletionHandler: &*done];
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_enabled_manual_launch_requests_a_handoff() {
        use LoginStatus::*;
        assert_eq!(Mac.login_status(), Unavailable);
        for status in [Unavailable, NotRegistered, RequiresApproval, NotFound] {
            for agent in [true, false] {
                assert_eq!(route(status, agent, || panic!()), Ok(Launch::Ordinary));
            }
        }
        assert_eq!(route(Enabled, true, || panic!()), Ok(Launch::Agent));
        assert_eq!(route(Enabled, false, || Ok(())), Ok(Launch::HandedOff));
        assert!(route(Enabled, false, || Err("denied".into())).is_err());
    }

    #[test]
    fn only_the_waiting_owner_yields_after_approval_to_a_verified_job() {
        use LoginStatus::*;
        for inactive in [NotRegistered, RequiresApproval, NotFound, Unavailable] {
            assert!(!can_yield(Some(7), 7, || inactive, || panic!()));
        }
        assert!(!can_yield(None, 7, || Enabled, || panic!()));
        assert!(!can_yield(Some(8), 7, || Enabled, || panic!()));
        assert!(!can_yield(Some(7), 7, || Enabled, || false));
        let status = std::cell::Cell::new(Enabled);
        assert!(!can_yield(
            Some(7),
            7,
            || status.get(),
            || {
                status.set(RequiresApproval);
                true
            }
        ));
        assert!(can_yield(Some(7), 7, || Enabled, || true));
    }

    #[test]
    fn exclusive_until_owner_exits() {
        const CHILD: &str = "BIP_TEST_HANDOFF";
        if let Some(dir) = env::var_os(CHILD) {
            // SAFETY: getppid takes no arguments; the parent waits for this child.
            assert!(same_package(unsafe { libc::getppid() }));
            assert!(!same_package(process::id() as i32));
            assert!(reserve(Path::new(&dir), || false).unwrap().is_none());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut owner = reserve(dir.path(), || panic!()).unwrap();
        let child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "login::mac::tests::exclusive_until_owner_exits"])
            .env(CHILD, dir.path())
            .output()
            .unwrap();
        let next = reserve(dir.path(), || {
            assert!(owner.take().is_some());
            true
        })
        .unwrap();
        assert!(next.is_some());
        assert!(owner.is_none());
        drop(next);
        assert!(child.status.success(), "{child:?}");
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            stdout.contains("1 passed"),
            "expected child test to execute: stdout={stdout:?}, stderr={:?}",
            String::from_utf8_lossy(&child.stderr)
        );
    }
}
}
