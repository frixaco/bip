//! One Mixer per kernel. Call off the UI thread. Only adjusted apps have a
//! watchdog; neither construction nor a snapshot starts a tap or asks for access.
mod headphones;

use bip_platform::audio::{Audio, Output, Process, Stream};
pub use headphones::{HeadphoneStatus, Headphones};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

/// Pro-audio DAWs and meeting apps that must never be tapped or opted in (macOS default list).
pub const HARD_EXCLUDED_BUNDLES: &[&str] = bip_platform::MACOS_HARD_EXCLUDED_AUDIO_APPS;

pub fn is_hard_excluded_bundle(bundle: &str) -> bool {
    HARD_EXCLUDED_BUNDLES
        .iter()
        .any(|b| b.eq_ignore_ascii_case(bundle))
}

/// Call/screen-share apps excluded by default to protect call audio (macOS default list).
/// Users may explicitly opt individual bundle IDs in via `[mixer].allow_excluded`.
pub const OPT_IN_EXCLUDED_BUNDLES: &[&str] = bip_platform::MACOS_OPT_IN_EXCLUDED_AUDIO_APPS;

pub fn is_opt_in_excluded_bundle(bundle: &str) -> bool {
    OPT_IN_EXCLUDED_BUNDLES
        .iter()
        .any(|b| b.eq_ignore_ascii_case(bundle))
}

fn contains_ci(list: &[&str], bundle: &str) -> bool {
    list.iter().any(|b| b.eq_ignore_ascii_case(bundle))
}

fn set_contains_ci(set: &HashSet<String>, bundle: &str) -> bool {
    set.contains(bundle) || set.iter().any(|b| b.eq_ignore_ascii_case(bundle))
}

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
    pub bundle: String,
    pub playing: bool,
    pub volume: u16,
    pub muted: bool,
    pub tapped: bool,
    pub can_mix: bool,
    pub excluded: bool,
    #[serde(rename = "optInAvailable")]
    pub opt_in_available: bool,
    pub warning: Option<String>,
}

pub struct Mixer(Arc<Mutex<State>>);

struct State {
    audio: Arc<dyn Audio>,
    routes: HashMap<String, Route>,
    hard_excluded: &'static [&'static str],
    opt_in_excluded: &'static [&'static str],
    allow_excluded: HashSet<String>,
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

fn adjusted_signature(routes: &HashMap<String, Route>) -> Vec<(String, u16, bool)> {
    let mut sig: Vec<(String, u16, bool)> = routes
        .iter()
        .filter(|(_, r)| r.volume != 100 || r.muted)
        .map(|(id, r)| (id.clone(), r.volume, r.muted))
        .collect();
    sig.sort_unstable();
    sig
}

fn exclusion_policy(
    app: &Process,
    hard_excluded: &[&str],
    opt_in_excluded: &[&str],
    allow_excluded: &HashSet<String>,
) -> (bool, bool) {
    if contains_ci(hard_excluded, &app.bundle) {
        return (true, false);
    }
    if contains_ci(opt_in_excluded, &app.bundle) {
        if set_contains_ci(allow_excluded, &app.bundle) {
            return (!app.mixable, false);
        }
        return (true, true);
    }
    (!app.mixable, false)
}

