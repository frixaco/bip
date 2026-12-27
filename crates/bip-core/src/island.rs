//! Dynamic Island state, transient activities, file shelf, and display context.

use crate::{api::Event, kernel::Kernel, store::StateDb};
use bip_platform::{
    Platform,
    pasteboard::Pasteboard,
    util::{file_uri_to_path, path_to_file_uri},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize)]
pub struct Activity {
    pub id: String,
    pub title: String,
    pub progress: Option<f64>,
    pub when: Option<String>,
    pub finished: bool,
    #[serde(skip)]
    expires: Option<Instant>,
}

#[derive(Default)]
pub struct Island(Mutex<Vec<Activity>>);

#[derive(Deserialize)]
#[serde(tag = "method", deny_unknown_fields)]
enum Update {
    #[serde(rename = "island.push")]
    Push {
        id: String,
        title: String,
        progress: Option<f64>,
        when: Option<String>,
    },
    #[serde(rename = "island.end")]
    End { id: String, title: Option<String> },
    #[serde(rename = "island.list")]
    List {},
}

impl Island {
    /// The kernel supplies the frontmost bundle id, never the posting script.
    pub fn dispatch(&self, request: &Value, frontmost: Option<&str>) -> Result<Value, String> {
        self.dispatch_with_ttl(request, frontmost, Duration::from_secs(5))
    }

    pub fn dispatch_with_ttl(
        &self,
        request: &Value,
        frontmost: Option<&str>,
        finished_for: Duration,
    ) -> Result<Value, String> {
        self.at(request, frontmost, Instant::now(), finished_for)
    }

    fn at(
        &self,
        request: &Value,
        frontmost: Option<&str>,
        now: Instant,
        finished_for: Duration,
    ) -> Result<Value, String> {
        let update = Update::deserialize(request).map_err(|e| e.to_string())?;
        let mut rows = self.0.lock().map_err(|_| "Island unavailable")?;
        rows.retain(|row| row.expires.is_none_or(|t| t > now));
        let valid =
            |s: &str| !s.trim().is_empty() && s.len() <= 1024 && !s.contains(char::is_control);
        match update {
            Update::Push {
                id,
                title,
                progress,
                when,
            } => {
                if !valid(&id) || !valid(&title) || !when.as_deref().is_none_or(valid) {
                    return Err("Invalid island id, title or bundle id".into());
                }
                if progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
                    return Err("Progress must be between 0 and 1".into());
                }
                let previous = rows.iter().position(|r| r.id == id).map(|i| rows.remove(i));
                if rows.len() >= 128 {
                    return Err("Too many island activities".into());
                }
                let when = when.or_else(|| previous.filter(|r| !r.finished).and_then(|r| r.when));
                rows.insert(
                    0,
                    Activity {
                        id,
                        title,
                        progress,
                        when,
                        finished: false,
                        expires: None,
                    },
                );
            }
            Update::End { id, title } => {
                if !title.as_deref().is_none_or(valid) {
                    return Err("Invalid result title".into());
                }
                let i = rows
                    .iter()
                    .position(|r| r.id == id && !r.finished)
                    .ok_or("No such active island item")?;
                let mut row = rows.remove(i);
                if let Some(title) = title {
                    row.title = title;
                    row.progress = None;
                    row.finished = true;
                    row.expires = Some(now + finished_for);
                    rows.insert(0, row);
                }
            }
            Update::List {} => {
                let mut items: Vec<_> = rows.iter().collect();
                items.sort_by_key(|r| {
                    (
                        r.when.is_none() || r.when.as_deref() != frontmost,
                        r.progress.is_none(),
                    )
                });
                return Ok(json!(items));
            }
        }
        Ok(Value::Null)
    }
}

pub(crate) fn list<P: Platform>(k: &Kernel<P>, request: &Value) -> Result<Value, String> {
    let front = k.platform.frontmost_bundle_id();
    k.activities.dispatch(request, front.as_deref())
}

pub(crate) fn parse_sound(request: &Value) -> Result<Option<bool>, String> {
    match request.get("sound") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_str() {
            Some("attention") => Ok(Some(true)),
            Some("done") => Ok(Some(false)),
            _ => Err("Invalid island sound; expected \"done\" or \"attention\"".into()),
        },
    }
}

