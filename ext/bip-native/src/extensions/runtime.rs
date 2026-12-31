//! Compile only the checked in-memory graph. No filesystem loader runs in JS.

use super::{EXTENSION_HEAP_LIMIT_MB, manifest, modules::Module};
use async_channel::{Receiver, Sender};
use bip_core::{
    api::Event,
    extensions::{self, Access},
    store::StateDb,
};
use bip_platform::{
    Native, commands::Commands, pasteboard::Pasteboard, processes::LocalSocket,
};
use cap_std::{ambient_authority, fs::Dir};
use nsh_core::{
    JsonValue,
    access::{Capabilities, HostPattern},
    element::Registry,
};
use nsh_engine::{Bundle, Chunk, HostCall, HostChannel, HostSender, Limits, Policy};
use serde::Deserialize;
use serde_json::json;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    io::Read,
    path::Path,
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const API: &str = include_str!("../../../../packages/api/index.tsx");
const THEME: &str = include_str!("../../../../theme.json");

/// Maximum synchronous JS call budget and host `bip.invoke` reply timeout (2s).
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// Maximum size of a single file read/written through `bip.fs` (256 KiB).
const FS_MAX_FILE_BYTES: usize = 256 * 1024;
/// Maximum total files in one extension's private `bip.fs` directory.
const FS_MAX_FILES: usize = 256;
/// Maximum total bytes across one extension's private `bip.fs` directory (8 MiB).
const FS_MAX_TOTAL_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum UTF-8 bytes accepted by `bip.clipboard.writeText` (1 MiB).
const CLIPBOARD_MAX_BYTES: usize = 1024 * 1024;
/// Maximum serialized JSON bytes for a single `bip.state` value (64 KiB).
const STATE_MAX_VALUE_BYTES: usize = 64 * 1024;
/// Concurrent worker threads per `HostChannel` so `Promise.all` runs in parallel.
const WORKER_POOL_SIZE: usize = 4;
/// Bounded pending request queue per `HostChannel`.
const WORKER_QUEUE_CAPACITY: usize = 16;

#[derive(Clone, Copy, Debug)]
pub(super) struct FsLimits {
    pub max_file_bytes: usize,
    pub max_files: usize,
    pub max_total_bytes: u64,
}

const DEFAULT_FS_LIMITS: FsLimits = FsLimits {
    max_file_bytes: FS_MAX_FILE_BYTES,
    max_files: FS_MAX_FILES,
    max_total_bytes: FS_MAX_TOTAL_BYTES,
};

/// Permission-free host API methods served directly by `bip-native`.
pub(super) const HOST_BASE_METHODS: &[&str] = &[
    "bip.fs.read_text",
    "bip.fs.write_text",
    "bip.fs.remove",
    "bip.fs.list",
    "bip.launcher.toast",
    "bip.launcher.hud",
    "bip.launcher.close",
    "bip.launcher.push_view",
    "bip.launcher.set_card_actions",
    "bip.hotkeys.list",
    "bip.audio.snapshot",
    "bip.audio.set_app_volume",
    "bip.audio.set_app_muted",
];

/// Privileged host API methods gated by `[access].clipboard = true`.
pub(super) const CLIPBOARD_METHODS: &[&str] = &[
    "bip.clipboard.read_text",
    "bip.clipboard.write_text",
];

/// VM resource limits applied to every embedded extension engine:
/// - `memory_bytes`: 256 MiB QuickJS heap ceiling (enforced natively by NSH/QuickJS)
/// - `call_budget`: 2 s per JS call / event / timer / microtask drain
/// - `load_budget`: 10 s bundle evaluation budget
/// - `stack_bytes`: 4 MiB interpreter stack (turns deep recursion into `RangeError`)
/// - `max_op_values` / `max_canvas_ops` / `max_nodes`: NSH Rust-side memory caps
///
/// Host-side caps complement these VM limits: 2 s `bip.invoke` reply timeout,
/// 30 s idle task shutdown, 16-request bounded concurrent worker pool (4 workers),
/// 64 KiB × 64 state keys, 64 KiB × 64 SQLite storage keys,
/// 256 KiB / 256 files / 8 MiB `bip.fs` quota, and a 50-entry log ring buffer.
pub(super) fn extension_limits() -> Limits {
    Limits {
        memory_bytes: (EXTENSION_HEAP_LIMIT_MB as usize) << 20,
        call_budget: CALL_TIMEOUT,
        ..Limits::default()
    }
}

/// `@bip/api` only re-exports core controls (Button, Input, Slider, Switch).
/// Registries share their tables on clone, including across guest engines.
pub(super) fn guest_ui_sets() -> Vec<Registry> {
    static BASE: LazyLock<Registry> = LazyLock::new(|| {
        nsh_base::registry_of([nsh_base::parts::core as nsh_base::parts::Part])
    });
    vec![BASE.clone()]
}

