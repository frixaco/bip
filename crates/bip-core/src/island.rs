//! The native bridge and the local socket share this dispatcher. Commands
//! become UI events, never calls to `perform` or the script runner.
mod amp;

use crate::{Row, config, ipc, kernel::Kernel};
pub use amp::configure_agents;
use bip_platform::{Accessibility, Desktop, Mac, island::IslandDisplay, pasteboard::Pasteboard};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{LazyLock, Mutex},
};
use url::Url;

static ACTIVITIES: LazyLock<ipc::Island> = LazyLock::new(ipc::Island::default);

pub fn start(k: &'static Kernel) -> Result<(), String> {
    static LISTENER: Mutex<Option<ipc::SocketServer>> = Mutex::new(None);
    let mut listener = LISTENER.lock().map_err(|_| "Bip socket unavailable")?;
    if listener.is_none() {
        *listener = Some(ipc::serve(&Mac, &k.data, move |req| dispatch(k, req))?);
    }
    k.power.start(k)?;
    configure_agents(k)
}

#[derive(Deserialize)]
#[serde(tag = "method", deny_unknown_fields)]
enum Request {
    #[serde(rename = "run")]
    Run {
        id: String,
        #[serde(default)]
        args: Vec<String>,
    },
    #[serde(rename = "search")]
    Search { query: String },
    #[serde(rename = "ext.reload")]
    Reload { name: String },
    #[serde(rename = "config.check")]
    Check {},
    #[serde(rename = "config.schema")]
    Schema {},
    #[serde(rename = "accessibility.status")]
    Access {},
    #[serde(rename = "island.context")]
    Context { bounds: [f64; 4] },
    #[serde(rename = "island.haptic")]
    Haptic { opening: bool },
    #[serde(rename = "island.agent.open")]
    OpenAgent { id: String },
}

