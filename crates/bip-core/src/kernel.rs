use crate::{
    Catalog, Row,
    audio::{Headphones, Mixer},
    clipboard::{Clipboard, Filters},
    commands::{self, Outcome},
    recovery::{self, Recovery, Startup},
};
use async_channel::{Receiver, Sender};
use bip_platform::{
    Accessibility, Desktop, Hotkeys, Mac, Region,
    island::{IslandDisplay, MediaKeys},
    launcher::Launcher,
    pasteboard::Pasteboard,
    processes::LocalSocket,
    switcher::Switcher,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, RwLock},
};

pub struct Kernel {
    pub catalog: RwLock<Catalog>,
    pub config: PathBuf,
    pub data: PathBuf,
    pub clipboard: Clipboard,
    pub headphones: Headphones,
    pub mixer: Mixer,
    pub power: crate::power::Manager,
    pub events: Receiver<String>,
    sender: Sender<String>,
    watchers: Mutex<Vec<Box<dyn Send>>>,
    diagnostics: Mutex<Registration>,
}

#[derive(Default)]
struct Registration {
    warnings: Vec<String>,
    shortcut_error: Option<String>,
    needs_accessibility: bool,
    media_keys: Option<Box<dyn Send>>,
    media_key_error: Option<String>,
    switcher_error: Option<String>,
}

impl Registration {
    /// Publish the reason and release the tap together. A heartbeat can
    /// pause a subscription, but only registration can start one.
    fn pause_if_conflicted(&mut self, check: impl FnOnce() -> Result<(), &'static str>) -> bool {
        if self.media_keys.is_some()
            && let Err(reason) = check()
        {
            self.media_keys = None;
            self.media_key_error = Some(reason.into());
            return true;
        }
        false
    }
}

static INSTANCE: OnceLock<Result<Kernel, String>> = OnceLock::new();
static STARTUP: OnceLock<Result<Startup, String>> = OnceLock::new();

/// A UI reload must neither count as a crash nor hand off to launchd twice.
pub fn attach_shell() -> Result<bool, String> {
    recovery::shell_thread();
    STARTUP
        .get_or_init(|| recovery::start(&Mac, &Mac.prototype_data()?))
        .as_ref()
        .map(|startup| matches!(startup, Startup::Run(_)))
        .map_err(Clone::clone)
}

pub fn recovery() -> Option<&'static Recovery> {
    match STARTUP.get()? {
        Ok(Startup::Run(state)) => state.as_ref(),
        _ => None,
    }
}

pub fn kernel() -> Result<&'static Kernel, String> {
    INSTANCE
        .get_or_init(Kernel::open)
        .as_ref()
        .map_err(Clone::clone)
}

