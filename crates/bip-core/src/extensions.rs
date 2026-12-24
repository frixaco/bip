//! Scoped guest calls. The embedding host supplies the authenticated
//! manifest name separately from the untrusted JSON argument.

use crate::{api, kernel::Kernel, store::StateDb};
use bip_platform::{
    Accessibility, Bundle, Platform,
    commands::{Commands, ExecSpec},
    secrets::Secrets,
    switcher::Switcher,
};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

/// Permission-free worker calls available to every enabled extension.
pub const BASE_METHODS: &[&str] = &[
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

/// Every worker method recognized by the extension host. Privileged methods
/// (`bip.exec`, `bip.secrets.*`) are only granted in NSH capabilities AND
/// accepted in the kernel when the manifest's `[access]` table is approved.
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
    "bip.exec",
    "bip.secrets.get",
    "bip.secrets.set",
    "bip.secrets.remove",
];

/// Declared `[access]` permissions in an extension manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    #[serde(default)]
    pub exec: Vec<String>,
    #[serde(default)]
    pub net: Vec<String>,
    #[serde(default)]
    pub secrets: bool,
    #[serde(default)]
    pub clipboard: bool,
    #[serde(default)]
    pub inherit_permissions: bool,
}

impl Access {
    pub fn is_empty(&self) -> bool {
        self.exec.is_empty()
            && self.net.is_empty()
            && !self.secrets
            && !self.clipboard
            && !self.inherit_permissions
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.exec.len() > 64 || self.net.len() > 64 {
            return Err("Too many entries in [access]".into());
        }
        for cmd in &self.exec {
            if cmd != "*"
                && (cmd.is_empty()
                    || cmd.len() > 128
                    || cmd.contains('/')
                    || cmd.contains('\\')
                    || cmd.bytes().any(|b| b.is_ascii_whitespace() || b == 0))
            {
                return Err(format!("Invalid [access].exec program `{cmd}`"));
            }
        }
        if self.inherit_permissions && self.exec.is_empty() {
            return Err("[access].inherit_permissions requires [access].exec".into());
        }
        Ok(())
    }

    pub fn allows_exec(&self, program: &str) -> bool {
        !program.is_empty()
            && !program.contains('/')
            && !program.contains('\0')
            && self.exec.iter().any(|entry| entry == "*" || entry == program)
    }

    /// Canonical serialized form used to hash and verify user consent.
    pub fn digest(&self, platform: &impl Commands) -> [u8; 32] {
        let mut exec = self.exec.clone();
        exec.sort();
        exec.dedup();
        let mut net: Vec<String> = self
            .net
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .collect();
        net.sort();
        net.dedup();
        let canonical = json!({
            "exec": exec,
            "net": net,
            "secrets": self.secrets,
            "clipboard": self.clipboard,
            "inherit_permissions": self.inherit_permissions,
        });
        platform.digest(canonical.to_string().as_bytes())
    }

    /// Human-readable permission summary shown in Manage Extensions.
    pub fn describe(&self) -> Vec<String> {
        let mut items = Vec::new();
        if !self.exec.is_empty() {
            items.push(if self.exec.iter().any(|e| e == "*") {
                "Run any program".into()
            } else {
                format!("Run programs: {}", self.exec.join(", "))
            });
        }
        if !self.net.is_empty() {
            items.push(format!("Network access: {}", self.net.join(", ")));
        }
        if self.secrets {
            items.push("Store secrets in Keychain".into());
        }
        if self.clipboard {
            items.push("Access clipboard history".into());
        }
        if self.inherit_permissions {
            items.push("Inherit Bip's macOS permissions".into());
        }
        items
    }
}

pub fn is_approved(
    db: &StateDb,
    platform: &impl Commands,
    owner: &str,
    access: &Access,
) -> Result<bool, String> {
    if access.is_empty() {
        return Ok(true);
    }
    let expected = access.digest(platform);
    let stored: Option<Vec<u8>> = db
        .with(|conn| {
            conn.query_row(
                "SELECT digest FROM ext_grants WHERE owner=?",
                [owner],
                |r| r.get(0),
            )
            .optional()
        })
        .map_err(|e| e.to_string())?;
    Ok(stored.as_deref() == Some(expected.as_slice()))
}

