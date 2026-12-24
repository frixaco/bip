//! An offscreen AppView shares the guest policy, never the shell's modules.
//! Search keeps its VM across keystrokes; one-shot entries release it on reply.
use super::{STATUS, manifest, runtime, status, surface::Surface};
use nsh_core::{JsonValue, prelude::*};
use serde_json::json;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

#[derive(Default)]
struct Slot {
    seq: u64,
    engine: Option<(JsonValue, Surface)>,
}

thread_local! {
    static SLOTS: RefCell<BTreeMap<String, Slot>> = const { RefCell::new(BTreeMap::new()) };
}

pub(super) fn stop(route: &str) {
    SLOTS.with_borrow_mut(|slots| {
        slots.remove(route);
    });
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

pub(super) async fn invoke(route: String, query: String) -> Result<JsonValue, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let (kind, path) = route.split_once(':').ok_or("Invalid task")?;
    let (owner, id) = path.split_once('/').ok_or("Invalid task ID")?;
    let search = kind == "search";
    if !matches!(kind, "action" | "background" | "search") || query.len() > 256 {
        return Err("Invalid extension request".into());
    }
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let key = route.clone();
    run_on_main_thread(move || {
        SLOTS.with_borrow_mut(|slots| {
            let slot = slots.entry(key).or_default();
            if !search && slot.seq != 0 {
                return Err("Task already running".to_string());
            }
            slot.seq = seq;
            Ok(())
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let result = run(&route, owner, id, kind, seq, query)
        .await
        .and_then(|v| validate(search, v));
    let message = result.as_ref().err().cloned();
    let owner = owner.to_owned();
    let expired = !search || message.is_some();
    run_on_main_thread(move || {
        SLOTS.with_borrow_mut(|slots| {
            if slots.get(&route).is_some_and(|slot| slot.seq == seq) {
                if expired {
                    slots.remove(&route);
                }
                STATUS.lock().unwrap().entry(owner).or_default().error = message;
            }
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    result
}

async fn run(
    route: &str,
    owner: &str,
    id: &str,
    kind: &str,
    seq: u64,
    query: String,
) -> Result<JsonValue, String> {
    let (name, id, kind) = (owner.to_owned(), id.to_owned(), kind.to_owned());
    let program = crate::worker(move || {
        let (sources, access) = manifest::source(&manifest::root()?, &name, &id, &kind)?;
        let mut program = runtime::compile(&sources, &access)?;
        program["task"] = true.into();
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
                .filter(|s| s.seq == seq && !status(&name).disabled)
                .ok_or("Task superseded")?;
            if slot.engine.as_ref().is_none_or(|(old, _)| old != &program) {
                let surface = Surface::new();
                surface.load(
                    &name,
                    runtime::access_of(&program),
                    runtime::bundle(&name, &program).ok_or("Invalid task bundle")?,
                );
                slot.engine = Some((program, surface));
            }
            let host = slot.engine.as_ref().unwrap().1.view.host();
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
            host.send("bip.invoke", json!({"query":query, "seq":seq}))
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let deadline = rx.clone();
    let timeout = spawn(async move {
        timer(Duration::from_secs(10)).await;
        deadline.close();
    });
    let response = rx.recv().await;
    timeout.cancel();
    response.map_err(|_| "Extension did not answer")?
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
