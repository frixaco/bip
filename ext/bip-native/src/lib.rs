mod drag;
mod extensions;

use bip_core::{
    api::{self, Event},
    kernel::{self, Kernel},
    recovery::{self, Recovery, Startup},
};
use bip_platform::{Desktop, Native, island::IslandDisplay, login::Login, processes::LocalSocket};
use nsh_core::{JsonValue, prelude::*};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};

static INSTANCE: OnceLock<&'static Kernel<Native>> = OnceLock::new();
static INSTANCE_INIT: Mutex<()> = Mutex::new(());
static STARTUP: OnceLock<&'static Startup> = OnceLock::new();
static STARTUP_INIT: Mutex<()> = Mutex::new(());

pub(crate) fn lock_mutex<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            mutex.clear_poison();
            poisoned.into_inner()
        }
    }
}

pub(crate) fn read_rwlock<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    match lock.read() {
        Ok(guard) => guard,
        Err(poisoned) => {
            lock.clear_poison();
            poisoned.into_inner()
        }
    }
}

pub(crate) fn write_rwlock<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    match lock.write() {
        Ok(guard) => guard,
        Err(poisoned) => {
            lock.clear_poison();
            poisoned.into_inner()
        }
    }
}

pub(crate) fn kernel_if_initialized() -> Option<&'static Kernel<Native>> {
    INSTANCE.get().copied()
}

pub(crate) fn kernel() -> Result<&'static Kernel<Native>, String> {
    if let Some(k) = INSTANCE.get() {
        return Ok(*k);
    }
    let _guard = lock_mutex(&INSTANCE_INIT);
    if let Some(k) = INSTANCE.get() {
        return Ok(*k);
    }
    let platform = Native;
    let config = platform.config_dir()?;
    let data = platform.data_dir()?;
    let k = Kernel::open(platform, config, data)?;
    let leaked: &'static Kernel<Native> = Box::leak(Box::new(k));
    let _ = INSTANCE.set(leaked);
    Ok(leaked)
}

pub(crate) fn recovery() -> Option<&'static Recovery> {
    match STARTUP.get()? {
        Startup::Run(state) => state.as_ref(),
        _ => None,
    }
}

async fn worker<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    blocking(work).await.map_err(|e| e.to_string())?
}

#[derive(Clone, Debug, JsObject)]
pub struct ResultRow {
    /// Stable result key.
    pub id: String,
    /// Primary text.
    pub label: String,
    /// Source name.
    pub kind: String,
    /// Section title.
    pub group: String,
    /// Available commands, primary first.
    pub actions: Vec<String>,
    /// Path, URL or calculator answer for copying.
    pub target: String,
    /// User-defined names in the emoji picker.
    pub keywords: Option<String>,
    /// Optional script or item icon (emoji, monochrome icon name, or safe file path).
    pub icon: Option<String>,
}

impl From<bip_core::Row> for ResultRow {
    fn from(row: bip_core::Row) -> Self {
        Self {
            id: row.id,
            label: row.label,
            kind: row.kind.into(),
            group: row.group.into(),
            actions: row.actions.into_iter().map(String::from).collect(),
            target: row.target,
            keywords: None,
            icon: row.icon,
        }
    }
}

#[native_module("bip-native")]
fn native(registry: &mut Registry) {
    registry
        .module::<Bip>()
        .module::<extensions::Extensions>()
        .register::<extensions::ExtensionSurface>()
        .register::<drag::FileDragSource>();
}

#[cfg(target_os = "macos")]
#[native_components(macos)]
fn components(components: &nsh_platform_macos::Components) {
    extensions::register(components);
}

#[cfg(target_os = "windows")]
#[native_components(windows)]
fn components(components: &nsh_platform_windows::Components) {
    extensions::register(components);
}

fn commands() -> Result<(), String> {
    let k = kernel()?;
    let mut guests = extensions::discover()?;
    guests.retain(|e| e.enabled);
    k.power
        .set_extensions(k, guests.iter().map(|e| e.name.clone()).collect())?;
    let commands = guests
        .into_iter()
        .flat_map(|e| e.commands)
        .map(|c| (c.id, c.title, c.action))
        .collect();
    write_rwlock(&k.catalog).set_extensions(commands);
    Ok(())
}

