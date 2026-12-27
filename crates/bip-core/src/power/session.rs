use bip_platform::power::Conditions;
use chrono::{DateTime, NaiveTime, TimeZone};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
#[cfg(test)]
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Rules {
    power: bool,
    external: bool,
    pub apps: Vec<String>,
    all: bool,
    grace: i64,
}

impl Rules {
    pub fn has_auto(&self) -> bool {
        self.power || self.external || !self.apps.is_empty()
    }
}

pub(super) struct Options {
    pub rules: Rules,
    pub lid: bool,
    pub darken: bool,
    pub display: bool,
    pub pointer: Option<i64>,
    pub pause: bool,
    launch: bool,
    battery: u8,
    heat: bool,
}

impl Options {
    pub fn from_settings(s: &crate::config::KeepAwakeSettings) -> Self {
        let seconds = |v: Option<&str>, default| v.and_then(duration).unwrap_or(default);
        Self {
            rules: Rules {
                power: s.start_on_power != Some(false),
                external: s.start_on_external_display != Some(false),
                apps: s.start_with_apps.clone().unwrap_or_default(),
                all: s.r#match.as_deref() == Some("all"),
                grace: seconds(s.unplug_delay.as_deref(), 0),
            },
            lid: s.lid_closed != Some(false),
            darken: s.display_off_when_lid_closed != Some(false),
            display: s.display_may_sleep == Some(false),
            pointer: (s.move_pointer == Some(true))
                .then(|| seconds(s.pointer_interval.as_deref(), 300)),
            pause: s.pause_while_locked == Some(true),
            launch: s.start_at_launch == Some(true),
            battery: s.stop_at_battery.unwrap_or(20),
            heat: s.stop_when_hot != Some(false),
        }
    }

    #[cfg(test)]
    pub fn read(v: &Value) -> Self {
        let s: crate::config::KeepAwakeSettings =
            serde_json::from_value(v.clone()).unwrap_or_default();
        Self::from_settings(&s)
    }
}

fn duration(text: &str) -> Option<i64> {
    let (digits, unit) = text.split_at_checked(text.len().checked_sub(1)?)?;
    let scale = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return None,
    };
    let n = digits.parse::<i64>().ok()?.checked_mul(scale)?;
    (n > 0 && digits.bytes().all(|b| b.is_ascii_digit())).then_some(n)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Length {
    Indefinite,
    Seconds(i64),
    Until(NaiveTime),
}

impl Length {
    pub fn parse(value: &str) -> Result<Self, String> {
        let text = value.strip_prefix("until ").unwrap_or(value).trim();
        if value.is_empty() || value == "forever" {
            return Ok(Self::Indefinite);
        }
        if let Some(seconds) = duration(value) {
            return Ok(Self::Seconds(seconds));
        }
        NaiveTime::parse_from_str(text, "%H:%M")
            .map(Self::Until)
            .map_err(|_| "Use a length like 30m or 2h, or a time like 18:30".into())
    }

    fn end(self, now: i64, zone: &str) -> Result<Option<i64>, String> {
        match self {
            Self::Indefinite => Ok(None),
            Self::Seconds(n) => add(now, n).map(Some),
            Self::Until(time) => {
                let tz: Tz = zone.parse().map_err(|_| "Unknown time zone")?;
                let local = DateTime::from_timestamp(now, 0)
                    .ok_or("Invalid date")?
                    .with_timezone(&tz);
                let today = local.date_naive();
                let day = if time <= local.time() {
                    today.succ_opt().ok_or("Invalid date")?
                } else {
                    today
                };
                let candidates = tz.from_local_datetime(&day.and_time(time));
                // In the second occurrence of a repeated hour, the first
                // occurrence of a later wall time may already be in the past.
                let end = candidates
                    .earliest()
                    .filter(|t| t.timestamp() > now)
                    .or_else(|| candidates.latest())
                    .ok_or("That time is skipped by the local clock change")?;
                Ok(Some(end.timestamp()))
            }
        }
    }
}