pub(crate) fn update<P: Platform>(k: &Kernel<P>, request: &Value) -> Result<(), String> {
    let sound = parse_sound(request)?;
    let mut clean = request.clone();
    if let Some(obj) = clean.as_object_mut() {
        obj.remove("sound");
    }
    let finished_for = k.current_settings().island_finished_for();
    k.activities.dispatch_with_ttl(&clean, None, finished_for)?;
    k.emit(Event::Island);
    if let Some(waiting) = sound {
        k.platform.agent_sound(waiting);
    }
    Ok(())
}

pub(crate) fn context<P: Platform>(k: &Kernel<P>, bounds: [f64; 4]) -> Result<Value, String> {
    if bounds[2] <= 0.0 || bounds[3] <= 0.0 {
        return Err("Invalid display bounds".into());
    }
    let current = k.current_settings();
    if !k.platform.capabilities().supports_island
        || !current.island_enabled()
        || !k.platform.interactive()
    {
        return Ok(Value::Null);
    }
    let hidden = current.island_hide_fullscreen() && k.platform.covered(bounds);
    let media_players = k.platform.default_media_players();
    let player_front = !hidden
        && k.platform.frontmost_bundle_id().as_deref().is_some_and(|id| {
            media_players
                .iter()
                .any(|p| p.eq_ignore_ascii_case(id))
        });
    Ok(json!({
        "hidden": hidden,
        "playerFront": player_front,
        "haptics": current.island_haptics(),
        "modules": current.island_modules(),
        "showAwake": current.island_show_awake(),
        "showServers": current.island_show_servers(),
        "showShelf": current.island_show_shelf(),
        "showMediaHud": current.island_show_media_hud(),
    }))
}

pub(crate) fn haptic<P: Platform>(k: &Kernel<P>, opening: bool) {
    let current = k.current_settings();
    if k.platform.capabilities().supports_island
        && current.island_enabled()
        && current.island_haptics()
        && k.platform.interactive()
    {
        k.platform.feedback(opening);
    }
}

#[derive(Deserialize)]
#[serde(tag = "method", deny_unknown_fields)]
enum Shelf {
    #[serde(rename = "shelf.list")]
    List {},
    #[serde(rename = "shelf.add")]
    Add { uris: Vec<String> },
    #[serde(rename = "shelf.remove")]
    Remove { id: i64 },
    #[serde(rename = "shelf.copy")]
    Copy { id: i64 },
}

pub(crate) fn shelf_dispatch<P: Platform>(k: &Kernel<P>, request: &Value) -> Result<Value, String> {
    let action = Shelf::deserialize(request).map_err(|e| e.to_string())?;
    let changed = matches!(action, Shelf::Add { .. } | Shelf::Remove { .. });
    let result = shelf(&k.platform, &k.state_db, action).map_err(|e| e.to_string())?;
    if changed {
        k.emit(Event::Island);
    }
    Ok(result)
}

fn parse_local_file_uri(uri: &str) -> Result<String, &'static str> {
    let rest = uri.strip_prefix("file://").ok_or("Drop local files only")?;
    if rest.contains(['?', '#']) {
        return Err("Drop local files only");
    }
    if !rest.starts_with('/') {
        let host = rest.split('/').next().unwrap_or("");
        if !host.eq_ignore_ascii_case("localhost") {
            return Err("Drop local files only");
        }
    }
    let path = file_uri_to_path(uri).ok_or("Invalid local file URL")?;
    path.to_str()
        .filter(|p| !p.contains('\0'))
        .map(str::to_owned)
        .ok_or("Invalid file path")
}

