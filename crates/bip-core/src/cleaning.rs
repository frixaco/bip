//! One lock per kernel. Neither the event loop nor the exit sequence needs the UI.
use bip_platform::cleaning::{Input, InputGuard};
use std::{
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Debug, Default, serde::Serialize)]
pub struct Status {
    pub active: bool,
    pub progress: u8,
    pub warning: Option<String>,
}

#[derive(Default)]
struct Escapes {
    count: u8,
    last: Duration,
}

impl Escapes {
    fn advance(&mut self, input: Input, elapsed: Duration) -> bool {
        if elapsed.saturating_sub(self.last) > Duration::from_secs(6) || input == Input::Reset {
            self.count = 0;
        }
        if input == Input::Escape {
            self.count += 1;
            self.last = elapsed;
        }
        self.count < 5
    }
}

#[derive(Default)]
struct Report {
    progress: AtomicU8,
    warning: OnceLock<String>,
}

struct Session {
    stop: mpsc::Sender<()>,
    report: Arc<Report>,
    worker: JoinHandle<()>,
}

#[derive(Default)]
pub struct Cleaner(Mutex<Option<Session>>);

impl Session {
    fn status(&self) -> Status {
        let active = !self.worker.is_finished();
        Status {
            active,
            progress: if active {
                self.report.progress.load(Ordering::Relaxed)
            } else {
                0
            },
            warning: self.report.warning.get().cloned(),
        }
    }
}

impl Cleaner {
    /// Call on an explicit user action. The overlay must be ready to intercept clicks.
    pub fn start(&self, platform: impl InputGuard) -> Result<Status, String> {
        {
            let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if slot.as_ref().is_some_and(|s| !s.worker.is_finished()) {
                return Err("Cleaning mode is already running".into());
            }
            if let Some(old) = slot.take() {
                let _ = old.worker.join();
            }
        }
        platform.check_start()?;
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|s| !s.worker.is_finished()) {
            return Err("Cleaning mode is already running".into());
        }