fn add(base: i64, seconds: i64) -> Result<i64, String> {
    base.checked_add(seconds)
        .filter(|&end| DateTime::from_timestamp(end, 0).is_some())
        .ok_or_else(|| "Session is too long".into())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Saved {
    // None is stopped; zero is a manual session without an end.
    pub(super) manual: Option<i64>,
    pub(super) suppression: Option<Rules>,
    pub(super) duration: Option<i64>,
    pub(super) until: Option<i64>,
    pub(super) saw_power: bool,
    pub withheld: bool,
}

#[derive(Default)]
pub(super) struct Sessions {
    pub saved: Saved,
    automatic: bool,
    launch: bool,
    plugged: bool,
    unplugged_at: Option<i64>,
    pub extensions: HashSet<String>,
}

pub(super) enum Action {
    Tick,
    Launch,
    Start(Length),
    Stop,
    Toggle,
    Extend(i64),
    Hold(String),
    Release(String),
}

pub(super) const TIMER: &str = "Your Keep Awake timer ended.";
pub(super) const BATTERY: &str = "Keep Awake stopped at the battery limit.";
pub(super) const HEAT: &str = "Keep Awake stopped because the Mac is hot with its lid closed.";
pub(super) const CONFLICT: &str = "Quit Vorssaint before using Keep Awake.";

#[derive(Default)]
pub(super) struct Change {
    pub notification: Option<&'static str>,
    pub blocked: Option<&'static str>,
}

impl Sessions {
    pub fn source(&self) -> &'static str {
        if self.saved.manual.is_some() {
            "Manual"
        } else if self.launch {
            "At launch"
        } else if self.automatic {
            "Automatic"
        } else if !self.extensions.is_empty() {
            "Extension"
        } else {
            ""
        }
    }

    pub fn active(&self) -> bool {
        self.local() || !self.extensions.is_empty()
    }

    pub fn local(&self) -> bool {
        self.saved.manual.is_some() || self.launch || self.automatic
    }

    pub fn remaining(&self, now: i64) -> Option<i64> {
        self.saved
            .manual
            .filter(|&t| t > 0)
            .map(|t| (t - now).max(0))
    }

    pub fn cancel(&mut self) {
        self.saved.manual = None;
        self.saved.saw_power = false;
        self.launch = false;
        self.automatic = false;
        self.extensions.clear();
    }

    pub fn advance(
        &mut self,
        prefs: &Options,
        c: Conditions,
        now: i64,
        zone: &str,
        action: Action,
    ) -> Result<Change, String> {
        let mut change = Change::default();
        let rules = &prefs.rules;
        if c.on_power {
            self.unplugged_at = None;
        } else if self.plugged {
            self.unplugged_at = Some(now);
        }
        self.plugged = c.on_power;
        let power = c.on_power || self.unplugged_at.is_some_and(|at| now < at + rules.grace);
        let conditions = [
            (rules.power, power),
            (rules.external, c.external),
            (!rules.apps.is_empty(), c.app_running),
        ];
        let mut enabled = conditions
            .into_iter()
            .filter_map(|(enabled, met)| enabled.then_some(met))
            .peekable();
        let matches = enabled.peek().is_some()
            && if rules.all {
                enabled.all(|v| v)
            } else {
                enabled.any(|v| v)
            };
        if !matches || self.saved.suppression.as_ref() != Some(rules) {
            self.saved.suppression = None;
        }
        if matches!(action, Action::Stop) || matches!(action, Action::Toggle) && self.active() {
            self.cancel();
            self.saved.suppression = matches.then(|| rules.clone());
            return Ok(change);
        }
        let blocked = if c.competing {
            Some(CONFLICT)
        } else if !c.on_power && prefs.battery > 0 && c.battery.is_some_and(|b| b <= prefs.battery)
        {
            Some(BATTERY)
        } else if c.lid_closed && c.thermal >= 2 && prefs.heat {
            Some(HEAT)
        } else {
            None
        };
        if let Some(reason) = blocked {
            if self.active() && !c.competing {
                change.notification = Some(reason);
            }
            if reason == HEAT {
                self.saved.suppression = matches.then(|| rules.clone());
            }
            self.cancel();
            change.blocked = Some(reason);
            return Ok(change);
        }
        let restoring = self.saved.manual.is_some();
        if self.remaining(now) == Some(0) && !matches!(action, Action::Extend(_)) {
            self.saved.manual = None;
            self.saved.saw_power = false;
            change.notification = Some(TIMER);
        }
        match action {
            Action::Start(_) | Action::Toggle | Action::Extend(_) => {
                let end = match action {
                    Action::Start(length) => {
                        let end = length.end(now, zone)?;
                        self.saved.until = if matches!(length, Length::Until(_)) {
                            end
                        } else {
                            self.saved.duration = end.map(|t| t - now);
                            None
                        };
                        end
                    }
                    Action::Extend(seconds) => {
                        if !self.active() {
                            return Err("Start Keep Awake before extending it".into());
                        }
                        Some(add(self.saved.manual.unwrap_or(0).max(now), seconds)?)
                    }
                    _ => self.saved.until.filter(|&at| at > now).or(self
                        .saved
                        .duration
                        .map(|n| add(now, n))
                        .transpose()?),
                };
                self.saved.manual = Some(end.unwrap_or(0));
                self.saved.suppression = None;
                self.saved.saw_power = false;
                if !matches!(action, Action::Extend(_)) {
                    self.saved.withheld = false;
                }
                self.launch = false;
            }
            Action::Launch => {
                self.launch = prefs.launch && !restoring && self.saved.suppression.is_none()
            }
            Action::Hold(owner) => {
                self.extensions.insert(owner);
            }
            Action::Release(owner) => {
                self.extensions.remove(&owner);
            }
            Action::Tick => (),
            Action::Stop => unreachable!(),
        }
        if rules.power && self.saved.manual == Some(0) {
            self.saved.saw_power |= c.on_power;
            if self.saved.saw_power && !power {
                self.saved.manual = None;
                self.saved.saw_power = false;
            }
        }
        self.automatic = matches
            && self.saved.suppression.is_none()
            && self.saved.manual.is_none()
            && !self.launch;
        Ok(change)
    }
}
