//! An offscreen AppView shares the guest policy, never the shell's modules.
//! Search and task engines stay warm between calls and shut down after 30s idle.

use super::{STATUS, is_session_disabled, manifest, runtime, status};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use super::surface::Surface;
use nsh_core::{JsonValue, prelude::*};
use serde_json::json;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Idle duration after which an inactive task/search engine is shut down (30s).
pub(super) const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum duration a `search` task call may run (2s).
pub(super) const SEARCH_CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// Maximum duration an `action` command call may run (15s).
pub(super) const ACTION_CALL_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum duration a `background` task call may run (30s).
pub(super) const BACKGROUND_CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Background reaper polling cadence.
const REAPER_INTERVAL: Duration = Duration::from_secs(5);

pub(super) fn timeout_for_kind(kind: &str) -> Duration {
    match kind {
        "action" => ACTION_CALL_TIMEOUT,
        "background" => BACKGROUND_CALL_TIMEOUT,
        _ => SEARCH_CALL_TIMEOUT,
    }
}

pub(super) struct Slot<T> {
    pub(super) owner: String,
    pub(super) seq: u64,
    pub(super) in_flight: bool,
    pub(super) last_used: Instant,
    pub(super) engine: Option<(JsonValue, T)>,
}

pub(super) struct SlotRegistry<T> {
    slots: BTreeMap<String, Slot<T>>,
}

impl<T> Default for SlotRegistry<T> {
    fn default() -> Self {
        Self {
            slots: BTreeMap::new(),
        }
    }
}

impl<T> SlotRegistry<T> {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(super) fn count_for_owner(&self, owner: &str) -> u32 {
        self.slots
            .values()
            .filter(|slot| slot.owner == owner && slot.engine.is_some())
            .count() as u32
    }

    pub(super) fn begin(
        &mut self,
        route: &str,
        owner: &str,
        search: bool,
        seq: u64,
        now: Instant,
    ) -> Result<(), String> {
        if let Some(slot) = self.slots.get_mut(route) {
            if !search && slot.in_flight {
                return Err("Task already running".to_string());
            }
            slot.seq = seq;
            slot.in_flight = true;
            slot.last_used = now;
        } else {
            self.slots.insert(
                route.to_owned(),
                Slot {
                    owner: owner.to_owned(),
                    seq,
                    in_flight: true,
                    last_used: now,
                    engine: None,
                },
            );
        }
        Ok(())
    }

    pub(super) fn get_mut(&mut self, route: &str) -> Option<&mut Slot<T>> {
        self.slots.get_mut(route)
    }

    /// Complete an in-flight call. Errors drop the engine immediately; clean
    /// completions leave the engine warm until `reap_idle_at` shuts it down.
    pub(super) fn finish(
        &mut self,
        route: &str,
        seq: u64,
        failed: bool,
        now: Instant,
    ) -> bool {
        let Some(slot) = self.slots.get_mut(route) else {
            return false;
        };
        if slot.seq != seq {
            return false;
        }
        if failed {
            self.slots.remove(route);
        } else {
            slot.in_flight = false;
            slot.last_used = now;
        }
        true
    }

    pub(super) fn stop_route(&mut self, route: &str) -> Option<String> {
        self.slots.remove(route).map(|slot| slot.owner)
    }

    pub(super) fn stop_owner(&mut self, owner: &str) -> usize {
        let before = self.slots.len();
        self.slots.retain(|_, slot| slot.owner != owner);
        before - self.slots.len()
    }

    /// Shut down and drop every non-in-flight engine idle for at least `timeout`.
    pub(super) fn reap_idle_at(&mut self, now: Instant, timeout: Duration) -> Vec<(String, String)> {
        let stale: Vec<String> = self
            .slots
            .iter()
            .filter(|(_, slot)| {
                !slot.in_flight && now.saturating_duration_since(slot.last_used) >= timeout
            })
            .map(|(route, _)| route.clone())
            .collect();
        let mut reaped = Vec::with_capacity(stale.len());
        for route in stale {
            if let Some(slot) = self.slots.remove(&route) {
                reaped.push((route, slot.owner));
            }
        }
        reaped
    }

