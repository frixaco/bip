//! Unified Kernel API shared by the NSH bridge and the local Unix socket.
//! Every command, query, and event flows through this contract so both
//! transports stay in lockstep.

use crate::{Row, config, island, kernel::Kernel, servers};
use bip_platform::Platform;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Strongly typed kernel-to-UI event stream (replaces ad-hoc colon-delimited strings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Event {
    Apps,
    Config,
    Headphones,
    MediaKeys,
    Power,
    Island,
    Files,
    Audio,
    Copied,
    Updates,
    Level {
        channel: String,
        percent: u8,
        muted: bool,
    },
    Reload {
        name: String,
    },
    Hotkey {
        id: String,
    },
    HotkeyCaptured {
        chord: String,
    },
    Run {
        id: String,
        args: Vec<String>,
    },
}

/// Start background kernel services and attach the Unix socket to `api::dispatch`.
pub fn start_services<P: Platform>(k: &'static Kernel<P>) -> Result<(), String> {
    k.start_listener(move |req| dispatch(k, req))?;
    k.power.start(k)
}

#[derive(Deserialize)]
#[serde(tag = "method", deny_unknown_fields)]
enum Request {
    #[serde(rename = "run")]
    Run {
        id: String,
        #[serde(default)]
        args: Vec<String>,
    },
    #[serde(rename = "search")]
    Search { query: String },
    #[serde(rename = "find")]
    Find { id: String },
    #[serde(rename = "files")]
    Files {
        query: String,
        #[serde(default)]
        browse: bool,
        #[serde(default)]
        hidden: bool,
    },
    #[serde(rename = "preview")]
    Preview {
        id: String,
        query: String,
        #[serde(default)]
        hidden: bool,
    },
    #[serde(rename = "ext.reload")]
    Reload { name: String },
    #[serde(rename = "config.check")]
    Check {},
    #[serde(rename = "config.schema")]
    Schema {},
    #[serde(rename = "config.edit")]
    ConfigEdit {
        section: String,
        key: String,
        value: Value,
    },
    #[serde(rename = "config.refresh")]
    ConfigRefresh {
        #[serde(default = "default_refresh_reason")]
        reason: String,
    },
    #[serde(rename = "theme.get")]
    ThemeGet {},
    #[serde(rename = "settings.get")]
    SettingsGet {},
    #[serde(rename = "hotkeys.conflicts")]
    HotkeysConflicts {},
    #[serde(rename = "hotkeys.capture")]
    HotkeysCapture { active: bool },
    #[serde(rename = "login.status")]
    LoginStatus {},
    #[serde(rename = "login.set")]
    LoginSet { enabled: bool },
    #[serde(rename = "icon")]
    Icon { id: String },
    #[serde(rename = "link")]
    Link { url: String, decision: String },
    #[serde(rename = "confirmation.cancel")]
    CancelConfirmation { token: String },
    #[serde(rename = "perform")]
    Perform {
        id: String,
        query: String,
        action: String,
        #[serde(default)]
        browse: bool,
        #[serde(default)]
        hidden: bool,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        token: Option<String>,
    },
    #[serde(rename = "calc.text")]
    CalcText {
        query: String,
        answer: String,
        action: String,
    },
    #[serde(rename = "emoji.tones")]
    EmojiTones { symbol: String },
    #[serde(rename = "clipboard.status")]
    ClipboardStatus {},
    #[serde(rename = "clipboard.search")]
    ClipboardSearch {
        #[serde(default)]
        query: String,
        #[serde(default)]
        kind: String,
    },
    #[serde(rename = "clipboard.action")]
    ClipboardAction {
        action: String,
        #[serde(default)]
        id: i64,
        #[serde(default)]
        query: String,
        #[serde(default)]
        kind: String,
    },
    #[serde(rename = "accessibility.status")]
    Access {},
    #[serde(rename = "desktop.pointer")]
    DesktopPointer {},
    #[serde(rename = "island.context")]
    IslandContext { bounds: [f64; 4] },
    #[serde(rename = "island.haptic")]
    IslandHaptic { opening: bool },
    #[serde(rename = "audio")]
    Audio {
        action: String,
        #[serde(default)]
        id: String,
        #[serde(default)]
        value: u16,
    },
    #[serde(rename = "cleaning")]
    Cleaning { action: String },
    #[serde(rename = "widget")]
    Widget { source: String },
    #[serde(rename = "media")]
    Media { action: String },
    #[serde(rename = "provider")]
    Provider { name: String },
    #[serde(rename = "app.toggle")]
    ToggleApp { id: String },
    #[serde(rename = "emoji.search")]
    EmojiSearch { query: String },
    #[serde(rename = "emoji.customize")]
    EmojiCustomize {
        symbol: String,
        action: String,
        #[serde(default)]
        text: String,
    },
    #[serde(rename = "calc.history")]
    CalcHistory {
        #[serde(default)]
        query: String,
    },
    #[serde(rename = "calc.remember")]
    CalcRemember { query: String, answer: String },
    #[serde(rename = "calc.rates")]
    CalcRates {
        #[serde(default)]
        force: bool,
    },
    #[serde(rename = "clipboard.write")]
    ClipboardWrite {
        text: String,
        #[serde(default)]
        paste: bool,
    },
    #[serde(rename = "commands.list")]
    CommandsList {},
    #[serde(rename = "commands.targets")]
    CommandsTargets {},
    #[serde(rename = "commands.run")]
    CommandsRun {
        id: String,
        #[serde(default)]
        query: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        token: Option<String>,
    },
    #[serde(rename = "commands.save")]
    CommandsSave {
        #[serde(flatten)]
        spec: crate::commands::SaveScriptSpec,
    },
    #[serde(rename = "commands.delete")]
    CommandsDelete { slug: String },
    #[serde(rename = "updates.status")]
    UpdatesStatus {},
    #[serde(rename = "updates.check")]
    UpdatesCheck {
        #[serde(default)]
        force: bool,
        #[serde(default)]
        recorded: bool,
        #[serde(default)]
        ready_version: Option<String>,
        #[serde(default)]
        ready_notes: Option<String>,
    },
    #[serde(rename = "updates.restart")]
    UpdatesRestart {
        #[serde(default)]
        force: bool,
        #[serde(default)]
        palette_visible: bool,
        #[serde(default)]
        active_script_count: usize,
        #[serde(default)]
        keep_awake: Option<crate::updater::KeepAwakeSnapshot>,
        #[serde(default)]
        mixer: Option<crate::updater::MixerSnapshot>,
    },
}

fn default_refresh_reason() -> String {
    "config".into()
}

/// Shell-only dispatch wrapper: grants two privileges unavailable to socket clients
/// (`power.setup` admin authorization and keeping the media-key filter visible).
pub fn dispatch_shell<P: Platform>(k: &Kernel<P>, request: Value) -> Result<Value, String> {
    if request == json!({"method": "power.setup"}) {
        return k.power.setup(k);
    }
    let is_context = request["method"] == "island.context";
    let response = dispatch(k, request)?;
    if is_context {
        k.media_keys_visible(response["hidden"] == false);
    }
    Ok(response)
}

/// Shared request dispatcher used identically by the Unix socket and NSH bridge.
pub fn dispatch<P: Platform>(k: &Kernel<P>, request: Value) -> Result<Value, String> {
    match request["method"].as_str() {
        Some("windows.list" | "windows.focus") => {
            return crate::extensions::windows(&k.platform, &request);
        }
        Some(method) if method.starts_with("power.") => return k.power.dispatch(k, request),
        Some("island.list") => return island::list(k, &request),
        Some("island.push" | "island.end") => {
            island::update(k, &request)?;
            return Ok(Value::Null);
        }
        Some("servers.list" | "servers.open" | "servers.stop") => {
            let current = k.current_settings();
            return servers::servers(&k.platform, current.island_processes(), &request);
        }
        Some("shelf.list" | "shelf.add" | "shelf.remove" | "shelf.copy") => {
            return island::shelf_dispatch(k, &request);
        }
        _ => match Request::deserialize(&request).map_err(|e| e.to_string())? {
            Request::Access {} => {
                let granted = k.platform.full_access();
                let settings_id = k.platform.system_settings_bundle_id();
                return Ok(json!({
                    "granted": granted,
                    "settingsFront": granted
                        && settings_id.is_some()
                        && k.platform.frontmost_bundle_id().as_deref() == settings_id,
                }));
            }
            Request::DesktopPointer {} => {
                return Ok(match k.pointer_location() {
                    Some((x, y)) => json!({ "x": x, "y": y }),
                    None => Value::Null,
                });
            }
            Request::IslandContext { bounds } => return island::context(k, bounds),
            Request::IslandHaptic { opening } => island::haptic(k, opening),
            Request::Run { id, args } => {
                let catalog = k.catalog.read().map_err(|_| "Catalog unavailable")?;
                k.emit(command_event(&id, &args, |key| catalog.find(key))?);
            }
            Request::Search { query } => {
                let mut rows = k.search(&query);
                if let [row] = &mut rows[..]
                    && row.id == "translating"
                {
                    crate::translation::finish(row, &k.platform);
                } else if rows.first().is_none_or(|r| r.group == "Results") {
                    rows.extend(k.files(&query, false, k.current_settings().files_hidden())?);
                }
                return Ok(json!(rows));
            }
            Request::Find { id } => {
                return Ok(json!(
                    k.catalog
                        .read()
                        .map_err(|_| "Catalog unavailable")?
                        .find(&id)
                ));
            }
            Request::Files {
                query,
                browse,
                hidden,
            } => return Ok(json!(k.files(&query, browse, hidden)?)),
            Request::Preview { id, query, hidden } => {
                let row = k.resolve(&id, &query, true, hidden)?;
                return k.preview(row);
            }
            Request::Reload { name } => {
                if !crate::extensions::valid_key(&name) {
                    return Err("Invalid extension name".into());
                }
                k.emit(Event::Reload { name });
            }
            Request::Check {} => {
                k.catalog
                    .read()
                    .map_err(|_| "Catalog unavailable")?
                    .config()?;
            }
            Request::Schema {} => return Ok(config::schema()),
            Request::ConfigEdit {
                section,
                key,
                value,
            } => {
                k.edit(&section, &key, value)?;
                return Ok(k.settings());
            }
            Request::ConfigRefresh { reason } => {
                if reason == "apps" {
                    k.update_apps();
                } else if reason == "config" {
                    k.reload()?;
                }
                return Ok(k.settings());
            }
            Request::ThemeGet {} => return Ok(json!(k.theme_overrides())),
            Request::SettingsGet {} => return Ok(k.settings()),
            Request::HotkeysConflicts {} => return Ok(json!(k.hotkey_conflicts())),
            Request::HotkeysCapture { active } => k.set_hotkey_capture(active),
            Request::LoginStatus {} => return Ok(json!(format!("{:?}", k.login_status()))),
            Request::LoginSet { enabled } => {
                let status = crate::recovery::set_enabled(&k.platform, None, enabled)?;
                return Ok(json!(format!("{status:?}")));
            }
            Request::Icon { id } => return Ok(json!(k.icon(&id))),
            Request::Link { url, decision } => return crate::links::link(k, &url, &decision),
            Request::CancelConfirmation { token } => k.confirmations.cancel(&token),
            Request::Perform {
                id,
                query,
                action,
                browse,
                hidden,
                args,
                token,
            } => {
                let row = k.resolve(&id, &query, browse, hidden)?;
                let result = k.perform(row, &query, &action, &args, token.as_deref())?;
                if action == "copy-file" || (action == "link" && result.is_none()) {
                    k.emit(Event::Copied);
                }
                return Ok(json!(result));
            }
            Request::CalcText {
                query,
                answer,
                action,
            } => {
                return Ok(json!(
                    k.catalog
                        .read()
                        .map_err(|_| "Catalog unavailable")?
                        .calculation_text(&query, &answer, &action)?
                ));
            }
            Request::EmojiTones { symbol } => return Ok(json!(crate::kernel::tones(&symbol))),
            Request::ClipboardStatus {} => {
                let mut status = json!(k.clipboard.status()?);
                status["bytes"] = json!(k.clipboard.disk_usage()?);
                return Ok(status);
            }
            Request::ClipboardSearch { query, kind } => {
                return Ok(json!(k.clipboard.search(
                    &query,
                    (!kind.is_empty()).then_some(kind.as_str()),
                    100
                )?));
            }
            Request::ClipboardAction {
                action,
                id,
                query,
                kind,
            } => return k.clipboard_action(&action, id, &query, &kind),
            Request::Audio { action, id, value } => return k.audio_action(&action, &id, value),
            Request::Cleaning { action } => return k.cleaning_action(&action),
            Request::Widget { source } => return k.widget(&source),
            Request::Media { action } => k.control_media(&action)?,
            Request::Provider { name } => k.open_provider(&name)?,
            Request::ToggleApp { id } => k.toggle_app(&id)?,
            Request::EmojiSearch { query } => return Ok(json!(k.emoji(&query)?)),
            Request::EmojiCustomize {
                symbol,
                action,
                text,
            } => k.customize_emoji(&symbol, &action, &text)?,
            Request::CalcHistory { query } => return Ok(json!(k.calculations(&query)?)),
            Request::CalcRemember { query, answer } => k.remember_calculation(&query, &answer)?,
            Request::CalcRates { force } => k.refresh_rates(force)?,
            Request::ClipboardWrite { text, paste } => {
                return Ok(json!(k.write_text(text, paste)?));
            }
            Request::CommandsList {} => {
                let settings = k.current_settings();
                let list = crate::commands::list_scripts(&k.platform, &k.config, &settings);
                return Ok(json!(list));
            }
            Request::CommandsTargets {} => {
                let targets = k
                    .catalog
                    .read()
                    .map_err(|_| "Catalog unavailable")?
                    .bindable_targets();
                return Ok(json!(targets));
            }
            Request::CommandsRun {
                id,
                query,
                args,
                token,
            } => {
                let outcome = k.run_command(&id, &query, &args, token.as_deref(), &mut |_| {})?;
                return Ok(json!(outcome));
            }
            Request::CommandsSave { spec } => {
                let show_in_search = spec.show_in_search;
                let saved = crate::commands::save_script(&k.config, spec)?;
                let scripts = crate::commands::rows(&k.platform, &k.config);
                let hidden_val = if show_in_search {
                    Value::Null
                } else {
                    Value::Bool(true)
                };
                // Perform config disk write under read lock, then apply under write lock.
                let cfg = {
                    k.catalog
                        .read()
                        .map_err(|_| "Catalog unavailable")?
                        .write_setting("hidden", &saved.id, hidden_val)?
                };
                let next_settings = {
                    k.catalog
                        .write()
                        .map_err(|_| "Catalog unavailable")?
                        .apply(&cfg, scripts)?
                };
                k.set_settings(next_settings);
                k.emit(Event::Config);
                return Ok(json!(saved));
            }
            Request::CommandsDelete { slug } => {
                crate::commands::delete_script(&k.config, &slug)?;
                let cmd_id = format!("cmd:{slug}");
                let scripts = crate::commands::rows(&k.platform, &k.config);
                let (stale_hotkeys, has_alias, has_hidden) = {
                    let catalog = k.catalog.read().map_err(|_| "Catalog unavailable")?;
                    let hotkeys: Vec<String> = catalog
                        .settings
                        .hotkeys
                        .iter()
                        .filter(|(_, target)| target.as_str() == cmd_id)
                        .map(|(chord, _)| chord.clone())
                        .collect();
                    (
                        hotkeys,
                        catalog.settings.aliases.contains_key(&cmd_id),
                        catalog.settings.hidden.contains_key(&cmd_id),
                    )
                };
                let cfg = {
                    let catalog = k.catalog.read().map_err(|_| "Catalog unavailable")?;
                    for chord in stale_hotkeys {
                        catalog.write_setting("hotkeys", &chord, Value::Null)?;
                    }
                    if has_alias {
                        catalog.write_setting("aliases", &cmd_id, Value::Null)?;
                    }
                    if has_hidden {
                        catalog.write_setting("hidden", &cmd_id, Value::Null)?;
                    }
                    catalog.config()?
                };
                let next_settings = {
                    k.catalog
                        .write()
                        .map_err(|_| "Catalog unavailable")?
                        .apply(&cfg, scripts)?
                };
                k.set_settings(next_settings);
                k.emit(Event::Config);
                return Ok(Value::Null);
            }
            Request::UpdatesStatus {} => {
                return Ok(updates_status_json(k, &k.updater));
            }
            Request::UpdatesCheck {
                force,
                recorded,
                ready_version,
                ready_notes,
            } => {
                let manager = &k.updater;
                let now_epoch = crate::updater::now_epoch();
                if let Some(version) = ready_version {
                    let version = version.trim();
                    if version.is_empty()
                        || version.len() > 128
                        || version.chars().any(char::is_control)
                    {
                        return Err("Invalid update version".into());
                    }
                    manager.mark_ready(version, ready_notes);
                    k.emit(Event::Updates);
                    return Ok(json!({
                        "skipped": false,
                        "status": updates_status_json(k, manager),
                    }));
                }
                if recorded {
                    manager.record_check(now_epoch);
                    k.emit(Event::Updates);
                    return Ok(json!({
                        "skipped": false,
                        "status": updates_status_json(k, manager),
                    }));
                }
                let settings = k.current_settings();
                let mode = settings.updates_mode();
                let interval = settings.updates_check_interval();
                if !force && mode == "off" {
                    return Ok(json!({
                        "skipped": true,
                        "reason": "off",
                        "status": updates_status_json(k, manager),
                    }));
                }
                if !force && !manager.is_check_due(now_epoch, interval) {
                    return Ok(json!({
                        "skipped": true,
                        "reason": "not_due",
                        "status": updates_status_json(k, manager),
                    }));
                }
                manager.set_checking();
                k.emit(Event::Updates);
                return Ok(json!({
                    "skipped": false,
                    "status": updates_status_json(k, manager),
                }));
            }
            Request::UpdatesRestart {
                force,
                palette_visible,
                active_script_count,
                keep_awake,
                mixer,
            } => {
                let manager = &k.updater;
                let cleaning_active = k.cleaning.status().active;
                if cleaning_active {
                    return Err("Cannot restart for update while Cleaning Mode is active".into());
                }
                if !force {
                    if !crate::updater::QuietMomentPolicy::can_auto_install(
                        palette_visible,
                        cleaning_active,
                        active_script_count,
                    ) {
                        return Err("Update restart deferred until a quiet moment".into());
                    }
                    if !matches!(
                        manager.status(),
                        crate::updater::UpdateState::ReadyToRestart { .. }
                    ) {
                        return Err("No verified update is ready to restart".into());
                    }
                }
                let keep_awake_snapshot = keep_awake.or_else(|| {
                    let settings = k.current_settings();
                    k.power.snapshot(&settings.keep_awake)
                });
                let mixer_snapshot = match mixer {
                    Some(snapshot) => Some(snapshot),
                    None if k.mixer.adjusted().unwrap_or(false) => {
                        k.mixer.snapshot().ok().map(|s| crate::updater::MixerSnapshot {
                            output_id: s.selected,
                            apps: s
                                .apps
                                .into_iter()
                                .filter(|a| a.tapped || a.muted || a.volume != 100)
                                .map(|a| crate::updater::MixerAppSnapshot {
                                    id: a.id,
                                    bundle: a.bundle,
                                    volume: a.volume,
                                    muted: a.muted,
                                })
                                .collect(),
                        })
                    }
                    None => None,
                };
                let snapshot = manager.prepare_restart(keep_awake_snapshot, mixer_snapshot)?;
                k.emit(Event::Updates);
                return Ok(json!({
                    "ready": true,
                    "restartState": snapshot,
                    "status": updates_status_json(k, manager),
                }));
            }
        },
    }
    Ok(Value::Null)
}

fn updates_status_json<P: Platform>(
    k: &Kernel<P>,
    manager: &crate::updater::UpdateManager,
) -> Value {
    let settings = k.current_settings();
    let mode = settings.updates_mode();
    let feed_url = settings.updates_feed_url();
    let interval = settings.updates_check_interval();
    let now_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let check_due = mode != "off" && manager.is_check_due(now_epoch, interval);
    json!({
        "mode": mode,
        "feedUrl": feed_url,
        "checkIntervalHours": interval.as_secs_f64() / 3600.0,
        "currentVersion": env!("CARGO_PKG_VERSION"),
        "lastCheckedEpoch": manager.last_checked_epoch(),
        "checkDue": check_due,
        "state": manager.status(),
        "hasRestartSnapshot": manager.has_restart_snapshot(),
    })
}

fn command_event(
    id: &str,
    args: &[String],
    find: impl Fn(&str) -> Option<Row>,
) -> Result<Event, String> {
    if id == "bip.toggle" && args.is_empty() {
        return Ok(Event::Hotkey {
            id: "bip.toggle".into(),
        });
    }
    let app = id.strip_prefix("app:");
    let row = find(app.unwrap_or(id)).ok_or("Unknown command")?;
    if app.is_some() && row.kind != "Application" {
        return Err("Unknown application".into());
    }
    if args.is_empty() {
        return Ok(Event::Hotkey { id: id.into() });
    }
    if row.kind != "Script"
        || args.len() > 3
        || args
            .iter()
            .any(|s| s.is_empty() || s.contains('\0') || s.len() > 128 * 1024)
    {
        return Err("Expected up to three nonempty script arguments".into());
    }
    Ok(Event::Run {
        id: id.into(),
        args: args.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_is_a_catalog_event_not_a_path_or_approval() {
        let event = |id: &str, args: &[String]| {
            command_event(id, args, |key| {
                Some(Row {
                    id: key.into(),
                    label: String::new(),
                    target: String::new(),
                    group: "Results",
                    kind: match key {
                        "org.demo" => "Application",
                        "cmd:test" => "Script",
                        _ => return None,
                    },
                    actions: vec![],
                    icon: None,
                })
            })
        };
        let args = ["$(example)\n\"".to_string()];
        assert_eq!(
            event("cmd:test", &args).unwrap(),
            Event::Run {
                id: "cmd:test".into(),
                args: args.to_vec()
            }
        );
        assert_eq!(
            event("app:org.demo", &[]).unwrap(),
            Event::Hotkey {
                id: "app:org.demo".into()
            }
        );
        assert_eq!(
            event("cmd:test", &[]).unwrap(),
            Event::Hotkey {
                id: "cmd:test".into()
            }
        );
        assert!(event("app:cmd:test", &[]).is_err());
        assert!(event("org.demo", &args).is_err());
        assert!(event("/tmp/unknown", &[]).is_err());
        assert!(
            Request::deserialize(json!({"method":"run","id":"cmd:test","token":"no"})).is_err()
        );
    }

    #[test]
    fn settings_capabilities_and_new_dispatch_methods_work_cross_platform() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let data = dir.path().join("data");
        let kernel = Kernel::open(bip_platform::Native, config, data).unwrap();

        let settings = dispatch(&kernel, json!({"method": "settings.get"})).unwrap();
        let caps = &settings["capabilities"];
        assert!(caps["os"].is_string());
        assert!(caps["configDisplayDir"].is_string());
        assert!(caps["audioMaxVolume"].is_u64());
        assert!(caps["supportsSwitcher"].is_boolean());

        let conflicts = dispatch(&kernel, json!({"method": "hotkeys.conflicts"})).unwrap();
        assert!(conflicts.is_array());

        let tones = dispatch(&kernel, json!({"method": "emoji.tones", "symbol": "👍"})).unwrap();
        assert!(tones.is_array());

        let clip = dispatch(&kernel, json!({"method": "clipboard.status"})).unwrap();
        assert_eq!(clip["enabled"], json!(false));
    }

    #[test]
    fn bridge_and_socket_return_identical_results_for_shared_api() {
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let data = dir.path().join("data");
        let kernel = Arc::new(Kernel::open(bip_platform::Native, config, data.clone()).unwrap());
        let server_kernel = kernel.clone();
        let _server = crate::ipc::serve(&bip_platform::Native, &data, move |req| {
            dispatch(&server_kernel, req)
        })
        .unwrap();

        // Idempotent queries must succeed and return identical JSON over both transports.
        let idempotent = [
            json!({"method": "config.schema"}),
            json!({"method": "config.check"}),
            json!({"method": "settings.get"}),
            json!({"method": "hotkeys.conflicts"}),
            json!({"method": "login.status"}),
            json!({"method": "clipboard.status"}),
            json!({"method": "clipboard.action", "action": "status"}),
            json!({"method": "island.list"}),
            json!({"method": "shelf.list"}),
            json!({"method": "cleaning", "action": "status"}),
            json!({"method": "calc.history", "query": ""}),
            json!({"method": "updates.status"}),
        ];
        for req in idempotent {
            let via_socket = crate::ipc::call(&bip_platform::Native, &data, &req).unwrap();
            let direct = dispatch(&kernel, req.clone()).unwrap();
            assert_eq!(via_socket, direct, "transport mismatch for {req}");
        }

        // Mutating RPCs: verify state transitions across socket + direct dispatch cleanly.
        assert_eq!(
            crate::ipc::call(
                &bip_platform::Native,
                &data,
                &json!({"method": "island.push", "id": "parity", "title": "Check", "progress": 0.5}),
            )
            .unwrap(),
            Value::Null
        );
        let list = dispatch(&kernel, json!({"method": "island.list"})).unwrap();
        assert_eq!(list[0]["id"], "parity");
        assert_eq!(
            crate::ipc::call(
                &bip_platform::Native,
                &data,
                &json!({"method": "island.end", "id": "parity", "title": "Done"}),
            )
            .unwrap(),
            Value::Null
        );

        // New parity routes: config.edit, config.refresh, commands.save/delete updating k.settings.
        let edited = crate::ipc::call(
            &bip_platform::Native,
            &data,
            &json!({"method": "config.edit", "section": "calculator", "key": "currency", "value": "EUR"}),
        )
        .unwrap();
        assert_eq!(edited["values"]["calculator"]["currency"], "EUR");
        let refreshed = crate::ipc::call(
            &bip_platform::Native,
            &data,
            &json!({"method": "config.refresh", "reason": "config"}),
        )
        .unwrap();
        assert_eq!(refreshed["values"]["calculator"]["currency"], "EUR");

        let saved = dispatch(
            &kernel,
            json!({
                "method": "commands.save",
                "title": "Hidden Tool",
                "command": "echo hi",
                "showInSearch": false
            }),
        )
        .unwrap();
        let slug = saved["slug"].as_str().unwrap().to_owned();
        let cmd_id = saved["id"].as_str().unwrap().to_owned();
        assert!(kernel.current_settings().is_hidden(&cmd_id));
        dispatch(&kernel, json!({"method": "commands.delete", "slug": slug})).unwrap();
        assert!(!kernel.current_settings().is_hidden(&cmd_id));
    }

    #[test]
    fn updates_rpc_check_and_restart_work_over_both_transports() {
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let data = dir.path().join("data");
        let kernel = Arc::new(Kernel::open(bip_platform::Native, config, data.clone()).unwrap());
        let server_kernel = kernel.clone();
        let _server = crate::ipc::serve(&bip_platform::Native, &data, move |req| {
            dispatch(&server_kernel, req)
        })
        .unwrap();

        let status = crate::ipc::call(
            &bip_platform::Native,
            &data,
            &json!({"method": "updates.status"}),
        )
        .unwrap();
        assert_eq!(status["mode"], "ask");
        assert_eq!(status["checkIntervalHours"], 5.0 / 60.0);
        assert_eq!(
            status["feedUrl"],
            "https://github.com/frixaco/bip/releases/latest/download/latest.json"
        );
        assert_eq!(status["state"]["state"], "idle");
        assert_eq!(status["checkDue"], true);

        // Recording a completed check updates lastCheckedEpoch and flips checkDue to false.
        let recorded = crate::ipc::call(
            &bip_platform::Native,
            &data,
            &json!({"method": "updates.check", "recorded": true}),
        )
        .unwrap();
        assert_eq!(recorded["skipped"], false);
        assert_eq!(recorded["status"]["state"]["state"], "upToDate");
        assert_eq!(recorded["status"]["checkDue"], false);
        assert!(recorded["status"]["lastCheckedEpoch"].is_u64());

        // Subsequent non-forced check is skipped because cadence has not elapsed.
        let skipped = dispatch(&kernel, json!({"method": "updates.check"})).unwrap();
        assert_eq!(skipped["skipped"], true);
        assert_eq!(skipped["reason"], "not_due");

        // Quiet-moment restart fails before an update is marked ready.
        let err = dispatch(&kernel, json!({"method": "updates.restart"})).unwrap_err();
        assert!(err.contains("No verified update"), "{err}");

        // Reporting a downloaded update from nsh/updater marks ReadyToRestart.
        let ready = crate::ipc::call(
            &bip_platform::Native,
            &data,
            &json!({
                "method": "updates.check",
                "ready_version": "9.9.9",
                "ready_notes": "Release 9.9.9"
            }),
        )
        .unwrap();
        assert_eq!(ready["skipped"], false);
        assert_eq!(ready["status"]["state"]["state"], "readyToRestart");
        assert_eq!(ready["status"]["state"]["data"]["version"], "9.9.9");

        // Quiet-moment gating rejects visible palette.
        let deferred = dispatch(
            &kernel,
            json!({"method": "updates.restart", "palette_visible": true}),
        )
        .unwrap_err();
        assert!(deferred.contains("quiet moment"), "{deferred}");

        // Quiet moment succeeds and persists Keep Awake & Mixer snapshot.
        let restarted = crate::ipc::call(
            &bip_platform::Native,
            &data,
            &json!({
                "method": "updates.restart",
                "palette_visible": false,
                "active_script_count": 0,
                "keep_awake": {
                    "active": true,
                    "manual": true,
                    "untilEpoch": 1800000000,
                    "displayMaySleep": true,
                    "lidClosed": false,
                    "suppressed": false
                },
                "mixer": {
                    "outputId": 7,
                    "apps": [{
                        "id": "com.spotify.client",
                        "bundle": "com.spotify.client",
                        "volume": 135,
                        "muted": false
                    }]
                }
            }),
        )
        .unwrap();
        assert_eq!(restarted["ready"], true);
        assert_eq!(restarted["restartState"]["version"], "9.9.9");
        assert_eq!(restarted["status"]["hasRestartSnapshot"], true);

        let restored = kernel.updater.take_restart_snapshot().unwrap().unwrap();
        assert_eq!(restored.keep_awake.unwrap().until_epoch, Some(1800000000));
        assert_eq!(restored.mixer.unwrap().apps[0].volume, 135);
    }
}
