//! A view command is resolved by id in Rust. Only this shell component can
//! deliver a compiled program to the AppKit component; TSX never passes code.

mod manifest;
mod modules;
mod runtime;
#[cfg(target_os = "macos")]
mod surface;
#[cfg(target_os = "windows")]
#[path = "extensions/surface_win.rs"]
mod surface;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod surface_common;
mod tasks;
#[cfg(test)]
mod tests;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) use surface::register;

use bip_platform::secrets::Secrets;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use nsh_core::{JsonValue, prelude::*};
use serde_json::json;
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Default QuickJS heap ceiling per embedded extension engine (256 MiB).
pub(crate) const EXTENSION_HEAP_LIMIT_MB: u32 = 256;
/// Maximum number of runtime log/error lines retained per extension.
pub(crate) const MAX_LOG_ENTRIES: usize = 50;

/// A manifest contribution, available before an engine starts.
#[derive(Clone, Debug, JsObject)]
pub struct ExtensionCommand {
    /// Stable route: ext:<name>/<command>.
    pub id: String,
    /// Launcher label.
    pub title: String,
    /// Runs without mounting a command view.
    pub action: bool,
}

/// Widget metadata declared in `[[widget]]`.
#[derive(Clone, Default, Debug, JsObject)]
pub struct ExtensionWidgetInfo {
    /// Full route: `<ext>/<widget_id>`.
    pub id: String,
    /// Display title.
    pub title: String,
    /// Declared surfaces (`"launcher"`, `"island"`).
    pub surfaces: Vec<String>,
    /// Preferred launcher grid column span (`3|4|6|8|9|12`, default `6`).
    pub launcher_span: u32,
    /// Preferred island tile width (`"half"` or `"full"`, default `"half"`).
    pub island_size: String,
}

/// Setting definition and current value declared in `[[setting]]`.
#[derive(Clone, Default, Debug, JsObject)]
pub struct ExtensionSettingInfo {
    /// Setting slug key.
    pub key: String,
    /// Display label.
    pub title: String,
    /// `"bool" | "string" | "choice" | "secret"`.
    pub kind: String,
    /// Optional helper description.
    pub description: Option<String>,
    /// Valid options for `"choice"` settings.
    pub options: Vec<String>,
    /// Optional input placeholder.
    pub placeholder: Option<String>,
    /// Declared default value (`Null` for secrets or when omitted).
    pub default_value: JsonValue,
    /// Current effective value (`Null` for secrets; raw secrets are never returned).
    pub value: JsonValue,
    /// Whether a `"secret"` setting currently has a stored Keychain value.
    pub has_secret: bool,
}

/// Static verification and compile check result for an extension folder.
#[derive(Clone, Default, Debug, JsObject)]
pub struct ExtensionVerifyResult {
    pub ok: bool,
    pub name: Option<String>,
    pub title: Option<String>,
    pub permissions: Vec<String>,
    pub entries: u32,
    pub error: Option<String>,
}

/// One row of Manage Extensions, including invalid manifests.
#[derive(Clone, Default, Debug, JsObject)]
pub struct ExtensionInfo {
    /// Folder name and state namespace.
    pub name: String,
    /// Display title.
    pub title: String,
    /// Optional semantic version declared in `extension.toml`.
    pub version: Option<String>,
    /// Whether this extension is shipped inside Bip's app bundle (cannot be removed).
    pub bundled: bool,
    /// Whether commands are available in this session.
    pub enabled: bool,
    /// Validated commands.
    pub commands: Vec<ExtensionCommand>,
    /// Has a provider that accepts main palette searches.
    pub search: bool,
    /// Timer intervals in seconds, in manifest order.
    pub background: Vec<u32>,
    /// Widget IDs eligible for the launcher's card grid.
    pub launcher: Vec<String>,
    /// Widget IDs eligible for the expanded island.
    pub island: Vec<String>,
    /// Human-readable permissions requested in `[access]`.
    pub permissions: Vec<String>,
    /// Whether `[access]` permissions have been approved (always true if empty or pure bundled).
    pub approved: bool,
    /// Manifest or last compile failure.
    pub error: Option<String>,
    /// Whether any view or task engine is currently running for this extension.
    pub running: bool,
    /// Number of mounted live view surfaces.
    pub active_views: u32,
    /// Epoch timestamp in milliseconds of the last engine activity.
    pub last_used_ms: Option<u64>,
    /// Total host and task calls handled in this session.
    pub calls: u64,
    /// Configured QuickJS heap limit in megabytes (256).
    pub heap_limit_mb: u32,
    /// Bounded ring buffer (last 50 entries) of runtime logs and errors.
    pub logs: Vec<String>,
    /// Whether this extension is installed (false for opt-in bundled extensions not yet installed).
    pub installed: bool,
    /// Install provenance: `"bundled" | "local" | "git" | "user"`.
    pub source: String,
    /// Whether `Extensions.update(name)` can refresh this extension from its source or bundled copy.
    pub can_update: bool,
    /// Full widget metadata in manifest order.
    pub widgets: Vec<ExtensionWidgetInfo>,
    /// Declared settings merged with persisted values and Keychain presence.
    pub settings: Vec<ExtensionSettingInfo>,
}

