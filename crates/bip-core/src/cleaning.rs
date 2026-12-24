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

// Required in every prototype build until M4-26 is proven on a real Mac.
const RELEASE_AFTER: Duration = Duration::from_secs(30);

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
        self.count < 5 && elapsed < RELEASE_AFTER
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
    fn gap_reset_expiry_and_prototype_deadline() {
        let mut seq = Escapes::default();
        for (event, ms, expected) in [
            (Input::Escape, 0, 1),
            (Input::Escape, 6000, 2),
            (Input::Escape, 12100, 1),
            (Input::Reset, 12200, 0),
            (Input::Escape, 12300, 1),
            (Input::Tick, 18400, 0),
            (Input::Tick, 29999, 0),
        ] {
            assert!(seq.advance(event, Duration::from_millis(ms)));
            assert_eq!(seq.count, expected);
        }
        assert!(!seq.advance(Input::Tick, Duration::from_secs(30)));
    }
}
