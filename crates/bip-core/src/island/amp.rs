//! Amp sends snapshots, not events. Only an observed transition can finish
//! an activity; missing fields, a lost connection and idle startup cannot.
use crate::kernel::{Kernel, kernel};
use bip_platform::{
    Mac,
    island::{Agents, IslandDisplay},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::Mutex,
    time::{Duration, Instant},
};

const THREADS: &str = "https://ampcode.com/threads/";
static FEED: Mutex<Feed> = Mutex::new(Feed(Vec::new()));

fn enabled(prefs: &Value) -> bool {
    prefs["island"]["enabled"] == true && prefs["island"]["agents"] == true
}

fn lifetime(prefs: &Value) -> Duration {
    let text = prefs["island"]["finished_for"].as_str().unwrap_or("5s");
    let units = [
        ("ms", 1),
        ("s", 1000),
        ("m", 60_000),
        ("h", 3_600_000),
        ("d", 86_400_000),
    ];
    let ms = units.into_iter().find_map(|(unit, scale)| {
        text.strip_suffix(unit)?
            .parse::<u64>()
            .ok()?
            .checked_mul(scale)
    });
    Duration::from_millis(ms.unwrap_or(5000))
}

/// Call after loading the catalog and on settings reload, outside its lock.
pub fn configure_agents(k: &Kernel) -> Result<(), String> {
    let active = enabled(
        &k.catalog
            .read()
            .map_err(|_| "Catalog unavailable")?
            .preferences,
    ) && Mac.interactive();
    Mac.watch_amp(active, update)?;
    if !active {
        let mut feed = FEED.lock().map_err(|_| "Amp unavailable")?;
        if !feed.0.is_empty() {
            feed.0.clear();
            k.notify("island");
        }
    }
    Ok(())
}

fn update(line: Option<&[u8]>) {
    let Ok(k) = kernel() else { return };
    let Ok(catalog) = k.catalog.read() else {
        return;
    };
    let prefs = &catalog.preferences;
    if enabled(prefs)
        && let Ok(mut feed) = FEED.lock()
        && feed.apply(line, Instant::now(), prefs, |waiting| {
            Mac.agent_sound(waiting)
        })
    {
        k.notify("island");
    }
}

pub(super) fn append(
    items: &mut Vec<Value>,
    front: Option<&str>,
    prefs: &Value,
) -> Result<(), String> {
    if enabled(prefs) {
        let mut feed = FEED.lock().map_err(|_| "Amp unavailable")?;
        feed.expire(Instant::now(), prefs);
        feed.append(items, front);
    }
    Ok(())
}

pub(super) fn source(id: &str, prefs: &Value) -> Result<String, String> {
    let mut feed = FEED.lock().map_err(|_| "Amp unavailable")?;
    feed.expire(Instant::now(), prefs);
    if enabled(prefs)
        && let Some(url) = feed.source(id)
    {
        return Ok(url);
    }
    Err("Amp thread no longer available".into())
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Waiting,
    Working,
    Finished(Instant),
}
use Phase::*;

#[derive(Clone, PartialEq)]
struct Thread {
    id: String,
    title: String,
    phase: Phase,
}