/// Live runtime telemetry for one extension.
#[derive(Clone, Default, Debug, JsObject)]
pub struct ExtensionRuntimeStatus {
    /// Folder name and state namespace.
    pub name: String,
    /// Whether any view or task engine is currently running.
    pub running: bool,
    /// Number of mounted live view surfaces.
    pub active_views: u32,
    /// Epoch timestamp in milliseconds of the last engine activity.
    pub last_used_ms: Option<u64>,
    /// Total host and task calls handled in this session.
    pub calls: u64,
    /// Configured QuickJS heap limit in megabytes (256).
    pub heap_limit_mb: u32,
    /// Bounded ring buffer (last 50 entries) of runtime logs and errors.
    pub logs: Vec<String>,
    /// Last compile or runtime error, if any.
    pub error: Option<String>,
}

#[derive(Clone, Default)]
struct Status {
    /// `Some(true)` = explicitly disabled in this session; `Some(false)` = explicitly enabled;
    /// `None` = defer to `recovery.extensions_off` and persisted `StateDb` state.
    disabled: Option<bool>,
    revision: u64,
    error: Option<String>,
    active_views: u32,
    active_tasks: u32,
    last_used_ms: Option<u64>,
    calls: u64,
    logs: VecDeque<String>,
}

impl Status {
    fn running(&self) -> bool {
        self.active_views > 0 || self.active_tasks > 0
    }

    fn push_log(&mut self, message: impl Into<String>) {
        let cleaned: String = message
            .into()
            .replace(['\r', '\n'], " ")
            .trim()
            .chars()
            .take(512)
            .collect();
        if cleaned.is_empty() {
            return;
        }
        while self.logs.len() >= MAX_LOG_ENTRIES {
            self.logs.pop_front();
        }
        self.logs.push_back(cleaned);
    }

    fn snapshot(&self, name: &str) -> ExtensionRuntimeStatus {
        ExtensionRuntimeStatus {
            name: name.to_owned(),
            running: self.running(),
            active_views: self.active_views,
            last_used_ms: self.last_used_ms,
            calls: self.calls,
            heap_limit_mb: EXTENSION_HEAP_LIMIT_MB,
            logs: self.logs.iter().cloned().collect(),
            error: self.error.clone(),
        }
    }
}

