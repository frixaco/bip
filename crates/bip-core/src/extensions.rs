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
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

macro_rules! define_methods {
    (base: [$($base:literal),* $(,)?], privileged: [$($priv:literal),* $(,)?]) => {
        /// Permission-free worker calls available to every enabled extension.
        pub const BASE_METHODS: &[&str] = &[$($base),*];

        /// Every worker method recognized by the extension host. Privileged methods
        /// (`bip.exec`, `bip.secrets.*`) are only granted in NSH capabilities AND
        /// accepted in the kernel when the manifest's `[access]` table is approved.
        pub const METHODS: &[&str] = &[$($base,)* $($priv),*];
    };
}

define_methods! {
    base: [
        "bip.storage.get",
        "bip.storage.set",
        "bip.storage.remove",
        "bip.settings.get",
        "bip.settings.list",
        "bip.open_url",
        "bip.apps.list",
        "bip.apps.frontmost",
        "bip.apps.launch",
        "bip.windows.list",
        "bip.windows.focus",
        "bip.power.hold",
        "bip.power.release",
        "bip.island.push",
        "bip.island.end",
    ],
    privileged: [
        "bip.exec",
        "bip.secrets.get",
        "bip.secrets.set",
        "bip.secrets.remove",
    ]
}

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
        for host in &self.net {
            if !valid_net_pattern(host) {
                return Err(format!("Invalid [access].net host `{host}`"));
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
            && !program.contains('\\')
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

pub fn get_state(db: &StateDb, owner: &str) -> Result<Option<(bool, Option<String>)>, String> {
    db.with(|conn| {
        conn.query_row(
            "SELECT enabled, source FROM ext_state WHERE owner=?",
            [owner],
            |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, Option<String>>(1)?)),
        )
        .optional()
    })
    .map_err(|e| e.to_string())
}

pub fn set_enabled(db: &StateDb, owner: &str, enabled: bool) -> Result<(), String> {
    if !valid_key(owner) {
        return Err("Invalid extension name".into());
    }
    db.with(|conn| {
        conn.execute(
            "INSERT INTO ext_state(owner, enabled, source) VALUES (?, ?, NULL) ON CONFLICT(owner) DO UPDATE SET enabled=excluded.enabled",
            params![owner, i64::from(enabled)],
        )
    })
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_source(db: &StateDb, owner: &str, source: Option<&str>) -> Result<(), String> {
    if !valid_key(owner) {
        return Err("Invalid extension name".into());
    }
    db.with(|conn| {
        conn.execute(
            "INSERT INTO ext_state(owner, enabled, source) VALUES (?, 1, ?) ON CONFLICT(owner) DO UPDATE SET source=excluded.source",
            params![owner, source],
        )
    })
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_state(db: &StateDb, owner: &str) -> Result<(), String> {
    db.with(|conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM ext_grants WHERE owner=?", [owner])?;
        tx.execute("DELETE FROM ext_state WHERE owner=?", [owner])?;
        tx.execute("DELETE FROM ext_settings WHERE owner=?", [owner])?;
        tx.execute("DELETE FROM ext_storage WHERE owner=?", [owner])?;
        tx.commit()
    })
    .map_err(|e| e.to_string())
}

pub fn get_setting(db: &StateDb, owner: &str, key: &str) -> Result<Option<Value>, String> {
    let text: Option<String> = db
        .with(|conn| {
            conn.query_row(
                "SELECT value FROM ext_settings WHERE owner=? AND key=?",
                [owner, key],
                |r| r.get(0),
            )
            .optional()
        })
        .map_err(|e| e.to_string())?;
    text.map(|raw| serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string()))
        .transpose()
}

pub fn list_settings(db: &StateDb, owner: &str) -> Result<BTreeMap<String, Value>, String> {
    let rows: Vec<(String, String)> = db
        .with(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT key, value FROM ext_settings WHERE owner=? ORDER BY key",
            )?;
            let iter = stmt.query_map([owner], |r| Ok((r.get(0)?, r.get(1)?)))?;
            iter.collect()
        })
        .map_err(|e| e.to_string())?;
    let mut map = BTreeMap::new();
    for (key, raw) in rows {
        let value = serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string())?;
        map.insert(key, value);
    }
    Ok(map)
}