        let (stop, cancel) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let report = Arc::new(Report::default());
        let output = report.clone();
        let worker = thread::Builder::new()
            .name("cleaning".into())
            .spawn(move || {
                let start = Instant::now();
                let mut escapes = Escapes::default();
                let result = platform.run(&mut |input| {
                    if cancel.try_recv() != Err(mpsc::TryRecvError::Empty) {
                        return false;
                    }
                    let keep = escapes.advance(input, start.elapsed());
                    output.progress.store(escapes.count, Ordering::Relaxed);
                    keep && (input != Input::Ready || ready.send(()).is_ok())
                });
                if let Err(message) = result {
                    let _ = output.warning.set(message);
                }
            })
            .map_err(|e| e.to_string())?;
        let session = Session {
            stop,
            report,
            worker,
        };
        if started.recv_timeout(Duration::from_secs(2)).is_err() {
            // Dropping both channels cancels even a late installation, before filtering.
            return Err(session
                .report
                .warning
                .get()
                .cloned()
                .unwrap_or_else(|| "The cleaning input guard did not start".into()));
        }
        let status = session.status();
        *slot = Some(session);
        Ok(status)
    }

    /// Idempotent. Do not dismiss the overlay until the tap has been removed.
    pub fn stop(&self) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = slot.take() {
            let _ = session.stop.send(());
            let _ = session.worker.join();
        }
    }

    pub fn status(&self) -> Status {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(Session::status)
            .unwrap_or_default()
    }

    pub fn progress(&self) -> u8 {
        self.status().progress
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_presses_use_the_previous_press_not_the_first() {
        let mut seq = Escapes::default();
        for n in 0..5 {
            assert_eq!(
                seq.advance(Input::Escape, Duration::from_millis(n * 5900)),
                n < 4
            );
        }
    }

    #[test]
    fn gap_reset_and_no_timeout() {
        let mut seq = Escapes::default();
        for (event, ms, expected) in [
            (Input::Escape, 0, 1),
            (Input::Escape, 6000, 2),
            (Input::Escape, 12100, 1),
            (Input::Reset, 12200, 0),
            (Input::Escape, 12300, 1),
            (Input::Tick, 18400, 0),
            (Input::Tick, 120_000, 0),
        ] {
            assert!(seq.advance(event, Duration::from_millis(ms)));
            assert_eq!(seq.count, expected);
        }
    }

    struct FakeGuard {
        check: Result<(), String>,
        pre_ready_err: Option<String>,
        rx: Option<mpsc::Receiver<Result<Input, String>>>,
    }

    impl InputGuard for FakeGuard {
        fn check_start(&self) -> Result<(), String> {
            self.check.clone()
        }

        fn run(self, notify: &mut dyn FnMut(Input) -> bool) -> Result<(), String> {
            if let Some(err) = self.pre_ready_err {
                return Err(err);
            }
            if !notify(Input::Ready) {
                return Ok(());
            }
            let Some(rx) = self.rx else {
                return Ok(());
            };
            loop {
                match rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(Ok(input)) => {
                        if !notify(input) {
                            return Ok(());
                        }
                    }
                    Ok(Err(err)) => return Err(err),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if !notify(Input::Tick) {
                            return Ok(());
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        }
    }

    #[test]
    fn cleaner_rejects_secure_input_and_accessibility_errors() {
        let cleaner = Cleaner::default();
        let err = cleaner
            .start(FakeGuard {
                check: Err("Cleaning mode is unavailable while Secure Input is on".into()),
                pre_ready_err: None,
                rx: None,
            })
            .unwrap_err();
        assert!(err.contains("Secure Input"));
        assert!(!cleaner.status().active);

        let err = cleaner
            .start(FakeGuard {
                check: Ok(()),
                pre_ready_err: Some("Accessibility permission required".into()),
                rx: None,
            })
            .unwrap_err();
        assert!(err.contains("Accessibility"));
        assert!(!cleaner.status().active);
    }

    #[test]
    fn cleaner_tracks_five_escapes_rejects_double_start_and_fails_open_on_tap_error() {
        let cleaner = Cleaner::default();
        let (tx, rx) = mpsc::channel();
        let status = cleaner
            .start(FakeGuard {
                check: Ok(()),
                pre_ready_err: None,
                rx: Some(rx),
            })
            .unwrap();
        assert!(status.active);
        assert_eq!(status.progress, 0);

        // Cannot start twice while active.
        assert!(
            cleaner
                .start(FakeGuard {
                    check: Ok(()),
                    pre_ready_err: None,
                    rx: None,
                })
                .is_err()
        );

        // 4 Escapes advance progress to 4 while remaining locked.
        for expected in 1..=4u8 {
            tx.send(Ok(Input::Escape)).unwrap();
            let deadline = Instant::now() + Duration::from_secs(1);
            while cleaner.progress() != expected && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(cleaner.progress(), expected);
            assert!(cleaner.status().active);
        }

        // Another key resets progress back to 0.
        tx.send(Ok(Input::Reset)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while cleaner.progress() != 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(cleaner.progress(), 0);

        // 5 consecutive Escapes unlock automatically.
        for _ in 0..5 {
            tx.send(Ok(Input::Escape)).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while cleaner.status().active && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        let finished = cleaner.status();
        assert!(!finished.active && finished.progress == 0 && finished.warning.is_none());

        // Mid-session guard failure fails open with warning, and a subsequent failed check_start clears stale warning.
        let (tx2, rx2) = mpsc::channel();
        cleaner
            .start(FakeGuard {
                check: Ok(()),
                pre_ready_err: None,
                rx: Some(rx2),
            })
            .unwrap();
        tx2.send(Err("macOS disabled the cleaning input guard".into()))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while cleaner.status().active && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        let warned = cleaner.status();
        assert!(!warned.active);
        assert_eq!(
            warned.warning.as_deref(),
            Some("macOS disabled the cleaning input guard")
        );

        // Starting again when Secure Input is on clears the finished prior session so stale warnings don't persist.
        assert!(
            cleaner
                .start(FakeGuard {
                    check: Err("Cleaning mode is unavailable while Secure Input is on".into()),
                    pre_ready_err: None,
                    rx: None,
                })
                .is_err()
        );
        assert!(cleaner.status().warning.is_none());

        // Idempotent stop when inactive.
        cleaner.stop();
        cleaner.stop();
    }
}