static STATUS: Mutex<BTreeMap<String, Status>> = Mutex::new(BTreeMap::new());

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn status(name: &str) -> Status {
    crate::lock_mutex(&STATUS)
        .get(name)
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
pub(super) fn clear_status(name: &str) {
    crate::lock_mutex(&STATUS).remove(name);
}

pub(super) fn is_session_disabled(name: &str) -> bool {
    match status(name).disabled {
        Some(disabled) => disabled,
        None => crate::recovery().is_some_and(|state| state.extensions_off),
    }
}

pub(super) fn is_disabled_with(name: &str, persisted_enabled: bool) -> bool {
    match status(name).disabled {
        Some(disabled) => disabled,
        None => {
            if crate::recovery().is_some_and(|state| state.extensions_off) {
                true
            } else {
                !persisted_enabled
            }
        }
    }
}

pub(super) fn record_call(name: &str) {
    let mut map = crate::lock_mutex(&STATUS);
    let entry = map.entry(name.to_owned()).or_default();
    entry.calls = entry.calls.saturating_add(1);
    entry.last_used_ms = Some(now_ms());
}

pub(super) fn record_log(name: &str, message: impl Into<String>) {
    let mut map = crate::lock_mutex(&STATUS);
    map.entry(name.to_owned()).or_default().push_log(message);
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn view_started(name: &str) {
    let mut map = crate::lock_mutex(&STATUS);
    let entry = map.entry(name.to_owned()).or_default();
    entry.active_views = entry.active_views.saturating_add(1);
    entry.last_used_ms = Some(now_ms());
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn view_stopped(name: &str) {
    let mut map = crate::lock_mutex(&STATUS);
    if let Some(entry) = map.get_mut(name) {
        entry.active_views = entry.active_views.saturating_sub(1);
    }
}

pub(super) fn set_active_tasks(name: &str, count: u32) {
    let mut map = crate::lock_mutex(&STATUS);
    let entry = map.entry(name.to_owned()).or_default();
    entry.active_tasks = count;
    if count > 0 {
        entry.last_used_ms = Some(now_ms());
    }
}

fn persist_enabled_async(name: String, enabled: bool) {
    static PERSIST_TX: OnceLock<std::sync::mpsc::Sender<(String, bool)>> = OnceLock::new();
    let tx = PERSIST_TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<(String, bool)>();
        let _ = std::thread::Builder::new()
            .name("bip-ext-persist".into())
            .spawn(move || {
                while let Ok((ext, is_enabled)) = rx.recv() {
                    if let Ok(k) = crate::kernel() {
                        let _ = bip_core::extensions::set_enabled(&k.state_db, &ext, is_enabled);
                    }
                }
            });
        tx
    });
    let _ = tx.send((name, enabled));
}

pub(super) fn apply_enabled_status(name: &str, enabled: bool) {
    {
        let mut map = crate::lock_mutex(&STATUS);
        let entry = map.entry(name.to_owned()).or_default();
        entry.disabled = Some(!enabled);
        entry.push_log(if enabled {
            "Extension enabled"
        } else {
            "Extension disabled"
        });
    }
    if !enabled {
        tasks::wake_reaper();
        evict_cache_later(Some(name.to_owned()));
    }
    notify_change();
}

#[cfg(test)]
pub(super) fn set_enabled_in_status_only(name: &str, enabled: bool) {
    if !manifest::slug(name) {
        return;
    }
    apply_enabled_status(name, enabled);
}

#[cfg(test)]
pub(super) fn set_enabled_with_db(
    db: &bip_core::store::StateDb,
    name: &str,
    enabled: bool,
) -> Result<(), String> {
    if !manifest::slug(name) {
        return Err("Invalid extension name".into());
    }
    bip_core::extensions::set_enabled(db, name, enabled)?;
    apply_enabled_status(name, enabled);
    Ok(())
}

/// Remove `<data>/extensions/<name>` (including its `files/` sandbox), delete all
/// declared Keychain secrets under the dev-isolated service name, invalidate the
/// secret-presence cache, and clear persisted SQLite extension state.
pub(super) fn cleanup_extension_data(
    data_dir: &Path,
    db: &bip_core::store::StateDb,
    platform: &impl Secrets,
    name: &str,
    secret_keys: &[String],
) -> Result<(), String> {
    if !manifest::slug(name) {
        return Err("Invalid extension name".into());
    }
    let ext_data = data_dir.join("extensions").join(name);
    if let Ok(meta) = std::fs::symlink_metadata(&ext_data)
        && !meta.file_type().is_symlink()
        && meta.is_dir()
    {
        std::fs::remove_dir_all(&ext_data).map_err(|e| e.to_string())?;
    }
    let service = bip_core::extensions::secret_service_for(data_dir, name);
    for key in secret_keys {
        if manifest::slug(key) {
            let _ = platform.secret_delete(&service, key);
        }
    }
    manifest::invalidate_secret_cache(name, None);
    bip_core::extensions::delete_state(db, name)
}

// --- Event-driven notify watcher hub ---

struct WatcherHub {
    subscribers: Arc<Mutex<Vec<async_channel::Sender<()>>>>,
}

impl WatcherHub {
    fn start() -> Self {
        let subscribers: Arc<Mutex<Vec<async_channel::Sender<()>>>> =
            Arc::new(Mutex::new(Vec::new()));
        let subs_thread = subscribers.clone();
        let (fs_tx, fs_rx) = async_channel::bounded::<()>(1);
        let _ = std::thread::Builder::new()
            .name("bip-ext-watch".into())
            .spawn(move || {
                let ext_root = manifest::root().ok();
                let config_root = ext_root
                    .as_ref()
                    .and_then(|p| p.parent().map(Path::to_path_buf));
                let mut watcher =
                    arm_watcher(config_root.as_deref(), ext_root.as_deref(), fs_tx.clone());
                let mut watching_config = config_root.as_ref().is_some_and(|p| p.is_dir());
                let mut watching_ext = ext_root.as_ref().is_some_and(|p| p.is_dir());

                while fs_rx.recv_blocking().is_ok() {
                    // Debounce ~100 ms to coalesce editor save / rename bursts.
                    std::thread::sleep(Duration::from_millis(100));
                    while fs_rx.try_recv().is_ok() {}

                    let now_config = config_root.as_ref().is_some_and(|p| p.is_dir());
                    let now_ext = ext_root.as_ref().is_some_and(|p| p.is_dir());
                    if now_config != watching_config || now_ext != watching_ext {
                        watcher =
                            arm_watcher(config_root.as_deref(), ext_root.as_deref(), fs_tx.clone());
                        watching_config = now_config;
                        watching_ext = now_ext;
                    }

                    tasks::clear_compile_cache();
                    broadcast_to(&subs_thread);
                }
                drop(watcher);
            });
        Self { subscribers }
    }

    fn subscribe(&self) -> async_channel::Receiver<()> {
        let (tx, rx) = async_channel::bounded(1);
        let mut subs = crate::lock_mutex(&self.subscribers);
        subs.retain(|s| !s.is_closed());
        subs.push(tx);
        rx
    }

    fn broadcast(&self) {
        broadcast_to(&self.subscribers);
    }
}

fn broadcast_to(subscribers: &Mutex<Vec<async_channel::Sender<()>>>) {
    let targets: Vec<async_channel::Sender<()>> = {
        let mut subs = crate::lock_mutex(subscribers);
        subs.retain(|tx| !tx.is_closed());
        subs.clone()
    };
    for tx in targets {
        let _ = tx.try_send(());
    }
}

fn arm_watcher(
    config_root: Option<&Path>,
    ext_root: Option<&Path>,
    tx: async_channel::Sender<()>,
) -> Option<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if !event.is_ok_and(|e| matches!(e.kind, EventKind::Access(_))) {
            let _ = tx.try_send(());
        }
    })
    .ok()?;
    if let Some(cfg) = config_root
        && cfg.is_dir()
    {
        let _ = watcher.watch(cfg, RecursiveMode::NonRecursive);
    }
    if let Some(ext) = ext_root
        && ext.is_dir()
    {
        let _ = watcher.watch(ext, RecursiveMode::Recursive);
    }
    Some(watcher)
}