pub(super) fn merged_theme_json() -> String {
    let Some(k) = crate::kernel_if_initialized() else {
        return THEME.to_owned();
    };
    let overrides = k.theme_overrides();
    if overrides.is_empty() {
        return THEME.to_owned();
    }
    bip_core::config::merge_theme(THEME, &overrides)
        .and_then(|value| serde_json::to_string(&value).map_err(|e| e.to_string()))
        .unwrap_or_else(|_| THEME.to_owned())
}

fn default_island_tile() -> &'static str {
    static TILE: OnceLock<String> = OnceLock::new();
    TILE.get_or_init(|| {
        serde_json::from_str::<JsonValue>(THEME)
            .ok()
            .and_then(|v| {
                v["cssVars"]["dark"]["island-tile"]
                    .as_str()
                    .or_else(|| v["cssVars"]["dark"]["card"].as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_default()
    })
}

/// Produce a forced-dark island theme JSON so island tiles always render on the
/// dark blackout palette even when macOS is in Light Mode.
pub(super) fn island_theme_from(base_json: &str) -> String {
    let Ok(mut root) = serde_json::from_str::<JsonValue>(base_json) else {
        return base_json.to_owned();
    };
    if let Some(vars) = root.get_mut("cssVars").and_then(JsonValue::as_object_mut)
        && let Some(mut dark) = vars.get("dark").and_then(JsonValue::as_object).cloned()
    {
        let tile = dark
            .get("island-tile")
            .and_then(JsonValue::as_str)
            .or_else(|| dark.get("card").and_then(JsonValue::as_str))
            .map(str::to_owned)
            .unwrap_or_else(|| default_island_tile().to_owned());
        dark.insert("background".into(), JsonValue::String(tile.clone()));
        dark.insert("card".into(), JsonValue::String(tile));
        vars.insert("dark".into(), JsonValue::Object(dark.clone()));
        vars.insert("light".into(), JsonValue::Object(dark));
    }
    serde_json::to_string(&root).unwrap_or_else(|_| base_json.to_owned())
}

pub(super) fn island_theme_json() -> String {
    island_theme_from(&merged_theme_json())
}

/// Use the watcher's snapshot for both the native view and the JS bootstrap.
/// Tasks and standalone bundles have no watcher.
pub(super) fn program_theme(program: &JsonValue) -> Cow<'_, str> {
    match program["theme"].as_str() {
        Some(theme) => Cow::Borrowed(theme),
        None if program["surface"]["kind"] == "island" => Cow::Owned(island_theme_json()),
        None => Cow::Owned(merged_theme_json()),
    }
}

pub(super) fn compile_surface(
    sources: &[Module],
    access: &Access,
    surface: &manifest::SurfaceMeta,
) -> Result<JsonValue, String> {
    let mut chunks = Vec::with_capacity(sources.len());
    for Module { path, source } in sources {
        let js =
            nsh_bundler::compile_module(path, source, &[]).map_err(|e| format!("{path}: {e}"))?;
        chunks.push(js);
    }
    static API_CODE: OnceLock<Result<String, String>> = OnceLock::new();
    let api = API_CODE.get_or_init(|| nsh_bundler::compile_module("index.tsx", API, &[]));
    Ok(json!({
        "chunks": chunks,
        "api": api.as_ref().map_err(Clone::clone)?,
        "access": access,
        "surface": {
            "kind": surface.kind,
            "size": surface.size,
        },
    }))
}

#[cfg(test)]
pub(super) fn compile(sources: &[Module], access: &Access) -> Result<JsonValue, String> {
    compile_surface(sources, access, &manifest::SurfaceMeta::view())
}

pub(super) fn access_of(program: &JsonValue) -> Access {
    serde_json::from_value(program["access"].clone()).unwrap_or_default()
}

pub(super) fn bundle(name: &str, program: &JsonValue) -> Option<Bundle> {
    let access = access_of(program);
    let mut grants = Capabilities::default();
    grants.host = vec!["bip.subscribe".into(), "bip.set".into()];
    if program["task"] == true {
        grants.host.push("bip.answer".into());
    }
    grants
        .host
        .extend(extensions::BASE_METHODS.iter().map(|s| (*s).into()));
    grants
        .host
        .extend(HOST_BASE_METHODS.iter().map(|s| (*s).into()));
    if !access.exec.is_empty() {
        grants.host.push("bip.exec".into());
    }
    if access.secrets {
        grants.host.extend([
            "bip.secrets.get".into(),
            "bip.secrets.set".into(),
            "bip.secrets.remove".into(),
        ]);
    }
    if access.clipboard {
        // Keep NSH's native Clipboard capability OFF; clipboard flows through Bip's host gate.
        grants
            .host
            .extend(CLIPBOARD_METHODS.iter().map(|s| (*s).into()));
    }
    if !access.net.is_empty() {
        let patterns: Vec<HostPattern> = access
            .net
            .iter()
            .map(|h| HostPattern::new(h).ok())
            .collect::<Option<Vec<_>>>()?;
        grants.network.hosts = patterns;
    }
    let surface = match program.get("surface") {
        Some(v) if v.is_object() => v.clone(),
        _ => json!({ "kind": "view", "size": "full" }),
    };
    let theme_json = program_theme(program);
    let surface_json = serde_json::to_string(&surface).ok()?;
    // Put theme + __bipSurface in a separate preceding chunk so ESM evaluates it
    // synchronously BEFORE @bip/module/0 (and its @bip/api import) runs.
    let bootstrap = format!(
        "import {{ setTheme }} from 'nsh'; import theme from '@bip/theme'; setTheme(theme); globalThis.__bipSurface = {surface_json};"
    );
    let mut chunks = vec![
        Chunk::source("@bip/theme", format!("export default {theme_json};")),
        Chunk::source("@bip/bootstrap", bootstrap),
        Chunk::source("@bip/api", program["api"].as_str()?.into()),
    ];
    for (id, code) in program["chunks"].as_array()?.iter().enumerate() {
        chunks.push(Chunk::source(
            format!("@bip/module/{id}"),
            code.as_str()?.into(),
        ));
    }
    let app_id = crate::kernel_if_initialized()
        .map(|k| extensions::secret_service_for(&k.data, name))
        .or_else(|| {
            Native
                .data_dir()
                .ok()
                .map(|data| extensions::secret_service_for(&data, name))
        })
        .unwrap_or_else(|| format!("com.frixaco.bip.ext.{name}"));
    Some(
        Bundle::source("import '@bip/bootstrap'; import '@bip/module/0';".into())
            .with_chunks(chunks)
            .with_app_id(Some(&app_id))
            .with_policy(Policy {
                harden: true,
                declared: Some(grants.clone()),
                granted: Some(grants),
            }),
    )
}

#[derive(Default)]
struct State {
    values: serde_json::Map<String, JsonValue>,
    listeners: Vec<HostSender>,
}

static STATES: Mutex<BTreeMap<String, State>> = Mutex::new(BTreeMap::new());
static LAUNCHER_SUBSCRIBERS: Mutex<Vec<Sender<JsonValue>>> = Mutex::new(Vec::new());
static FS_OWNER_LOCKS: Mutex<BTreeMap<String, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());

