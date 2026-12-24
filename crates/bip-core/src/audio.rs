//! One Mixer per kernel. Call off the UI thread. Only adjusted apps have a
//! watchdog; neither construction nor a snapshot starts a tap or asks for access.
mod headphones;

use bip_platform::audio::{Audio, Output, Process, Stream};
pub use headphones::{HeadphoneStatus, Headphones};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

#[derive(Serialize)]
pub struct Snapshot {
    pub outputs: Vec<Device>,
    pub selected: Option<u32>,
    pub volume: Option<u16>,
    pub can_set_volume: bool,
    pub muted: Option<bool>,
    pub can_mute: bool,
    pub apps: Vec<App>,
    pub warning: Option<String>,
}

#[derive(Serialize)]
pub struct Device {
    pub id: u32,
    pub name: String,
    pub bluetooth: bool,
}

#[derive(Serialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub playing: bool,
    pub volume: u16,
    pub muted: bool,
    pub tapped: bool,
    pub can_mix: bool,
    pub warning: Option<String>,
}

pub struct Mixer(Arc<Mutex<State>>);

struct State {
    audio: Box<dyn Audio>,
    routes: HashMap<String, Route>,
    watching: bool,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
}

struct Route {
    app: Process,
    output: Output,
    stream: Option<Box<dyn Stream>>,
    volume: u16,
    muted: bool,
    failures: u8,
    error: Option<String>,
}

fn eligibility(app: &Process, output: &Output) -> Result<(), String> {
    if output.bluetooth {
        return Err("Bluetooth mixing awaits the latency trial".into());
    }
    if !output.mixable {
        return Err("Mixing requires an output-only stereo device".into());
    }
    if !app.mixable {
        return Err("This app or audio route is not supported for mixing".into());
    }
    if !app.playing {
        return Err("Start playback to adjust this app".into());
    }
    Ok(())
}

impl Route {
    fn changed(&self, app: &Process, output: &Output) -> bool {
        self.app.objects != app.objects || self.output != *output
    }

    fn failed(&mut self, message: String) -> String {
        self.stream = None;
        self.failures += 1;
        if self.failures >= 2 {
            self.volume = 100;
            self.muted = false;
        }
        self.error = Some(message.clone());
        message
    }

    fn adjust(
        &mut self,
        audio: &dyn Audio,
        app: &Process,
        output: &Output,
        volume: u16,
        muted: bool,
    ) -> Result<(), String> {
        if self.changed(app, output) {
            self.stream = None;
            self.app = app.clone();
            self.output = output.clone();
            self.failures = 0;
        }
        let percent = if muted { 0 } else { volume };
        if let Some(stream) = &self.stream {
            stream.set_volume(percent);
        } else if percent != 100 {
            if self.failures >= 2 {
                return Err("Mixing stopped after two failures".into());
            }
            audio.recording_allowed()?;
            match audio.start(app, output, percent) {
                Ok(stream) => self.stream = Some(stream),
                Err(error) => return Err(self.failed(error)),
            }
        }
        self.volume = volume;
        self.muted = muted;
        self.error = None;
        Ok(())
    }
}

impl State {
    fn tick(&mut self) -> Result<(), String> {
        self.routes.retain(|_, r| self.audio.alive(&r.app));
        if self.routes.values().all(|r| r.error.is_some()) {
            return Ok(());
        }
        self.audio.recording_allowed()?;
        let outputs = self.audio.outputs()?;
        let apps = self.audio.processes()?;
        self.routes.retain(|id, route| {
            let app = apps.iter().find(|a| &a.id == id);
            let active = app
                .zip(outputs.current())
                .filter(|(a, o)| eligibility(a, o).is_ok());
            if let Some((app, output)) = active {
                if route.stream.as_mut().is_some_and(|s| !s.healthy()) {
                    route.failed("Mixing stopped: no valid audio received".into());
                }
                // A failed start requires another explicit adjustment. Don't
                // apply a delayed mute after reporting failure to the caller.
                if route.error.is_none() && (route.stream.is_none() || route.changed(app, output)) {
                    let _ = route.adjust(&*self.audio, app, output, route.volume, route.muted);
                }
            } else {
                route.stream = None;
            }
            route.stream.is_some() || route.volume != 100 || route.muted || route.failures != 0
        });
        Ok(())
    }

