//! Retain one instance in the kernel. Nothing observes audio before opt-in.
use bip_platform::audio::{Endpoint, HeadphoneAudio, Speakers};
use serde::Serialize;
use std::{
    fs::{self, File},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, mpsc},
    thread,
};

#[derive(Serialize)]
pub struct HeadphoneStatus {
    pub enabled: bool,
    /// Offer explicit restoration even on launch with the feature switched off.
    pub pending: bool,
    pub warning: Option<String>,
}

pub struct Headphones {
    state: Arc<Mutex<State>>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

struct State {
    audio: Box<dyn HeadphoneAudio>,
    path: PathBuf,
    listener: Option<Box<dyn Send>>,
    generation: u64,
    warning: Option<String>,
}

impl Headphones {
    pub fn new(
        audio: impl HeadphoneAudio,
        data: &Path,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                audio: Box::new(audio),
                path: data.join("speaker-restore.json"),
                listener: None,
                generation: 0,
                warning: None,
            })),
            notify: Arc::new(notify),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, String> {
        self.state
            .lock()
            .map_err(|_| "Headphone protection unavailable".into())
    }

    pub fn status(&self) -> Result<HeadphoneStatus, String> {
        let state = self.lock()?;
        Ok(HeadphoneStatus {
            enabled: state.listener.is_some(),
            pending: state.path.try_exists().map_err(|e| e.to_string())?,
            warning: state.warning.clone(),
        })
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let mut state = self.lock()?;
        if enabled == state.listener.is_some() {
            return Ok(());
        }
        state.generation += 1;
        let generation = state.generation;
        if !enabled {
            state.listener = None;
            return Ok(());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let listener = state.audio.listen(tx)?;
        let mut headphones = state.audio.endpoint()? == Endpoint::Headphones;
        let weak = Arc::downgrade(&self.state);
        let notify = self.notify.clone();
        thread::Builder::new()
            .name("headphones".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let Some(shared) = weak.upgrade() else { break };
                    let Ok(mut state) = shared.lock() else { break };
                    if state.generation != generation {
                        break;
                    }
                    // An unreadable or ambiguous route breaks the transition chain.
                    let previous = std::mem::take(&mut headphones);
                    match state.audio.endpoint() {
                        Ok(Endpoint::Headphones) => headphones = true,
                        Ok(Endpoint::Speakers(s)) if previous => {
                            state.warning = state.disconnect(s).err()
                        }
                        Err(e) => state.warning = Some(e),
                        _ => {}
                    }
                    drop(state);
                    notify();
                }
            })
            .map_err(|e| e.to_string())?;
        state.listener = Some(listener);
        Ok(())
    }

    /// Only call from the owner's Unmute/Restore action, never on startup.
    pub fn restore(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        let file = File::open(&state.path).map_err(|e| e.to_string())?;
        file.try_lock().map_err(|e| e.to_string())?;
        let (uid, bits, muted): (String, u32, bool) =
            serde_json::from_reader(&file).map_err(|e| e.to_string())?;
        let volume = f32::from_bits(bits);
        let Endpoint::Speakers(now) = state.audio.endpoint()? else {
            return Err("Select the original speakers to restore them".into());
        };
        if uid != now.uid || muted || !(0.0..=1.0).contains(&volume) {
            return Err("Speaker recovery state does not match".into());
        }
        // Do not overwrite a manual unmute or a new volume chosen by the owner.
        if now.muted {
            state.audio.set_speaker_mute(
                &Speakers {
                    uid,
                    volume,
                    muted: true,
                },
                false,
            )?;
        }
        fs::remove_file(&state.path).map_err(|e| e.to_string())?;
        state.warning = None;
        Ok(())
    }
}

impl State {
    fn disconnect(&self, mut speakers: Speakers) -> Result<(), String> {
        if speakers.muted {
            return self.audio.pause();
        }
        // Exclusive creation makes a previous crash a hard stop. Keep the lock
        // across pause and readback so a second process cannot recover mid-mute.
        let file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.path)
            .map_err(|e| format!("Cannot save speaker state: {e}"))?;
        file.try_lock().map_err(|e| e.to_string())?;
        serde_json::to_writer(
            &file,
            &(&speakers.uid, speakers.volume.to_bits(), speakers.muted),
        )
        .map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;

        self.audio.set_speaker_mute(&speakers, true)?;
        speakers.muted = true;
        self.audio.pause()?;
        self.audio.confirm_quiet()?;
        self.audio.set_speaker_mute(&speakers, false)?;
        fs::remove_file(&self.path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Weak, time::Duration};

    struct Hardware {
        route: Endpoint,
        changed: Weak<mpsc::SyncSender<()>>,
        quiet: bool,
        log: Vec<&'static str>,
    }

    #[derive(Clone)]
    struct Fake(Arc<Mutex<Hardware>>);