/// Local launcher kernel.
#[module]
pub struct Bip;

#[module]
impl Bip {
    /// A packaged agent can wait for the previous instance to release its socket.
    /// Returns whether this host may take keyboard focus.
    pub async fn prepare_launch() -> Result<bool, String> {
        worker(|| {
            let platform = Native;
            platform.launch().map(|_| platform.interactive())
        })
        .await
    }

    /// Attach this shell engine before any extension, watcher or app window starts.
    pub fn attach() -> Result<bool, String> {
        recovery::shell_thread();
        let startup = if let Some(s) = STARTUP.get() {
            *s
        } else {
            let _guard = lock_mutex(&STARTUP_INIT);
            if let Some(s) = STARTUP.get() {
                *s
            } else {
                let platform = Native;
                let value = recovery::start(&platform, &platform.data_dir()?)?;
                let leaked: &'static Startup = Box::leak(Box::new(value));
                let _ = STARTUP.set(leaked);
                leaked
            }
        };
        Ok(matches!(startup, Startup::Run(_)))
    }

    /// A requested quit should leave the agent stopped until the next launch.
    pub fn prepare_quit() -> Result<(), String> {
        let k = kernel()?;
        k.power.quit()?;
        if let Some(state) = recovery() {
            state.quit(&k.platform)?;
        }
        Ok(())
    }

    /// Omitting the value only inspects the signed package's registration.
    pub async fn login(enabled: Option<bool>) -> Result<String, String> {
        worker(move || {
            let k = kernel()?;
            let status = match enabled {
                None => k.login_status(),
                Some(value) => recovery::set_enabled(&k.platform, recovery(), value)?,
            };
            Ok(format!("{status:?}"))
        })
        .await
    }

    /// Connect the view to the resident kernel.
    pub async fn start() -> Result<JsonValue, String> {
        let k = worker(kernel).await?;
        worker(commands).await?;
        run_on_main_thread(move || k.register())
            .await
            .map_err(|e| e.to_string())?;
        worker(move || {
            k.update_apps();
            let mut state = k.settings();
            if let Err(error) = api::start_services(k) {
                state["warning"] = json!(error);
            }
            if let Some(previous) = recovery() {
                if previous.extensions_off {
                    state["warning"] = json!(
                        "Extensions paused after a crash. Open Manage Extensions to enable them."
                    );
                } else if let Some(error) = &previous.last_error {
                    state["warning"] = json!(error);
                }
            }
            Ok(state)
        })
        .await
    }

    /// Send the same request accepted by the local CLI.
    pub async fn request(request: JsonValue) -> Result<JsonValue, String> {
        worker(move || api::dispatch_shell(kernel()?, request)).await
    }

    /// Return the merged theme.json + theme.toml overrides, or null when using defaults.
    pub fn theme() -> Result<Option<JsonValue>, String> {
        let overrides = kernel()?.theme_overrides();
        if overrides.is_empty() {
            return Ok(None);
        }
        bip_core::config::merge_theme(include_str!("../../../theme.json"), &overrides).map(Some)
    }

    /// Resolve or authorize one incoming link, with its exact input.
    pub async fn link(url: String, decision: String) -> Result<JsonValue, String> {
        worker(move || bip_core::links::link(kernel()?, &url, &decision)).await
    }

    /// Refresh the affected providers after an external change.
    pub async fn refresh(reason: String) -> Result<JsonValue, String> {
        let k = kernel()?;
        if reason == "apps" {
            worker(move || {
                k.update_apps();
                Ok(())
            })
            .await?;
        }
        if reason == "config" {
            worker(move || k.reload()).await?;
        }
        if reason == "extensions" || reason == "config" {
            worker(commands).await?;
        }
        if matches!(reason.as_str(), "extensions" | "config" | "accessibility") {
            run_on_main_thread(move || k.register())
                .await
                .map_err(|e| e.to_string())?;
        }
        worker(move || Ok(k.settings())).await
    }

    /// Change a single key in the file that sets it.
    pub async fn edit(section: String, key: String, value: JsonValue) -> Result<JsonValue, String> {
        let k = kernel()?;
        let needs_register = matches!(section.as_str(), "hotkeys" | "switcher" | "island");
        worker(move || k.edit(&section, &key, value)).await?;
        if needs_register {
            run_on_main_thread(move || k.register())
                .await
                .map_err(|e| e.to_string())?;
        }
        worker(move || Ok(k.settings())).await
    }