static WATCHER_HUB: OnceLock<WatcherHub> = OnceLock::new();

fn subscribe_changes() -> async_channel::Receiver<()> {
    WATCHER_HUB.get_or_init(WatcherHub::start).subscribe()
}

pub(super) fn notify_change() {
    if let Some(hub) = WATCHER_HUB.get() {
        hub.broadcast();
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn evict_cache_later(owner: Option<String>) {
    surface::evict_island_cache_later(owner);
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn evict_cache_later(_owner: Option<String>) {}

/// Blocking manifest scan. The launcher can also do this on its catalog worker.
pub(crate) fn discover() -> Result<Vec<ExtensionInfo>, String> {
    Ok(manifest::list(&manifest::root()?))
}

/// Extension discovery and session controls for the shell only.
#[module]
pub struct Extensions;

#[module]
impl Extensions {
    /// Rescan manifests without compiling or executing entries.
    pub async fn list() -> Result<Vec<ExtensionInfo>, String> {
        blocking(discover).await.map_err(|e| e.to_string())?
    }

    /// Inspect live engine telemetry for one extension or all discovered extensions.
    pub async fn status(name: Option<String>) -> Result<Vec<ExtensionRuntimeStatus>, String> {
        blocking(move || {
            if let Some(name) = name {
                if !manifest::slug(&name) {
                    return Err("Invalid extension name".into());
                }
                return Ok(vec![status(&name).snapshot(&name)]);
            }
            let mut names: Vec<String> = manifest::list(&manifest::root()?)
                .into_iter()
                .filter(|r| !r.name.is_empty())
                .map(|r| r.name)
                .collect();
            {
                let map = crate::lock_mutex(&STATUS);
                for key in map.keys() {
                    if !names.iter().any(|n| n == key) {
                        names.push(key.clone());
                    }
                }
            }
            names.sort();
            Ok(names
                .into_iter()
                .map(|n| status(&n).snapshot(&n))
                .collect())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// An offscreen entry can return text, never a launcher command or a path.
    pub async fn invoke(route: String, query: String) -> Result<JsonValue, String> {
        tasks::invoke(route, query).await
    }

    /// Stop a provider when the palette stops accepting queries.
    pub async fn stop(route: String) -> Result<(), String> {
        run_on_main_thread(move || tasks::stop(&route))
            .await
            .map_err(|e| e.to_string())
    }

    /// Enable or disable an extension, persisting state across restarts.
    pub fn set_enabled(name: String, enabled: bool) {
        if !manifest::slug(&name) {
            return;
        }
        apply_enabled_status(&name, enabled);
        persist_enabled_async(name, enabled);
    }

    /// Replace every mounted copy, even if its source has not changed.
    pub fn reload(name: String) {
        if !manifest::slug(&name) {
            return;
        }
        {
            let mut map = crate::lock_mutex(&STATUS);
            let entry = map.entry(name.clone()).or_default();
            entry.revision += 1;
            entry.push_log("Reload requested");
        }
        tasks::invalidate_cache_for(&name);
        evict_cache_later(Some(name));
        notify_change();
    }

    /// Approve an extension's current `[access]` table and enable it.
    pub async fn approve(name: String) -> Result<(), String> {
        blocking(move || {
            let k = crate::kernel()?;
            let (access, is_bundled) = manifest::read_access_with_bundled(
                &manifest::root()?,
                manifest::bundled_root().as_deref(),
                &name,
            )?;
            bip_core::extensions::approve(&k.state_db, &k.platform, &name, &access)?;
            bip_core::extensions::set_enabled(&k.state_db, &name, true)?;
            let prev_source = bip_core::extensions::get_state(&k.state_db, &name)?
                .and_then(|(_, s)| s);
            if is_bundled {
                if prev_source.as_deref() == Some("bundled:revoked") {
                    bip_core::extensions::set_source(&k.state_db, &name, Some("bundled"))?;
                }
            } else if matches!(prev_source.as_deref(), Some("bundled") | Some("bundled:revoked")) {
                bip_core::extensions::set_source(&k.state_db, &name, None)?;
            }
            tasks::invalidate_cache_for(&name);
            let mut map = crate::lock_mutex(&STATUS);
            let entry = map.entry(name).or_default();
            entry.disabled = Some(false);
            entry.error = None;
            entry.revision += 1;
            entry.push_log("Permissions approved");
            Ok::<(), String>(())
        })
        .await
        .map_err(|e| e.to_string())??;
        notify_change();
        Ok(())
    }

    /// Revoke an extension's `[access]` grant and stop it.
    pub async fn revoke(name: String) -> Result<(), String> {
        if !manifest::slug(&name) {
            return Err("Invalid extension name".into());
        }
        let owner = name.clone();
        blocking(move || {
            let k = crate::kernel()?;
            let is_bundled = manifest::root()
                .ok()
                .and_then(|root| {
                    manifest::read_access_with_bundled(
                        &root,
                        manifest::bundled_root().as_deref(),
                        &name,
                    )
                    .ok()
                })
                .is_some_and(|(_, bundled)| bundled);
            bip_core::extensions::revoke(&k.state_db, &name)?;
            bip_core::extensions::set_enabled(&k.state_db, &name, false)?;
            if is_bundled {
                bip_core::extensions::set_source(&k.state_db, &name, Some("bundled:revoked"))?;
            }
            tasks::invalidate_cache_for(&name);
            let mut map = crate::lock_mutex(&STATUS);
            let entry = map.entry(name).or_default();
            entry.disabled = Some(true);
            entry.revision += 1;
            entry.push_log("Permissions revoked");
            Ok::<(), String>(())
        })
        .await
        .map_err(|e| e.to_string())??;
        let _ = run_on_main_thread(move || {
            tasks::stop_owner(&owner);
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            surface::evict_island_cache(Some(&owner));
        })
        .await;
        notify_change();
        Ok(())
    }

    /// Permanently delete `<config>/extensions/<name>`, stop its runtime, and clear state,
    /// sandboxed files, and Keychain secrets.
    pub async fn remove(name: String) -> Result<(), String> {
        if !manifest::slug(&name) {
            return Err("Invalid extension name".into());
        }
        // Validate the target directory before mutating runtime status or stopping engines,
        // so removing a non-existent or symlinked path never pollutes STATUS.
        let check_name = name.clone();
        blocking(move || {
            let root = manifest::root()?;
            manifest::check_removable_dir(&root, &check_name).map(|_| ())
        })
        .await
        .map_err(|e| e.to_string())??;
        let prev_status = {
            let mut map = crate::lock_mutex(&STATUS);
            let prev = map.get(&name).cloned();
            let entry = map.entry(name.clone()).or_default();
            entry.disabled = Some(true);
            entry.revision += 1;
            prev
        };
        let stop_owner = name.clone();
        let rollback_name = name.clone();
        let _ = run_on_main_thread(move || {
            tasks::stop_owner(&stop_owner);
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            surface::evict_island_cache(Some(&stop_owner));
        })
        .await;
        let result = blocking(move || {
            let root = manifest::root()?;
            // Read declared secret keys BEFORE deleting the extension directory.
            let secret_keys = manifest::secret_setting_keys(&root, &name);
            manifest::remove_dir(&root, &name)?;
            runtime::clear_state(&name);
            tasks::invalidate_cache_for(&name);
            if let Ok(k) = crate::kernel() {
                cleanup_extension_data(&k.data, &k.state_db, &k.platform, &name, &secret_keys)?;
                let _ = bip_core::extensions::call(
                    k,
                    &name,
                    &bip_core::extensions::Access::default(),
                    "bip.power.release",
                    JsonValue::Null,
                );
            } else {
                manifest::invalidate_secret_cache(&name, None);
            }
            crate::lock_mutex(&STATUS).remove(&name);
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?;
        if result.is_err() {
            let mut map = crate::lock_mutex(&STATUS);
            match prev_status {
                Some(prev) => {
                    map.insert(rollback_name, prev);
                }
                None => {
                    map.remove(&rollback_name);
                }
            }
        } else {
            notify_change();
        }
        result
    }

    /// Validate an extension's manifest and compile every declared entry.
    pub async fn verify(target: String) -> Result<ExtensionVerifyResult, String> {
        blocking(move || {
            let user_root = manifest::root()?;
            Ok(manifest::verify_target(
                &user_root,
                manifest::bundled_root().as_deref(),
                &target,
            ))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Install a bundled (`"bundled:<name>"`), git (`"https://..."`), or local path extension.
    pub async fn install(source: String) -> Result<ExtensionInfo, String> {
        let name = blocking(move || {
            let k = crate::kernel()?;
            let user_root = manifest::root()?;
            let bundled_root = manifest::bundled_root();
            let name = manifest::install_in(
                &user_root,
                bundled_root.as_deref(),
                &k.state_db,
                &k.platform,
                &source,
            )?;
            tasks::invalidate_cache_for(&name);
            let mut map = crate::lock_mutex(&STATUS);
            let entry = map.entry(name.clone()).or_default();
            entry.disabled = Some(false);
            entry.error = None;
            entry.revision += 1;
            entry.push_log("Extension installed");
            Ok::<String, String>(name)
        })
        .await
        .map_err(|e| e.to_string())??;

        let owner = name.clone();
        let _ = run_on_main_thread(move || {
            tasks::stop_owner(&owner);
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            surface::evict_island_cache(Some(&owner));
        })
        .await;
        notify_change();

        blocking(move || {
            let rows = manifest::list(&manifest::root()?);
            rows.into_iter()
                .find(|r| r.name == name)
                .ok_or_else(|| "Installed extension not found".into())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Refresh an extension from its recorded git/local source or bundled copy.
    pub async fn update(name: String) -> Result<ExtensionInfo, String> {
        if !manifest::slug(&name) {
            return Err("Invalid extension name".into());
        }
        let target_name = name.clone();
        blocking(move || {
            let k = crate::kernel()?;
            let user_root = manifest::root()?;
            let bundled_root = manifest::bundled_root();
            manifest::update_in(
                &user_root,
                bundled_root.as_deref(),
                &k.state_db,
                &k.platform,
                &target_name,
            )?;
            tasks::invalidate_cache_for(&target_name);
            let mut map = crate::lock_mutex(&STATUS);
            let entry = map.entry(target_name).or_default();
            entry.error = None;
            entry.revision += 1;
            entry.push_log("Extension updated");
            Ok::<(), String>(())
        })
        .await
        .map_err(|e| e.to_string())??;

        let owner = name.clone();
        let _ = run_on_main_thread(move || {
            tasks::stop_owner(&owner);
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            surface::evict_island_cache(Some(&owner));
        })
        .await;
        notify_change();

        blocking(move || {
            let rows = manifest::list(&manifest::root()?);
            rows.into_iter()
                .find(|r| r.name == name)
                .ok_or_else(|| "Updated extension not found".into())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Persist a non-secret extension setting and broadcast to all open surfaces.
    pub async fn set_setting(name: String, key: String, value: JsonValue) -> Result<(), String> {
        if !manifest::slug(&name) || !manifest::slug(&key) {
            return Err("Invalid extension or setting name".into());
        }
        blocking(move || {
            let k = crate::kernel()?;
            manifest::validate_setting_value(
                &manifest::root()?,
                manifest::bundled_root().as_deref(),
                &name,
                &key,
                &value,
            )?;
            if value.is_null() {
                bip_core::extensions::remove_setting(&k.state_db, &name, &key)?;
            } else {
                bip_core::extensions::set_setting(&k.state_db, &name, &key, &value)?;
            }
            let updated = bip_core::extensions::list_settings(&k.state_db, &name)?;
            runtime::broadcast_settings(&name, json!(updated));
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Store or delete a Keychain secret declared as a `"secret"` setting.
    pub async fn set_secret(
        name: String,
        key: String,
        value: Option<String>,
    ) -> Result<(), String> {
        if !manifest::slug(&name) || !manifest::slug(&key) {
            return Err("Invalid extension or secret key".into());
        }
        blocking(move || {
            let k = crate::kernel()?;
            manifest::validate_secret_setting(
                &manifest::root()?,
                manifest::bundled_root().as_deref(),
                &name,
                &key,
            )?;
            let service = bip_core::extensions::secret_service_for(&k.data, &name);
            match value.as_deref() {
                Some(secret) if !secret.is_empty() => {
                    if secret.len() > 16 * 1024 {
                        return Err("Secret exceeds 16 KiB".into());
                    }
                    k.platform.secret_set(&service, &key, secret)?;
                }
                _ => {
                    k.platform.secret_delete(&service, &key)?;
                }
            }
            manifest::invalidate_secret_cache(&name, Some(&key));
            let updated = bip_core::extensions::list_settings(&k.state_db, &name)?;
            runtime::broadcast_settings(&name, json!(updated));
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Deliver a contextual ⌘K card action to a mounted launcher widget.
    pub async fn trigger_card_action(route: String, action_id: String) -> Result<(), String> {
        let stripped = route.strip_prefix("launcher:").unwrap_or(&route);
        let (owner, widget) = stripped
            .split_once('/')
            .filter(|(o, w)| manifest::slug(o) && manifest::slug(w))
            .ok_or("Invalid widget route")?;
        if !manifest::slug(&action_id) {
            return Err("Invalid action id".into());
        }
        let widget_route = format!("{owner}/{widget}");
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            run_on_main_thread(move || surface_common::send_card_action(&widget_route, &action_id))
                .await
                .map_err(|e| e.to_string())?
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = widget_route;
            Err("Card actions are not supported on this platform".into())
        }
    }

    /// Evict warm cached island AppViews for one extension or all extensions.
    pub async fn evict_island_cache(name: Option<String>) -> Result<(), String> {
        if let Some(ref owner) = name
            && !manifest::slug(owner)
        {
            return Err("Invalid extension name".into());
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            run_on_main_thread(move || surface::evict_island_cache(name.as_deref()))
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Observe launcher notifications emitted by extension `bip.launcher.*` calls.
    pub fn on_launcher_event(handler: Callback<JsonValue>, _cx: &mut ModuleCx) -> Stop {
        let rx = runtime::subscribe_launcher();
        let task = spawn(async move {
            while let Ok(event) = rx.recv().await {
                handler.post(event);
            }
        });
        Stop::new(move || task.cancel())
    }
}

/// The selected, fully qualified view command.
#[derive(Debug, Clone, PartialEq, Props)]
pub struct ExtensionSurfaceProps {
    /// An id from Extensions.list, never a path or a JS string.
    pub command: Prop<String>,
    /// Changes on Return while this launcher widget is selected.
    #[prop(default)]
    pub activation: Prop<u32>,
}

/// One AppView per mounted copy; replacing the command cancels its old watcher.
#[component]
pub fn ExtensionSurface(props: ExtensionSurfaceProps) -> impl IntoElement {
    dynamic(move || {
        let command = props.command.get();
        let activation = props.activation;
        let program = signal(JsonValue::Null);
        let error = signal(String::new());
        spawn(async move {
            if let Err(message) = watch(command, program, error).await {
                program.set(JsonValue::Null);
                error.set(message);
            }
        });
        view()
            .flex_1()
            .child(when(
                move || error.with(|e| !e.is_empty()),
                move || {
                    text(move || error.get())
                        .text_sm()
                        .text_color(move || nsh_base::theme().destructive)
                        .p_2()
                },
            ))
            .child(
                native("bip.extension")
                    .flex_1()
                    .prop("activation", move || JsonValue::from(activation.get()))
                    .prop("program", program),
            )
    })
}

async fn watch(
    command: String,
    program: Signal<JsonValue>,
    error: Signal<String>,
) -> Result<(), String> {
    let (surface, route) = command.split_once(':').ok_or("Invalid extension route")?;
    let (name, id) = route
        .split_once('/')
        .filter(|(name, id)| manifest::slug(name) && manifest::slug(id))
        .ok_or("Invalid extension command")?;
    let rx = subscribe_changes();
    let mut previous = None;
    loop {
        if is_session_disabled(name) {
            return Err("Extension disabled".into());
        }
        let current = status(name);
        let (scope, action) = (name.to_owned(), id.to_owned());
        let surface_str = surface.to_owned();
        let command_str = command.clone();
        // Compare the reachable modules, including edits in shared components.
        let (snapshot, change) = blocking(move || {
            let source = manifest::root()
                .and_then(|root| manifest::source(&root, &scope, &action, &surface_str));
            let theme = if surface_str == "island" {
                runtime::island_theme_json()
            } else {
                runtime::merged_theme_json()
            };
            let snapshot = (current.revision, theme.clone(), source);
            let change = (previous.as_ref() != Some(&snapshot)).then(|| {
                let (modules, access, is_bundled, surface_meta) =
                    snapshot.2.as_ref().map_err(Clone::clone)?;
                let mut js = runtime::compile_surface(modules, access, surface_meta)?;
                js["name"] = scope.clone().into();
                js["route"] = command_str.into();
                js["bundled"] = (*is_bundled).into();
                js["revision"] = current.revision.into();
                js["theme"] = theme.into();
                if matches!(surface_str.as_str(), "launcher" | "island") {
                    js["widget"] = format!("{scope}/{action}").into();
                }
                Ok::<_, String>(js)
            });
            (snapshot, change)
        })
        .await
        .map_err(|e| e.to_string())?;
        previous = Some(snapshot);
        if let Some(result) = change {
            if result
                .as_ref()
                .is_err_and(|msg| msg == "Extension folder unavailable")
            {
                return Err("Extension removed".into());
            }
            if result
                .as_ref()
                .is_err_and(|msg| msg == "Extension unavailable")
            {
                return Err("Extension disabled".into());
            }
            let message = result.as_ref().err().cloned();
            {
                let mut map = crate::lock_mutex(&STATUS);
                let entry = map.entry(name.to_owned()).or_default();
                entry.error = message.clone();
                if let Some(ref msg) = message {
                    entry.push_log(format!("Compile error: {msg}"));
                }
            }
            error.set(message.unwrap_or_default());
            // A compiler error updates only the diagnostic, never the live view.
            if let Ok(js) = result {
                program.set(js);
            }
        }
        if rx.recv().await.is_err() {
            break;
        }
    }
    Ok(())
}
