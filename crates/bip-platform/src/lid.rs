//! The guard owns the writes, not just the cleanup. If the app dies while
//! sudo is running, the guard still waits for that write before undoing it.
#[cfg(target_os = "macos")]
mod grant;
#[cfg(target_os = "macos")]
mod guard;
#[cfg(target_os = "macos")]
mod hardware;
#[cfg(target_os = "macos")]
mod journal;
#[cfg(all(test, target_os = "macos"))]
mod tests;

#[cfg(target_os = "macos")]
use crate::{Mac, processes::LocalSocket};
#[cfg(target_os = "macos")]
pub use guard::run_guard;
use std::path::Path;

#[cfg(not(target_os = "macos"))]
pub fn run_guard() -> Result<(), String> {
    Err("The closed-lid guard is only supported on macOS".into())
}

pub trait LidControl {
    /// Before starting automation. True means withhold closed-lid mode even
    /// if the guard already finished the repair. An error also blocks use.
    fn recover_lid(&self, data: &Path) -> Result<bool, String>;
    fn lid_ready(&self) -> bool;
    /// Only the user's explicit action may request administrator approval.
    fn setup_lid(&self) -> Result<(), String>;
    fn enable_lid(&self, data: &Path) -> Result<Box<dyn LidSession>, String>;
}

pub trait LidSession: Send {
    /// Also call on each tick: a sleeping panel may have woken up, or the
    /// helper may have exited. An error ends this session.
    fn update(&mut self, closed: bool, external: bool, darken: bool) -> Result<(), String>;
    fn restore(&mut self) -> Result<(), String>;
}

#[cfg(target_os = "macos")]
impl LidControl for Mac {
    fn recover_lid(&self, data: &Path) -> Result<bool, String> {
        let can_lock = guard::default_profile() && data == self.data_dir()?;
        if !journal::pending(data, can_lock)? {
            return Ok(false);
        }
        if !can_lock {
            return Err("Use the default Bip profile to restore lid sleep".into());
        }
        recover(&mut journal::Journal::lock(data, true)?)
    }

    fn lid_ready(&self) -> bool {
        guard::helper().is_ok() && grant::ready()
    }

    fn setup_lid(&self) -> Result<(), String> {
        guard::helper()?;
        grant::setup()
    }

    fn enable_lid(&self, data: &Path) -> Result<Box<dyn LidSession>, String> {
        if data != self.data_dir()? || !self.lid_ready() {
            return Err("Closed-lid mode needs Bip’s own administrator rule".into());
        }
        guard::start(data)
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Marker {
    sleep: bool,
    brightness: Option<f32>,
}

#[cfg(target_os = "macos")]
#[derive(PartialEq)]
enum Restore {
    Shutdown,
    Crash,
    Recovery,
}

#[cfg(target_os = "macos")]
trait Host {
    fn load(&self) -> Result<Option<Marker>, String>;
    fn save(&mut self, marker: Option<Marker>) -> Result<(), String>;
    fn disabled(&self) -> Result<bool, String>;
    fn set_disabled(&mut self, disabled: bool) -> Result<(), String>;
    fn sleep_if_closed(&mut self) -> Result<(), String>;
    fn display_asleep(&self) -> Result<bool, String>;
    fn sleep_display(&mut self);
    fn brightness(&self) -> Result<f32, String>;
    fn set_brightness(&mut self, value: f32) -> Result<(), String>;
}

#[cfg(target_os = "macos")]
fn recover(host: &mut impl Host) -> Result<bool, String> {
    let Some(marker) = host.load()? else {
        return Ok(false);
    };
    marker.restore(host, Restore::Recovery)?;
    Ok(true)
}

#[cfg(target_os = "macos")]
impl Marker {
    fn update(
        &mut self,
        host: &mut impl Host,
        closed: bool,
        external: bool,
        darken: bool,
    ) -> Result<(), String> {
        if !closed || !darken {
            if let Some(value) = self.brightness {
                host.set_brightness(value)?;
                self.brightness = None;
                host.save(Some(*self))?;
            }
            return Ok(());
        }
        if host.display_asleep()? {
            return Ok(());
        }
        let value = host.brightness();
        if value == Ok(0.0) {
            return Ok(());
        }
        if !external {
            host.sleep_display();
            if host.display_asleep()? {
                return Ok(());
            }
        }
        // Never replace the original level when re-darkening a woken panel.
        if self.brightness.is_none() {
            let saved = Self {
                brightness: Some(value?),
                ..*self
            };
            host.save(Some(saved))?;
            *self = saved;
        }
        host.set_brightness(0.0)
    }

    fn restore(mut self, host: &mut impl Host, reason: Restore) -> Result<(), String> {
        // Always counter an attempted disable, even on an ambiguous failure
        // or stale readback. Only launch recovery may find it already undone.
        // Try both repairs even when one fails, sleep first.
        let mut errors = Vec::new();
        if self.sleep && (reason != Restore::Recovery || host.disabled() != Ok(false)) {
            let result = host.set_disabled(false);
            if host.disabled() != Ok(false) {
                errors.push(
                    result
                        .err()
                        .unwrap_or_else(|| "Could not verify lid sleep".into()),
                );
            }
        }
        let can_sleep = self.sleep && errors.is_empty();
        if let Some(value) = self.brightness {
            match host.set_brightness(value) {
                Ok(()) => self.brightness = None,
                Err(e) => errors.push(e),
            }
        }
        if can_sleep {
            match host.sleep_if_closed() {
                Ok(()) => self.sleep = false,
                Err(e) => errors.push(e),
            }
        }
        // A repaired crash leaves an empty receipt, not stale instructions
        // to overwrite the user's next brightness or sleep setting.
        if let Err(e) = host.save((reason == Restore::Crash || !errors.is_empty()).then_some(self))
        {
            errors.push(e);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}
