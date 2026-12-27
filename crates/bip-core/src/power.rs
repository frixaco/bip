//! One power policy for the socket, launcher, widgets and extension hosts.
mod session;

use crate::{api::Event, catalog::now, kernel::Kernel};
use bip_platform::{
    Platform,
    lid::{LidControl, LidSession},
    power::{Conditions, Power},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub(crate) use session::Length;
use session::{Action, Options, Saved, Sessions};
use std::{
    collections::HashSet,
    fs, io,
    path::Path,
    sync::{Condvar, Mutex},
    thread,
    time::Duration,
};

#[derive(Default)]
pub struct Manager {
    state: Mutex<State>,
    wake: Condvar,
}

impl Drop for Manager {
    fn drop(&mut self) {
        let mut slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(run) = slot.running.as_mut() {
            let _ = run.release();
        }
        slot.running = None;
        self.wake.notify_all();
    }
}

#[derive(Default)]
struct State {
    running: Option<Running>,
    enabled: HashSet<String>,
}

#[derive(Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    active: bool,
    paused: bool,
    label: String,
    remaining: Option<i64>,
    source: &'static str,
    lid: bool,
    lid_ready: bool,
    withheld: bool,
    accessibility: bool,
    warning: Option<String>,
}

#[derive(Default)]
struct Running {
    sessions: Sessions,
    saved: Saved,
    assertions: Option<(bool, Box<dyn Send>)>,
    lid: Option<Box<dyn LidSession>>,
    ready: bool,
    lid_error: Option<String>,
    pointer_at: Option<i64>,
    pointer_error: Option<String>,
    status: Option<Status>,
}

fn save(data: &Path, saved: &Saved) -> io::Result<()> {
    let bytes = serde_json::to_vec(saved)?;
    crate::store::write_atomic(&data.join("power.json"), &bytes)
}