pub fn approve(
    db: &StateDb,
    platform: &impl Commands,
    owner: &str,
    access: &Access,
) -> Result<(), String> {
    if !valid_key(owner) {
        return Err("Invalid extension name".into());
    }
    access.validate()?;
    let digest = access.digest(platform);
    db.with(|conn| {
        conn.execute(
            "INSERT INTO ext_grants(owner, digest) VALUES (?, ?) ON CONFLICT(owner) DO UPDATE SET digest=excluded.digest",
            params![owner, digest.as_slice()],
        )
    })
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn revoke(db: &StateDb, owner: &str) -> Result<(), String> {
    db.with(|conn| conn.execute("DELETE FROM ext_grants WHERE owner=?", [owner]))
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExecRequest {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    stdin: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretWrite {
    key: String,
    value: String,
}

fn secret_service(owner: &str) -> String {
    format!("com.frixaco.bip.ext.{owner}")
}

fn secret_call(
    platform: &impl Secrets,
    owner: &str,
    method: &str,
    args: Value,
) -> Result<Value, String> {
    let service = secret_service(owner);
    match method {
        "bip.secrets.get" => {
            let Key { key } = serde_json::from_value(args).map_err(|e| e.to_string())?;
            if !valid_key(&key) {
                return Err("Invalid secret key".into());
            }
            Ok(match platform.secret_get(&service, &key)? {
                Some(value) => json!({ "value": value }),
                None => Value::Null,
            })
        }
        "bip.secrets.set" => {
            let SecretWrite { key, value } =
                serde_json::from_value(args).map_err(|e| e.to_string())?;
            if !valid_key(&key) {
                return Err("Invalid secret key".into());
            }
            if value.len() > 16 * 1024 {
                return Err("Secret exceeds 16 KiB".into());
            }
            platform.secret_set(&service, &key, &value)?;
            Ok(Value::Null)
        }
        "bip.secrets.remove" => {
            let Key { key } = serde_json::from_value(args).map_err(|e| e.to_string())?;
            if !valid_key(&key) {
                return Err("Invalid secret key".into());
            }
            platform.secret_delete(&service, &key)?;
            Ok(Value::Null)
        }
        _ => Err("Unsupported secret operation".into()),
    }
}

/// Run on a worker, never the main thread or a guest's JS thread.
pub fn call<P: Platform>(
    k: &Kernel<P>,
    owner: &str,
    access: &Access,
    method: &str,
    args: Value,
) -> Result<Value, String> {
    if !access.is_empty() && !is_approved(&k.state_db, &k.platform, owner, access)? {
        return Err("Extension permissions have not been approved".into());
    }
    if method.starts_with("bip.windows.") && !k.current_settings().window_access_allowed(owner) {
        return Err("Allow this extension in Bip Settings → App Switcher.".into());
    }
    match method {
        "bip.storage.get" | "bip.storage.set" | "bip.storage.remove" => {
            storage(&k.state_db, owner, method, args).map_err(|e| e.to_string())
        }
        "bip.exec" => {
            let req: ExecRequest = serde_json::from_value(args).map_err(|e| e.to_string())?;
            if !access.allows_exec(&req.program) {
                return Err(format!(
                    "Extension is not permitted to run `{}`",
                    req.program
                ));
            }
            if req.args.len() > 64 {
                return Err("Too many arguments".into());
            }
            if req.stdin.as_ref().is_some_and(|s| s.len() > 1024 * 1024) {
                return Err("Stdin exceeds 1 MiB".into());
            }
            let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(15_000).clamp(100, 60_000));
            let env = json!(k.current_settings().env);
            let out = k.platform.exec(ExecSpec {
                program: &req.program,
                args: &req.args,
                env: &env,
                stdin: req.stdin.as_deref().map(str::as_bytes),
                inherit_permissions: access.inherit_permissions,
                timeout,
            })?;
            Ok(json!({
                "status": out.status,
                "stdout": out.stdout,
                "stderr": out.stderr,
            }))
        }
        "bip.secrets.get" | "bip.secrets.set" | "bip.secrets.remove" => {
            if !access.secrets {
                return Err("Extension is not permitted to access Keychain secrets".into());
            }
            secret_call(&k.platform, owner, method, args)
        }
        "bip.apps.list" if args.is_null() => Ok(apps(k.platform.bundles(), k.platform.running())),
        "bip.apps.frontmost" if args.is_null() => Ok(json!(k.platform.frontmost_bundle_id())),
        "bip.windows.list" if args.is_null() => {
            windows(&k.platform, &json!({"method":"windows.list"}))
        }
        "bip.windows.focus" if args.is_object() && args.get("method").is_none() => {
            let mut request = args;
            request["method"] = "windows.focus".into();
            windows(&k.platform, &request)
        }
        "bip.power.hold" | "bip.power.release" if args.is_null() => {
            k.power.extension(k, owner, method == "bip.power.hold")?;
            Ok(Value::Null)
        }
        "bip.island.push" | "bip.island.end" => api::dispatch(k, activity(owner, method, args)?),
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
pub fn windows(platform: &(impl Accessibility + Switcher), request: &Value) -> Result<Value, String> {
    match window_request(request, platform.full_access())? {
        WindowRequest::List {} => platform.windows(),
        WindowRequest::Focus { id } => platform.focus_window(id.get()).map(|()| Value::Null),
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
    db: &StateDb,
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
    if let Some(text) = value {
        // Serialize the quota check with writes from the extension's other surfaces.
        let full = db.with(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let others: i64 = tx.query_row(
                "SELECT count(*) FROM ext_storage WHERE owner=? AND key<>?",
                [owner, &key],
                |r| r.get(0),
            )?;
            if others >= 64 {
                return Ok(true);
            }
            tx.execute(
                "INSERT INTO ext_storage VALUES (?,?,?) ON CONFLICT(owner,key) DO UPDATE SET value=excluded.value",
                params![owner, key, text],
            )?;
            tx.commit()?;
            Ok(false)
        })?;
        if full {
            return Err("Too many storage keys".into());
        }
    } else if method == "bip.storage.remove" {
        db.with(|conn| {
            conn.execute(
                "DELETE FROM ext_storage WHERE owner=? AND key=?",
                [owner, &key],
            )
        })?;
    } else {
        let text: Option<String> = db.with(|conn| {
            conn.query_row(
                "SELECT value FROM ext_storage WHERE owner=? AND key=?",
                [owner, &key],
                |r| r.get(0),
            )
            .optional()
        })?;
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
        let db = StateDb::open(root.path()).unwrap();
        let send = |owner, method, args| storage(&db, owner, method, args);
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
        drop(db);
        let raw = rusqlite::Connection::open(root.path().join(crate::store::STATE_DB_FILE)).unwrap();
        raw.pragma_update(None, "user_version", 3).unwrap();
        assert!(StateDb::open(root.path()).is_err());
    }

    #[test]
    fn state_db_migrates_from_v1_to_v2_and_tracks_access_grants() {
        let root = tempfile::tempdir().unwrap();
        let db_path = root.path().join(crate::store::STATE_DB_FILE);
        {
            let raw = rusqlite::Connection::open(&db_path).unwrap();
            raw.execute_batch(
                "CREATE TABLE usage(id TEXT PRIMARY KEY, count INTEGER NOT NULL, last INTEGER NOT NULL);
                 CREATE TABLE picks(query TEXT PRIMARY KEY, id TEXT NOT NULL);
                 CREATE TABLE emoji(symbol TEXT PRIMARY KEY, pin INTEGER, keywords TEXT NOT NULL DEFAULT '');
                 CREATE TABLE shelf(id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT UNIQUE NOT NULL);
                 CREATE TABLE script_grants(path TEXT PRIMARY KEY, hash BLOB NOT NULL);
                 CREATE TABLE link_grants(invocation BLOB PRIMARY KEY);
                 CREATE TABLE ext_storage(owner TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(owner, key)) WITHOUT ROWID;
                 INSERT INTO ext_storage VALUES ('demo', 'k', '\"kept\"');
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let db = StateDb::open(root.path()).unwrap();
        assert_eq!(
            storage(&db, "demo", "bip.storage.get", json!({"key": "k"})).unwrap(),
            json!({"value": "kept"})
        );
        let platform = bip_platform::Mac;
        let empty = Access::default();
        assert!(is_approved(&db, &platform, "ai-usage", &empty).unwrap());

        let access = Access {
            exec: vec!["codex".into(), "agy".into()],
            net: vec!["api.example.com".into()],
            secrets: true,
            ..Access::default()
        };
        assert!(!is_approved(&db, &platform, "ai-usage", &access).unwrap());
        assert!(access.allows_exec("codex"));
        assert!(!access.allows_exec("rm"));
        assert!(!access.allows_exec("/usr/bin/codex"));

        approve(&db, &platform, "ai-usage", &access).unwrap();
        assert!(is_approved(&db, &platform, "ai-usage", &access).unwrap());

        // Changing requested permissions invalidates the previous grant.
        let expanded = Access {
            exec: vec!["codex".into(), "agy".into(), "amp".into()],
            ..access.clone()
        };
        assert!(!is_approved(&db, &platform, "ai-usage", &expanded).unwrap());

        revoke(&db, "ai-usage").unwrap();
        assert!(!is_approved(&db, &platform, "ai-usage", &access).unwrap());
    }

    #[test]
    fn storage_bounds_are_per_owner_and_allow_replacing_a_full_key() {
        let root = tempfile::tempdir().unwrap();
        let db = StateDb::open(root.path()).unwrap();
        let write = |owner, key, value| {
            storage(
                &db,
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
            storage(&db, "one", "bip.storage.get", json!({"key":"0"})).unwrap(),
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