// Store only references. Never recycle a removed row's id: a menu can
// outlive the item it was opened on, even across a second client's edits.
fn shelf(
    board: &impl Pasteboard,
    db: &StateDb,
    action: Shelf,
) -> Result<Value, Box<dyn std::error::Error>> {
    match action {
        Shelf::List {} => {
            let stored: Vec<(i64, String)> = db.with(|conn| {
                let mut stmt = conn.prepare_cached("SELECT id, path FROM shelf ORDER BY id DESC")?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })?;
            // Check file existence outside the global StateDb lock so slow mounts cannot stall DB access.
            let rows = stored
                .into_iter()
                .map(|(id, path)| {
                    let file = Path::new(&path);
                    let name = file.file_name().and_then(|s| s.to_str()).unwrap_or(&path);
                    json!({"id": id, "name": name, "path": path, "available": file.exists()})
                })
                .collect();
            return Ok(Value::Array(rows));
        }
        Shelf::Add { uris } => {
            let mut paths = Vec::with_capacity(uris.len());
            for uri in uris {
                paths.push(parse_local_file_uri(&uri)?);
            }
            db.with(|conn| {
                let tx = conn.transaction()?;
                for path in &paths {
                    tx.execute("INSERT OR IGNORE INTO shelf(path) VALUES (?)", [path])?;
                }
                tx.commit()
            })?;
        }
        Shelf::Remove { id } => {
            db.with(|conn| conn.execute("DELETE FROM shelf WHERE id=?", [id]))?;
        }
        Shelf::Copy { id } => {
            let path: String = db.with(|conn| {
                conn.query_row("SELECT path FROM shelf WHERE id=?", [id], |r| r.get(0))
            })?;
            let uri = path_to_file_uri(Path::new(&path));
            board.write(&[vec![("public.file-url".into(), uri.into_bytes())]])?;
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_upserts_prioritizes_and_respects_finished_for_ttl() {
        let island = Island::default();
        let now = Instant::now();
        let ttl = Duration::from_secs(12);
        let send = |request| island.at(&request, None, now, ttl);
        let list = |app, seconds| {
            island
                .at(
                    &json!({"method":"island.list"}),
                    app,
                    now + Duration::from_secs(seconds),
                    ttl,
                )
                .unwrap()
        };
        send(json!({"method":"island.push", "id":"a", "title":"Build", "progress":0.1, "when":"demo"})).unwrap();
        send(json!({"method":"island.push", "id":"a", "title":"Build", "progress":0.4})).unwrap();
        assert!(
            send(json!({"method":"island.push", "id":"a", "title":"Bad", "progress":1.1})).is_err()
        );
        send(json!({"method":"island.push", "id":"b", "title":"Tests", "progress":0.2})).unwrap();
        assert_eq!(list(None, 0)[0]["id"], "b");
        assert_eq!(list(Some("demo"), 0)[0]["progress"], 0.4);
        send(json!({"method":"island.end", "id":"b"})).unwrap();
        send(json!({"method":"island.end", "id":"a", "title":"Passed"})).unwrap();
        assert_eq!(
            list(None, 11),
            json!([{"id":"a","title":"Passed","progress":null,"when":"demo","finished":true}])
        );
        assert_eq!(list(None, 12), json!([]));
    }

    #[test]
    fn shelf_is_atomic_and_keeps_references_after_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a #b");
        std::fs::write(&file, b"example").unwrap();
        let uri = path_to_file_uri(&file);
        let db = StateDb::open(dir.path()).unwrap();
        let send = |action| shelf(&bip_platform::Native, &db, action);
        for bad in [
            "https://example.test/",
            "file://remote/path",
            "file:///a%00b",
        ] {
            assert!(
                send(Shelf::Add {
                    uris: vec![uri.clone(), bad.into()]
                })
                .is_err()
            );
        }
        assert_eq!(send(Shelf::List {}).unwrap(), json!([]));
        send(Shelf::Add {
            uris: vec![uri.clone(), uri],
        })
        .unwrap();
        let rows = send(Shelf::List {}).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["name"], "a #b");
        assert_eq!(rows[0]["available"], true);
        std::fs::remove_file(file).unwrap();
        assert_eq!(send(Shelf::List {}).unwrap()[0]["available"], false);
        send(Shelf::Remove {
            id: rows[0]["id"].as_i64().unwrap(),
        })
        .unwrap();
        assert_eq!(send(Shelf::List {}).unwrap(), json!([]));
    }

    #[test]
    fn parse_sound_accepts_done_attention_and_rejects_other_values() {
        assert_eq!(parse_sound(&json!({"id": "a"})).unwrap(), None);
        assert_eq!(parse_sound(&json!({"id": "a", "sound": null})).unwrap(), None);
        assert_eq!(
            parse_sound(&json!({"id": "a", "sound": "done"})).unwrap(),
            Some(false)
        );
        assert_eq!(
            parse_sound(&json!({"id": "a", "sound": "attention"})).unwrap(),
            Some(true)
        );
        for bad in [json!(""), json!("glass"), json!(1), json!(false), json!([])] {
            assert!(parse_sound(&json!({"id": "a", "sound": bad})).is_err());
        }
    }
}