    /// Drop every slot whose owner is currently disabled.
    pub(super) fn reap_disabled(&mut self, is_disabled: impl Fn(&str) -> bool) -> Vec<(String, String)> {
        let stale: Vec<String> = self
            .slots
            .iter()
            .filter(|(_, slot)| is_disabled(&slot.owner))
            .map(|(route, _)| route.clone())
            .collect();
        let mut reaped = Vec::with_capacity(stale.len());
        for route in stale {
            if let Some(slot) = self.slots.remove(&route) {
                reaped.push((route, slot.owner));
            }
        }
        reaped
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
thread_local! {
    static SLOTS: RefCell<SlotRegistry<Surface>> = RefCell::new(SlotRegistry::new());
}

static REAPER_ACTIVE: AtomicBool = AtomicBool::new(false);
static REAPER_WAKE: Mutex<Option<async_channel::Sender<()>>> = Mutex::new(None);

pub(super) fn wake_reaper() {
    if let Some(tx) = REAPER_WAKE.lock().unwrap().as_ref() {
        let _ = tx.try_send(());
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn sync_owner_tasks(slots: &SlotRegistry<Surface>, owner: &str) {
    super::set_active_tasks(owner, slots.count_for_owner(owner));
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn stop(route: &str) {
    SLOTS.with_borrow_mut(|slots| {
        if let Some(owner) = slots.stop_route(route) {
            sync_owner_tasks(slots, &owner);
        }
    });
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn stop(_route: &str) {}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn stop_owner(owner: &str) {
    SLOTS.with_borrow_mut(|slots| {
        if slots.stop_owner(owner) > 0 {
            sync_owner_tasks(slots, owner);
            super::record_log(owner, "Task engines stopped");
        }
    });
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn stop_owner(_owner: &str) {}

/// Reap any idle task/search engines that have been inactive for at least `timeout`,
/// plus any slots whose extension has been disabled.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn reap_idle_with(timeout: Duration) -> usize {
    let now = Instant::now();
    SLOTS.with_borrow_mut(|slots| {
        let mut reaped = slots.reap_disabled(is_session_disabled);
        let idle = slots.reap_idle_at(now, timeout);
        let count = reaped.len() + idle.len();
        let mut touched = HashSet::new();
        for (route, owner) in reaped.drain(..) {
            super::record_log(&owner, format!("Engine {route} stopped (extension disabled)"));
            touched.insert(owner);
        }
        for (route, owner) in idle {
            super::record_log(&owner, format!("Engine {route} stopped after idle timeout"));
            touched.insert(owner);
        }
        for owner in touched {
            sync_owner_tasks(slots, &owner);
        }
        count
    })
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn reap_idle_with(_timeout: Duration) -> usize {
    0
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn ensure_reaper() {
    if REAPER_ACTIVE.swap(true, Ordering::AcqRel) {
        return;
    }
    let (tx, rx) = async_channel::bounded(1);
    *REAPER_WAKE.lock().unwrap() = Some(tx);
    spawn(async move {
        struct ReaperGuard {
            released: bool,
        }
        impl Drop for ReaperGuard {
            fn drop(&mut self) {
                if !self.released {
                    *REAPER_WAKE.lock().unwrap() = None;
                    REAPER_ACTIVE.store(false, Ordering::Release);
                }
            }
        }
        let mut guard = ReaperGuard { released: false };
        loop {
            let (done_tx, done_rx) = async_channel::bounded::<()>(1);
            let done_tick = done_tx.clone();
            let timer_task = spawn(async move {
                timer(REAPER_INTERVAL).await;
                let _ = done_tick.try_send(());
            });
            let wake_rx = rx.clone();
            let wake_task = spawn(async move {
                let _ = wake_rx.recv().await;
                let _ = done_tx.try_send(());
            });
            let _ = done_rx.recv().await;
            timer_task.cancel();
            wake_task.cancel();
            let done = match run_on_main_thread(|| {
                let _ = reap_idle_with(IDLE_TIMEOUT);
                let empty = SLOTS.with_borrow(|slots| slots.is_empty());
                if empty {
                    *REAPER_WAKE.lock().unwrap() = None;
                    REAPER_ACTIVE.store(false, Ordering::Release);
                }
                empty
            })
            .await
            {
                Ok(true) => {
                    guard.released = true;
                    true
                }
                Ok(false) => false,
                Err(_) => true,
            };
            if done {
                break;
            }
        }
    });
}

pub(super) async fn await_reply(
    rx: async_channel::Receiver<Result<JsonValue, String>>,
    timeout: Duration,
) -> Result<JsonValue, String> {
    let deadline = rx.clone();
    let guard = spawn(async move {
        timer(timeout).await;
        deadline.close();
    });
    let response = rx.recv().await;
    guard.cancel();
    match response {
        Ok(answer) => answer,
        Err(_) => Err(format!(
            "Extension timed out after {}s",
            timeout.as_secs().max(1)
        )),
    }
}

fn validate(search: bool, result: JsonValue) -> Result<JsonValue, String> {
    if !search {
        return match result {
            JsonValue::Null => Ok(result),
            JsonValue::String(ref s) if s.len() <= 1024 => Ok(result),
            _ => Err("An action may return a short message".into()),
        };
    }
    let mut seen = HashSet::new();
    let rows = result.as_array().ok_or("Expected search results")?;
    let mut output = Vec::new();
    for row in rows.iter().take(10) {
        let id = row["id"]
            .as_str()
            .filter(|id| manifest::slug(id) && seen.insert(*id))
            .ok_or("Invalid search result ID")?;
        let field = |key: &str| {
            row[key]
                .as_str()
                .filter(|s| !s.trim().is_empty() && s.len() <= 256)
                .ok_or("Invalid search result text")
        };
        output.push(json!({"id": id, "title": field("title")?, "value": field("value")?}));
    }
    Ok(JsonValue::Array(output))
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) async fn invoke(route: String, query: String) -> Result<JsonValue, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let (kind, path) = route.split_once(':').ok_or("Invalid task")?;
    let (owner, id) = path.split_once('/').ok_or("Invalid task ID")?;
    let search = kind == "search";
    if !matches!(kind, "action" | "background" | "search")
        || !manifest::slug(owner)
        || !manifest::slug(id)
        || query.len() > 256
    {
        return Err("Invalid extension request".into());
    }
    super::record_call(owner);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let key = route.clone();
    let owner_name = owner.to_owned();
    run_on_main_thread(move || {
        SLOTS.with_borrow_mut(|slots| slots.begin(&key, &owner_name, search, seq, Instant::now()))
    })
    .await
    .map_err(|e| e.to_string())??;
    ensure_reaper();
    let result = run(&route, owner, id, kind, seq, query)
        .await
        .and_then(|v| validate(search, v));
    let message = result.as_ref().err().cloned();
    let owner_name = owner.to_owned();
    let failed = message.is_some();
    run_on_main_thread(move || {
        SLOTS.with_borrow_mut(|slots| {
            if slots.finish(&route, seq, failed, Instant::now()) {
                sync_owner_tasks(slots, &owner_name);
                let mut map = STATUS.lock().unwrap();
                let entry = map.entry(owner_name).or_default();
                entry.error = message.clone();
                if let Some(ref msg) = message {
                    entry.push_log(format!("{route}: {msg}"));
                }
            }
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    result
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) async fn invoke(_route: String, _query: String) -> Result<JsonValue, String> {
    Err("Extension task runtime is not supported on this platform".into())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
async fn run(
    route: &str,
    owner: &str,
    id: &str,
    kind: &str,
    seq: u64,
    query: String,
) -> Result<JsonValue, String> {
    let timeout = timeout_for_kind(kind);
    let (name, id, kind_owned) = (owner.to_owned(), id.to_owned(), kind.to_owned());
    let program = crate::worker(move || {
        let (sources, access, bundled_trusted, surface_meta) =
            manifest::source(&manifest::root()?, &name, &id, &kind_owned)?;
        let mut program = runtime::compile_surface(&sources, &access, &surface_meta)?;
        program["task"] = true.into();
        program["bundled"] = bundled_trusted.into();
        program["revision"] = status(&name).revision.into();
        Ok(program)
    })
    .await?;
    let (tx, rx) = async_channel::bounded(1);
    let (key, name) = (route.to_owned(), owner.to_owned());
    run_on_main_thread(move || {
        SLOTS.with_borrow_mut(|slots| {
            let slot = slots
                .get_mut(&key)
                .filter(|s| s.seq == seq && !is_session_disabled(&name))
                .ok_or("Task superseded")?;
            if slot.engine.as_ref().is_none_or(|(old, _)| old != &program) {
                let mut surface = Surface::new_task();
                let bundled_trusted = program["bundled"].as_bool().unwrap_or(false);
                surface.load(
                    &name,
                    runtime::access_of(&program),
                    bundled_trusted,
                    None,
                    runtime::bundle(&name, &program).ok_or("Invalid task bundle")?,
                    false,
                );
                slot.engine = Some((program, surface));
            }
            let host = slot.engine.as_ref().unwrap().1.host();
            sync_owner_tasks(slots, &name);
            host.handle("bip.answer", move |mut call| {
                let mut data = call.take_data();
                if data["seq"] == seq && !call.sender().is_closed() {
                    let answer = match data["error"].as_str() {
                        Some(error) => Err(error.chars().take(512).collect::<String>()),
                        None => Ok(data["result"].take()),
                    };
                    let _ = tx.try_send(answer);
                }
                call.resolve(JsonValue::Null);
            });
            host.send("bip.invoke", json!({"query": query, "seq": seq}))
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    await_reply(rx, timeout).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_suggestions_are_text_not_actions() {
        let hit = json!({"id":"hit", "title":"One", "value":"1", "actions":["run"], "target":"system:lock"});
        assert_eq!(
            validate(true, json!([hit])).unwrap(),
            json!([{"id":"hit", "title":"One", "value":"1"}])
        );
        assert!(validate(true, json!([hit, hit])).is_err());
        assert!(
            validate(
                true,
                json!([{"id":"app:fake", "title":"Fake", "value":"1"}])
            )
            .is_err()
        );
        assert!(validate(false, json!([hit])).is_err());
    }
}