// Never forward a URL from a stream or a request to the OS. Accept a bare
// thread id, or recover it from the exact public URL when id is absent.
fn identity(row: &Value) -> Option<&str> {
    let id = row["id"]
        .as_str()
        .or_else(|| row["url"].as_str()?.strip_prefix(THREADS))?;
    let key = id.strip_prefix("T-")?;
    (!key.is_empty()
        && key.len() <= 128
        && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    .then_some(id)
}

#[derive(Default)]
struct Feed(Vec<Thread>);

impl Feed {
    fn expire(&mut self, now: Instant, prefs: &Value) {
        let ttl = lifetime(prefs);
        self.0
            .retain(|t| !matches!(t.phase, Finished(at) if now.duration_since(at) >= ttl));
    }

    fn apply(
        &mut self,
        line: Option<&[u8]>,
        now: Instant,
        prefs: &Value,
        mut sound: impl FnMut(bool),
    ) -> bool {
        let len = self.0.len();
        self.expire(now, prefs);
        let Some(line) = line else {
            self.0.retain(|t| t.phase != Working);
            return len != self.0.len();
        };
        let Ok(snapshot) = serde_json::from_slice::<Value>(line) else {
            return false;
        };
        let Some(rows) = snapshot.get("threads").unwrap_or(&snapshot).as_array() else {
            return false;
        };
        let mut next = Vec::new();
        let mut seen = HashSet::new();
        let mut incomplete = false;
        for row in rows {
            let Some(id) = identity(row) else {
                incomplete = true;
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            let old = self.0.iter().find(|t| t.id == id);
            let prior = old.map(|t| t.phase);
            // Only explicit approval states count. A disconnected executor,
            // status prose, or working=false alone never means approval.
            let state = row["agentState"]["state"].as_str();
            let working = row["working"].as_bool().or(match state {
                Some("working") => Some(true),
                Some("idle") => Some(false),
                _ => None,
            });
            let phase = match (state.or(row["status"].as_str()), working) {
                (Some("awaiting_approval" | "awaiting-approval"), _) => Waiting,
                (_, Some(true)) => Working,
                (_, Some(false)) if matches!(prior, Some(Working | Waiting)) => Finished(now),
                _ => match prior {
                    Some(phase) => phase,
                    None => continue,
                },
            };
            if Some(phase) != prior && phase != Working && prefs["sounds"]["agents"] != false {
                sound(phase == Waiting);
            }
            let title = row["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.contains(char::is_control))
                .or_else(|| old.map(|t| t.title.as_str()))
                .unwrap_or("Amp thread");
            next.push(Thread {
                id: id.to_owned(),
                title: title.chars().take(256).collect(),
                phase,
            });
            if next.len() == 128 {
                break;
            }
        }
        // Only a complete list can remove unseen work. Finished items keep
        // their original deadline and approval needs an explicit answer.
        for t in &self.0 {
            if next.len() == 128 {
                break;
            }
            if (incomplete || t.phase != Working) && !seen.contains(t.id.as_str()) {
                next.push(t.clone());
            }
        }
        let changed = len != next.len() || self.0 != next;
        self.0 = next;
        changed
    }

    fn source(&self, activity: &str) -> Option<String> {
        let id = activity.strip_prefix("amp:")?;
        self.0
            .iter()
            .any(|t| t.id == id)
            .then(|| format!("{THREADS}{id}"))
    }

    fn append(&self, items: &mut Vec<Value>, front: Option<&str>) {
        items.extend(self.0.iter().map(|t| {
            let agent = match t.phase {
                Working => "working",
                Waiting => "waiting",
                Finished(_) => "finished",
            };
            json!({"id":format!("amp:{}", t.id), "title":t.title, "agent":agent,
                "progress":null, "when":"com.superlogical.rex", "finished": agent == "finished"})
        }));
        items.sort_by_key(|row| {
            (
                row["agent"] != "waiting",
                front.is_none() || row["when"].as_str() != front,
                row["agent"] != "finished",
                row["progress"].is_null() && row["agent"] != "working",
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_snapshots_finish_only_once_and_do_not_extend_the_deadline() {
        let mut feed = Feed::default();
        let start = Instant::now();
        let prefs = json!({});
        let mut alerts = vec![];
        let fixture = r#"{"threads":[{},null,{"id":"T-idle","working":false}]}
{"threads":[{"id":"T-a","title":"Check","working":true,"url":"file:///invalid"}]}
not JSON
{"threads":[{"title":"Check"}]}
{"threads":[{"id":"T-a","working":"false","executorConnected":false}]}
{"threads":[{"id":"T-a","working":false}]}"#;
        for (s, line) in fixture.lines().enumerate() {
            let changed = feed.apply(
                Some(line.as_bytes()),
                start + Duration::from_secs(s as u64),
                &prefs,
                |waiting| alerts.push(waiting),
            );
            assert_eq!(changed, matches!(s, 1 | 5));
        }
        let done = start + Duration::from_secs(5);
        feed.apply(
            Some(br#"[{"id":"T-a","working":false}]"#),
            done + Duration::from_secs(1),
            &prefs,
            |waiting| alerts.push(waiting),
        );
        feed.apply(
            Some(b"[]"),
            done + Duration::from_secs(2),
            &prefs,
            |waiting| alerts.push(waiting),
        );
        assert_eq!(alerts, [false]);
        feed.expire(done + Duration::from_millis(4999), &prefs);
        assert_eq!(
            feed.source("amp:T-a").as_deref(),
            Some("https://ampcode.com/threads/T-a")
        );
        let mut list = vec![];
        feed.append(&mut list, None);
        assert_eq!(list[0]["title"], "Check");
        assert_eq!(list[0]["finished"], true);
        assert!(list[0].get("url").is_none());
        feed.expire(done + Duration::from_secs(5), &prefs);
        assert!(feed.source("amp:T-a").is_none());
    }

    #[test]
    fn approval_beats_front_app_and_survives_until_answered() {
        let mut feed = Feed::default();
        let now = Instant::now();
        let mut alerts = vec![];
        let prefs = json!({"island":{"finished_for":"300ms"}});
        let waiting = br#"{"threads":[{"id":"T-one","working":true},{"id":"T-two","working":false,"status":"awaiting_approval"}]}"#;
        for _ in 0..2 {
            feed.apply(Some(waiting), now, &prefs, |w| alerts.push(w));
        }
        let later = now + Duration::from_secs(60);
        feed.apply(Some(b"[]"), later, &prefs, |w| alerts.push(w));
        let mut rows = vec![json!({"when":"demo","progress":0.5})];
        feed.append(&mut rows, Some("demo"));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["agent"], "waiting");
        assert_eq!(alerts, [true]);
        let resume = br#"[{"id":"T-two","agentState":{"state":"working"}}]"#;
        feed.apply(Some(resume), later, &prefs, |w| alerts.push(w));
        assert!(feed.0[0].phase == Working);
        feed.apply(
            Some(br#"[{"id":"T-two","working":false}]"#),
            later,
            &prefs,
            |w| alerts.push(w),
        );
        assert_eq!(alerts, [true, false]);
        feed.expire(later + Duration::from_millis(300), &prefs);
        assert!(feed.0.is_empty());
    }

    #[test]
    fn opt_in_is_separate_from_sounds_and_only_known_ids_are_openable() {
        let prefs = json!({"island":{"enabled":true,"agents":true},"sounds":{"agents":false}});
        assert!(enabled(&prefs));
        assert!(!enabled(&json!({"island":{"enabled":true}})));
        assert!(!enabled(&json!({"island":{"enabled":false,"agents":true}})));
        let mut feed = Feed::default();
        let now = Instant::now();
        let fixture = r#"[{"id":"T-../x","working":true},{"url":"https://ampcode.com.evil.test/threads/T-fake","working":true},{"url":"https://ampcode.com/threads/T-safe","working":true}]
[{"id":"T-safe","agentState":{"state":"awaiting_approval"}}]
[{"id":"T-safe","working":false}]"#;
        for line in fixture.lines() {
            feed.apply(Some(line.as_bytes()), now, &prefs, |_| panic!("muted"));
            assert_eq!(feed.0.len(), 1);
            assert!(feed.source("amp:T-safe").is_some());
            assert!(feed.source("amp:T-fake").is_none());
            assert!(feed.source("amp:T-safe/other").is_none());
        }
        assert!(matches!(feed.0[0].phase, Finished(_)));
    }

    #[test]
    fn disconnect_does_not_turn_stale_work_into_a_completion() {
        let mut feed = Feed::default();
        let now = Instant::now();
        for line in [
            Some(br#"[{"id":"T-a","working":true}]"#.as_slice()),
            None,
            Some(br#"[{"id":"T-a","working":false}]"#),
        ] {
            feed.apply(line, now, &Value::Null, |_| panic!("no transition"));
        }
        assert!(feed.0.is_empty());
    }
}