fn fs_owner_lock(owner: &str) -> Arc<Mutex<()>> {
    let mut map = crate::lock_mutex(&FS_OWNER_LOCKS);
    map.entry(owner.to_owned())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

pub(super) fn clear_state(scope: &str) {
    crate::lock_mutex(&STATES).remove(scope);
    let mut fs_locks = crate::lock_mutex(&FS_OWNER_LOCKS);
    if fs_locks
        .get(scope)
        .is_some_and(|lock| Arc::strong_count(lock) == 1)
    {
        fs_locks.remove(scope);
    }
}

pub(super) fn broadcast_settings(owner: &str, settings: JsonValue) {
    let listeners: Vec<HostSender> = {
        let mut states = crate::lock_mutex(&STATES);
        let Some(state) = states.get_mut(owner) else {
            return;
        };
        state.listeners.retain(|sender| !sender.is_closed());
        state.listeners.clone()
    };
    let mut any_dead = false;
    for sender in &listeners {
        if sender.send("bip.settings", settings.clone()) != Ok(true) {
            any_dead = true;
        }
    }
    if any_dead {
        let mut states = crate::lock_mutex(&STATES);
        if let Some(state) = states.get_mut(owner) {
            state.listeners.retain(|sender| !sender.is_closed());
        }
    }
}

pub(super) fn subscribe_launcher() -> Receiver<JsonValue> {
    let (tx, rx) = async_channel::bounded(64);
    let mut subs = crate::lock_mutex(&LAUNCHER_SUBSCRIBERS);
    subs.retain(|s| !s.is_closed());
    subs.push(tx);
    rx
}

fn emit_launcher_event(event: JsonValue) {
    let targets: Vec<Sender<JsonValue>> = {
        let mut subs = crate::lock_mutex(&LAUNCHER_SUBSCRIBERS);
        subs.retain(|tx| !tx.is_closed());
        subs.clone()
    };
    for tx in targets {
        let _ = tx.try_send(event.clone());
    }
}

// AppView reuses a channel across loads. A late call from the outgoing VM
// must not run against the next guest's newly installed handlers.
fn available(scope: &str, call: &HostCall) -> bool {
    !call.sender().is_closed() && manifest::slug(scope) && !super::is_session_disabled(scope)
}

type GuestCall = Box<dyn Fn(&str, &str, JsonValue) -> Result<JsonValue, String> + Send + Sync>;

// NSH delivers calls on the engine thread. Start a bounded concurrent pool
// on first use so `Promise.all` calls run in parallel; replacing the handlers
// drops the sender and retires all workers cleanly.
fn worker(scope: String, run: Arc<GuestCall>) -> Result<Sender<HostCall>, String> {
    let (tx, rx) = async_channel::bounded::<HostCall>(WORKER_QUEUE_CAPACITY);
    for idx in 0..WORKER_POOL_SIZE {
        let rx = rx.clone();
        let scope = scope.clone();
        let run = run.clone();
        std::thread::Builder::new()
            .name(format!("bip-ext-{idx}"))
            .spawn(move || {
                while let Ok(mut call) = rx.recv_blocking() {
                    if !available(&scope, &call) {
                        call.reject("Extension unavailable");
                        continue;
                    }
                    super::record_call(&scope);
                    let method = call.name().to_owned();
                    let args = call.take_data();
                    let result = run(&scope, &method, args);
                    if let Err(ref error) = result {
                        super::record_log(&scope, format!("{method}: {error}"));
                    }
                    call.reply(result);
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(tx)
}

pub(super) fn check_access_in(
    db: &StateDb,
    platform: &impl Commands,
    owner: &str,
    access: &Access,
    bundled_trusted: bool,
) -> Result<(), String> {
    if access.is_empty() {
        return Ok(());
    }
    let state = extensions::get_state(db, owner)?;
    let db_source = state.as_ref().and_then(|(_, s)| s.as_deref());
    if bundled_trusted {
        // Pure-bundled extensions are signed with Bip.app; auto-approve only if
        // not explicitly revoked (`bundled:revoked` or disabled without a grant).
        if !extensions::is_approved(db, platform, owner, access)? {
            let explicitly_revoked =
                db_source == Some("bundled:revoked") || matches!(state, Some((false, _)));
            if explicitly_revoked {
                return Err("Extension permissions have been revoked".into());
            }
            extensions::approve(db, platform, owner, access)?;
            if db_source.is_none() {
                extensions::set_source(db, owner, Some("bundled"))?;
            }
        }
    } else if matches!(db_source, Some("bundled") | Some("bundled:revoked"))
        || !extensions::is_approved(db, platform, owner, access)?
    {
        return Err("Extension permissions have not been approved".into());
    }
    Ok(())
}

pub(super) fn connect(
    channel: &HostChannel,
    name: &str,
    access: Access,
    bundled_trusted: bool,
    widget_route: Option<String>,
) {
    connect_with_settings(
        channel,
        name,
        |owner| {
            crate::kernel()
                .ok()
                .and_then(|k| extensions::list_settings(&k.state_db, owner).ok())
                .map(|m| json!(m))
                .unwrap_or_else(|| json!({}))
        },
        move |owner, method, args| {
            let k = crate::kernel()?;
            check_access_in(&k.state_db, &k.platform, owner, &access, bundled_trusted)?;
            if method.starts_with("bip.fs.") {
                return fs_call(&k.data, owner, method, args);
            }
            if method.starts_with("bip.clipboard.") {
                return clipboard_call_with(
                    &access,
                    method,
                    args,
                    || Ok(read_plain_text(&k.platform)),
                    |text| k.write_text(text, false).map(|_| ()),
                );
            }
            if method.starts_with("bip.launcher.") {
                return launcher_call_with(owner, widget_route.as_deref(), method, args, |route| {
                    let is_view = crate::read_rwlock(&k.catalog)
                        .find(&route)
                        .is_some_and(|row| row.actions.first() == Some(&"view"));
                    if !is_view {
                        return Err("Unknown extension view command".into());
                    }
                    k.emit(Event::Run {
                        id: route,
                        args: vec![],
                    });
                    Ok(())
                });
            }
            if method == "bip.hotkeys.list" {
                let bindings = crate::read_rwlock(&k.catalog).bindings();
                return hotkeys_call(&bindings, args);
            }
            if method.starts_with("bip.audio.") {
                return audio_call_with(method, args, |action, id, value| {
                    k.audio_action(action, id, value)
                });
            }
            let result = extensions::call(k, owner, &access, method, args);
            if result.is_ok() && matches!(method, "bip.secrets.set" | "bip.secrets.remove") {
                manifest::invalidate_secret_cache(owner, None);
            }
            result
        },
    );
}

fn read_plain_text(platform: &impl Pasteboard) -> Option<String> {
    let items = platform.read(CLIPBOARD_MAX_BYTES)?;
    for item in items {
        for (ty, bytes) in item {
            if matches!(
                ty.as_str(),
                "public.utf8-plain-text" | "public.plain-text" | "UTF8_STRING" | "text/plain"
            ) && let Ok(text) = String::from_utf8(bytes)
            {
                return Some(text);
            }
        }
    }
    None
}

// --- Sandboxed bip.fs (<data>/extensions/<owner>/files/) ---

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FsPathArg {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FsWriteArg {
    path: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FsListArg {
    #[serde(default)]
    path: Option<String>,
}

fn validate_rel_path(path: &str) -> Result<Vec<&str>, String> {
    if path.is_empty() || path.len() > 512 {
        return Err("Expected a non-empty relative path (max 512 chars)".into());
    }
    if path.starts_with(['/', '\\'])
        || path.contains('\\')
        || path.chars().any(char::is_control)
    {
        return Err("Path must be relative and use '/' separators".into());
    }
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() > 16
        || segments
            .iter()
            .any(|s| matches!(*s, "" | "." | "..") || s.trim().is_empty())
    {
        return Err("Path escapes extension sandbox".into());
    }
    Ok(segments)
}

fn reject_symlinks(dir: &Dir, segments: &[&str]) -> Result<(), String> {
    let mut prefix = String::new();
    for seg in segments {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(seg);
        match dir.symlink_metadata(&prefix) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err("Symlinks are not permitted in extension storage".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

fn open_or_create_subdir(parent: &Dir, name: &str, create: bool) -> Result<Option<Dir>, String> {
    match parent.symlink_metadata(name) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err("Extension storage path is invalid".into());
            }
            parent.open_dir(name).map(Some).map_err(|e| e.to_string())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
            match parent.create_dir(name) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.to_string()),
            }
            let meta = parent.symlink_metadata(name).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err("Extension storage path is invalid".into());
            }
            parent.open_dir(name).map(Some).map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn ensure_sandbox_dir(data_dir: &Path, owner: &str, create: bool) -> Result<Option<Dir>, String> {
    if !manifest::slug(owner) {
        return Err("Invalid extension name".into());
    }
    let root = match Dir::open_ambient_dir(data_dir, ambient_authority()) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
            std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
            Dir::open_ambient_dir(data_dir, ambient_authority()).map_err(|e| e.to_string())?
        }
        Err(e) => return Err(e.to_string()),
    };
    let Some(ext_root) = open_or_create_subdir(&root, "extensions", create)? else {
        return Ok(None);
    };
    let Some(owner_dir) = open_or_create_subdir(&ext_root, owner, create)? else {
        return Ok(None);
    };
    open_or_create_subdir(&owner_dir, "files", create)
}

fn count_sandbox_usage(dir: &Dir, depth: usize) -> Result<(usize, u64), String> {
    if depth > 16 {
        return Ok((0, 0));
    }
    let mut files = 0usize;
    let mut bytes = 0u64;
    for entry in dir.entries().map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            let sub = entry.open_dir().map_err(|e| e.to_string())?;
            let (sub_files, sub_bytes) = count_sandbox_usage(&sub, depth + 1)?;
            files = files.saturating_add(sub_files);
            bytes = bytes.saturating_add(sub_bytes);
        } else if ft.is_file() {
            let meta = entry.metadata().map_err(|e| e.to_string())?;
            files = files.saturating_add(1);
            bytes = bytes.saturating_add(meta.len());
        }
    }
    Ok((files, bytes))
}

pub(super) fn fs_call(
    data_dir: &Path,
    owner: &str,
    method: &str,
    args: JsonValue,
) -> Result<JsonValue, String> {
    fs_call_with_limits(data_dir, owner, method, args, DEFAULT_FS_LIMITS)
}

pub(super) fn fs_call_with_limits(
    data_dir: &Path,
    owner: &str,
    method: &str,
    args: JsonValue,
    limits: FsLimits,
) -> Result<JsonValue, String> {
    match method {
        "bip.fs.read_text" => {
            let FsPathArg { path } = serde_json::from_value(args).map_err(|e| e.to_string())?;
            let segments = validate_rel_path(&path)?;
            let Some(sandbox) = ensure_sandbox_dir(data_dir, owner, false)? else {
                return Err("File not found".into());
            };
            reject_symlinks(&sandbox, &segments)?;
            let meta = sandbox
                .symlink_metadata(&path)
                .map_err(|_| "File not found".to_string())?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err("Expected a regular file inside extension storage".into());
            }
            let mut text = String::new();
            sandbox
                .open(&path)
                .and_then(|f| {
                    f.take(limits.max_file_bytes as u64 + 1)
                        .read_to_string(&mut text)
                })
                .map_err(|e| e.to_string())?;
            if text.len() > limits.max_file_bytes {
                return Err("File exceeds 256 KiB".into());
            }
            Ok(JsonValue::String(text))
        }
        "bip.fs.write_text" => {
            let FsWriteArg { path, text } =
                serde_json::from_value(args).map_err(|e| e.to_string())?;
            let segments = validate_rel_path(&path)?;
            if text.len() > limits.max_file_bytes {
                return Err("File exceeds 256 KiB".into());
            }
            let owner_lock = fs_owner_lock(owner);
            let _guard = crate::lock_mutex(&owner_lock);
            let sandbox = ensure_sandbox_dir(data_dir, owner, true)?
                .ok_or("Extension storage unavailable")?;
            reject_symlinks(&sandbox, &segments)?;
            let existing_len = match sandbox.symlink_metadata(&path) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() || meta.is_dir() {
                        return Err("Cannot overwrite directory or symlink".into());
                    }
                    Some(meta.len())
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.to_string()),
            };
            let (file_count, total_bytes) = count_sandbox_usage(&sandbox, 0)?;
            if existing_len.is_none() && file_count >= limits.max_files {
                return Err(format!(
                    "Extension file limit ({} files) exceeded",
                    limits.max_files
                ));
            }
            let next_total = total_bytes
                .saturating_sub(existing_len.unwrap_or(0))
                .saturating_add(text.len() as u64);
            if next_total > limits.max_total_bytes {
                return Err("Extension storage quota (8 MiB) exceeded".into());
            }
            if segments.len() > 1 {
                let parent = segments[..segments.len() - 1].join("/");
                sandbox.create_dir_all(&parent).map_err(|e| e.to_string())?;
            }
            sandbox
                .write(&path, text.as_bytes())
                .map_err(|e| e.to_string())?;
            Ok(JsonValue::Null)
        }
        "bip.fs.remove" => {
            let FsPathArg { path } = serde_json::from_value(args).map_err(|e| e.to_string())?;
            let segments = validate_rel_path(&path)?;
            let owner_lock = fs_owner_lock(owner);
            let _guard = crate::lock_mutex(&owner_lock);
            let Some(sandbox) = ensure_sandbox_dir(data_dir, owner, false)? else {
                return Err("File not found".into());
            };
            reject_symlinks(&sandbox, &segments)?;
            let meta = sandbox
                .symlink_metadata(&path)
                .map_err(|_| "File not found".to_string())?;
            if meta.file_type().is_symlink() {
                return Err("Symlinks are not permitted in extension storage".into());
            }
            if meta.is_dir() {
                sandbox.remove_dir(&path).map_err(|e| e.to_string())?;
            } else {
                sandbox.remove_file(&path).map_err(|e| e.to_string())?;
            }
            Ok(JsonValue::Null)
        }
        "bip.fs.list" => {
            let FsListArg { path } = if args.is_null() {
                FsListArg { path: None }
            } else {
                serde_json::from_value(args).map_err(|e| e.to_string())?
            };
            let target_rel = path.as_deref().filter(|p| !p.is_empty() && *p != ".");
            let segments = match target_rel {
                Some(rel) => Some(validate_rel_path(rel)?),
                None => None,
            };
            let Some(sandbox) = ensure_sandbox_dir(data_dir, owner, false)? else {
                if target_rel.is_some() {
                    return Err("Directory not found".into());
                }
                return Ok(JsonValue::Array(vec![]));
            };
            let dir = match (target_rel, segments) {
                (Some(rel), Some(segs)) => {
                    reject_symlinks(&sandbox, &segs)?;
                    sandbox
                        .open_dir(rel)
                        .map_err(|_| "Directory not found".to_string())?
                }
                _ => sandbox,
            };
            let mut rows = Vec::new();
            for entry in dir.entries().map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                let ft = entry.file_type().map_err(|e| e.to_string())?;
                if ft.is_symlink() {
                    continue;
                }
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let kind = if ft.is_dir() { "dir" } else { "file" };
                rows.push((name, kind, size));
                if rows.len() >= limits.max_files {
                    break;
                }
            }
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            Ok(JsonValue::Array(
                rows.into_iter()
                    .map(|(name, kind, size)| json!({ "name": name, "kind": kind, "size": size }))
                    .collect(),
            ))
        }
        _ => Err("Unsupported filesystem operation".into()),
    }
}