impl Kernel {
    fn open() -> Result<Self, String> {
        let home = std::env::home_dir().ok_or("Home folder unavailable")?;
        let config = std::env::var_os("BIP_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config/bip-prototype"));
        let data = Mac.prototype_data()?;
        fs::create_dir_all(&config).map_err(|e| e.to_string())?;
        let mut catalog = Catalog::load(&Mac, data.clone(), config.join("config.toml"))?;
        catalog.calc.time_zone = Mac.zone();
        catalog.calc.currency = Mac.currency();
        let (sender, events) = async_channel::unbounded();
        let mut watchers = vec![];
        let mut filters = Filters {
            enabled: false,
            ..Filters::default()
        };
        if let Ok(settings) = catalog.config() {
            filters = Filters::from_config(&settings.doc)?;
            filters.enabled = catalog.preferences["clipboard"]["enabled"] == true;
            let tx = sender.clone();
            match settings.watch(move || {
                let _ = tx.try_send("config".into());
            }) {
                Ok(watch) => watchers.push(watch),
                Err(e) => catalog.warning = Some(e),
            }
        }
        let clipboard = Clipboard::open(Mac, &data, filters)?;
        let tx = sender.clone();
        let headphones = Headphones::new(Mac, &data, move || {
            let _ = tx.try_send("headphones".into());
        });
        if let Err(error) =
            headphones.set_enabled(catalog.preferences["audio"]["pause_on_disconnect"] == true)
        {
            catalog.warning = Some(error);
        }
        Ok(Self {
            catalog: RwLock::new(catalog),
            config,
            data,
            clipboard,
            headphones,
            mixer: Mixer::new(Mac),
            power: crate::power::Manager::default(),
            sender,
            events,
            watchers: Mutex::new(watchers),
            diagnostics: Mutex::default(),
        })
    }

    pub fn notify(&self, event: &str) {
        let _ = self.sender.try_send(event.into());
    }

    /// A rejected shortcut stays in the saved configuration. Keep its diagnostic
    /// across unrelated refreshes until the next registration attempt.
    pub fn register(&'static self) {
        if !Mac.interactive() {
            return;
        }
        let mut guards = self.watchers.lock().unwrap();
        static APPS: OnceLock<Result<(), String>> = OnceLock::new();
        let watch = APPS.get_or_init(|| {
            guards.push(Mac.watch_apps(move || self.notify("apps"))?);
            Ok(())
        });
        let mut warnings = Mac.bind(self.catalog.read().unwrap().bindings(), move |command| {
            bip_platform::pasteboard::remember_target(&Mac);
            self.notify(&format!("key:{command}"))
        });
        if let Err(e) = watch {
            warnings.push(e.clone());
        }
        let shortcut_error = Mac
            .register_toggle(move || {
                bip_platform::pasteboard::remember_target(&Mac);
                self.notify("key:bip.toggle")
            })
            .err();
        let island = self.catalog.read().unwrap().preferences["island"].clone();
        let switcher = self.catalog.read().unwrap().preferences["switcher"].clone();
        let switcher_error = Mac
            .configure_switcher(
                switcher["enabled"] == true,
                switcher["window_pictures"] != false,
                switcher["hide_apps_without_windows"]
                    .as_str()
                    .unwrap_or("all"),
            )
            .err();
        let enabled = island["enabled"] == true && island["media_keys"] == true;
        let mut registration = self.diagnostics.lock().unwrap();
        registration.switcher_error = switcher_error;
        registration.warnings = warnings;
        registration.shortcut_error = shortcut_error;
        registration.needs_accessibility = enabled && !Mac.full_access();
        registration.media_key_error = None;
        if !enabled || registration.needs_accessibility {
            registration.media_keys = None;
        } else if registration.media_keys.is_some() {
            registration.pause_if_conflicted(|| Mac.check_media_key_conflicts());
        } else {
            match Mac.watch_media_keys(move |kind, level, muted| {
                let percent = (level * 100.0).round() as u8;
                self.notify(&format!("level:{kind}:{percent}:{muted}"));
            }) {
                Ok(guard) => registration.media_keys = Some(guard),
                Err(e) => registration.media_key_error = Some(e),
            }
        }
    }

    pub fn media_keys_visible(&self, visible: bool) {
        let mut registration = self.diagnostics.lock().unwrap();
        if registration.pause_if_conflicted(|| Mac.check_media_key_conflicts()) {
            self.notify("media-keys");
        } else if registration.media_keys.is_some() {
            Mac.media_keys_visible(visible);
        }
    }

    pub fn update_apps(&self) {
        let installed = Mac.bundles();
        let running = Mac.running();
        self.catalog
            .write()
            .unwrap()
            .replace_apps(installed, running);
    }

    pub fn reload(&self) -> Result<(), String> {
        let config = self.catalog.read().unwrap().config();
        let (filters, pause) = config
            .and_then(|config| {
                let mut filters = Filters::from_config(&config.doc)?;
                let scripts = commands::rows(&self.config);
                let mut c = self.catalog.write().unwrap();
                c.apply(&config.doc, scripts)?;
                filters.enabled = c.preferences["clipboard"]["enabled"] == true;
                Ok((
                    filters,
                    c.preferences["audio"]["pause_on_disconnect"] == true,
                ))
            })
            .inspect_err(|e| self.catalog.write().unwrap().warning = Some(e.clone()))?;
        self.clipboard.set_filters(filters)?;
        self.headphones.set_enabled(pause)?;
        self.power.refresh(self)?;
        crate::island::configure_agents(self)
    }

    pub fn settings(&self) -> Value {
        let c = self.catalog.read().unwrap();
        let mut sources = json!({});
        if let Ok(config) = c.config() {
            for (section, table) in config.doc.iter() {
                if let Some(table) = table.as_table_like() {
                    for (key, _) in table.iter() {
                        let path = config.source(section, key);
                        sources[format!("{section}.{key}")] =
                            json!(path.strip_prefix(&self.config).unwrap_or(&path));
                    }
                }
            }
        }
        let sites: serde_json::Map<_, _> = crate::catalog::SITES
            .iter()
            .map(|(key, _, url)| (key.to_string(), json!(url)))
            .collect();
        let registration = self.diagnostics.lock().unwrap();
        json!({
            "values": c.preferences, "sites": sites, "sources": sources, "warning": c.warning,
            "files": c.files.is_some(), "bindings": registration.warnings,
            "shortcutError": registration.shortcut_error, "currency": c.calc.currency,
            "needsAccessibility": registration.needs_accessibility,
            "mediaKeyError": registration.media_key_error,
            "switcherError": registration.switcher_error,
            "screenAccess": Mac.screen_access(),
            "headphones": self.headphones.status().ok(),
        })
    }

    pub fn search(&self, query: &str) -> Vec<Row> {
        let latin = Mac.latin(query);
        self.catalog
            .read()
            .unwrap()
            .search_both(query, latin.as_deref())
    }

    pub fn files(&self, query: &str, browse: bool, hidden: bool) -> Result<Vec<Row>, String> {
        let Some(source) = self.catalog.read().unwrap().files.clone() else {
            return Ok(vec![]);
        };
        source.subscribe(&self.sender);
        let mut rows = source.query(query, Mac.latin(query).as_deref(), browse, hidden)?;
        for row in &mut rows {
            row.actions.extend([
                "open-with",
                "quick-look",
                "info",
                "copy-file",
                "paste-file",
                "duplicate",
                "share",
                "terminal",
                "save-link",
                "hidden",
                "trash",
            ]);
        }
        Ok(rows)
    }

    pub fn resolve(
        &self,
        id: &str,
        query: &str,
        browse: bool,
        hidden: bool,
    ) -> Result<Row, String> {
        let row = if id.starts_with("file:") {
            self.files(query, browse, hidden)?
                .into_iter()
                .find(|r| r.id == id)
        } else if id.starts_with("web:") || id == "calc" {
            self.search(query).into_iter().find(|r| r.id == id)
        } else {
            self.catalog.read().unwrap().find(id)
        };
        row.ok_or_else(|| "Result no longer available".into())
    }

    pub fn run_command(
        &self,
        id: &str,
        query: &str,
        args: &[String],
        token: Option<&str>,
        output: &mut dyn FnMut(&[u8]),
    ) -> Result<Outcome, String> {
        let (row, preferences) = {
            let catalog = self.catalog.read().unwrap();
            let row = catalog
                .find(id)
                .filter(|r| r.actions.contains(&"run"))
                .ok_or("Command unavailable")?;
            (row, catalog.preferences.clone())
        };
        let active = std::cell::Cell::new(false);
        let started = || {
            if preferences["island"]["enabled"] == true {
                let update = json!({"method":"island.push", "id":id, "title":row.label});
                active.set(crate::island::dispatch(self, update).is_ok());
            }
        };
        let context = commands::Context {
            config_dir: &self.config,
            data_dir: &self.data,
            preferences: &preferences,
            started: &started,
        };
        let result = commands::run(&Mac, context, &row.target, args, token, output);
        if active.get() {
            let status = if result.is_ok() { "Finished" } else { "Failed" };
            let _ = crate::island::dispatch(
                self,
                json!({"method":"island.end", "id":id, "title":format!("{status}: {}", row.label)}),
            );
        }
        if matches!(result, Ok(Outcome::Done { .. })) {
            self.catalog.write().unwrap().picked(id, query)?;
        }
        result
    }

    pub fn perform(
        &self,
        mut row: Row,
        query: &str,
        action: &str,
        args: &[String],
        token: Option<&str>,
    ) -> Result<Option<Outcome>, String> {
        if !row.actions.contains(&action) {
            return Err("Action unavailable".into());
        }
        if row.kind == "Quicklink" && row.target.contains("{clipboard}") {
            if action == "open-with" && args.is_empty() {
                return commands::open_with(&Mac, &row.target.replace("{clipboard}", ""), args)
                    .map(Some);
            }
            if matches!(action, "open" | "open-with" | "link") {
                let url =
                    crate::catalog::quicklink_url(&row.target).ok_or("Invalid clipboard link")?;
                let destination = url.origin().ascii_serialization();
                let verb = if action == "link" {
                    "Copy a link to"
                } else {
                    "Open"
                };
                if let Some(prompt) = commands::confirm(
                    &Mac,
                    token,
                    (&row.id, &row.target, action, args),
                    format!("{verb} {destination} with the current clipboard text?"),
                )? {
                    return Ok(Some(prompt));
                }
                row.target = self.clipboard.quicklink(&row.target)?;
            }
        }
        match action {
            "link" => Mac.write(&[vec![(
                "public.utf8-plain-text".into(),
                row.target.into_bytes(),
            )]])?,
            "delete-link" => {
                let name = row.id.strip_prefix("link:").ok_or("Invalid quicklink")?;
                if let Some(prompt) = commands::confirm(
                    &Mac,
                    token,
                    (action, name, &row.target),
                    format!("Remove the quicklink “{name}”?"),
                )? {
                    return Ok(Some(prompt));
                }
                let built_in = crate::catalog::SITES.iter().any(|s| s.0 == name);
                self.catalog.write().unwrap().edit(
                    "quicklinks",
                    name,
                    if built_in { json!("") } else { Value::Null },
                )?;
            }
            "favorite" | "unfavorite" => self
                .catalog
                .write()
                .unwrap()
                .set_favorite(&row.id, action == "favorite")?,
            "move-up" | "move-down" => self
                .catalog
                .write()
                .unwrap()
                .move_favorite(&row.id, if action == "move-up" { -1 } else { 1 })?,
            "exclude" => self
                .catalog
                .write()
                .unwrap()
                .edit("hidden", &row.id, json!(true))?,
            "forget" => self.catalog.write().unwrap().forget(&row.id)?,
            "hide" | "quit-app" | "force-quit" | "restart-app" => {
                Mac.app_action(&row.id, action)?
            }
            "contents" => Mac.open(&format!("{}/Contents", row.target), false)?,
            "open" | "reveal" => {
                Mac.open(&row.target, action == "reveal")?;
                if row.id.starts_with("file:") {
                    let source = self.catalog.read().unwrap().files.clone();
                    if let Some(source) = source {
                        source.picked(&row.target, query)?;
                    }
                } else if row.kind != "Quicklink" {
                    self.catalog.write().unwrap().picked(&row.id, query)?;
                }
            }
            "open-with" => return commands::open_with(&Mac, &row.target, args).map(Some),
            "edit" | "quick-look" | "duplicate" | "terminal" | "trash" | "info" | "uninstall"
            | "copy-file" | "paste-file" | "share" => {
                return commands::file_action(&Mac, action, &row.target, token).map(Some);
            }
            _ => return Err("Unknown action".into()),
        }
        Ok(None)
    }
}

