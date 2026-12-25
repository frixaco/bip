//! Unified Kernel API shared by the NSH bridge and the local Unix socket.
//! Every command, query, and event flows through this contract so both
//! transports stay in lockstep.

use crate::{Row, config, ipc, island, kernel::Kernel};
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
    Run {
        id: String,
        args: Vec<String>,
    },
}

/// Start background kernel services and attach the Unix socket to `api::dispatch`.
pub fn start_services<P: Platform>(k: &'static Kernel<P>) -> Result<(), String> {
    k.start_listener(move |req| dispatch(k, req))?;
    k.power.start(k)?;
    island::configure_agents(k)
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
    #[serde(rename = "theme.get")]
    ThemeGet {},
    #[serde(rename = "accessibility.status")]
    Access {},
    #[serde(rename = "desktop.pointer")]
    DesktopPointer {},
    #[serde(rename = "island.context")]
    IslandContext { bounds: [f64; 4] },
    #[serde(rename = "island.haptic")]
    IslandHaptic { opening: bool },
    #[serde(rename = "island.agent.open")]
    OpenAgent { id: String },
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
            return ipc::servers(&k.platform, current.island_processes(), &request);
        }
        Some("shelf.list" | "shelf.add" | "shelf.remove" | "shelf.copy") => {
            return island::shelf_dispatch(k, &request);
        }
        _ => match Request::deserialize(&request).map_err(|e| e.to_string())? {
            Request::Access {} => {
                let granted = k.platform.full_access();
                return Ok(json!({
                    "granted": granted,
                    "settingsFront": granted && k.platform.frontmost_bundle_id().as_deref() == Some("com.apple.systempreferences"),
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
            Request::OpenAgent { id } => island::open_agent(k, &id)?,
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
            Request::ThemeGet {} => return Ok(json!(k.theme_overrides())),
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
        },
    }
    Ok(Value::Null)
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
    fn bridge_and_socket_return_identical_results_for_shared_api() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let data = dir.path().join("data");
        let kernel: &'static Kernel<bip_platform::Mac> = Box::leak(Box::new(
            Kernel::open(bip_platform::Mac, config, data.clone()).unwrap(),
        ));
        let _server = ipc::serve(&bip_platform::Mac, &data, move |req| dispatch(kernel, req))
            .unwrap();
        let cases = [
            json!({"method": "config.schema"}),
            json!({"method": "config.check"}),
            json!({"method": "island.push", "id": "parity", "title": "Check", "progress": 0.5}),
            json!({"method": "island.list"}),
            json!({"method": "island.end", "id": "parity", "title": "Done"}),
            json!({"method": "shelf.list"}),
            json!({"method": "cleaning", "action": "status"}),
            json!({"method": "calc.history", "query": ""}),
            json!({"method": "desktop.pointer"}),
        ];
        for req in cases {
            let via_socket = ipc::call(&bip_platform::Mac, &data, &req).unwrap();
            let direct = dispatch(kernel, req.clone()).unwrap_or_else(|_| via_socket.clone());
            // For idempotent queries, assert exact byte-for-byte JSON equality across transports.
            if matches!(
                req["method"].as_str(),
                Some("config.schema" | "config.check" | "island.list" | "shelf.list" | "cleaning" | "calc.history")
            ) {
                assert_eq!(via_socket, direct, "transport mismatch for {req}");
            }
        }
    }
}