pub fn dispatch(k: &Kernel, request: Value) -> Result<Value, String> {
    let catalog = || k.catalog.read().map_err(|_| "Catalog unavailable");
    match request["method"].as_str() {
        Some("windows.list" | "windows.focus") => return crate::extensions::windows(&request),
        Some(method) if method.starts_with("power.") => return k.power.dispatch(k, request),
        Some("island.list") => {
            let front = Mac.frontmost_bundle_id();
            let mut list = ACTIVITIES.dispatch(&request, front.as_deref())?;
            if let Some(items) = list.as_array_mut() {
                amp::append(items, front.as_deref(), &catalog()?.preferences)?;
            }
            return Ok(list);
        }
        Some("island.push" | "island.end") => {
            if request["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("amp:"))
            {
                return Err("Reserved island activity id".into());
            }
            ACTIVITIES.dispatch(&request, None)?;
            k.notify("island");
        }
        Some("servers.list" | "servers.open" | "servers.stop") => {
            let names: Vec<String> = catalog()?.preferences["island"]["processes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect();
            return ipc::servers(&Mac, &names, &request);
        }
        Some("shelf.list" | "shelf.add" | "shelf.remove" | "shelf.copy") => {
            let action = Shelf::deserialize(&request).map_err(|e| e.to_string())?;
            let changed = matches!(action, Shelf::Add { .. } | Shelf::Remove { .. });
            let result = shelf(&k.data, action).map_err(|e| e.to_string())?;
            if changed {
                k.notify("island");
            }
            return Ok(result);
        }
        _ => match Request::deserialize(&request).map_err(|e| e.to_string())? {
            Request::Access {} => {
                let granted = Mac.full_access();
                return Ok(json!({
                    "granted": granted,
                    "settingsFront": granted && Mac.frontmost_bundle_id().as_deref() == Some("com.apple.systempreferences"),
                }));
            }
            Request::Context { bounds } => {
                if bounds[2] <= 0.0 || bounds[3] <= 0.0 {
                    return Err("Invalid display bounds".into());
                }
                let settings = catalog()?.preferences["island"].clone();
                if settings["enabled"] != true || !Mac.interactive() {
                    return Ok(Value::Null);
                }
                let hidden = settings["full_screen"] != "show" && Mac.covered(bounds);
                let player_front = !hidden
                    && matches!(
                        Mac.frontmost_bundle_id().as_deref(),
                        Some("com.apple.Music" | "com.spotify.client")
                    );
                return Ok(json!({
                    "hidden": hidden, "playerFront": player_front,
                    "haptics": settings["haptics"] != false,
                    "limitWarning": settings["limit_warning"].as_u64().unwrap_or(80),
                }));
            }
            Request::Haptic { opening } => {
                let enabled = {
                    let guard = catalog()?;
                    let settings = &guard.preferences["island"];
                    settings["enabled"] == true && settings["haptics"] != false
                };
                if enabled && Mac.interactive() {
                    Mac.feedback(opening);
                }
            }
            Request::OpenAgent { id } => {
                let url = amp::source(&id, &catalog()?.preferences)?;
                Mac.open(&url, false)?;
            }
            Request::Run { id, args } => {
                let catalog = catalog()?;
                k.notify(&command_event(&id, &args, |key| catalog.find(key))?);
            }
            Request::Search { query } => {
                let mut rows = k.search(&query);
                if let [row] = &mut rows[..]
                    && row.id == "translating"
                {
                    crate::translation::finish(row, &Mac);
                } else if rows.first().is_none_or(|r| r.group == "Results") {
                    let hidden = catalog()?.preferences["files"]["hidden"] == true;
                    rows.extend(k.files(&query, false, hidden)?);
                }
                return Ok(json!(rows));
            }
            Request::Reload { name } => {
                if !crate::extensions::valid_key(&name) {
                    return Err("Invalid extension name".into());
                }
                k.notify(&format!("reload:{name}"));
            }
            Request::Check {} => {
                catalog()?.config()?;
            }
            Request::Schema {} => return Ok(config::schema()),
        },
    }
    Ok(Value::Null)
}

fn command_event(
    id: &str,
    args: &[String],
    find: impl Fn(&str) -> Option<Row>,
) -> Result<String, String> {
    if id == "bip.toggle" && args.is_empty() {
        return Ok("key:bip.toggle".into());
    }
    let app = id.strip_prefix("app:");
    let row = find(app.unwrap_or(id)).ok_or("Unknown command")?;
    if app.is_some() && row.kind != "Application" {
        return Err("Unknown application".into());
    }
    if args.is_empty() {
        return Ok(format!("key:{id}"));
    }
    if row.kind != "Script"
        || args.len() > 3
        || args
            .iter()
            .any(|s| s.is_empty() || s.contains('\0') || s.len() > 128 * 1024)
    {
        return Err("Expected up to three nonempty script arguments".into());
    }
    Ok(format!("run:{}", json!({"id":id,"args":args})))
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

// Store only references. Never recycle a removed row's id: a menu can
// outlive the item it was opened on, even across a second client's edits.
fn shelf(data: &Path, action: Shelf) -> Result<Value, Box<dyn std::error::Error>> {
    let mut db = Connection::open(data.join("shelf.sqlite"))?;
    match db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? {
        0 => db.execute_batch(
            "CREATE TABLE IF NOT EXISTS shelf(id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT UNIQUE NOT NULL);
             PRAGMA user_version=1;",
        )?,
        1 => {}
        _ => return Err("Unsupported shelf version".into()),
    }
    match action {
        Shelf::List {} => {
            let mut stmt = db.prepare("SELECT id, path FROM shelf ORDER BY id DESC")?;
            let rows = stmt.query_map([], |r| {
                let id: i64 = r.get(0)?;
                let path: String = r.get(1)?;
                let file = Path::new(&path);
                let name = file.file_name().and_then(|s| s.to_str()).unwrap_or(&path);
                Ok(json!({"id":id,"name":name,"path":path,"available":file.exists()}))
            })?;
            return Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?));
        }
        Shelf::Add { uris } => {
            let tx = db.transaction()?;
            for uri in uris {
                let url = Url::parse(&uri)?;
                if url.scheme() != "file" || url.query().is_some() || url.fragment().is_some() {
                    return Err("Drop local files only".into());
                }
                let path = url.to_file_path().map_err(|_| "Invalid local file URL")?;
                let path = path
                    .to_str()
                    .filter(|p| !p.contains('\0'))
                    .ok_or("Invalid file path")?;
                tx.execute("INSERT OR IGNORE INTO shelf(path) VALUES (?)", [path])?;
            }
            tx.commit()?;
        }
        Shelf::Remove { id } => {
            db.execute("DELETE FROM shelf WHERE id=?", [id])?;
        }
        Shelf::Copy { id } => {
            let path: String =
                db.query_row("SELECT path FROM shelf WHERE id=?", [id], |r| r.get(0))?;
            let uri = Url::from_file_path(path).map_err(|_| "Invalid file path")?;
            Mac.write(&[vec![(
                "public.file-url".into(),
                uri.as_str().as_bytes().to_vec(),
            )]])?;
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_is_a_catalog_event_not_a_path_or_approval() {
        let event = |id: &str, args: &[String]| {
            command_event(id, args, |key| {
                Some(Row {
                    id: key.into(),
                    label: String::new(),
                    target: String::new(),
                    group: "Results",
                    kind: match key {
                        "org.demo" => "Application",
                        "cmd:test" => "Script",
                        _ => return None,
                    },
                    actions: vec![],
                })
            })
        };
        let args = ["$(example)\n\"".to_string()];
        let run = event("cmd:test", &args).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(run.strip_prefix("run:").unwrap()).unwrap(),
            json!({"id":"cmd:test","args":args})
        );
        assert_eq!(event("app:org.demo", &[]).unwrap(), "key:app:org.demo");
        assert_eq!(event("cmd:test", &[]).unwrap(), "key:cmd:test");
        assert!(event("app:cmd:test", &[]).is_err());
        assert!(event("org.demo", &args).is_err());
        assert!(event("/tmp/unknown", &[]).is_err());
        assert!(
            Request::deserialize(json!({"method":"run","id":"cmd:test","token":"no"})).is_err()
        );
    }

    #[test]
    fn shelf_is_atomic_and_keeps_references_after_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a #b");
        std::fs::write(&file, b"example").unwrap();
        let uri = Url::from_file_path(&file).unwrap().to_string();
        let send = |action| shelf(dir.path(), action);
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
}