pub fn preview(row: Row) -> Result<Value, String> {
    let path = Path::new(&row.target);
    let info = fs::metadata(path).map_err(|e| e.to_string())?;
    let kind = if info.is_dir() {
        "Folder"
    } else {
        path.extension().and_then(|e| e.to_str()).unwrap_or("File")
    };
    let zone = Mac.zone();
    let date = |d: std::io::Result<std::time::SystemTime>| {
        bip_calc::local_date(time::OffsetDateTime::from(d.ok()?).unix_timestamp(), &zone)
    };
    Ok(
        json!({"kind":kind,"size":(!info.is_dir()).then_some(info.len()),"created":date(info.created()),"modified":date(info.modified()),"icon":Mac.icon(path)}),
    )
}

pub fn tones(symbol: &str) -> Vec<String> {
    emojis::get(symbol)
        .and_then(|e| e.skin_tones())
        .into_iter()
        .flatten()
        .map(|e| e.as_str().to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_media_key_conflict_releases_the_tap_and_reports_once() {
        let (tap, witness) = async_channel::bounded::<()>(1);
        let mut registration = Registration {
            media_keys: Some(Box::new(tap)),
            ..Default::default()
        };
        assert!(!registration.pause_if_conflicted(|| Ok(())));
        assert!(!witness.is_closed());
        assert!(registration.media_key_error.is_none());

        let reason = "Another utility took the keys";
        assert!(registration.pause_if_conflicted(|| Err(reason)));
        assert!(witness.is_closed());
        assert!(!registration.pause_if_conflicted(|| panic!("paused tap polled again")));
        assert_eq!(registration.media_key_error.as_deref(), Some(reason));
        assert!(!registration.needs_accessibility);
    }
}