    fn apps(&self, output: Option<&Output>) -> Result<Vec<App>, String> {
        self.audio.recording_allowed()?;
        let output = output.ok_or("No audio output selected")?;
        let mut rows = Vec::new();
        for app in self.audio.processes()? {
            let route = self
                .routes
                .get(&app.id)
                .filter(|r| !r.changed(&app, output));
            let active = route.filter(|r| r.stream.is_some());
            let reason = eligibility(&app, output).err();
            let blocked = route.is_some_and(|r| r.failures >= 2);
            rows.push(App {
                id: app.id,
                name: app.name,
                playing: app.playing,
                volume: active.map_or(100, |r| r.volume),
                muted: active.is_some_and(|r| r.muted),
                tapped: active.is_some(),
                can_mix: reason.is_none() && !blocked,
                warning: reason.or_else(|| route.and_then(|r| r.error.clone())),
            });
        }
        Ok(rows)
    }
}

impl Mixer {
    pub fn new(audio: impl Audio) -> Self {
        Self::with_notify(audio, || {})
    }

    pub fn with_notify(
        audio: impl Audio,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Mutex::new(State {
            audio: Box::new(audio),
            routes: HashMap::new(),
            watching: false,
            on_change: Some(Arc::new(on_change)),
        })))
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, String> {
        self.0.lock().map_err(|e| {
            e.into_inner().routes.clear();
            "Mixer unavailable".into()
        })
    }

    pub fn adjusted(&self) -> Result<bool, String> {
        Ok(self
            .lock()?
            .routes
            .values()
            .any(|r| r.volume != 100 || r.muted))
    }

    pub fn snapshot(&self) -> Result<Snapshot, String> {
        let mut state = self.lock()?;
        let outputs = state.audio.outputs()?;
        let (apps, warning) = match state.apps(outputs.current()) {
            Ok(apps) => (apps, None),
            Err(error) => {
                state.routes.clear();
                (Vec::new(), Some(error))
            }
        };
        Ok(Snapshot {
            outputs: outputs
                .devices
                .into_iter()
                .map(|d| Device {
                    id: d.id,
                    name: d.name,
                    bluetooth: d.bluetooth,
                })
                .collect(),
            selected: outputs.selected,
            volume: outputs.volume,
            can_set_volume: outputs.can_set_volume,
            muted: outputs.muted,
            can_mute: outputs.can_mute,
            apps,
            warning,
        })
    }

    pub fn set_output(&self, id: u32) -> Result<(), String> {
        let mut state = self.lock()?;
        state.audio.set_output(id)?;
        for route in state.routes.values_mut() {
            route.stream = None;
        }
        Ok(())
    }

    pub fn set_volume(&self, id: u32, percent: u16) -> Result<(), String> {
        self.lock()?.audio.set_volume(id, percent)
    }

    pub fn set_muted(&self, id: u32, muted: bool) -> Result<(), String> {
        self.lock()?.audio.set_muted(id, muted)
    }

    pub fn set_app_volume(&self, id: &str, percent: u16) -> Result<(), String> {
        if percent > 200 {
            return Err("App volume must be 0–200%".into());
        }
        self.adjust(id, Some(percent), false)
    }

    pub fn set_app_muted(&self, id: &str, muted: bool) -> Result<(), String> {
        self.adjust(id, None, muted)
    }

    pub fn reset_app(&self, id: &str) -> Result<(), String> {
        let mut state = self.lock()?;
        // Reset is not permission to bypass the failure limit for this route.
        if let Some(route) = state.routes.get_mut(id) {
            route.stream = None;
            route.volume = 100;
            route.muted = false;
            if route.failures == 0 {
                state.routes.remove(id);
            }
        }
        Ok(())
    }

    fn adjust(&self, id: &str, volume: Option<u16>, muted: bool) -> Result<(), String> {
        let mut state = self.lock()?;
        state.audio.recording_allowed()?;
        let outputs = state.audio.outputs()?;
        let output = outputs.current().ok_or("No audio output selected")?;
        let apps = state.audio.processes()?;
        let app = apps
            .iter()
            .find(|a| a.id == id)
            .ok_or("App no longer connected")?;
        eligibility(app, output)?;
        // Releasing a slider at its original position isn't an unmute command.
        if let Some(level) = volume
            && state
                .routes
                .get(id)
                .is_some_and(|r| r.muted && r.volume == level)
        {
            return Ok(());
        }
        let volume = volume.unwrap_or_else(|| state.routes.get(id).map_or(100, |r| r.volume));
        if volume == 100 && !muted && !state.routes.contains_key(id) {
            return Ok(());
        }
        if !state.watching {
            let weak = Arc::downgrade(&self.0);
            thread::Builder::new()
                .name("audio".into())
                .spawn(move || {
                    loop {
                        thread::sleep(Duration::from_millis(200));
                        let Some(shared) = weak.upgrade() else { break };
                        let mixer = Mixer(shared);
                        let Ok(mut state) = mixer.lock() else { break };
                        let was_adjusted = state.routes.values().any(|r| r.volume != 100 || r.muted);
                        if state.tick().is_err() {
                            state.routes.clear();
                        }
                        let is_adjusted = state.routes.values().any(|r| r.volume != 100 || r.muted);
                        let notify = (was_adjusted != is_adjusted)
                            .then(|| state.on_change.clone())
                            .flatten();
                        let done = state.routes.is_empty();
                        if done {
                            state.watching = false;
                        }
                        drop(state);
                        if let Some(notify) = notify {
                            notify();
                        }
                        if done {
                            break;
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            state.watching = true;
        }
        let State { audio, routes, .. } = &mut *state;
        let route = routes.entry(id.to_owned()).or_insert_with(|| Route {
            app: app.clone(),
            output: output.clone(),
            stream: None,
            volume: 100,
            muted: false,
            failures: 0,
            error: None,
        });
        route.adjust(&**audio, app, output, volume, muted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bip_platform::audio::Outputs;
    use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering::Relaxed};

    #[derive(Default)]
    struct Fixture {
        allowed: AtomicBool,
        bluetooth: AtomicBool,
        fail: AtomicBool,
        quiet: AtomicBool,
        quit: AtomicBool,
        rate_change: AtomicBool,
        starts: AtomicUsize,
        stops: AtomicUsize,
        gain: AtomicU16,
    }

    struct Fake(Arc<Fixture>);
    struct Replay(Arc<Fixture>);

    impl Audio for Fake {
        fn outputs(&self) -> Result<Outputs, String> {
            Ok(Outputs {
                devices: vec![Output {
                    id: 7,
                    name: "Test".into(),
                    bluetooth: self.0.bluetooth.load(Relaxed),
                    rate: if self.0.rate_change.load(Relaxed) {
                        44_100.0
                    } else {
                        48_000.0
                    },
                    mixable: true,
                }],
                selected: Some(7),
                volume: Some(42),
                can_set_volume: true,
                muted: None,
                can_mute: false,
            })
        }
        fn set_output(&self, _: u32) -> Result<(), String> {
            panic!("unexpected output change")
        }
        fn set_volume(&self, _: u32, _: u16) -> Result<(), String> {
            panic!("unexpected master change")
        }
        fn set_muted(&self, _: u32, _: bool) -> Result<(), String> {
            panic!("unexpected master mute")
        }
        fn processes(&self) -> Result<Vec<Process>, String> {
            assert!(self.0.allowed.load(Relaxed));
            Ok(vec![Process {
                id: "test".into(),
                pid: 2,
                name: "Player".into(),
                bundle: "test.player".into(),
                playing: !self.0.quiet.load(Relaxed),
                objects: vec![15],
                mixable: true,
            }])
        }
        fn alive(&self, _: &Process) -> bool {
            !self.0.quit.load(Relaxed)
        }
        fn recording_allowed(&self) -> Result<(), String> {
            self.0
                .allowed
                .load(Relaxed)
                .then_some(())
                .ok_or_else(|| "unconfirmed".into())
        }
        fn start(&self, _: &Process, _: &Output, percent: u16) -> Result<Box<dyn Stream>, String> {
            self.0.starts.fetch_add(1, Relaxed);
            if self.0.fail.load(Relaxed) {
                return Err("start failed".into());
            }
            self.0.gain.store(percent, Relaxed);
            Ok(Box::new(Replay(self.0.clone())))
        }
    }

    impl Stream for Replay {
        fn set_volume(&self, percent: u16) {
            self.0.gain.store(percent, Relaxed);
        }
        fn healthy(&mut self) -> bool {
            !self.0.fail.load(Relaxed)
        }
    }

    impl Drop for Replay {
        fn drop(&mut self) {
            self.0.stops.fetch_add(1, Relaxed);
        }
    }

    #[test]
    fn no_unconfirmed_tap_or_bluetooth_mixing_even_on_direct_calls() {
        let f = Arc::<Fixture>::default();
        let mixer = Mixer::new(Fake(f.clone()));
        let snap = mixer.snapshot().unwrap();
        assert!(snap.apps.is_empty() && snap.warning.is_some());
        assert_eq!(snap.volume, Some(42));
        assert_eq!(snap.muted, None);
        assert!(mixer.set_app_muted("test", true).is_err());
        f.allowed.store(true, Relaxed);
        f.bluetooth.store(true, Relaxed);
        assert!(!mixer.snapshot().unwrap().apps[0].can_mix);
        assert!(mixer.set_app_volume("test", 50).is_err());
        f.bluetooth.store(false, Relaxed);
        mixer.set_app_volume("test", 100).unwrap();
        assert!(mixer.set_app_volume("test", 201).is_err());
        assert_eq!(f.starts.load(Relaxed), 0);
        mixer.set_app_volume("test", 50).unwrap();
        f.allowed.store(false, Relaxed);
        assert!(mixer.snapshot().unwrap().apps.is_empty());
        assert_eq!(f.stops.load(Relaxed), 1);
    }

    #[test]
    fn return_to_unity_waits_for_quiet_and_quit_forgets_the_level() {
        let f = Arc::<Fixture>::default();
        let mixer = Mixer::new(Fake(f.clone()));
        f.allowed.store(true, Relaxed);
        mixer.set_app_volume("test", 150).unwrap();
        mixer.set_app_muted("test", true).unwrap();
        assert_eq!(f.gain.load(Relaxed), 0);
        mixer.set_app_volume("test", 150).unwrap();
        assert!(mixer.snapshot().unwrap().apps[0].muted);
        assert_eq!(f.gain.load(Relaxed), 0);
        mixer.set_app_muted("test", false).unwrap();
        assert_eq!(f.gain.load(Relaxed), 150);
        f.rate_change.store(true, Relaxed);
        mixer.lock().unwrap().tick().unwrap();
        assert_eq!(f.starts.load(Relaxed), 2);
        assert_eq!(f.stops.load(Relaxed), 1);
        mixer.set_app_volume("test", 100).unwrap();
        assert!(mixer.snapshot().unwrap().apps[0].tapped);
        f.quiet.store(true, Relaxed);
        mixer.lock().unwrap().tick().unwrap();
        assert_eq!(f.stops.load(Relaxed), 2);
        f.quiet.store(false, Relaxed);
        mixer.set_app_volume("test", 25).unwrap();
        f.quit.store(true, Relaxed);
        mixer.lock().unwrap().tick().unwrap();
        assert_eq!(f.stops.load(Relaxed), 3);
        assert_eq!(mixer.snapshot().unwrap().apps[0].volume, 100);
    }

    #[test]
    fn bad_stream_releases_reader_and_two_failures_block_further_attempts() {
        let f = Arc::<Fixture>::default();
        let mixer = Mixer::new(Fake(f.clone()));
        f.allowed.store(true, Relaxed);
        mixer.set_app_volume("test", 50).unwrap();
        f.fail.store(true, Relaxed);
        mixer.lock().unwrap().tick().unwrap();
        assert_eq!(f.stops.load(Relaxed), 1);
        assert!(mixer.set_app_volume("test", 75).is_err());
        f.fail.store(false, Relaxed);
        mixer.reset_app("test").unwrap();
        assert!(mixer.set_app_volume("test", 75).is_err());
        assert_eq!(f.starts.load(Relaxed), 2);
        let row = &mixer.snapshot().unwrap().apps[0];
        assert!(!row.tapped && !row.can_mix && row.warning.is_some());
        assert_eq!(row.volume, 100);
    }
}