pub fn set_setting(db: &StateDb, owner: &str, key: &str, value: &Value) -> Result<(), String> {
    if !valid_key(owner) {
        return Err("Invalid extension name".into());
    }
    if !valid_key(key) {
        return Err("Invalid setting key".into());
    }
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    if text.len() > 16 * 1024 {
        return Err("Setting value exceeds 16 KiB".into());
    }
    db.with(|conn| {
        conn.execute(
            "INSERT INTO ext_settings(owner, key, value) VALUES (?, ?, ?) ON CONFLICT(owner, key) DO UPDATE SET value=excluded.value",
            params![owner, key, text],
        )
    })
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn remove_setting(db: &StateDb, owner: &str, key: &str) -> Result<(), String> {
    db.with(|conn| {
        conn.execute(
            "DELETE FROM ext_settings WHERE owner=? AND key=?",
            [owner, key],
        )
    })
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
    until_stdout: Option<String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretWrite {
    key: String,
    value: String,
}

fn valid_net_pattern(entry: &str) -> bool {
    if entry.is_empty()
        || entry.len() > 256
        || entry.chars().any(|c| c.is_whitespace() || c.is_control())
        || entry.contains(['@', '/', '\\', '?', '#'])
    {
        return false;
    }
    if let Some(rest) = entry.strip_prefix('[') {
        let Some((v6, tail)) = rest.split_once(']') else {
            return false;
        };
        if v6.is_empty() || !v6.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.') {
            return false;
        }
        return tail.is_empty()
            || tail
                .strip_prefix(':')
                .is_some_and(|p| p.parse::<u16>().is_ok_and(|n| n > 0));
    }
    let (host_part, port) = match entry.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (entry, None),
    };
    if let Some(port) = port
        && !port.parse::<u16>().is_ok_and(|n| n > 0)
    {
        return false;
    }
    let host = host_part.strip_prefix("*.").unwrap_or(host_part);
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

fn production_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(local).join("bip"));
        }
        std::env::home_dir().map(|home| home.join("AppData").join("Local").join("bip"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::home_dir().map(|home| home.join("Library/Application Support/com.frixaco.bip"))
    }
}

/// Canonical Keychain / credential service name for an extension.
/// Production profiles use `com.frixaco.bip.ext.<owner>`, while dev/test/overridden
/// data directories are isolated under `com.frixaco.bip.dev.<hash8>.ext.<owner>`.
pub fn secret_service_for(data: &Path, owner: &str) -> String {
    let canonical = data.canonicalize().unwrap_or_else(|_| data.to_path_buf());
    let env_overridden = std::env::var_os("BIP_DATA_DIR").is_some_and(|v| !v.is_empty());
    if !env_overridden
        && let Some(prod) = production_data_dir()
    {
        let prod_canon = prod.canonicalize().unwrap_or(prod);
        if canonical == prod_canon {
            return format!("com.frixaco.bip.ext.{owner}");
        }
    }
    let hash = bip_platform::crypto::sha256_hex(canonical.to_string_lossy().as_bytes());
    format!("com.frixaco.bip.dev.{}.ext.{owner}", &hash[..8])
}

