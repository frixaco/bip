mod extensions;

use bip_core::{
    calculator, cleaning, island,
    kernel::{self, kernel},
};
use bip_platform::{
    Accessibility, Desktop, Mac, island::IslandDisplay, launcher::Launcher, login::Login,
    pasteboard::Pasteboard, switcher::Switcher, widgets::Widgets,
};
use nsh_core::{JsonValue, prelude::*};
use serde_json::json;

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
        }
    }
}

#[native_module("bip-native")]
fn native(registry: &mut Registry) {
    registry
        .module::<Bip>()
        .module::<extensions::Extensions>()
        .register::<extensions::ExtensionSurface>();
}

#[native_components(macos)]
fn components(components: &nsh_platform_macos::Components) {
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
    k.catalog.write().unwrap().set_extensions(commands);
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
        worker(|| Mac.launch().map(|_| Mac.interactive())).await
    }

    /// Attach this shell engine before any extension, watcher or app window starts.
    pub fn attach() -> Result<bool, String> {
        kernel::attach_shell()
    }

    /// A requested quit should leave the agent stopped until the next launch.
    pub fn prepare_quit() -> Result<(), String> {
        kernel()?.power.quit()?;
        if let Some(state) = kernel::recovery() {
            state.quit(&Mac)?;
        }
        Ok(())
    }

    /// Omitting the value only inspects the signed package's registration.
    pub async fn login(enabled: Option<bool>) -> Result<String, String> {
        worker(move || {
            let status = match enabled {
                None => Mac.login_status(),
                Some(value) => bip_core::recovery::set_enabled(&Mac, kernel::recovery(), value)?,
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
            if let Err(error) = island::start(k) {
                state["warning"] = json!(error);
            }
            if let Some(previous) = kernel::recovery() {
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
        worker(move || {
            let k = kernel()?;
            if request == json!({"method":"power.setup"}) {
                return k.power.setup(k);
            }
            let context = request["method"] == "island.context";
            let response = island::dispatch(k, request)?;
            // Only the shell, never a socket client, can keep the key filter live.
            if context {
                k.media_keys_visible(response["hidden"] == false);
            }
            Ok(response)
        })
        .await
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
        worker(move || {
            kernel()?
                .catalog
                .write()
                .unwrap()
                .edit(&section, &key, value)
        })
        .await?;
        Self::refresh("config".into()).await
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
        Ok(kernel()?.catalog.read().unwrap().find(&id).map(Into::into))
    }

    /// Revoke a pending confirmation when its question is dismissed.
    pub fn cancel_confirmation(token: String) {
        bip_core::commands::cancel(&token);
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

    /// Inspect the selected file, without reading its contents.
    pub async fn preview(id: String, query: String, hidden: bool) -> Result<JsonValue, String> {
        worker(move || kernel::preview(kernel()?.resolve(&id, &query, true, hidden)?)).await
    }

    /// Fetch the system icon for a visible row.
    pub async fn icon(id: String) -> Result<Option<String>, String> {
        let Some(path) = kernel()?.catalog.read().unwrap().icon_path(&id) else {
            return Ok(None);
        };
        blocking(move || Mac.icon(&path))
            .await
            .map_err(|e| e.to_string())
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
        spawn(async move {
            while let Ok(text) = rx.recv().await {
                output.post(text);
            }
        });
        worker(move || {
            let mut preview = std::collections::VecDeque::new();
            let mut last = None;
            let result =
                kernel()?.run_command(&id, &query, &args, token.as_deref(), &mut |bytes| {
                    preview.extend(bytes);
                    preview.drain(..preview.len().saturating_sub(64 * 1024));
                    let now = std::time::Instant::now();
                    if last.is_none_or(|t| now.duration_since(t).as_millis() >= 50) {
                        // The start notification must not throttle the first line.
                        last = (!bytes.is_empty()).then_some(now);
                        let _ = tx.try_send(
                            String::from_utf8_lossy(preview.make_contiguous()).into_owned(),
                        );
                    }
                })?;
            Ok(json!(result))
        })
        .await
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
                k.notify("copied");
            }
            Ok(json!(result))
        })
        .await
    }

    /// Observe app changes, preferences and global keyboard events.
    pub fn on_event(handler: Callback<String>, _cx: &mut ModuleCx) -> Stop {
        let task = spawn(async move {
            if let Ok(k) = worker(kernel).await {
                while let Ok(event) = k.events.recv().await {
                    handler.post(event);
                }
            }
        });
        Stop::new(move || task.cancel())
    }

    /// Toggle an app without focusing the palette first.
    pub async fn toggle_app(id: String) -> Result<(), String> {
        worker(move || Mac.app_action(&id, "toggle")).await
    }

    /// Open a provider or the prototype configuration folder.
    pub async fn provider(name: String) -> Result<(), String> {
        worker(move || {
            let target = match name.as_str() {
                "codex" => "https://chatgpt.com/codex/settings/usage",
                "antigravity" => "https://antigravity.google.com/",
                "settings" => kernel()?.config.to_str().ok_or("Invalid directory")?,
                "lock-screen" => {
                    "x-apple.systempreferences:com.apple.Lock-Screen-Settings.extension"
                }
                "audio" => {
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture"
                }
                "accessibility" => return Mac.request_access(),
                "screen-recording" => {
                    if !Mac.screen_access() {
                        Mac.request_screen_access();
                    }
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
                }
                "reveal-bip" => return Mac.reveal_app(),
                _ => return Err("Unknown provider".into()),
            };
            Mac.open(target, false)
        })
        .await
    }

    /// Fetch one visible widget's live state.
    pub async fn widget(source: String) -> Result<JsonValue, String> {
        worker(move || {
            if source == "media" {
                Mac.media()
            } else {
                Mac.limits(&source)
            }
        })
        .await
    }

    /// Send a playback command to the current player.
    pub async fn media(action: String) -> Result<(), String> {
        worker(move || Mac.control(&action)).await
    }

    /// Search Unicode names and shortcodes.
    pub async fn emoji(query: String) -> Result<Vec<ResultRow>, String> {
        worker(move || {
            Ok(bip_core::emoji::search(&kernel()?.data, &query)?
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
        worker(move || bip_core::emoji::customize(&kernel()?.data, &symbol, &action, &text)).await
    }

    /// Return a plain answer or the query with its units reversed.
    pub fn calculation_text(
        query: String,
        answer: String,
        action: String,
    ) -> Result<String, String> {
        kernel()?
            .catalog
            .read()
            .unwrap()
            .calculation_text(&query, &answer, &action)
    }

    /// Query past answers without evaluating them again.
    pub async fn calculations(query: String) -> Result<Vec<ResultRow>, String> {
        worker(move || {
            Ok(calculator::history(&kernel()?.data, &query)?
                .into_iter()
                .map(Into::into)
                .collect())
        })
        .await
    }

    /// Add an accepted answer to the history.
    pub async fn remember(query: String, answer: String) -> Result<(), String> {
        worker(move || calculator::record(&kernel()?.data, &query, &answer)).await
    }

    /// Only public, dated tables are requested, never calculator input.
    pub async fn rates(force: bool) -> Result<(), String> {
        worker(move || {
            let k = kernel()?;
            let rates = calculator::rates(&k.data, force)?;
            k.catalog.write().unwrap().calc.rates = rates;
            Ok(())
        })
        .await
    }

    /// Read or change the selected output or a single application.
    pub async fn audio(action: String, id: String, value: u16) -> Result<JsonValue, String> {
        worker(move || {
            let k = kernel()?;
            let mixer = &k.mixer;
            let device = || id.parse().map_err(|_| "Invalid output");
            match action.as_str() {
                "adjusted" => return Ok(json!(mixer.adjusted()?)),
                "snapshot" => {}
                "output" => mixer.set_output(device()?)?,
                "volume" => mixer.set_volume(device()?, value)?,
                "mute" => mixer.set_muted(device()?, value != 0)?,
                "app-volume" => mixer.set_app_volume(&id, value)?,
                "app-mute" => mixer.set_app_muted(&id, value != 0)?,
                "reset" => mixer.reset_app(&id)?,
                "restore-speakers" => {
                    k.headphones.restore()?;
                    k.notify("headphones");
                    return Ok(JsonValue::Null);
                }
                _ => return Err("Unknown volume action".into()),
            }
            if action != "snapshot" {
                k.notify("audio");
            }
            Ok(json!(mixer.snapshot()?))
        })
        .await
    }

    /// Supported variations of the selected emoji.
    pub fn tones(symbol: String) -> Vec<String> {
        kernel::tones(&symbol)
    }

    /// Copy text without re-recording it in Bip history.
    pub async fn write(text: String, paste: bool) -> Result<String, String> {
        worker(move || {
            Mac.write(&[vec![("public.utf8-plain-text".into(), text.into_bytes())]])?;
            Ok(if paste {
                Mac.paste().err().unwrap_or_default()
            } else {
                kernel()?.notify("copied");
                String::new()
            })
        })
        .await
    }

    /// Read history only from the local store. Enable requires explicit consent.
    pub async fn clipboard(
        action: String,
        id: i64,
        query: String,
        kind: String,
    ) -> Result<JsonValue, String> {
        worker(move || {
            let k = kernel()?;
            let clip = &k.clipboard;
            match action.as_str() {
                "status" => {
                    let mut status = json!(clip.status()?);
                    status["bytes"] = json!(clip.disk_usage()?);
                    return Ok(status);
                }
                "search" => {
                    return Ok(json!(clip.search(
                        &query,
                        (!kind.is_empty()).then_some(kind.as_str()),
                        100
                    )?));
                }
                "enable" | "disable" => {
                    let enabled = action == "enable";
                    if !enabled {
                        clip.stop()?;
                    }
                    k.catalog
                        .write()
                        .unwrap()
                        .edit("clipboard", "enabled", json!(enabled))?;
                    k.reload()?;
                    if enabled {
                        clip.start()?;
                    }
                }
                "pin" | "unpin" => clip.pin(id, action == "pin")?,
                "request" => bip_platform::pasteboard::request_access(&Mac)?,
                "delete" => clip.delete(id)?,
                "delete-range" => {
                    return Ok(json!(format!(
                        "Deleted {} items",
                        clip.delete_range(&query)?
                    )));
                }
                "edit" => clip.edit(id, &query)?,
                "rename" => clip.rename(id, &query)?,
                "text" => return Ok(json!(clip.text(id)?)),
                "paste-plain" => return Ok(json!(clip.paste_plain(id)?)),
                "paste-png" => return Ok(json!(clip.paste_png(id)?)),
                "copy-image-text" => return Ok(json!(clip.copy_image_text(id, &Mac)?)),
                "open" | "reveal" | "quick-look" | "share" => clip.open_entry(id, &action, &Mac)?,
                "copy" | "paste" => {
                    let warning = clip.restore(id, action == "paste")?;
                    if action == "copy" {
                        k.notify("copied");
                    }
                    return Ok(json!(warning));
                }
                "permissions" => Mac.open(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard",
                    false,
                )?,
                _ => return Err("Unknown clipboard action".into()),
            }
            Ok(json!(""))
        })
        .await
    }

    /// The lock and safety timeout are independent of this view.
    pub async fn cleaning(action: String) -> Result<JsonValue, String> {
        worker(move || {
            match action.as_str() {
                "start" => {
                    cleaning::start(Mac)?;
                }
                "stop" => cleaning::stop(),
                "status" => {}
                _ => return Err("Unknown cleaning action".into()),
            }
            Ok(json!(cleaning::status()))
        })
        .await
    }
}