    /// Rank catalog results synchronously.
    pub fn search(query: String) -> Result<Vec<ResultRow>, String> {
        Ok(kernel()?
            .search(&query)
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Resolve a catalog command selected by a global key.
    pub fn find(id: String) -> Result<Option<ResultRow>, String> {
        Ok(read_rwlock(&kernel()?.catalog).find(&id).map(Into::into))
    }

    /// Revoke a pending confirmation when its question is dismissed.
    pub fn cancel_confirmation(token: String) {
        if let Ok(k) = kernel() {
            k.confirmations.cancel(&token);
        }
    }

    /// Append the best files without blocking catalog search.
    pub async fn files(
        query: String,
        browse: bool,
        hidden: bool,
    ) -> Result<Vec<ResultRow>, String> {
        let rows = worker(move || kernel()?.files(&query, browse, hidden)).await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// Inspect the selected file and include a bounded excerpt for readable text.
    pub async fn preview(id: String, query: String, hidden: bool) -> Result<JsonValue, String> {
        worker(move || {
            let k = kernel()?;
            k.preview(k.resolve(&id, &query, true, hidden)?)
        })
        .await
    }

    /// Fetch the system icon for a visible row.
    pub async fn icon(id: String) -> Result<Option<String>, String> {
        worker(move || Ok(kernel()?.icon(&id))).await
    }

    /// Stream a bounded preview. The final result contains the platform's full output tail.
    pub async fn run_command(
        id: String,
        query: String,
        args: Vec<String>,
        output: Callback<String>,
        token: Option<String>,
    ) -> Result<JsonValue, String> {
        let (tx, rx) = async_channel::bounded(2);
        let (done_tx, done_rx) = async_channel::bounded::<()>(1);
        spawn(async move {
            while let Ok(text) = rx.recv().await {
                output.post(text);
            }
            let _ = done_tx.try_send(());
        });
        let outcome = worker(move || {
            let mut preview = std::collections::VecDeque::new();
            let mut last = None;
            let mut dirty = false;
            let result =
                kernel()?.run_command(&id, &query, &args, token.as_deref(), &mut |bytes| {
                    preview.extend(bytes);
                    preview.drain(..preview.len().saturating_sub(64 * 1024));
                    if !bytes.is_empty() {
                        dirty = true;
                    }
                    let now = std::time::Instant::now();
                    if last.is_none_or(|t| now.duration_since(t).as_millis() >= 50) {
                        // The start notification must not throttle the first line.
                        last = (!bytes.is_empty()).then_some(now);
                        if tx
                            .try_send(
                                String::from_utf8_lossy(preview.make_contiguous()).into_owned(),
                            )
                            .is_ok()
                        {
                            dirty = false;
                        }
                    }
                });
            if dirty && !preview.is_empty() {
                let _ = tx.send_blocking(
                    String::from_utf8_lossy(preview.make_contiguous()).into_owned(),
                );
            }
            drop(tx);
            result.map(|r| json!(r))
        })
        .await;
        let _ = done_rx.recv().await;
        outcome
    }

    /// Run an action on a matching result, never a path supplied by a view.
    pub async fn perform(
        id: String,
        query: String,
        action: String,
        browse: bool,
        hidden: bool,
        args: Vec<String>,
        token: Option<String>,
    ) -> Result<JsonValue, String> {
        worker(move || {
            let k = kernel()?;
            let row = k.resolve(&id, &query, browse, hidden)?;
            let result = k.perform(row, &query, &action, &args, token.as_deref())?;
            if action == "copy-file" || (action == "link" && result.is_none()) {
                k.emit(Event::Copied);
            }
            Ok(json!(result))
        })
        .await
    }

    /// Observe app changes, preferences and global keyboard events.
    pub fn on_event(handler: Callback<JsonValue>, _cx: &mut ModuleCx) -> Stop {
        let task = spawn(async move {
            if let Ok(k) = worker(kernel).await {
                while let Ok(event) = k.events.recv().await {
                    handler.post(json!(event));
                }
            }
        });
        Stop::new(move || task.cancel())
    }

    /// Toggle an app without focusing the palette first.
    pub async fn toggle_app(id: String) -> Result<(), String> {
        worker(move || kernel()?.toggle_app(&id)).await
    }

    /// Open a provider or the Bip configuration folder.
    pub async fn provider(name: String) -> Result<(), String> {
        worker(move || kernel()?.open_provider(&name)).await
    }

    /// Fetch one visible widget's live state.
    pub async fn widget(source: String) -> Result<JsonValue, String> {
        worker(move || kernel()?.widget(&source)).await
    }

    /// Send a playback command to the current player.
    pub async fn media(action: String) -> Result<(), String> {
        worker(move || kernel()?.control_media(&action)).await
    }

    /// Search Unicode names and shortcodes.
    pub async fn emoji(query: String) -> Result<Vec<ResultRow>, String> {
        worker(move || {
            Ok(kernel()?
                .emoji(&query)?
                .into_iter()
                .map(|(row, keywords)| ResultRow {
                    keywords,
                    ..row.into()
                })
                .collect())
        })
        .await
    }

    /// Change the selected emoji's pin or custom keywords.
    pub async fn customize_emoji(
        symbol: String,
        action: String,
        text: String,
    ) -> Result<(), String> {
        worker(move || kernel()?.customize_emoji(&symbol, &action, &text)).await
    }

    /// Return a plain answer or the query with its units reversed.
    pub fn calculation_text(
        query: String,
        answer: String,
        action: String,
    ) -> Result<String, String> {
        read_rwlock(&kernel()?.catalog).calculation_text(&query, &answer, &action)
    }

    /// Query past answers without evaluating them again.
    pub async fn calculations(query: String) -> Result<Vec<ResultRow>, String> {
        worker(move || {
            Ok(kernel()?
                .calculations(&query)?
                .into_iter()
                .map(Into::into)
                .collect())
        })
        .await
    }

    /// Add an accepted answer to the history.
    pub async fn remember(query: String, answer: String) -> Result<(), String> {
        worker(move || kernel()?.remember_calculation(&query, &answer)).await
    }

    /// Only public, dated tables are requested, never calculator input.
    pub async fn rates(force: bool) -> Result<(), String> {
        worker(move || kernel()?.refresh_rates(force)).await
    }

    /// Read or change the selected output or a single application.
    pub async fn audio(action: String, id: String, value: u16) -> Result<JsonValue, String> {
        worker(move || kernel()?.audio_action(&action, &id, value)).await
    }

    /// Supported variations of the selected emoji.
    pub fn tones(symbol: String) -> Vec<String> {
        kernel::tones(&symbol)
    }

    /// Copy text without re-recording it in Bip history.
    pub async fn write(text: String, paste: bool) -> Result<String, String> {
        worker(move || kernel()?.write_text(text, paste)).await
    }

    /// Read history only from the local store. Enable requires explicit consent.
    pub async fn clipboard(
        action: String,
        id: i64,
        query: String,
        kind: String,
    ) -> Result<JsonValue, String> {
        worker(move || kernel()?.clipboard_action(&action, id, &query, &kind)).await
    }

    /// The lock and safety timeout are independent of this view.
    pub async fn cleaning(action: String) -> Result<JsonValue, String> {
        worker(move || kernel()?.cleaning_action(&action)).await
    }

    /// Global pointer coordinates in top-left display points, or null when unavailable.
    pub fn pointer_location() -> Result<Option<JsonValue>, String> {
        Ok(kernel()?
            .pointer_location()
            .map(|(x, y)| json!({ "x": x, "y": y })))
    }

    /// Structured hotkey registration conflicts (`[{ action, chord, reason }]`).
    pub fn hotkey_conflicts() -> Result<JsonValue, String> {
        Ok(json!(kernel()?.hotkey_conflicts()))
    }

    /// Enable or disable OS-level shortcut capture while recording a hotkey in Settings/Onboarding.
    pub fn hotkey_capture(active: bool) -> Result<(), String> {
        kernel()?.set_hotkey_capture(active);
        Ok(())
    }

    /// Begin a native OS drag session for the supplied local file paths.
    pub async fn start_file_drag(paths: Vec<String>) -> Result<u32, String> {
        run_on_main_thread(move || {
            bip_platform::island::drag::begin_file_drag(&paths).map(|n| n as u32)
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
