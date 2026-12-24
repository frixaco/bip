//! Scoped guest calls. The embedding host supplies the authenticated
//! manifest name separately from the untrusted JSON argument.

use crate::{island, kernel::Kernel};
use bip_platform::{
    Accessibility, Bundle, Desktop, Mac, launcher::Launcher, pasteboard::Pasteboard,
    switcher::Switcher,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashSet, fs::OpenOptions, os::unix::fs::OpenOptionsExt, path::Path};

/// These are the only worker calls a guest can make. No generic kernel request.
pub const METHODS: &[&str] = &[
    "bip.storage.get",
    "bip.storage.set",
    "bip.storage.remove",
    "bip.apps.list",
    "bip.apps.frontmost",
    "bip.windows.list",
    "bip.windows.focus",
    "bip.power.hold",
    "bip.power.release",
    "bip.island.push",
    "bip.island.end",
];

/// Run on a worker, never the main thread or a guest's JS thread.
pub fn call(k: &Kernel, owner: &str, method: &str, args: Value) -> Result<Value, String> {
    if method.starts_with("bip.windows.")
        && k.catalog.read().unwrap().preferences["window_access"][owner] != true
    {
        return Err("Allow this extension in Bip Settings → App Switcher.".into());
    }
    match method {
        "bip.storage.get" | "bip.storage.set" | "bip.storage.remove" => {
            storage(&k.data, owner, method, args).map_err(|e| e.to_string())
        }
        "bip.apps.list" if args.is_null() => Ok(apps(Mac.bundles(), Mac.running())),
        "bip.apps.frontmost" if args.is_null() => Ok(json!(Mac.frontmost_bundle_id())),
        "bip.windows.list" if args.is_null() => windows(&json!({"method":"windows.list"})),
        "bip.windows.focus" if args.is_object() && args.get("method").is_none() => {
            let mut request = args;
            request["method"] = "windows.focus".into();
            windows(&request)
        }
        "bip.power.hold" | "bip.power.release" if args.is_null() => {
            k.power.extension(k, owner, method == "bip.power.hold")?;
            Ok(Value::Null)
        }
        "bip.island.push" | "bip.island.end" => island::dispatch(k, activity(owner, method, args)?),
        _ => Err("Unsupported extension call or arguments".into()),
    }
}

#[derive(Deserialize)]
#[serde(tag = "method", deny_unknown_fields)]
enum WindowRequest {
    #[serde(rename = "windows.list")]
    List {},
    #[serde(rename = "windows.focus")]
    Focus { id: std::num::NonZeroU32 },
}

fn window_request(request: &Value, full_access: bool) -> Result<WindowRequest, String> {
    if !full_access {
        return Err("Windows require Accessibility access to the entire Mac".into());
    }
    WindowRequest::deserialize(request).map_err(|e| e.to_string())
}

/// Shared by the socket and guest worker. A grant can change while a guest runs.
pub fn windows(request: &Value) -> Result<Value, String> {
    match window_request(request, Mac.full_access())? {
        WindowRequest::List {} => Mac.windows(),
        WindowRequest::Focus { id } => Mac.focus_window(id.get()).map(|()| Value::Null),
    }
}

fn apps(installed: Vec<Bundle>, running: Vec<Bundle>) -> Value {
    let active: HashSet<_> = running.iter().map(|app| &app.id).collect();
    let mut seen = HashSet::new();
    Value::Array(
        installed
            .iter()
            .chain(&running)
            .filter(|app| !app.settings && seen.insert(&app.id))
            .map(|app| json!({"id":app.id, "name":app.name, "running":active.contains(&app.id)}))
            .collect(),
    )
}

// Reuse the island's validation, transitions and notification path. Never
// accept a kernel method, global activity id or owner from the guest.
fn activity(owner: &str, method: &str, mut args: Value) -> Result<Value, String> {
    let method = match method {
        "bip.island.push" => "island.push",
        "bip.island.end" => "island.end",
        _ => return Err("Unsupported island operation".into()),
    };
    let id = args["id"]
        .as_str()
        .filter(|id| valid_key(id))
        .ok_or("Invalid activity id")?;
    if args.get("method").is_some() {
        return Err("Unexpected method".into());
    }
    args["id"] = format!("ext:{owner}/{id}").into();
    args["method"] = method.into();
    Ok(args)
}