fn eligibility(
    app: &Process,
    output: &Output,
    hard_excluded: &[&str],
    opt_in_excluded: &[&str],
    allow_excluded: &HashSet<String>,
    bluetooth_mixable: bool,
) -> Result<(), String> {
    if contains_ci(hard_excluded, &app.bundle) {
        return Err("This app or audio route is not supported for mixing".into());
    }
    if contains_ci(opt_in_excluded, &app.bundle) && !set_contains_ci(allow_excluded, &app.bundle) {
        return Err(
            "Excluded by default to protect call audio; enable in Mixer settings to opt in".into(),
        );
    }
    if output.bluetooth && !bluetooth_mixable {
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
        let hard_excluded = self.hard_excluded;
        let opt_in_excluded = self.opt_in_excluded;
        let allow_excluded = &self.allow_excluded;
        let bluetooth_mixable = self.audio.bluetooth_mixable();
        self.routes.retain(|id, route| {
            let app = apps.iter().find(|a| &a.id == id);
            let active = app.zip(outputs.current()).filter(|(a, o)| {
                eligibility(
                    a,
                    o,
                    hard_excluded,
                    opt_in_excluded,
                    allow_excluded,
                    bluetooth_mixable,
                )
                .is_ok()
            });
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

    fn build_apps(&self, output: Option<&Output>, processes: Vec<Process>) -> Result<Vec<App>, String> {
        let output = output.ok_or("No audio output selected")?;
        let mut rows = Vec::new();
        for app in processes {
            let route = self
                .routes
                .get(&app.id)
                .filter(|r| !r.changed(&app, output));
            let active = route.filter(|r| r.stream.is_some());
            let (excluded, opt_in_available) = exclusion_policy(
                &app,
                self.hard_excluded,
                self.opt_in_excluded,
                &self.allow_excluded,
            );
            let reason = eligibility(
                &app,
                output,
                self.hard_excluded,
                self.opt_in_excluded,
                &self.allow_excluded,
                self.audio.bluetooth_mixable(),
            )
            .err();
            let blocked = route.is_some_and(|r| r.failures >= 2);
            rows.push(App {
                id: app.id,
                name: app.name,
                bundle: app.bundle,
                playing: app.playing,
                volume: active.map_or(100, |r| r.volume),
                muted: active.is_some_and(|r| r.muted),
                tapped: active.is_some(),
                can_mix: reason.is_none() && !blocked,
                excluded,
                opt_in_available,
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
        Self::with_exclusions(
            audio,
            HARD_EXCLUDED_BUNDLES,
            OPT_IN_EXCLUDED_BUNDLES,
            on_change,
        )
    }

    pub fn with_exclusions(
        audio: impl Audio,
        hard_excluded: &'static [&'static str],
        opt_in_excluded: &'static [&'static str],
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Mutex::new(State {
            audio: Arc::new(audio),
            routes: HashMap::new(),
            hard_excluded,
            opt_in_excluded,
            allow_excluded: HashSet::new(),
            watching: false,
            on_change: Some(Arc::new(on_change)),
        })))
    }

    pub fn set_allow_excluded(
        &self,
        bundles: impl IntoIterator<Item = String>,
    ) -> Result<(), String> {
        let notify = {
            let mut state = self.lock()?;
            let before = adjusted_signature(&state.routes);
            let opt_in = state.opt_in_excluded;
            state.allow_excluded = bundles
                .into_iter()
                .filter(|b| contains_ci(opt_in, b))
                .collect();
            let allowed = state.allow_excluded.clone();
            state.routes.retain(|_, route| {
                !contains_ci(opt_in, &route.app.bundle)
                    || set_contains_ci(&allowed, &route.app.bundle)
            });
            let after = adjusted_signature(&state.routes);
            (before != after).then(|| state.on_change.clone()).flatten()
        };
        if let Some(notify) = notify {
            notify();
        }
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, String> {
        match self.0.lock() {
            Ok(guard) => Ok(guard),
            Err(poisoned) => {
                let mut guard = poisoned.into_inner();
                guard.routes.clear();
                guard.watching = false;
                drop(guard);
                self.0.clear_poison();
                Err("Mixer unavailable".into())
            }
        }
    }

    pub fn adjusted(&self) -> Result<bool, String> {
        Ok(self
            .lock()?
            .routes
            .values()
            .any(|r| r.volume != 100 || r.muted))
    }

    pub fn snapshot(&self) -> Result<Snapshot, String> {
        let audio = self.lock()?.audio.clone();
        let outputs = audio.outputs()?;
        let (apps, warning) = match audio.recording_allowed() {
            Err(error) => {
                // Permission revoked: stop any active taps immediately.
                self.lock()?.routes.clear();
                (Vec::new(), Some(error))
            }
            Ok(()) => match audio.processes() {
                Ok(processes) => {
                    let state = self.lock()?;
                    match state.build_apps(outputs.current(), processes) {
                        Ok(apps) => (apps, None),
                        Err(error) => (Vec::new(), Some(error)),
                    }
                }
                // Transient audio enumeration error: preserve active route preferences.
                Err(error) => (Vec::new(), Some(error)),
            },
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
        let audio = self.lock()?.audio.clone();
        audio.set_output(id)?;
        let mut state = self.lock()?;
        for route in state.routes.values_mut() {
            route.stream = None;
        }
        Ok(())
    }

    pub fn set_volume(&self, id: u32, percent: u16) -> Result<(), String> {
        if percent > 100 {
            return Err("Master volume must be 0–100%".into());
        }
        let audio = self.lock()?.audio.clone();
        audio.set_volume(id, percent)
    }

    pub fn set_muted(&self, id: u32, muted: bool) -> Result<(), String> {
        let audio = self.lock()?.audio.clone();
        audio.set_muted(id, muted)
    }

    pub fn set_app_volume(&self, id: &str, percent: u16) -> Result<(), String> {
        let max = self.lock()?.audio.max_app_volume();
        if percent > max {
            return Err(format!("App volume must be 0–{max}%"));
        }
        self.adjust(id, Some(percent), false)
    }

    pub fn set_app_muted(&self, id: &str, muted: bool) -> Result<(), String> {
        self.adjust(id, None, muted)
    }

    pub fn reset_app(&self, id: &str) -> Result<(), String> {
        let notify = {
            let mut state = self.lock()?;
            let before = adjusted_signature(&state.routes);
            // Reset is not permission to bypass the failure limit for this route.
            if let Some(route) = state.routes.get_mut(id) {
                route.stream = None;
                route.volume = 100;
                route.muted = false;
                if route.failures == 0 {
                    state.routes.remove(id);
                }
            }
            let after = adjusted_signature(&state.routes);
            (before != after).then(|| state.on_change.clone()).flatten()
        };
        if let Some(notify) = notify {
            notify();
        }
        Ok(())
    }

    fn adjust(&self, id: &str, volume: Option<u16>, muted: bool) -> Result<(), String> {
        let audio = self.lock()?.audio.clone();
        audio.recording_allowed()?;
        let outputs = audio.outputs()?;
        let output = outputs.current().ok_or("No audio output selected")?.clone();
        let apps = audio.processes()?;
        let app = apps
            .into_iter()
            .find(|a| a.id == id)
            .ok_or("App no longer connected")?;

        let notify = {
            let mut state = self.lock()?;
            eligibility(
                &app,
                &output,
                state.hard_excluded,
                state.opt_in_excluded,
                &state.allow_excluded,
                state.audio.bluetooth_mixable(),
            )?;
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
            let before = adjusted_signature(&state.routes);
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
            route.adjust(&**audio, &app, &output, volume, muted)?;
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
                            let before = adjusted_signature(&state.routes);
                            if state.tick().is_err() {
                                state.routes.clear();
                            }
                            let after = adjusted_signature(&state.routes);
                            let notify = (before != after)
                                .then(|| state.on_change.clone())
                                .flatten();
                            let done = state.routes.is_empty()
                                || state.routes.values().all(|r| r.error.is_some());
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
            let after = adjusted_signature(&state.routes);
            (before != after).then(|| state.on_change.clone()).flatten()
        };
        if let Some(notify) = notify {
            notify();
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod mock {
    use super::*;
    use bip_platform::audio::Outputs;
    use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering::Relaxed};

    pub(crate) struct MockAudioState {
        pub allowed: AtomicBool,
        pub bluetooth: AtomicBool,
        pub fail: AtomicBool,
        pub fail_processes: AtomicBool,
        pub quiet: AtomicBool,
        pub quit: AtomicBool,
        pub rate_change: AtomicBool,
        pub starts: AtomicUsize,
        pub stops: AtomicUsize,
        pub gain: AtomicU16,
        pub selected_output: AtomicU32,
        pub processes: Mutex<Vec<Process>>,
    }

    impl Default for MockAudioState {
        fn default() -> Self {
            Self {
                allowed: AtomicBool::new(false),
                bluetooth: AtomicBool::new(false),
                fail: AtomicBool::new(false),
                fail_processes: AtomicBool::new(false),
                quiet: AtomicBool::new(false),
                quit: AtomicBool::new(false),
                rate_change: AtomicBool::new(false),
                starts: AtomicUsize::new(0),
                stops: AtomicUsize::new(0),
                gain: AtomicU16::new(0),
                selected_output: AtomicU32::new(7),
                processes: Mutex::new(vec![Process {
                    id: "test".into(),
                    pid: 2,
                    name: "Player".into(),
                    bundle: "test.player".into(),
                    playing: true,
                    objects: vec![15],
                    mixable: true,
                }]),
            }
        }
    }

    #[derive(Clone)]
    pub(crate) struct MockAudio(pub Arc<MockAudioState>);

    impl MockAudio {
        pub fn new() -> (Self, Arc<MockAudioState>) {
            let state = Arc::new(MockAudioState::default());
            (Self(state.clone()), state)
        }

        pub fn with_processes(processes: Vec<Process>) -> (Self, Arc<MockAudioState>) {
            let state = Arc::new(MockAudioState {
                allowed: AtomicBool::new(true),
                processes: Mutex::new(processes),
                ..Default::default()
            });
            (Self(state.clone()), state)
        }
    }

    struct MockStream(Arc<MockAudioState>);

    impl Stream for MockStream {
        fn set_volume(&self, percent: u16) {
            self.0.gain.store(percent, Relaxed);
        }
        fn healthy(&mut self) -> bool {
            !self.0.fail.load(Relaxed)
        }
    }

    impl Drop for MockStream {
        fn drop(&mut self) {
            self.0.stops.fetch_add(1, Relaxed);
        }
    }

    impl Audio for MockAudio {
        fn outputs(&self) -> Result<Outputs, String> {
            let selected = self.0.selected_output.load(Relaxed);
            Ok(Outputs {
                devices: vec![Output {
                    id: selected,
                    name: "Test".into(),
                    bluetooth: self.0.bluetooth.load(Relaxed),
                    rate: if self.0.rate_change.load(Relaxed) {
                        44_100.0
                    } else {
                        48_000.0
                    },
                    mixable: true,
                }],
                selected: Some(selected),
                volume: Some(42),
                can_set_volume: true,
                muted: None,
                can_mute: false,
            })
        }
        fn set_output(&self, id: u32) -> Result<(), String> {
            self.0.selected_output.store(id, Relaxed);
            Ok(())
        }
        fn set_volume(&self, _: u32, _: u16) -> Result<(), String> {
            Ok(())
        }
        fn set_muted(&self, _: u32, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn processes(&self) -> Result<Vec<Process>, String> {
            assert!(self.0.allowed.load(Relaxed));
            if self.0.fail_processes.load(Relaxed) {
                return Err("transient process list failure".into());
            }
            let quiet = self.0.quiet.load(Relaxed);
            Ok(self
                .0
                .processes
                .lock()
                .unwrap()
                .iter()
                .map(|p| Process {
                    playing: p.playing && !quiet,
                    ..p.clone()
                })
                .collect())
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
            Ok(Box::new(MockStream(self.0.clone())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mock::MockAudio;
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    #[test]
    fn no_unconfirmed_tap_or_bluetooth_mixing_even_on_direct_calls() {
        let (audio, f) = MockAudio::new();
        let mixer = Mixer::new(audio);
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
        // Transient processes() failure must NOT wipe routes.
        f.fail_processes.store(true, Relaxed);
        let transient = mixer.snapshot().unwrap();
        assert!(transient.apps.is_empty() && transient.warning.is_some());
        assert!(mixer.adjusted().unwrap());
        f.fail_processes.store(false, Relaxed);
        // Permission revocation DOES drop active taps.
        f.allowed.store(false, Relaxed);
        assert!(mixer.snapshot().unwrap().apps.is_empty());
        assert_eq!(f.stops.load(Relaxed), 1);
    }

    #[test]
    fn return_to_unity_waits_for_quiet_and_quit_forgets_the_level() {
        let (audio, f) = MockAudio::new();
        let mixer = Mixer::new(audio);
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
        let (audio, f) = MockAudio::new();
        let mixer = Mixer::new(audio);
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

    #[test]
    fn discord_and_teams_are_excluded_by_default_and_respect_allow_excluded_opt_in() {
        let (audio, f) = MockAudio::with_processes(vec![
            Process {
                id: "discord".into(),
                pid: 10,
                name: "Discord".into(),
                bundle: "com.hnc.Discord".into(),
                playing: true,
                objects: vec![101],
                mixable: true,
            },
            Process {
                id: "teams".into(),
                pid: 11,
                name: "Microsoft Teams".into(),
                bundle: "com.microsoft.teams2".into(),
                playing: true,
                objects: vec![102],
                mixable: true,
            },
            Process {
                id: "logic".into(),
                pid: 12,
                name: "Logic Pro".into(),
                bundle: "com.apple.logic10".into(),
                playing: true,
                objects: vec![103],
                mixable: false,
            },
        ]);
        let mixer = Mixer::new(audio);

        let snap = mixer.snapshot().unwrap();
        let discord = snap.apps.iter().find(|a| a.id == "discord").unwrap();
        let teams = snap.apps.iter().find(|a| a.id == "teams").unwrap();
        let logic = snap.apps.iter().find(|a| a.id == "logic").unwrap();
        assert!(!discord.can_mix && discord.excluded && discord.opt_in_available);
        assert!(!teams.can_mix && teams.excluded && teams.opt_in_available);
        assert!(!logic.can_mix && logic.excluded && !logic.opt_in_available);
        assert!(mixer.set_app_volume("discord", 60).is_err());
        assert!(mixer.set_app_volume("teams", 60).is_err());
        assert_eq!(f.starts.load(Relaxed), 0);

        let discord_json = serde_json::to_value(discord).unwrap();
        assert_eq!(discord_json["excluded"], true);
        assert_eq!(discord_json["optInAvailable"], true);

        mixer
            .set_allow_excluded(["com.hnc.Discord".into(), "com.apple.logic10".into()])
            .unwrap();
        let snap = mixer.snapshot().unwrap();
        let discord = snap.apps.iter().find(|a| a.id == "discord").unwrap();
        let teams = snap.apps.iter().find(|a| a.id == "teams").unwrap();
        let logic = snap.apps.iter().find(|a| a.id == "logic").unwrap();
        assert!(discord.can_mix && !discord.excluded && !discord.opt_in_available);
        assert!(!teams.can_mix && teams.excluded && teams.opt_in_available);
        assert!(!logic.can_mix && logic.excluded && !logic.opt_in_available);

        mixer.set_app_volume("discord", 75).unwrap();
        assert_eq!(f.starts.load(Relaxed), 1);
        assert_eq!(f.gain.load(Relaxed), 75);
        assert!(mixer.set_app_volume("teams", 75).is_err());
        assert!(mixer.set_app_volume("logic", 75).is_err());

        mixer.set_allow_excluded(Vec::<String>::new()).unwrap();
        assert_eq!(f.stops.load(Relaxed), 1);
        let snap = mixer.snapshot().unwrap();
        let discord = snap.apps.iter().find(|a| a.id == "discord").unwrap();
        assert!(!discord.tapped && !discord.can_mix && discord.excluded && discord.opt_in_available);
    }

    #[test]
    fn hard_excluded_daws_and_zoom_cannot_opt_in_and_changes_notify_on_change() {
        let (audio, f) = MockAudio::with_processes(vec![
            Process {
                id: "discord".into(),
                pid: 10,
                name: "Discord".into(),
                bundle: "com.hnc.Discord".into(),
                playing: true,
                objects: vec![101],
                mixable: true,
            },
            Process {
                id: "zoom".into(),
                pid: 11,
                name: "zoom.us".into(),
                bundle: "us.zoom.xos".into(),
                playing: true,
                objects: vec![102],
                mixable: true,
            },
            Process {
                id: "facetime".into(),
                pid: 12,
                name: "FaceTime".into(),
                bundle: "com.apple.FaceTime".into(),
                playing: true,
                objects: vec![103],
                mixable: true,
            },
        ]);

        let notifications = Arc::new(AtomicUsize::new(0));
        let notify_count = notifications.clone();
        let mixer = Mixer::with_notify(audio, move || {
            notify_count.fetch_add(1, Relaxed);
        });

        assert!(mixer.set_volume(7, 101).is_err());
        assert!(mixer.set_volume(7, 100).is_ok());

        mixer
            .set_allow_excluded([
                "com.hnc.Discord".into(),
                "us.zoom.xos".into(),
                "com.apple.FaceTime".into(),
            ])
            .unwrap();
        let snap = mixer.snapshot().unwrap();
        let zoom = snap.apps.iter().find(|a| a.id == "zoom").unwrap();
        let facetime = snap.apps.iter().find(|a| a.id == "facetime").unwrap();
        assert!(!zoom.can_mix && zoom.excluded && !zoom.opt_in_available);
        assert!(!facetime.can_mix && facetime.excluded && !facetime.opt_in_available);
        assert!(mixer.set_app_volume("zoom", 80).is_err());
        assert!(mixer.set_app_volume("facetime", 80).is_err());

        // Adjusting Discord fires on_change; revoking drops active tap and fires on_change again.
        mixer.set_app_volume("discord", 70).unwrap();
        assert!(mixer.adjusted().unwrap());
        assert_eq!(notifications.load(Relaxed), 1);
        mixer.set_app_muted("discord", true).unwrap();
        assert_eq!(notifications.load(Relaxed), 2);
        mixer.set_allow_excluded(Vec::<String>::new()).unwrap();
        assert!(!mixer.adjusted().unwrap());
        assert_eq!(f.stops.load(Relaxed), 1);
        assert_eq!(notifications.load(Relaxed), 3);
    }

    #[test]
    fn poison_recovery_clears_poison_so_subsequent_calls_succeed() {
        let (audio, f) = MockAudio::new();
        f.allowed.store(true, Relaxed);
        let mixer = Mixer::new(audio);
        let shared = mixer.0.clone();
        let _ = std::thread::spawn(move || {
            let _guard = shared.lock().unwrap();
            panic!("simulated mixer panic");
        })
        .join();
        // First call notices poison, clears routes and clears poison.
        assert!(mixer.adjusted().is_err());
        // Next call succeeds cleanly instead of staying permanently bricked.
        assert!(!mixer.adjusted().unwrap());
    }
}
