//! Dynamic Island state, file shelf, and display context.

use crate::{api::Event, kernel::Kernel, store::StateDb};
use bip_platform::{Platform, pasteboard::Pasteboard};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use url::Url;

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
    k.activities.dispatch(&clean, None)?;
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
    let player_front = !hidden
        && matches!(
            k.platform.frontmost_bundle_id().as_deref(),
            Some("com.apple.Music" | "com.spotify.client")
        );
    Ok(json!({
        "hidden": hidden,
        "playerFront": player_front,
        "haptics": current.island_haptics(),
        "limitWarning": current.island_limit_warning(),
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

// Store only references. Never recycle a removed row's id: a menu can
// outlive the item it was opened on, even across a second client's edits.
fn shelf(
    board: &impl Pasteboard,
    db: &StateDb,
    action: Shelf,
) -> Result<Value, Box<dyn std::error::Error>> {
    match action {
        Shelf::List {} => {
            let rows = db.with(|conn| {
                let mut stmt = conn.prepare_cached("SELECT id, path FROM shelf ORDER BY id DESC")?;
                let rows = stmt.query_map([], |r| {
                    let id: i64 = r.get(0)?;
                    let path: String = r.get(1)?;
                    let file = Path::new(&path);
                    let name = file.file_name().and_then(|s| s.to_str()).unwrap_or(&path);
                    Ok(json!({"id":id,"name":name,"path":path,"available":file.exists()}))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })?;
            return Ok(Value::Array(rows));
        }
        Shelf::Add { uris } => {
            let mut paths = Vec::with_capacity(uris.len());
            for uri in uris {
                let url = Url::parse(&uri)?;
                if url.scheme() != "file"
                    || url.query().is_some()
                    || url.fragment().is_some()
                    || url
                        .host_str()
                        .is_some_and(|h| !h.is_empty() && !h.eq_ignore_ascii_case("localhost"))
                {
                    return Err("Drop local files only".into());
                }
                let path = url.to_file_path().map_err(|_| "Invalid local file URL")?;
                let path = path
                    .to_str()
                    .filter(|p| !p.contains('\0'))
                    .ok_or("Invalid file path")?
                    .to_owned();
                paths.push(path);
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
            let uri = Url::from_file_path(path).map_err(|_| "Invalid file path")?;
            board.write(&[vec![(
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
    fn shelf_is_atomic_and_keeps_references_after_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a #b");
        std::fs::write(&file, b"example").unwrap();
        let uri = Url::from_file_path(&file).unwrap().to_string();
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
