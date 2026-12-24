use super::*;
use std::cell::RefCell;

const ACTIVE: Marker = Marker {
    sleep: true,
    brightness: None,
};
const DIMMED: Marker = Marker {
    sleep: true,
    brightness: Some(0.625),
};

#[derive(Default)]
struct Fake {
    log: RefCell<Vec<&'static str>>,
    marker: Option<Marker>,
    disabled: bool,
    panel: f32,
    asleep: bool,
    display_sleep_works: bool,
    fault: &'static str,
}

impl Fake {
    fn record(&self, action: &'static str) -> Result<(), String> {
        self.log.borrow_mut().push(action);
        if action == self.fault {
            Err(action.into())
        } else {
            Ok(())
        }
    }

    fn drive(&mut self, mut commands: &[u8]) -> Result<Vec<u8>, String> {
        let mut replies = Vec::new();
        guard::serve(self, &mut commands, &mut replies)?;
        Ok(replies)
    }
}

impl Host for Fake {
    fn load(&self) -> Result<Option<Marker>, String> {
        self.record("load")?;
        Ok(self.marker)
    }
    fn save(&mut self, marker: Option<Marker>) -> Result<(), String> {
        self.record(match marker {
            None => "remove",
            Some(m) if m.brightness.is_some() => "save panel",
            Some(m) if m.sleep => "save sleep",
            _ => "receipt",
        })?;
        self.marker = marker;
        Ok(())
    }
    fn disabled(&self) -> Result<bool, String> {
        self.record(if self.disabled { "read 1" } else { "read 0" })?;
        Ok(self.disabled && self.fault != "stale")
    }
    fn set_disabled(&mut self, value: bool) -> Result<(), String> {
        // Failure can arrive after the change, and success before it applies.
        if value || self.fault != "ignored restore" {
            self.disabled = value;
        }
        self.record(if value { "disable" } else { "enable" })
    }
    fn sleep_if_closed(&mut self) -> Result<(), String> {
        self.record("check lid")
    }
    fn display_asleep(&self) -> Result<bool, String> {
        Ok(self.asleep)
    }
    fn sleep_display(&mut self) {
        self.record("display sleep").unwrap();
        self.asleep = self.display_sleep_works;
    }
    fn brightness(&self) -> Result<f32, String> {
        Ok(self.panel)
    }
    fn set_brightness(&mut self, value: f32) -> Result<(), String> {
        self.record(if value == 0.0 { "dim" } else { "restore panel" })?;
        self.panel = value;
        Ok(())
    }
}

#[test]
fn durable_before_each_write_and_verified_before_clean_shutdown() {
    let mut f = Fake {
        panel: 0.625,
        ..Fake::default()
    };
    assert_eq!(f.drive(b"+\x05-").unwrap(), b"OK\nOK\nOK\nOK\n");
    assert_eq!(
        f.log.into_inner(),
        [
            "load",
            "read 0",
            "save sleep",
            "disable",
            "read 1",
            "display sleep",
            "save panel",
            "dim",
            "enable",
            "read 0",
            "restore panel",
            "check lid",
            "remove",
        ]
    );
    assert!(!f.disabled && f.marker.is_none());
    assert_eq!(f.panel, 0.625);
}

#[test]
fn the_guard_repairs_on_eof_and_launch_consumes_the_receipt_once() {
    let mut f = Fake {
        panel: 0.625,
        ..Fake::default()
    };
    f.drive(b"+\x07").unwrap();
    assert!(!f.log.borrow().contains(&"display sleep"));
    assert!(f.log.borrow().contains(&"dim"));
    assert!(!f.disabled);
    assert_eq!(f.panel, 0.625);
    assert_eq!(f.marker, Some(Marker::default()));
    // A subsequent change by the user or another tool is not ours to undo.
    f.disabled = true;
    f.panel = 0.8;
    assert_eq!(recover(&mut f), Ok(true));
    assert_eq!(recover(&mut f), Ok(false));
    assert!(f.disabled);
    assert_eq!(f.panel, 0.8);
}

