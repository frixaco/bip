use super::*;
use session::{BATTERY, HEAT, TIMER};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn start(value: &str) -> Action {
    Action::Start(Length::parse(value).unwrap())
}

fn restored(s: &Sessions) -> Sessions {
    let dir = tempfile::tempdir().unwrap();
    save(dir.path(), &s.saved).unwrap();
    let mut next = Sessions::default();
    next.saved = serde_json::from_slice(&fs::read(dir.path().join("power.json")).unwrap()).unwrap();
    next
}

#[test]
fn absolute_timer_extends_and_survives_relaunch_but_not_expiry() {
    let p = Options::read(&json!({"start_at_launch":true}));
    let c = Conditions::default();
    let mut s = Sessions::default();
    s.advance(&p, c, 100, "UTC", start("2h")).unwrap();
    s.advance(&p, c, 300, "UTC", Action::Extend(1800)).unwrap();
    let mut s = restored(&s);
    s.advance(&p, c, 500, "UTC", Action::Launch).unwrap();
    assert_eq!(s.remaining(500), Some(8600));
    assert_eq!(s.remaining(499), Some(8601));
    let mut expired = restored(&s);
    assert_eq!(
        expired
            .advance(&p, c, 9100, "UTC", Action::Launch)
            .unwrap()
            .notification,
        Some(TIMER)
    );
    assert!(!expired.active());
    assert!(
        expired
            .advance(&p, c, 9101, "UTC", Action::Tick)
            .unwrap()
            .notification
            .is_none()
    );
    assert_eq!(
        s.advance(&p, c, 600, "UTC", Action::Stop)
            .unwrap()
            .notification,
        None
    );
}