fn secret_call(
    platform: &impl Secrets,
    data: &Path,
    owner: &str,
    method: &str,
    args: Value,
) -> Result<Value, String> {
    let service = secret_service_for(data, owner);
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
        "bip.settings.get" => {
            let Key { key } = serde_json::from_value(args).map_err(|e| e.to_string())?;
            if !valid_key(&key) {
                return Err("Invalid setting key".into());
            }
            Ok(match get_setting(&k.state_db, owner, &key)? {
                Some(value) => json!({ "value": value }),
                None => Value::Null,
            })
        }
        "bip.settings.list" if args.is_null() => Ok(json!(list_settings(&k.state_db, owner)?)),
        "bip.open_url" => {
            let OpenUrl { url } = serde_json::from_value(args).map_err(|e| e.to_string())?;
            let valid = validate_open_url(&url)?;
            k.platform.open(valid, false)?;
            Ok(Value::Null)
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
            if req
                .until_stdout
                .as_ref()
                .is_some_and(|s| s.is_empty() || s.len() > 256 || s.chars().any(char::is_control))
            {
                return Err("Invalid until_stdout marker".into());
            }
            let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(15_000).clamp(100, 60_000));
            let env = json!(k.current_settings().env);
            let out = k.platform.exec(ExecSpec {
                program: &req.program,
                args: &req.args,
                env: &env,
                stdin: req.stdin.as_deref().map(str::as_bytes),
                until_stdout: req.until_stdout.as_deref(),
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
            secret_call(&k.platform, &k.data, owner, method, args)
        }
        "bip.apps.list" if args.is_null() => Ok(apps(k.platform.bundles(), k.platform.running())),
        "bip.apps.frontmost" if args.is_null() => Ok(json!(k.platform.frontmost_bundle_id())),
        "bip.apps.launch" => {
            let AppId { id } = serde_json::from_value(args).map_err(|e| e.to_string())?;
            if !known_app(&id, &k.platform.bundles(), &k.platform.running()) {
                return Err("Unknown application".into());
            }
            k.platform.app_action(&id, "open")?;
            Ok(Value::Null)
        }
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenUrl {
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppId {
    id: String,
}

fn validate_open_url(raw: &str) -> Result<&str, String> {
    if raw.is_empty() || raw.len() > 2048 || raw.chars().any(char::is_control) {
        return Err("Invalid URL".into());
    }
    let parsed = url::Url::parse(raw).map_err(|_| "Invalid URL")?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none_or(str::is_empty) {
        return Err("URL must use http or https with a host".into());
    }
    Ok(raw)
}

fn known_app(id: &str, installed: &[Bundle], running: &[Bundle]) -> bool {
    !id.is_empty()
        && installed
            .iter()
            .chain(running)
            .any(|app| !app.settings && app.id == id)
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
    crate::island::parse_sound(&args)?;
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
        raw.pragma_update(None, "user_version", 4).unwrap();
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
        let platform = bip_platform::Native;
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

    #[test]
    fn state_db_migrates_from_v2_to_v3_and_persists_state_and_settings() {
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
                 CREATE TABLE ext_grants(owner TEXT PRIMARY KEY, digest BLOB NOT NULL);
                 INSERT INTO ext_storage VALUES ('demo', 'k', '\"v2\"');
                 INSERT INTO ext_grants VALUES ('demo', X'0102');
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        }
        let db = StateDb::open(root.path()).unwrap();
        let version: i64 = db
            .with(|conn| conn.pragma_query_value(None, "user_version", |r| r.get(0)))
            .unwrap();
        assert_eq!(version, 3);
        assert_eq!(
            storage(&db, "demo", "bip.storage.get", json!({"key": "k"})).unwrap(),
            json!({"value": "v2"})
        );

        // ext_state helpers preserve orthogonal columns on conflict.
        assert_eq!(get_state(&db, "demo").unwrap(), None);
        set_source(&db, "demo", Some("bundled")).unwrap();
        assert_eq!(
            get_state(&db, "demo").unwrap(),
            Some((true, Some("bundled".into())))
        );
        set_enabled(&db, "demo", false).unwrap();
        assert_eq!(
            get_state(&db, "demo").unwrap(),
            Some((false, Some("bundled".into())))
        );
        set_source(&db, "demo", Some("https://example.com/ext")).unwrap();
        assert_eq!(
            get_state(&db, "demo").unwrap(),
            Some((false, Some("https://example.com/ext".into())))
        );
        set_source(&db, "demo", None).unwrap();
        assert_eq!(get_state(&db, "demo").unwrap(), Some((false, None)));

        // ext_settings helpers validate keys/size and scope per owner.
        assert_eq!(get_setting(&db, "demo", "interval").unwrap(), None);
        assert!(list_settings(&db, "demo").unwrap().is_empty());
        set_setting(&db, "demo", "interval", &json!(60)).unwrap();
        set_setting(&db, "demo", "empty", &Value::Null).unwrap();
        set_setting(&db, "other", "interval", &json!(10)).unwrap();
        assert_eq!(
            get_setting(&db, "demo", "interval").unwrap(),
            Some(json!(60))
        );
        assert_eq!(
            get_setting(&db, "demo", "empty").unwrap(),
            Some(Value::Null)
        );
        assert_eq!(
            json!(list_settings(&db, "demo").unwrap()),
            json!({"empty": null, "interval": 60})
        );
        assert!(set_setting(&db, "BadOwner", "k", &json!(1)).is_err());
        assert!(set_setting(&db, "demo", "bad/key", &json!(1)).is_err());
        assert!(set_setting(&db, "demo", "huge", &json!("x".repeat(16 * 1024))).is_err());
        remove_setting(&db, "demo", "empty").unwrap();
        assert_eq!(get_setting(&db, "demo", "empty").unwrap(), None);

        // delete_state wipes all four extension tables for owner only.
        delete_state(&db, "demo").unwrap();
        assert_eq!(get_state(&db, "demo").unwrap(), None);
        assert!(list_settings(&db, "demo").unwrap().is_empty());
        assert_eq!(
            storage(&db, "demo", "bip.storage.get", json!({"key": "k"})).unwrap(),
            Value::Null
        );
        let grant_count: i64 = db
            .with(|conn| {
                conn.query_row(
                    "SELECT count(*) FROM ext_grants WHERE owner='demo'",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(grant_count, 0);
        assert_eq!(
            get_setting(&db, "other", "interval").unwrap(),
            Some(json!(10))
        );
    }

    #[test]
    fn open_url_app_launch_and_island_sound_validation() {
        assert_eq!(
            validate_open_url("https://example.com/path?a=1#b").unwrap(),
            "https://example.com/path?a=1#b"
        );
        assert_eq!(
            validate_open_url("http://127.0.0.1:8080/").unwrap(),
            "http://127.0.0.1:8080/"
        );
        let long_url = format!("https://example.com/{}", "a".repeat(2040));
        for bad in [
            "",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "http://",
            "https://example.com/\nheader",
            &long_url,
        ] {
            assert!(validate_open_url(bad).is_err(), "expected error for {bad}");
        }

        let app = |id: &str, settings: bool| Bundle {
            id: id.into(),
            name: id.into(),
            path: "/fake".into(),
            settings,
            alternates: vec![],
            controls: vec![],
        };
        let installed = vec![app("com.example.app", false), app("com.apple.pane", true)];
        let running = vec![app("com.example.live", false)];
        assert!(known_app("com.example.app", &installed, &running));
        assert!(known_app("com.example.live", &installed, &running));
        assert!(!known_app("com.apple.pane", &installed, &running));
        assert!(!known_app("com.example.missing", &installed, &running));
        assert!(!known_app("", &installed, &running));

        let pushed = activity(
            "amp",
            "bip.island.push",
            json!({"id": "t1", "title": "Working", "sound": "attention"}),
        )
        .unwrap();
        assert_eq!(pushed["id"], "ext:amp/t1");
        assert_eq!(pushed["method"], "island.push");
        assert_eq!(pushed["sound"], "attention");

        let ended = activity(
            "amp",
            "bip.island.end",
            json!({"id": "t1", "title": "Done", "sound": "done"}),
        )
        .unwrap();
        assert_eq!(ended["sound"], "done");

        for bad_sound in [json!("beep"), json!(""), json!(123), json!(true)] {
            assert!(
                activity(
                    "amp",
                    "bip.island.push",
                    json!({"id": "t1", "title": "Bad", "sound": bad_sound}),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn host_call_handles_settings_open_url_launch_and_island_sound() {
        let dir = tempfile::tempdir().unwrap();
        let kernel = Kernel::open(
            bip_platform::Native,
            dir.path().join("config"),
            dir.path().join("data"),
        )
        .unwrap();
        let access = Access::default();

        set_setting(&kernel.state_db, "ai-usage", "provider", &json!("codex")).unwrap();
        assert_eq!(
            call(
                &kernel,
                "ai-usage",
                &access,
                "bip.settings.get",
                json!({"key": "provider"}),
            )
            .unwrap(),
            json!({"value": "codex"})
        );
        assert_eq!(
            call(
                &kernel,
                "ai-usage",
                &access,
                "bip.settings.get",
                json!({"key": "missing"}),
            )
            .unwrap(),
            Value::Null
        );
        assert!(
            call(
                &kernel,
                "ai-usage",
                &access,
                "bip.settings.get",
                json!({"key": "Bad Key"}),
            )
            .is_err()
        );
        assert_eq!(
            call(
                &kernel,
                "ai-usage",
                &access,
                "bip.settings.list",
                Value::Null,
            )
            .unwrap(),
            json!({"provider": "codex"})
        );
        assert!(
            call(
                &kernel,
                "ai-usage",
                &access,
                "bip.open_url",
                json!({"url": "file:///etc/hosts"}),
            )
            .is_err()
        );
        assert!(
            call(
                &kernel,
                "ai-usage",
                &access,
                "bip.apps.launch",
                json!({"id": "com.nonexistent.bip.test.app"}),
            )
            .is_err()
        );

        call(
            &kernel,
            "amp",
            &access,
            "bip.island.push",
            json!({"id": "t1", "title": "Need approval", "sound": "attention"}),
        )
        .unwrap();
        let list = crate::api::dispatch(&kernel, json!({"method": "island.list"})).unwrap();
        assert_eq!(list[0]["id"], "ext:amp/t1");
        assert_eq!(list[0]["title"], "Need approval");
        assert!(list[0].get("sound").is_none());

        assert!(
            call(
                &kernel,
                "amp",
                &access,
                "bip.island.end",
                json!({"id": "t1", "title": "Done", "sound": "nope"}),
            )
            .is_err()
        );
        call(
            &kernel,
            "amp",
            &access,
            "bip.island.end",
            json!({"id": "t1", "title": "Done", "sound": "done"}),
        )
        .unwrap();
    }

    #[test]
    fn access_validates_net_patterns_and_exec_rejects_backslashes() {
        let valid = Access {
            exec: vec!["codex".into()],
            net: vec![
                "api.anthropic.com".into(),
                "*.example.com".into(),
                "localhost:4199".into(),
                "[::1]:8080".into(),
            ],
            ..Access::default()
        };
        assert!(valid.validate().is_ok());
        assert!(valid.allows_exec("codex"));
        assert!(!valid.allows_exec(r"C:\Windows\codex.exe"));
        assert!(!valid.allows_exec(r"..\codex"));

        for bad_net in [
            "",
            "bad host",
            "user:pass@api.example.com",
            "https://api.example.com",
            "api.example.com/path",
            "api.example.com:0",
            "api.example.com:99999",
            "*.bad..host",
            "*",
            "host\nname",
        ] {
            let a = Access {
                net: vec![bad_net.into()],
                ..Access::default()
            };
            assert!(a.validate().is_err(), "expected invalid net: {bad_net:?}");
        }

        // Dev/test data dirs are isolated from the production Keychain service namespace.
        let tmp_a = tempfile::tempdir().unwrap();
        let tmp_b = tempfile::tempdir().unwrap();
        let svc_a = secret_service_for(tmp_a.path(), "amp");
        let svc_b = secret_service_for(tmp_b.path(), "amp");
        assert!(svc_a.starts_with("com.frixaco.bip.dev."));
        assert!(svc_a.ends_with(".ext.amp"));
        assert_ne!(svc_a, svc_b);
        assert_eq!(svc_a, secret_service_for(tmp_a.path(), "amp"));
    }
}