#[test]
fn both_processes_lost_and_partial_recovery_retries_only_unfinished_repairs() {
    for fault in ["ignored restore", "restore panel"] {
        let mut f = Fake {
            disabled: true,
            marker: Some(DIMMED),
            fault,
            ..Fake::default()
        };
        assert!(recover(&mut f).is_err());
        assert!(!f.log.borrow().contains(&"remove"));
        if fault == "ignored restore" {
            assert!(f.disabled);
            assert_eq!(f.panel, 0.625);
            assert_eq!(f.marker, Some(ACTIVE));
        } else {
            assert!(!f.disabled);
            assert_eq!(
                f.marker,
                Some(Marker {
                    sleep: false,
                    ..DIMMED
                })
            );
        }
        f.fault = "";
        assert_eq!(recover(&mut f), Ok(true));
        assert!(!f.disabled && f.marker.is_none());
        assert_eq!(f.panel, 0.625);
    }
}

#[test]
fn refusal_to_arm_never_writes_sleep_or_clears_foreign_state() {
    for mut f in [
        Fake {
            disabled: true,
            ..Fake::default()
        },
        Fake {
            marker: Some(ACTIVE),
            ..Fake::default()
        },
        Fake {
            fault: "read 0",
            ..Fake::default()
        },
        Fake {
            fault: "save sleep",
            ..Fake::default()
        },
    ] {
        let original = (f.disabled, f.marker);
        assert!(f.drive(b"+-").is_err());
        assert_eq!((f.disabled, f.marker), original);
        assert!(!f.log.borrow().contains(&"disable"));
    }
}

#[test]
fn ambiguous_writes_lost_acknowledgements_and_invalid_messages_roll_back() {
    for fault in ["disable", "read 1", "stale", "save panel", "dim", ""] {
        let mut f = Fake {
            panel: 0.625,
            fault,
            ..Fake::default()
        };
        let commands = if fault.is_empty() {
            b"+\x07!"
        } else {
            b"+\x07-"
        };
        assert!(f.drive(commands).is_err());
        assert!(!f.disabled);
        assert_eq!(f.panel, 0.625);
        if fault == "save panel" {
            assert!(!f.log.borrow().contains(&"dim"));
        }
    }
    let mut f = Fake::default();
    let mut first_ack_only = [0; 3];
    assert!(guard::serve(&mut f, &mut &b"+"[..], &mut &mut first_ack_only[..]).is_err());
    assert!(f.log.borrow().contains(&"disable"));
    assert!(!f.disabled);
}

#[test]
fn shutdown_that_cannot_confirm_sleep_keeps_the_marker_for_launch() {
    let mut f = Fake {
        fault: "ignored restore",
        ..Fake::default()
    };
    assert!(f.drive(b"+-").is_err());
    assert!(f.disabled);
    assert_eq!(f.marker, Some(ACTIVE));
    f.fault = "";
    assert_eq!(recover(&mut f), Ok(true));
    assert!(!f.disabled && f.marker.is_none());
}

#[test]
fn a_waking_panel_is_darkened_again_without_losing_the_first_level() {
    let mut f = Fake {
        panel: 0.625,
        display_sleep_works: true,
        ..Fake::default()
    };
    let mut m = ACTIVE;
    m.update(&mut f, true, false, true).unwrap();
    assert!(f.asleep);
    assert_eq!(m, ACTIVE);
    f.asleep = false;
    f.display_sleep_works = false;
    m.update(&mut f, true, false, true).unwrap();
    assert_eq!(f.panel, 0.0);
    f.panel = 0.25;
    m.update(&mut f, true, true, true).unwrap();
    assert_eq!(f.panel, 0.0);
    assert_eq!(f.marker, Some(DIMMED));
    m.update(&mut f, false, true, true).unwrap();
    assert_eq!(f.marker, Some(ACTIVE));
    assert_eq!(f.panel, 0.625);
    m.update(&mut f, true, true, false).unwrap();
    assert_eq!(f.panel, 0.625);
}