pub fn valid_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Write {
    key: String,
    value: Value,
}

fn storage(
    data: &Path,
    owner: &str,
    method: &str,
    args: Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    let (key, value) = match method {
        "bip.storage.set" => {
            let Write { key, value } = serde_json::from_value(args)?;
            let text = serde_json::to_string(&value)?;
            if text.len() > 64 * 1024 {
                return Err("Storage values may not exceed 64 KiB".into());
            }
            (key, Some(text))
        }
        "bip.storage.get" | "bip.storage.remove" => {
            (serde_json::from_value::<Key>(args)?.key, None)
        }
        _ => return Err("Unsupported storage operation".into()),
    };
    if !valid_key(&key) {
        return Err("Invalid storage key".into());
    }
    let path = data.join("extensions.sqlite");
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&path)?;
    let mut db = Connection::open(path)?;
    match db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? {
        0 => db.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS storage(owner TEXT NOT NULL, key TEXT NOT NULL,
                 value TEXT NOT NULL, PRIMARY KEY(owner,key)) WITHOUT ROWID;
             PRAGMA user_version=1;
             COMMIT;",
        )?,
        1 => (),
        _ => return Err("Unsupported extension storage schema".into()),
    }
    if let Some(text) = value {
        // Serialize the quota check with writes from the extension's other surfaces.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let others: i64 = tx.query_row(
            "SELECT count(*) FROM storage WHERE owner=? AND key<>?",
            [owner, &key],
            |r| r.get(0),
        )?;
        if others >= 64 {
            return Err("Too many storage keys".into());
        }
        tx.execute(
            "INSERT INTO storage VALUES (?,?,?) ON CONFLICT(owner,key) DO UPDATE SET value=excluded.value",
            params![owner, key, text],
        )?;
        tx.commit()?;
    } else if method == "bip.storage.remove" {
        db.execute("DELETE FROM storage WHERE owner=? AND key=?", [owner, &key])?;
    } else {
        let text: Option<String> = db
            .query_row(
                "SELECT value FROM storage WHERE owner=? AND key=?",
                [owner, &key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(text) = text {
            // A stored JSON null is different from an absent key.
            return Ok(json!({"value":serde_json::from_str::<Value>(&text)?}));
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Island;

    #[test]
    fn storage_survives_reopen_and_scopes_every_operation() {
        let root = tempfile::tempdir().unwrap();
        let send = |owner, method, args| storage(root.path(), owner, method, args);
        let read = |owner| send(owner, "bip.storage.get", json!({"key":"card"})).unwrap();
        let value = json!({"sizes":[2,4],"enabled":true});
        send(
            "one",
            "bip.storage.set",
            json!({"key":"card","value":value}),
        )
        .unwrap();
        assert_eq!(read("two"), Value::Null);
        send("two", "bip.storage.set", json!({"key":"card","value":null})).unwrap();
        assert_eq!(read("two"), json!({"value":null}));
        send("two", "bip.storage.remove", json!({"key":"card"})).unwrap();
        assert_eq!(read("two"), Value::Null);
        assert_eq!(read("one"), json!({"value":value}));
        assert!(
            send(
                "two",
                "bip.storage.get",
                json!({"key":"card","owner":"one"})
            )
            .is_err()
        );
        assert!(send("two", "bip.storage.set", json!({"key":"card"})).is_err());
        assert!(send("two", "bip.storage.remove", json!({"key":"../one/card"})).is_err());
        let db = Connection::open(root.path().join("extensions.sqlite")).unwrap();
        db.pragma_update(None, "user_version", 2).unwrap();
        assert!(send("one", "bip.storage.get", json!({"key":"card"})).is_err());
    }

    #[test]
    fn storage_bounds_are_per_owner_and_allow_replacing_a_full_key() {
        let root = tempfile::tempdir().unwrap();
        let write = |owner, key, value| {
            storage(
                root.path(),
                owner,
                "bip.storage.set",
                json!({"key":key,"value":value}),
            )
        };
        for i in 0..64 {
            write("one", i.to_string(), json!(i)).unwrap();
        }
        assert!(write("one", "extra".into(), json!(true)).is_err());
        write("two", "extra".into(), json!(true)).unwrap();
        write("one", "0".into(), json!(false)).unwrap();
        assert!(write("one", "0".into(), json!("a".repeat(65536))).is_err());
        assert_eq!(
            storage(root.path(), "one", "bip.storage.get", json!({"key":"0"})).unwrap(),
            json!({"value":false})
        );
    }

    #[test]
    fn island_updates_are_local_and_cannot_become_kernel_commands() {
        let island = Island::default();
        let send = |owner, method, args| island.dispatch(&activity(owner, method, args)?, None);
        let list = || {
            island
                .dispatch(&json!({"method":"island.list"}), None)
                .unwrap()
        };
        for owner in ["one", "two"] {
            send(
                owner,
                "bip.island.push",
                json!({"id":"job", "title":"Building", "progress":0.1}),
            )
            .unwrap();
        }
        send(
            "one",
            "bip.island.push",
            json!({"id":"job", "title":"Testing", "progress":0.8}),
        )
        .unwrap();
        assert_eq!(list()[0]["progress"], 0.8);
        for args in [
            json!({"id":"ext:one/job"}),
            json!({"id":"amp:job"}),
            json!({"id":"job", "method":"run"}),
            json!({"id":"job", "owner":"one"}),
        ] {
            assert!(send("two", "bip.island.end", args).is_err());
        }
        assert!(
            send(
                "one",
                "bip.island.push",
                json!({"id":"job", "title":"Bad", "progress":2})
            )
            .is_err()
        );
        send("one", "bip.island.end", json!({"id":"job", "title":"Done"})).unwrap();
        let rows = list();
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert_eq!(rows[0]["id"], "ext:two/job");
        assert_eq!(rows[0]["progress"], 0.1);
        assert_eq!(rows[1]["finished"], true);
        assert_eq!(rows[1]["title"], "Done");
        send("two", "bip.island.end", json!({"id":"job"})).unwrap();
        assert_eq!(list().as_array().unwrap().len(), 1);
    }

    #[test]
    fn window_requests_reject_invalid_ids_and_extra_authority() {
        let list = json!({"method":"windows.list"});
        let focus = json!({"method":"windows.focus", "id":42});
        assert!(window_request(&list, false).is_err());
        assert!(window_request(&focus, false).is_err());
        assert!(matches!(
            window_request(&list, true),
            Ok(WindowRequest::List {})
        ));
        assert!(
            matches!(window_request(&focus, true), Ok(WindowRequest::Focus { id }) if id.get() == 42)
        );
        for id in [
            json!(0),
            json!(-1),
            json!(1.5),
            json!(4294967296_u64),
            json!("1"),
            Value::Null,
        ] {
            assert!(window_request(&json!({"method":"windows.focus", "id":id}), true).is_err());
        }
        for request in [
            json!({"method":"windows.list", "id":1}),
            json!({"method":"windows.focus", "id":1, "granted":true}),
            json!({"method":"windows.focus"}),
            json!({"method":"run", "id":1}),
        ] {
            assert!(window_request(&request, true).is_err());
        }
    }

    #[test]
    fn app_list_omits_settings_paths_and_duplicates() {
        let app = |id: &str| Bundle {
            id: id.into(),
            name: id.into(),
            path: "/fake/path".into(),
            settings: id == "pane",
            alternates: vec!["alias".into()],
            controls: vec![],
        };
        let list = apps(
            vec![app("one"), app("two"), app("pane")],
            vec![app("two"), app("three")],
        );
        assert_eq!(
            list,
            json!([
                {"id":"one","name":"one","running":false},
                {"id":"two","name":"two","running":true},
                {"id":"three","name":"three","running":true},
            ])
        );
    }
}
