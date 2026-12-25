//! A view command is resolved by id in Rust. Only this shell component can
//! deliver a compiled program to the AppKit component; TSX never passes code.

mod manifest;
mod modules;
mod runtime;
#[cfg(target_os = "macos")]
mod surface;
mod tasks;
#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
pub(crate) use surface::register;

use nsh_core::{JsonValue, prelude::*};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Mutex,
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

/// One row of Manage Extensions, including invalid manifests.
#[derive(Clone, Default, Debug, JsObject)]
pub struct ExtensionInfo {
    /// Folder name and state namespace.
    pub name: String,
    /// Display title.
    pub title: String,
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
    /// Whether `[access]` permissions have been approved (always true if empty).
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
    disabled: bool,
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
    STATUS
        .lock()
        .unwrap()
        .get(name)
        .cloned()
        .unwrap_or_else(|| Status {
            disabled: crate::recovery().is_some_and(|state| state.extensions_off),
            ..Status::default()
        })
}

pub(super) fn record_call(name: &str) {
    let mut map = STATUS.lock().unwrap();
    let entry = map.entry(name.to_owned()).or_default();
    entry.calls = entry.calls.saturating_add(1);
    entry.last_used_ms = Some(now_ms());
}

pub(super) fn record_log(name: &str, message: impl Into<String>) {
    let mut map = STATUS.lock().unwrap();
    map.entry(name.to_owned()).or_default().push_log(message);
}

#[cfg(target_os = "macos")]
pub(super) fn view_started(name: &str) {
    let mut map = STATUS.lock().unwrap();
    let entry = map.entry(name.to_owned()).or_default();
    entry.active_views = entry.active_views.saturating_add(1);
    entry.last_used_ms = Some(now_ms());
}

#[cfg(target_os = "macos")]
pub(super) fn view_stopped(name: &str) {
    let mut map = STATUS.lock().unwrap();
    if let Some(entry) = map.get_mut(name) {
        entry.active_views = entry.active_views.saturating_sub(1);
    }
}

pub(super) fn set_active_tasks(name: &str, count: u32) {
    let mut map = STATUS.lock().unwrap();
    let entry = map.entry(name.to_owned()).or_default();
    entry.active_tasks = count;
    if count > 0 {
        entry.last_used_ms = Some(now_ms());
    }
}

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
                let map = STATUS.lock().unwrap();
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

    /// Disable live views and commands until enabled again or Bip quits.
    pub fn set_enabled(name: String, enabled: bool) {
        if !manifest::slug(&name) {
            return;
        }
        {
            let mut map = STATUS.lock().unwrap();
            let entry = map.entry(name).or_default();
            entry.disabled = !enabled;
            entry.push_log(if enabled {
                "Extension enabled"
            } else {
                "Extension disabled"
            });
        }
        if !enabled {
            tasks::wake_reaper();
        }
    }

    /// Replace every mounted copy, even if its source has not changed.
    pub fn reload(name: String) {
        if !manifest::slug(&name) {
            return;
        }
        let current = status(&name);
        let mut map = STATUS.lock().unwrap();
        let entry = map.entry(name).or_insert(current);
        entry.revision += 1;
        entry.push_log("Reload requested");
    }

    /// Approve an extension's current `[access]` table and enable it.
    pub async fn approve(name: String) -> Result<(), String> {
        blocking(move || {
            let k = crate::kernel()?;
            let access = manifest::read_access(&manifest::root()?, &name)?;
            bip_core::extensions::approve(&k.state_db, &k.platform, &name, &access)?;
            let mut map = STATUS.lock().unwrap();
            let entry = map.entry(name).or_default();
            entry.disabled = false;
            entry.error = None;
            entry.revision += 1;
            entry.push_log("Permissions approved");
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Revoke an extension's `[access]` grant and stop it.
    pub async fn revoke(name: String) -> Result<(), String> {
        if !manifest::slug(&name) {
            return Err("Invalid extension name".into());
        }
        let owner = name.clone();
        blocking(move || {
            let k = crate::kernel()?;
            bip_core::extensions::revoke(&k.state_db, &name)?;
            let mut map = STATUS.lock().unwrap();
            let entry = map.entry(name).or_default();
            entry.disabled = true;
            entry.revision += 1;
            entry.push_log("Permissions revoked");
            Ok::<(), String>(())
        })
        .await
        .map_err(|e| e.to_string())??;
        let _ = run_on_main_thread(move || tasks::stop_owner(&owner)).await;
        Ok(())
    }

    /// Permanently delete `<config>/extensions/<name>`, stop its runtime, and revoke grants.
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
            let mut map = STATUS.lock().unwrap();
            let prev = map.get(&name).cloned();
            let entry = map.entry(name.clone()).or_default();
            entry.disabled = true;
            entry.revision += 1;
            prev
        };
        let stop_owner = name.clone();
        let rollback_name = name.clone();
        let _ = run_on_main_thread(move || tasks::stop_owner(&stop_owner)).await;
        let result = blocking(move || {
            let root = manifest::root()?;
            manifest::remove_dir(&root, &name)?;
            runtime::clear_state(&name);
            if let Ok(k) = crate::kernel() {
                bip_core::extensions::revoke(&k.state_db, &name)?;
                let _ = bip_core::extensions::call(
                    k,
                    &name,
                    &bip_core::extensions::Access::default(),
                    "bip.power.release",
                    JsonValue::Null,
                );
            }
            STATUS.lock().unwrap().remove(&name);
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?;
        if result.is_err() {
            let mut map = STATUS.lock().unwrap();
            match prev_status {
                Some(prev) => {
                    map.insert(rollback_name, prev);
                }
                None => {
                    map.remove(&rollback_name);
                }
            }
        }
        result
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
    let mut previous = None;
    loop {
        let current = status(name);
        if current.disabled {
            return Err("Extension disabled".into());
        }
        let (scope, action) = (name.to_owned(), id.to_owned());
        let surface = surface.to_owned();
        // Compare the reachable modules, including edits in shared components.
        let (snapshot, change) = blocking(move || {
            let source = manifest::root()
                .and_then(|root| manifest::source(&root, &scope, &action, &surface));
            let theme = runtime::merged_theme_json();
            let snapshot = (current.revision, theme, source);
            let change = (previous.as_ref() != Some(&snapshot)).then(|| {
                let (modules, access) = snapshot.2.as_ref().map_err(Clone::clone)?;
                let mut js = runtime::compile(modules, access)?;
                js["name"] = scope.into();
                js["revision"] = current.revision.into();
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
            let message = result.as_ref().err().cloned();
            {
                let mut map = STATUS.lock().unwrap();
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
        timer(Duration::from_millis(400)).await;
    }
}
