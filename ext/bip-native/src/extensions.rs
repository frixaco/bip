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
use std::{collections::BTreeMap, sync::Mutex, time::Duration};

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
}

#[derive(Clone, Default)]
struct Status {
    disabled: bool,
    revision: u64,
    error: Option<String>,
}

static STATUS: Mutex<BTreeMap<String, Status>> = Mutex::new(BTreeMap::new());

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
        STATUS.lock().unwrap().entry(name).or_default().disabled = !enabled;
    }

    /// Replace every mounted copy, even if its source has not changed.
    pub fn reload(name: String) {
        let current = status(&name);
        STATUS
            .lock()
            .unwrap()
            .entry(name)
            .or_insert(current)
            .revision += 1;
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
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Revoke an extension's `[access]` grant and stop it.
    pub async fn revoke(name: String) -> Result<(), String> {
        blocking(move || {
            let k = crate::kernel()?;
            bip_core::extensions::revoke(&k.state_db, &name)?;
            let mut map = STATUS.lock().unwrap();
            let entry = map.entry(name).or_default();
            entry.disabled = true;
            entry.revision += 1;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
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
            let message = result.as_ref().err().cloned();
            STATUS
                .lock()
                .unwrap()
                .entry(name.to_owned())
                .or_default()
                .error = message.clone();
            error.set(message.unwrap_or_default());
            // A compiler error updates only the diagnostic, never the live view.
            if let Ok(js) = result {
                program.set(js);
            }
        }
        timer(Duration::from_millis(400)).await;
    }
}