// --- Gated bip.clipboard ---

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipboardWriteArg {
    text: String,
}

pub(super) fn clipboard_call_with(
    access: &Access,
    method: &str,
    args: JsonValue,
    read_fn: impl FnOnce() -> Result<Option<String>, String>,
    write_fn: impl FnOnce(String) -> Result<(), String>,
) -> Result<JsonValue, String> {
    if !access.clipboard {
        return Err("Extension is not permitted to access clipboard".into());
    }
    match method {
        "bip.clipboard.read_text" => {
            if !args.is_null() {
                return Err("Unexpected arguments for clipboard.readText".into());
            }
            Ok(match read_fn()? {
                Some(text) => JsonValue::String(text),
                None => JsonValue::Null,
            })
        }
        "bip.clipboard.write_text" => {
            let ClipboardWriteArg { text } =
                serde_json::from_value(args).map_err(|e| e.to_string())?;
            if text.len() > CLIPBOARD_MAX_BYTES {
                return Err("Clipboard text exceeds 1 MiB".into());
            }
            write_fn(text)?;
            Ok(JsonValue::Null)
        }
        _ => Err("Unsupported clipboard operation".into()),
    }
}

// --- bip.launcher ---

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToastArg {
    message: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HudArg {
    title: String,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PushViewArg {
    command: String,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct CardActionArg {
    id: String,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shortcut: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetCardActionsArg {
    actions: Vec<CardActionArg>,
}

fn valid_ui_text(text: &str, max_len: usize) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && text.len() <= max_len && !text.chars().any(char::is_control)
}

pub(super) fn launcher_call_with(
    owner: &str,
    widget_route: Option<&str>,
    method: &str,
    args: JsonValue,
    emit_run: impl FnOnce(String) -> Result<(), String>,
) -> Result<JsonValue, String> {
    match method {
        "bip.launcher.toast" => {
            let ToastArg { message } = serde_json::from_value(args).map_err(|e| e.to_string())?;
            if !valid_ui_text(&message, 256) {
                return Err("Toast message must be 1–256 printable characters".into());
            }
            super::record_log(owner, format!("toast: {message}"));
            emit_launcher_event(json!({
                "kind": "toast",
                "owner": owner,
                "message": message,
            }));
            Ok(JsonValue::Null)
        }
        "bip.launcher.hud" => {
            let HudArg { title, detail } =
                serde_json::from_value(args).map_err(|e| e.to_string())?;
            if !valid_ui_text(&title, 128) {
                return Err("HUD title must be 1–128 printable characters".into());
            }
            if let Some(ref d) = detail
                && !valid_ui_text(d, 256)
            {
                return Err("HUD detail must be 1–256 printable characters".into());
            }
            let summary = match &detail {
                Some(d) => format!("hud: {title} — {d}"),
                None => format!("hud: {title}"),
            };
            super::record_log(owner, summary);
            emit_launcher_event(json!({
                "kind": "hud",
                "owner": owner,
                "title": title,
                "detail": detail,
            }));
            Ok(JsonValue::Null)
        }
        "bip.launcher.close" => {
            if !args.is_null() {
                return Err("Unexpected arguments for launcher.close".into());
            }
            super::record_log(owner, "launcher.close");
            emit_launcher_event(json!({
                "kind": "close",
                "owner": owner,
            }));
            Ok(JsonValue::Null)
        }
        "bip.launcher.push_view" => {
            let PushViewArg { command } =
                serde_json::from_value(args).map_err(|e| e.to_string())?;
            let route = if let Some(rest) = command.strip_prefix("ext:") {
                let (ext_owner, cmd_id) = rest
                    .split_once('/')
                    .filter(|(o, c)| manifest::slug(o) && manifest::slug(c))
                    .ok_or("Invalid extension command")?;
                if ext_owner != owner {
                    return Err("Extensions may only push their own views".into());
                }
                format!("ext:{ext_owner}/{cmd_id}")
            } else if manifest::slug(&command) {
                format!("ext:{owner}/{command}")
            } else {
                return Err("Invalid extension command".into());
            };
            emit_run(route.clone())?;
            super::record_log(owner, format!("launcher.pushView: {route}"));
            emit_launcher_event(json!({
                "kind": "push-view",
                "owner": owner,
                "command": route,
            }));
            Ok(JsonValue::Null)
        }
        "bip.launcher.set_card_actions" => {
            let SetCardActionsArg { actions } =
                serde_json::from_value(args).map_err(|e| e.to_string())?;
            if actions.len() > 12 {
                return Err("At most 12 card actions are permitted".into());
            }
            let mut seen = std::collections::HashSet::new();
            for action in &actions {
                if !manifest::slug(&action.id) || !seen.insert(action.id.as_str()) {
                    return Err("Card action ids must be unique slugs".into());
                }
                if !valid_ui_text(&action.label, 64) {
                    return Err("Card action labels must be 1–64 printable characters".into());
                }
                if let Some(ref sc) = action.shortcut
                    && !valid_ui_text(sc, 32)
                {
                    return Err("Card action shortcuts must be 1–32 printable characters".into());
                }
            }
            emit_launcher_event(json!({
                "kind": "card-actions",
                "owner": owner,
                "widget": widget_route,
                "actions": actions,
            }));
            Ok(JsonValue::Null)
        }
        _ => Err("Unsupported launcher operation".into()),
    }
}

// --- bip.hotkeys ---

pub(super) fn hotkeys_call(
    bindings: &BTreeMap<String, String>,
    args: JsonValue,
) -> Result<JsonValue, String> {
    if !args.is_null() {
        return Err("Unexpected arguments for hotkeys.list".into());
    }
    Ok(JsonValue::Array(
        bindings
            .iter()
            .map(|(keys, command)| json!({ "keys": keys, "command": command }))
            .collect(),
    ))
}

// --- bip.audio ---

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AudioVolumeArg {
    id: String,
    percent: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AudioMuteArg {
    id: String,
    muted: bool,
}

pub(super) fn audio_call_with(
    method: &str,
    args: JsonValue,
    audio_fn: impl FnOnce(&str, &str, u16) -> Result<JsonValue, String>,
) -> Result<JsonValue, String> {
    match method {
        "bip.audio.snapshot" => {
            if !args.is_null() {
                return Err("Unexpected arguments for audio.snapshot".into());
            }
            audio_fn("snapshot", "", 0)
        }
        "bip.audio.set_app_volume" => {
            let AudioVolumeArg { id, percent } =
                serde_json::from_value(args).map_err(|e| e.to_string())?;
            if id.trim().is_empty()
                || id.len() > 128
                || id.chars().any(char::is_control)
                || percent > 200
            {
                return Err("Invalid audio app id or volume percent (0–200)".into());
            }
            audio_fn("app-volume", &id, percent)
        }
        "bip.audio.set_app_muted" => {
            let AudioMuteArg { id, muted } =
                serde_json::from_value(args).map_err(|e| e.to_string())?;
            if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
                return Err("Invalid audio app id".into());
            }
            audio_fn("app-mute", &id, u16::from(muted))
        }
        _ => Err("Unsupported audio operation".into()),
    }
}

#[cfg(test)]
pub(super) fn connect_with(
    channel: &HostChannel,
    name: &str,
    run: impl Fn(&str, &str, JsonValue) -> Result<JsonValue, String> + Send + Sync + 'static,
) {
    connect_with_settings(channel, name, |_| json!({}), run);
}

fn connect_with_settings(
    channel: &HostChannel,
    name: &str,
    initial_settings_fn: impl Fn(&str) -> JsonValue + Send + Sync + 'static,
    run: impl Fn(&str, &str, JsonValue) -> Result<JsonValue, String> + Send + Sync + 'static,
) {
    let run: Arc<GuestCall> = Arc::new(Box::new(run));
    let queue = Arc::new(OnceLock::new());
    for &method in extensions::METHODS
        .iter()
        .chain(HOST_BASE_METHODS.iter())
        .chain(CLIPBOARD_METHODS.iter())
    {
        let queue = queue.clone();
        let run = run.clone();
        let scope = name.to_owned();
        channel.handle(method, move |call| {
            if call.is_post() || !available(&scope, &call) {
                return call.reject("Extension unavailable");
            }
            let tx = match queue.get_or_init(|| worker(scope.clone(), run.clone())) {
                Ok(tx) => tx,
                Err(error) => return call.reject(error),
            };
            match tx.try_send(call) {
                Ok(()) => (),
                Err(async_channel::TrySendError::Full(call)) => {
                    call.reject("Too many pending extension requests")
                }
                Err(async_channel::TrySendError::Closed(call)) => {
                    call.reject("Extension worker unavailable")
                }
            }
        });
    }
    let scope = name.to_owned();
    let subscribed = AtomicBool::new(false);
    channel.handle("bip.subscribe", move |call| {
        if !available(&scope, &call) {
            return call.reject("Extension unavailable");
        }
        if !subscribed.swap(true, Ordering::Relaxed) {
            let initial_settings = initial_settings_fn(&scope);
            let sender = call.sender();
            let snapshot = {
                let mut states = crate::lock_mutex(&STATES);
                let state = states.entry(scope.clone()).or_default();
                state.listeners.retain(|listener| !listener.is_closed());
                state.listeners.push(sender.clone());
                JsonValue::Object(state.values.clone())
            };
            if sender.send("bip.state", snapshot) == Ok(true) {
                let _ = sender.send("bip.settings", initial_settings);
            } else {
                let mut states = crate::lock_mutex(&STATES);
                if let Some(state) = states.get_mut(&scope) {
                    state.listeners.retain(|listener| !listener.is_closed());
                }
            }
        }
        call.resolve(JsonValue::Null);
    });
    let scope = name.to_owned();
    channel.handle("bip.set", move |call| {
        if !available(&scope, &call) {
            return call.reject("Extension unavailable");
        }
        let Some(key) = call.data()["key"]
            .as_str()
            .filter(|key| manifest::slug(key))
        else {
            return call.reject("Invalid state key");
        };
        let value = &call.data()["value"];
        let encoded_len = match serde_json::to_string(value) {
            Ok(text) => text.len(),
            Err(_) => return call.reject("Invalid JSON state value"),
        };
        if encoded_len > STATE_MAX_VALUE_BYTES {
            return call.reject("State value exceeds 64 KiB");
        }
        let (listeners, snapshot) = {
            let mut states = crate::lock_mutex(&STATES);
            let state = states.entry(scope.clone()).or_default();
            if state.values.len() >= 64 && !state.values.contains_key(key) {
                return call.reject("Too many state keys");
            }
            state.values.insert(key.into(), value.clone());
            state.listeners.retain(|sender| !sender.is_closed());
            (
                state.listeners.clone(),
                JsonValue::Object(state.values.clone()),
            )
        };
        let mut any_dead = false;
        for sender in &listeners {
            if sender.send("bip.state", snapshot.clone()) != Ok(true) {
                any_dead = true;
            }
        }
        if any_dead {
            let mut states = crate::lock_mutex(&STATES);
            if let Some(state) = states.get_mut(&scope) {
                state.listeners.retain(|sender| !sender.is_closed());
            }
        }
        call.resolve(JsonValue::Null);
    });
}