#[test]
fn clock_time_uses_tomorrows_local_offset_and_never_rolls_a_saved_pick() {
    // New York, March 9, 2024 at noon. The following day has no 02:30.
    let now = 1710003600;
    let zone = "America/New_York";
    let p = Options::read(&Value::Null);
    let c = Conditions::default();
    let mut s = Sessions::default();
    s.advance(&p, c, now, zone, start("15m")).unwrap();
    s.advance(&p, c, now, zone, start("until 09:00")).unwrap();
    assert_eq!(s.remaining(now), Some(20 * 3600));
    assert!(s.advance(&p, c, now, zone, start("02:30")).is_err());
    s.advance(&p, c, now + 1, zone, Action::Stop).unwrap();
    s.advance(&p, c, now + 86400, zone, Action::Toggle).unwrap();
    assert_eq!(s.remaining(now + 86400), Some(900));
    for bad in [
        "0s",
        "0h",
        "-5m",
        "24:00",
        "15:60",
        "12345678901234567890h",
        "until ",
    ] {
        assert!(Length::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn repeated_hour_uses_a_future_end_and_an_extension_does_not_rearm_the_lid() {
    let now = 1730614500; // 2024-11-03 06:15 UTC, 01:15 EST after the fall-back
    let p = Options::read(&Value::Null);
    let c = Conditions::default();
    let mut s = Sessions::default();
    s.advance(&p, c, now, "America/New_York", start("01:30"))
        .unwrap();
    assert_eq!(s.remaining(now), Some(900));
    s.saved.withheld = true;
    let mut s = restored(&s);
    s.advance(&p, c, now + 10, "UTC", Action::Launch).unwrap();
    s.advance(&p, c, now + 30, "UTC", Action::Extend(60))
        .unwrap();
    assert_eq!(s.remaining(now + 30), Some(930));
    assert!(s.saved.withheld);
    s.advance(&p, c, now + 31, "UTC", start("1h")).unwrap();
    assert!(!s.saved.withheld);
}

#[test]
fn automation_matches_only_enabled_rules_and_honors_suppression_across_launch() {
    for all in [true, false] {
        let p = Options::read(
            &json!({"match":if all {"all"} else {"any"},"start_with_apps":["org.test"]}),
        );
        for mask in 0..8 {
            let c = Conditions {
                on_power: mask & 1 != 0,
                external: mask & 2 != 0,
                app_running: mask & 4 != 0,
                ..Default::default()
            };
            let mut s = Sessions::default();
            s.advance(&p, c, 1, "UTC", Action::Launch).unwrap();
            assert_eq!(s.active(), if all { mask == 7 } else { mask != 0 });
            if !s.active() {
                continue;
            }
            assert!(!restored(&s).active());
            s.advance(&p, c, 2, "UTC", Action::Stop).unwrap();
            let mut s = restored(&s);
            s.advance(&p, c, 3, "UTC", Action::Launch).unwrap();
            assert!(!s.active());
            s.advance(&p, Conditions::default(), 4, "UTC", Action::Tick)
                .unwrap();
            s.advance(&p, c, 5, "UTC", Action::Tick).unwrap();
            assert_eq!(s.source(), "Automatic");
        }
    }
    let p = Options::read(
        &json!({"match":"all","start_on_power":false,"start_on_external_display":false}),
    );
    let mut s = Sessions::default();
    s.advance(&p, Conditions::default(), 1, "UTC", Action::Launch)
        .unwrap();
    assert!(!s.active());
}

#[test]
fn only_power_has_grace_and_a_timer_hands_back_to_automation() {
    let p = Options::read(&json!({"unplug_delay":"10s"}));
    let ac = Conditions {
        on_power: true,
        ..Default::default()
    };
    let off = Conditions::default();
    let mut s = Sessions::default();
    s.advance(&p, ac, 10, "UTC", start("1m")).unwrap();
    s.advance(&p, off, 12, "UTC", Action::Tick).unwrap();
    s.advance(&p, off, 65, "UTC", Action::Tick).unwrap();
    assert_eq!(s.remaining(65), Some(5));
    s.advance(&p, ac, 70, "UTC", Action::Tick).unwrap();
    assert_eq!(s.source(), "Automatic");
    s.advance(&p, off, 71, "UTC", Action::Tick).unwrap();
    s.advance(&p, off, 80, "UTC", Action::Tick).unwrap();
    assert!(s.active());
    s.advance(&p, off, 81, "UTC", Action::Tick).unwrap();
    assert!(!s.active());
    s.advance(
        &p,
        Conditions {
            external: true,
            ..off
        },
        82,
        "UTC",
        Action::Tick,
    )
    .unwrap();
    assert!(s.active());
    s.advance(&p, off, 83, "UTC", Action::Tick).unwrap();
    assert!(!s.active());
}

#[test]
fn cutoff_checks_battery_inclusively_but_not_ac_and_heat_only_under_a_closed_lid() {
    for on_power in [true, false] {
        for battery in [19, 20, 21] {
            let mut s = Sessions::default();
            let p = Options::read(&Value::Null);
            let c = Conditions {
                on_power,
                battery: Some(battery),
                external: true,
                ..Default::default()
            };
            s.advance(&p, Conditions::default(), 1, "UTC", start("2h"))
                .unwrap();
            let change = s.advance(&p, c, 2, "UTC", Action::Tick).unwrap();
            let allowed = on_power || battery > 20;
            assert_eq!(s.active(), allowed);
            assert_eq!(change.notification, (!allowed).then_some(BATTERY));
            s.advance(&p, c, 3, "UTC", Action::Tick).unwrap();
            assert_eq!(s.active(), allowed);
        }
    }
    for enabled in [true, false] {
        for lid_closed in [true, false] {
            for thermal in 0..=3 {
                let mut s = Sessions::default();
                let p = Options::read(&json!({"stop_when_hot":enabled}));
                let c = Conditions {
                    on_power: true,
                    lid_closed,
                    thermal,
                    ..Default::default()
                };
                s.advance(&p, Conditions::default(), 1, "UTC", start("2h"))
                    .unwrap();
                let change = s.advance(&p, c, 2, "UTC", Action::Tick).unwrap();
                let cut = enabled && lid_closed && thermal >= 2;
                assert_eq!(s.active(), !cut);
                assert_eq!(change.notification, cut.then_some(HEAT));
            }
        }
    }
}

#[derive(Default)]
struct Fake(Arc<AtomicUsize>);
struct Assertions(Arc<AtomicUsize>, usize);
impl Drop for Assertions {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Ordering::SeqCst);
    }
}
impl Power for Fake {
    fn assert_awake(&self, display: bool) -> Result<Box<dyn Send>, String> {
        let count = 1 + usize::from(display);
        self.0.fetch_add(count, Ordering::SeqCst);
        Ok(Box::new(Assertions(self.0.clone(), count)))
    }
    fn observe(&self, _: &[String]) -> Result<Conditions, String> {
        unreachable!()
    }
    fn move_pointer(&self) -> Result<(), String> {
        unreachable!()
    }
    fn display_warning(&self) -> Option<String> {
        unreachable!()
    }
    fn notify_power(&self, _: &str) {
        unreachable!()
    }
}
impl LidControl for Fake {
    fn recover_lid(&self, _: &Path) -> Result<bool, String> {
        unreachable!()
    }
    fn lid_ready(&self) -> bool {
        false
    }
    fn setup_lid(&self) -> Result<(), String> {
        unreachable!()
    }
    fn enable_lid(&self, _: &Path) -> Result<Box<dyn LidSession>, String> {
        panic!("no approval")
    }
}

#[test]
fn extension_holds_share_one_assertion_and_release_independently_even_over_lock() {
    let fake = Fake::default();
    let mut run = Running {
        ready: true,
        ..Default::default()
    };
    let mut p = Options::read(&json!({"pause_while_locked":true}));
    let mut step = |prefs: &Options, locked, action, count| {
        let c = Conditions {
            locked,
            ..Default::default()
        };
        run.sessions.advance(prefs, c, 1, "UTC", action).unwrap();
        run.apply(Path::new("."), prefs, c, 1, &fake).unwrap();
        assert_eq!(fake.0.load(Ordering::SeqCst), count);
    };
    step(&p, false, Action::Hold("one".into()), 1);
    step(&p, false, Action::Hold("two".into()), 1);
    step(&p, true, Action::Tick, 0);
    p.display = true;
    step(&p, false, Action::Release("one".into()), 2);
    step(&p, false, Action::Release("two".into()), 0);
    p.lid = false;
    step(&p, false, start("1h"), 2);
    step(&p, false, Action::Release("two".into()), 2);
    step(&p, false, Action::Stop, 0);
}