    impl HeadphoneAudio for Fake {
        fn listen(&self, tx: mpsc::SyncSender<()>) -> Result<Box<dyn Send>, String> {
            let tx = Arc::new(tx);
            self.0.lock().unwrap().changed = Arc::downgrade(&tx);
            Ok(Box::new(tx))
        }
        fn endpoint(&self) -> Result<Endpoint, String> {
            Ok(self.0.lock().unwrap().route.clone())
        }
        fn set_speaker_mute(&self, previous: &Speakers, muted: bool) -> Result<(), String> {
            let mut h = self.0.lock().unwrap();
            if h.route != Endpoint::Speakers(previous.clone()) {
                return Err("unexpected speakers".into());
            }
            h.log.push(if muted { "mute" } else { "unmute" });
            h.route = Endpoint::Speakers(Speakers {
                muted,
                ..previous.clone()
            });
            Ok(())
        }
        fn pause(&self) -> Result<(), String> {
            self.0.lock().unwrap().log.push("pause");
            Ok(())
        }
        fn confirm_quiet(&self) -> Result<(), String> {
            let mut h = self.0.lock().unwrap();
            h.log.push("check");
            h.quiet.then_some(()).ok_or_else(|| "another player".into())
        }
    }

    fn speakers(muted: bool) -> Endpoint {
        Endpoint::Speakers(Speakers {
            uid: "test".into(),
            volume: 0.41687,
            muted,
        })
    }

    impl Fake {
        fn new(quiet: bool) -> Self {
            Self(Arc::new(Mutex::new(Hardware {
                route: Endpoint::Headphones,
                changed: Weak::new(),
                quiet,
                log: Vec::new(),
            })))
        }
        fn switch(&self, route: Endpoint, rx: &mpsc::Receiver<()>) {
            let mut h = self.0.lock().unwrap();
            h.route = route;
            h.changed.upgrade().unwrap().try_send(()).unwrap();
            drop(h);
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
        }
    }

    #[test]
    fn opt_in_only_and_only_direct_transitions_preserving_a_prior_mute() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new(true);
        let (tx, rx) = mpsc::channel();
        let guard = Headphones::new(fake.clone(), dir.path(), move || tx.send(()).unwrap());
        guard.set_enabled(false).unwrap();
        assert!(!guard.status().unwrap().enabled);
        assert!(fake.0.lock().unwrap().changed.upgrade().is_none());
        guard.set_enabled(true).unwrap();
        fake.switch(Endpoint::Other, &rx);
        fake.switch(speakers(false), &rx);
        assert!(fake.0.lock().unwrap().log.is_empty());
        fake.switch(Endpoint::Headphones, &rx);
        fake.switch(speakers(true), &rx);
        assert_eq!(fake.0.lock().unwrap().log, ["pause"]);
        fake.switch(Endpoint::Headphones, &rx);
        fake.switch(speakers(false), &rx);
        assert_eq!(
            fake.0.lock().unwrap().log,
            ["pause", "mute", "pause", "check", "unmute"]
        );
        assert_eq!(fake.endpoint().unwrap(), speakers(false));
        guard.set_enabled(false).unwrap();
        assert!(fake.0.lock().unwrap().changed.upgrade().is_none());
        assert!(!guard.status().unwrap().pending);
    }

    #[test]
    fn still_playing_requires_explicit_restore_even_after_restart_and_reenable() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new(false);
        let (tx, rx) = mpsc::channel();
        let guard = Headphones::new(fake.clone(), dir.path(), move || tx.send(()).unwrap());
        guard.set_enabled(true).unwrap();
        fake.switch(speakers(false), &rx);
        assert_eq!(fake.endpoint().unwrap(), speakers(true));
        assert!(guard.status().unwrap().warning.is_some());
        drop(guard);

        let (tx, rx) = mpsc::channel();
        let next = Headphones::new(fake.clone(), dir.path(), move || tx.send(()).unwrap());
        assert!(next.status().unwrap().pending);
        fake.0.lock().unwrap().quiet = true;
        next.set_enabled(true).unwrap();
        fake.switch(Endpoint::Headphones, &rx);
        assert!(next.restore().is_err());
        fake.switch(speakers(false), &rx);
        assert_eq!(fake.0.lock().unwrap().log, ["mute", "pause", "check"]);
        assert!(next.status().unwrap().pending);
        next.set_enabled(false).unwrap();
        fake.0.lock().unwrap().route = speakers(true);
        next.restore().unwrap();
        assert_eq!(fake.endpoint().unwrap(), speakers(false));
        assert!(!next.status().unwrap().pending);
        assert!(next.restore().is_err());
    }

    #[test]
    fn no_mute_if_recovery_record_cannot_be_created() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new(true);
        let (tx, rx) = mpsc::channel();
        let guard = Headphones::new(fake.clone(), &dir.path().join("missing"), move || {
            tx.send(()).unwrap()
        });
        guard.set_enabled(true).unwrap();
        fake.switch(speakers(false), &rx);
        assert!(guard.status().unwrap().warning.is_some());
        assert!(fake.0.lock().unwrap().log.is_empty());
    }
}
