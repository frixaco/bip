//! One power policy for the socket, launcher, widgets and extension hosts.
mod session;

use crate::{catalog::now, kernel::Kernel};
use bip_platform::{
    Accessibility, Mac, Region,
    island::IslandDisplay,
    lid::{LidControl, LidSession},
    power::{Conditions, Power},
};
use serde::Deserialize;
use serde_json::{Value, json};
pub(crate) use session::Length;
use session::{Action, Options, Saved, Sessions};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::Mutex,
    thread,
    time::Duration,
};

#[derive(Default)]
pub struct Manager(Mutex<State>);

#[derive(Default)]
struct State {
    running: Option<Running>,
    enabled: HashSet<String>,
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
    status: Value,
}

fn save(data: &Path, saved: &Saved) -> io::Result<()> {
    let temp = data.join(format!(".power-{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .mode(0o600)
        .create_new(true)
        .open(&temp)?;
    let result = file
        .write_all(&serde_json::to_vec(saved)?)
        .and_then(|_| fs::rename(&temp, data.join("power.json")));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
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
            self.lid
                .as_mut()
                .unwrap()
                .update(c.lid_closed, c.external, opts.darken)?;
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

    fn step(&mut self, k: &Kernel, action: Action) -> Result<Value, String> {
        let opts = Options::read(&k.catalog.read().unwrap().preferences["keep_awake"]);
        let now = now();
        let mut error = None;
        let mut warning = None;
        let requested = matches!(
            action,
            Action::Start(_) | Action::Extend(_) | Action::Hold(_) | Action::Toggle
        );
        let c = Mac.observe(&opts.rules.apps);
        let result = c.and_then(|c| {
            let zone = if matches!(action, Action::Start(Length::Until(_))) {
                Mac.zone()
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
                Mac.notify_power(message);
            }
            if let Some(reason) = change.blocked {
                warning = Some(reason.to_owned());
                if requested {
                    error = warning.clone();
                }
            }
            self.apply(&k.data, &opts, c, now, &Mac)
        });
        if let Err(reason) = result {
            self.sessions.cancel();
            self.sessions.saved.withheld = true;
            self.ready = Mac.lid_ready();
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
        let status = json!({
            "active":active, "paused":paused, "label":label, "remaining":remaining,
            "source":self.sessions.source(), "lid": self.lid.is_some(), "lidReady":self.ready,
            "withheld":self.sessions.saved.withheld, "accessibility":Mac.full_access(),
            "warning":warning.or_else(||self.lid_error.clone()).or_else(||self.pointer_error.clone()),
        });
        if self.status != status {
            self.status = status;
            k.notify("power");
        }
        if let Some(error) = error {
            return Err(error);
        }
        Ok(self.status.clone())
    }
}

impl Manager {
    // Only the interactive instance that owns the socket may touch power or recover a marker.
    pub fn start(&self, k: &'static Kernel) -> Result<(), String> {
        if !Mac.interactive() {
            return Ok(());
        }
        let mut slot = self.0.lock().unwrap();
        if slot.running.is_some() {
            return Ok(());
        }
        let recovered = Mac.recover_lid(&k.data)?;
        let saved = match fs::read(k.data.join("power.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("Invalid Keep Awake state: {e}"))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(e.to_string()),
        };
        let mut run = Running {
            saved,
            ready: Mac.lid_ready(),
            ..Default::default()
        };
        run.sessions.saved = run.saved.clone();
        run.sessions.saved.withheld |= recovered;
        thread::Builder::new()
            .name("bip power".into())
            .spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(1));
                    let mut slot = k.power.0.lock().unwrap();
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
        result.map(|_| ())
    }

    pub fn quit(&self) -> Result<(), String> {
        let mut slot = self.0.lock().unwrap();
        if let Some(run) = slot.running.as_mut() {
            run.release()?;
        }
        slot.running = None;
        Ok(())
    }

    pub(crate) fn refresh(&self, k: &Kernel) -> Result<(), String> {
        if let Some(run) = self.0.lock().unwrap().running.as_mut() {
            run.pointer_at = None;
            run.step(k, Action::Tick)?;
        }
        Ok(())
    }

    pub fn set_extensions(&self, k: &Kernel, enabled: HashSet<String>) -> Result<(), String> {
        let mut slot = self.0.lock().unwrap();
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
        }
        Ok(())
    }

    pub(crate) fn extension(&self, k: &Kernel, owner: &str, hold: bool) -> Result<(), String> {
        let mut slot = self.0.lock().unwrap();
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
        Ok(())
    }

    /// Only an explicit Settings action, never a socket, hotkey, or automated start.
    pub fn setup(&self, k: &Kernel) -> Result<Value, String> {
        if self.0.lock().unwrap().running.is_none() {
            return Err("Keep Awake unavailable".into());
        }
        // Continue watching the battery, timer and temperature during approval.
        if !Mac.lid_ready() {
            Mac.setup_lid()?;
        }
        let mut slot = self.0.lock().unwrap();
        let run = slot.running.as_mut().ok_or("Keep Awake unavailable")?;
        run.ready = Mac.lid_ready();
        if !run.ready {
            return Err("Closed-lid authorization could not be verified".into());
        }
        run.sessions.saved.withheld = false;
        run.lid_error = None;
        run.step(k, Action::Tick)
    }

    pub(crate) fn dispatch(&self, k: &Kernel, request: Value) -> Result<Value, String> {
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
            return Ok(json!(Mac.display_warning()));
        }
        let mut slot = self.0.lock().unwrap();
        if matches!(request, Request::Status {}) {
            return Ok(slot
                .running
                .as_ref()
                .map_or(Value::Null, |run| run.status.clone()));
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
        run.step(k, action)
    }
}

#[cfg(test)]
mod tests;