/// Apply a pre-restart Keep Awake snapshot into `power.json` so the next `Manager::start`
/// resumes the active session cleanly without relying on untyped JSON manipulation.
pub(crate) fn restore_restart_snapshot(data: &Path, keep_awake: &crate::updater::KeepAwakeSnapshot) {
    if !keep_awake.active {
        return;
    }
    let power_path = data.join("power.json");
    let mut saved: Saved = fs::read(&power_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let manual = if keep_awake.manual {
        Some(keep_awake.until_epoch.filter(|&t| t > 0).unwrap_or(0))
    } else {
        keep_awake.until_epoch.filter(|&t| t > 0)
    };
    if let Some(target) = manual {
        saved.manual = Some(target);
        saved.until = (target > 0).then_some(target);
    }
    saved.suppression = None;
    let _ = save(data, &saved);
}

impl Running {
    fn restore(&mut self) -> Result<(), String> {
        if let Some(lid) = self.lid.as_mut() {
            lid.restore()?;
            self.lid = None;
        }
        Ok(())
    }

    fn release(&mut self) -> Result<(), String> {
        self.assertions = None;
        self.pointer_at = None;
        self.pointer_error = None;
        self.restore()
    }

    fn apply(
        &mut self,
        data: &Path,
        opts: &Options,
        c: Conditions,
        now: i64,
        platform: &(impl Power + LidControl),
    ) -> Result<(), String> {
        if !self.sessions.active() || (opts.pause && c.locked) {
            return self.release();
        }
        if self
            .assertions
            .as_ref()
            .is_none_or(|(display, _)| *display != opts.display)
        {
            self.assertions = Some((opts.display, platform.assert_awake(opts.display)?));
        }
        // Permission-free extension holds must never engage the lid guard.
        if opts.lid && self.ready && !self.sessions.saved.withheld && self.sessions.local() {
            if self.lid.is_none() {
                self.lid = Some(platform.enable_lid(data)?);
            }
            if let Some(lid) = self.lid.as_mut() {
                lid.update(c.lid_closed, c.external, opts.darken)?;
            }
        } else {
            self.restore()?;
        }
        if let Some(interval) = opts.pointer
            && self.sessions.local()
        {
            if now >= *self.pointer_at.get_or_insert(now + interval) {
                self.pointer_at = Some(now + interval);
                self.pointer_error = platform.move_pointer().err();
            }
        } else {
            self.pointer_at = None;
            self.pointer_error = None;
        }
        Ok(())
    }

    fn step<P: Platform>(&mut self, k: &Kernel<P>, action: Action) -> Result<Value, String> {
        let opts = Options::from_settings(&k.current_settings().keep_awake);
        // When idle with no automatic rules enabled, a periodic tick has nothing to observe.
        if matches!(action, Action::Tick)
            && let Some(status) = &self.status
            && !self.sessions.active()
            && !opts.rules.has_auto()
        {
            return Ok(json!(status));
        }
        let now = now();
        let mut error = None;
        let mut warning = None;
        let requested = matches!(
            action,
            Action::Start(_) | Action::Extend(_) | Action::Hold(_) | Action::Toggle
        );
        let c = k.platform.observe(&opts.rules.apps);
        let result = c.and_then(|c| {
            let zone = if matches!(action, Action::Start(Length::Until(_))) {
                k.platform.zone()
            } else {
                String::new()
            };
            let change = match self.sessions.advance(&opts, c, now, &zone, action) {
                Ok(change) => change,
                Err(reason) => {
                    error = Some(reason);
                    self.sessions.advance(&opts, c, now, &zone, Action::Tick)?
                }
            };
            if let Some(message) = change.notification {
                k.platform.notify_power(message);
            }
            if let Some(reason) = change.blocked {
                warning = Some(reason.to_owned());
                if requested {
                    error = warning.clone();
                }
            }
            self.apply(&k.data, &opts, c, now, &k.platform)
        });
        if let Err(reason) = result {
            self.sessions.cancel();
            self.sessions.saved.withheld = true;
            self.ready = k.platform.lid_ready();
            let failure = self.release().err().unwrap_or(reason);
            self.lid_error = Some(failure.clone());
            error = Some(failure);
        } else if !self.sessions.saved.withheld {
            self.lid_error = None;
        }
        if self.saved != self.sessions.saved {
            match save(&k.data, &self.sessions.saved) {
                Ok(()) => self.saved = self.sessions.saved.clone(),
                Err(e) => error = Some(format!("Could not save Keep Awake: {e}")),
            }
        }
        let active = self.sessions.active();
        let paused = active && self.assertions.is_none();
        let remaining = self.sessions.remaining(now);
        let label = match remaining {
            _ if !active => "Off".into(),
            _ if paused => "Paused".into(),
            Some(s) if s >= 3600 => {
                let minutes = (s + 59) / 60;
                format!("{}h {:02}m", minutes / 60, minutes % 60)
            }
            Some(s) => format!("{}:{:02}", s / 60, s % 60),
            None if self.sessions.source() == "Manual" => "Until stopped".into(),
            None => self.sessions.source().into(),
        };
        let status = Status {
            active,
            paused,
            label,
            remaining,
            source: self.sessions.source(),
            lid: self.lid.is_some(),
            lid_ready: self.ready,
            withheld: self.sessions.saved.withheld,
            accessibility: k.platform.full_access(),
            warning: warning
                .or_else(|| self.lid_error.clone())
                .or_else(|| self.pointer_error.clone()),
        };
        if self.status.as_ref() != Some(&status) {
            self.status = Some(status);
            k.emit(Event::Power);
        }
        if let Some(error) = error {
            return Err(error);
        }
        Ok(json!(self.status))
    }
}

impl Manager {
    /// Capture current Keep Awake state for an update restart snapshot.
    pub(crate) fn snapshot(
        &self,
        settings: &crate::config::KeepAwakeSettings,
    ) -> Option<crate::updater::KeepAwakeSnapshot> {
        let slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let run = slot.running.as_ref()?;
        let active = run.sessions.active();
        if !active {
            return None;
        }
        let opts = Options::from_settings(settings);
        let manual = run.sessions.saved.manual.is_some();
        let until_epoch = run
            .sessions
            .saved
            .until
            .or_else(|| run.sessions.saved.manual.filter(|&t| t > 0));
        Some(crate::updater::KeepAwakeSnapshot {
            active,
            manual,
            until_epoch,
            display_may_sleep: !opts.display,
            lid_closed: run.lid.is_some() || opts.lid,
            suppressed: run.sessions.saved.suppression.is_some(),
        })
    }

    // Only the interactive instance that owns the socket may touch power or recover a marker.
    pub fn start<P: Platform>(&self, k: &'static Kernel<P>) -> Result<(), String> {
        if !k.platform.interactive() {
            return Ok(());
        }
        let mut slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if slot.running.is_some() {
            return Ok(());
        }
        let recovered = k.platform.recover_lid(&k.data)?;
        let power_path = k.data.join("power.json");
        let saved = match fs::read(&power_path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(saved) => saved,
                Err(e) => {
                    eprintln!("Keep Awake: ignoring corrupt power.json ({e})");
                    let _ = fs::remove_file(&power_path);
                    Saved::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(e.to_string()),
        };
        let mut run = Running {
            saved,
            ready: k.platform.lid_ready(),
            ..Default::default()
        };
        run.sessions.saved = run.saved.clone();
        run.sessions.saved.withheld |= recovered;
        thread::Builder::new()
            .name("bip power".into())
            .spawn(move || {
                let mut slot = k.power.state.lock().unwrap_or_else(|e| e.into_inner());
                while let Some(run) = slot.running.as_mut() {
                    let opts = Options::from_settings(&k.current_settings().keep_awake);
                    let needs_poll = run.sessions.active() || opts.rules.has_auto();
                    slot = if needs_poll {
                        let (guard, _) = k
                            .power
                            .wake
                            .wait_timeout(slot, Duration::from_secs(1))
                            .unwrap_or_else(|e| e.into_inner());
                        guard
                    } else {
                        // Park indefinitely when Keep Awake is off and no automatic rules are enabled.
                        k.power
                            .wake
                            .wait(slot)
                            .unwrap_or_else(|e| e.into_inner())
                    };
                    let Some(run) = slot.running.as_mut() else {
                        break;
                    };
                    if let Err(e) = run.step(k, Action::Tick) {
                        eprintln!("Keep Awake: {e}");
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let result = run.step(k, Action::Launch);
        slot.running = Some(run);
        self.wake.notify_all();
        result.map(|_| ())
    }

    pub fn quit(&self) -> Result<(), String> {
        let mut slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(run) = slot.running.as_mut() {
            run.release()?;
        }
        slot.running = None;
        self.wake.notify_all();
        Ok(())
    }

    pub(crate) fn refresh<P: Platform>(&self, k: &Kernel<P>) -> Result<(), String> {
        let mut slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(run) = slot.running.as_mut() {
            run.pointer_at = None;
            run.step(k, Action::Tick)?;
            self.wake.notify_all();
        }
        Ok(())
    }

    pub fn set_extensions<P: Platform>(
        &self,
        k: &Kernel<P>,
        enabled: HashSet<String>,
    ) -> Result<(), String> {
        let mut slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let State {
            running,
            enabled: current,
        } = &mut *slot;
        *current = enabled;
        if let Some(run) = running
            && !run.sessions.extensions.is_subset(current)
        {
            run.sessions.extensions.retain(|id| current.contains(id));
            run.step(k, Action::Tick)?;
            self.wake.notify_all();
        }
        Ok(())
    }

    pub(crate) fn extension<P: Platform>(
        &self,
        k: &Kernel<P>,
        owner: &str,
        hold: bool,
    ) -> Result<(), String> {
        let mut slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // A request can be queued before its owner is disabled.
        if !slot.enabled.contains(owner) {
            return Err("Extension unavailable".into());
        }
        let run = slot.running.as_mut().ok_or("Keep Awake unavailable")?;
        run.step(
            k,
            if hold {
                Action::Hold(owner.into())
            } else {
                Action::Release(owner.into())
            },
        )?;
        self.wake.notify_all();
        Ok(())
    }

    /// Only an explicit Settings action, never a socket, hotkey, or automated start.
    pub fn setup<P: Platform>(&self, k: &Kernel<P>) -> Result<Value, String> {
        if self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .running
            .is_none()
        {
            return Err("Keep Awake unavailable".into());
        }
        // Continue watching the battery, timer and temperature during approval.
        if !k.platform.lid_ready() {
            k.platform.setup_lid()?;
        }
        let mut slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let run = slot.running.as_mut().ok_or("Keep Awake unavailable")?;
        run.ready = k.platform.lid_ready();
        if !run.ready {
            return Err("Closed-lid authorization could not be verified".into());
        }
        run.sessions.saved.withheld = false;
        run.lid_error = None;
        let out = run.step(k, Action::Tick);
        self.wake.notify_all();
        out
    }

    pub(crate) fn dispatch<P: Platform>(
        &self,
        k: &Kernel<P>,
        request: Value,
    ) -> Result<Value, String> {
        #[derive(Deserialize)]
        #[serde(tag = "method", deny_unknown_fields)]
        enum Request {
            #[serde(rename = "power.status")]
            Status {},
            #[serde(rename = "power.display")]
            Display {},
            #[serde(rename = "power.start")]
            Start {
                #[serde(default)]
                value: String,
            },
            #[serde(rename = "power.extend")]
            Extend { value: String },
            #[serde(rename = "power.stop")]
            Stop {},
            #[serde(rename = "power.toggle")]
            Toggle {},
        }
        let request = Request::deserialize(request).map_err(|e| e.to_string())?;
        if matches!(request, Request::Display {}) {
            return Ok(json!(k.platform.display_warning()));
        }
        let mut slot = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(request, Request::Status {}) {
            return Ok(slot
                .running
                .as_ref()
                .map_or(Value::Null, |run| json!(run.status)));
        }
        let run = slot
            .running
            .as_mut()
            .ok_or("Keep Awake requires an interactive session")?;
        let action = match request {
            Request::Start { value } => Action::Start(Length::parse(&value)?),
            Request::Extend { value } => {
                let Length::Seconds(n) = Length::parse(&value)? else {
                    return Err("Extend by a duration, such as 30m".into());
                };
                Action::Extend(n)
            }
            Request::Stop {} => Action::Stop,
            Request::Toggle {} => Action::Toggle,
            _ => unreachable!(),
        };
        let out = run.step(k, action);
        self.wake.notify_all();
        out
    }
}

#[cfg(test)]
mod tests;
