use crate::{
    Catalog, Row,
    api::{self, Event},
    audio::{Headphones, Mixer},
    calculator::CalculatorService,
    cleaning::Cleaner,
    clipboard::{Clipboard, Filters},
    commands::{self, Confirmations, Outcome},
    config::{Config, Settings, ThemeOverrides},
    ipc,
    links::PendingLink,
    store::StateDb,
};
use async_channel::{Receiver, Sender};
use bip_platform::{Platform, login::LoginStatus};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, RwLock},
};

pub struct Kernel<P: Platform> {
    pub platform: P,
    pub catalog: RwLock<Catalog>,
    settings: RwLock<Settings>,
    theme: RwLock<ThemeOverrides>,
    theme_warning: RwLock<Option<String>>,
    pub config: PathBuf,
    pub data: PathBuf,
    pub state_db: StateDb,
    pub clipboard: Clipboard,
    pub headphones: Headphones,
    pub mixer: Mixer,
    pub power: crate::power::Manager,
    pub cleaning: Cleaner,
    pub activities: ipc::Island,
    pub confirmations: Confirmations,
    pub links: PendingLink,
    pub calculator: CalculatorService,
    pub events: Receiver<Event>,
    sender: Sender<Event>,
    event_hub: ipc::EventHub,
    watchers: Mutex<Vec<Box<dyn Send>>>,
    listener: Mutex<Option<ipc::SocketServer>>,
    diagnostics: Mutex<Registration>,
    icons: RwLock<HashMap<PathBuf, Option<String>>>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct HotkeyConflict {
    pub action: String,
    pub chord: String,
    pub reason: String,
}

pub fn parse_hotkey_conflicts(
    bindings: &std::collections::BTreeMap<String, String>,
    warnings: &[String],
) -> Vec<HotkeyConflict> {
    warnings
        .iter()
        .filter_map(|warning| {
            let (chord, reason) = warning.split_once(": ")?;
            let action = bindings
                .get(chord)
                .or_else(|| {
                    bindings
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(chord))
                        .map(|(_, v)| v)
                })
                .cloned()
                .unwrap_or_default();
            Some(HotkeyConflict {
                action,
                chord: chord.to_owned(),
                reason: reason.to_owned(),
            })
        })
        .collect()
}

#[derive(Default)]
struct Registration {
    apps_watched: bool,
    warnings: Vec<String>,
    hotkey_conflicts: Vec<HotkeyConflict>,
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

impl<P: Platform> Kernel<P> {
    pub fn open(platform: P, config: PathBuf, data: PathBuf) -> Result<Self, String> {
        platform.warm_env();
        fs::create_dir_all(&config).map_err(|e| e.to_string())?;
        let mut catalog = Catalog::load(&platform, data.clone(), config.join("config.toml"))?;
        catalog.calc.time_zone = platform.zone();
        catalog.calc.currency = platform.currency();
        let scripts = commands::rows(&platform, &config);
        let loaded = catalog.config();
        let (sender, ingress) = async_channel::unbounded();
        let (bridge_tx, events) = async_channel::unbounded();
        let event_hub = ipc::EventHub::new();
        let hub = event_hub.clone();
        std::thread::Builder::new()
            .name("bip events".into())
            .spawn(move || {
                while let Ok(event) = ingress.recv_blocking() {
                    hub.publish(&event);
                    let _ = bridge_tx.try_send(event);
                }
            })
            .map_err(|e| e.to_string())?;
        let mut watchers = vec![];
        let mut filters = Filters {
            enabled: false,
            ..Filters::default()
        };
        if let Ok(loaded) = loaded {
            if let Ok(next) = catalog.apply(&loaded, scripts) {
                filters = Filters::from_settings(&next.clipboard)?;
                filters.enabled = next.clipboard_enabled();
            }
            let tx = sender.clone();
            match loaded.watch(platform.clone(), move || {
                let _ = tx.try_send(Event::Config);
            }) {
                Ok(watch) => watchers.push(watch),
                Err(e) => catalog.warning = Some(e),
            }
        }
        let (initial_theme, initial_theme_warning) = match crate::config::load_theme(&config) {
            Ok(overrides) => (overrides, None),
            Err(error) => (ThemeOverrides::default(), Some(error)),
        };
        let state_db = catalog.state_db.clone();
        let initial_settings = catalog.settings.clone();
        let clipboard = Clipboard::open(platform.clone(), &data, filters)?;
        let tx = sender.clone();
        let headphones = Headphones::new(platform.clone(), &data, move || {
            let _ = tx.try_send(Event::Headphones);
        });
        if let Err(error) = headphones.set_enabled(initial_settings.audio.pause_on_disconnect) {
            catalog.warning = Some(error);
        }
        let audio_tx = sender.clone();
        let mixer = Mixer::with_notify(platform.clone(), move || {
            let _ = audio_tx.try_send(Event::Audio);
        });
        let _ = mixer.set_allow_excluded(initial_settings.mixer_allow_excluded().iter().cloned());
        if let Ok(Some(snapshot)) = crate::updater::for_data(&data).take_restart_snapshot() {
            restore_restart_snapshot(&data, &mixer, &snapshot);
        }
        Ok(Self {
            platform,
            catalog: RwLock::new(catalog),
            settings: RwLock::new(initial_settings),
            theme: RwLock::new(initial_theme),
            theme_warning: RwLock::new(initial_theme_warning),
            config,
            data,
            state_db,
            clipboard,
            headphones,
            mixer,
            power: crate::power::Manager::default(),
            cleaning: Cleaner::default(),
            activities: ipc::Island::default(),
            confirmations: Confirmations::default(),
            links: PendingLink::default(),
            calculator: CalculatorService::default(),
            sender,
            events,
            event_hub,
            watchers: Mutex::new(watchers),
            listener: Mutex::new(None),
            diagnostics: Mutex::default(),
            icons: RwLock::default(),
        })
    }

    pub fn event_hub(&self) -> ipc::EventHub {
        self.event_hub.clone()
    }

    pub(crate) fn start_listener(
        &self,
        dispatch: impl Fn(Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Result<(), String> {
        let mut listener = self
            .listener
            .lock()
            .map_err(|_| "Bip socket unavailable")?;
        if listener.is_none() {
            *listener = Some(ipc::serve_with_events(
                &self.platform,
                &self.data,
                dispatch,
                self.event_hub.clone(),
            )?);
        }
        Ok(())
    }

    pub fn current_settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }

    pub fn theme_overrides(&self) -> ThemeOverrides {
        self.theme.read().unwrap().clone()
    }

    fn reload_theme(&self) {
        match crate::config::load_theme(&self.config) {
            Ok(overrides) => {
                *self.theme.write().unwrap() = overrides;
                *self.theme_warning.write().unwrap() = None;
            }
            Err(error) => {
                *self.theme_warning.write().unwrap() = Some(error);
            }
        }
    }

    pub fn emit(&self, event: Event) {
        let _ = self.sender.try_send(event);
    }

    /// A rejected shortcut stays in the saved configuration. Keep its diagnostic
    /// across unrelated refreshes until the next registration attempt.
    pub fn register(&'static self) {
        if !self.platform.interactive() {
            return;
        }
        let mut guards = self.watchers.lock().unwrap();
        let mut registration = self.diagnostics.lock().unwrap();
        let mut watch_error = None;
        if !registration.apps_watched {
            match self.platform.watch_apps(move || self.emit(Event::Apps)) {
                Ok(guard) => {
                    guards.push(guard);
                    registration.apps_watched = true;
                }
                Err(e) => watch_error = Some(e),
            }
        }
        drop(guards);
        let bindings = self.catalog.read().unwrap().bindings();
        let toggle_keys: Vec<String> = bindings
            .iter()
            .filter(|(_, cmd)| cmd.as_str() == "bip.toggle")
            .map(|(k, _)| format!("{k}: "))
            .collect();
        let mut warnings = self.platform.bind(bindings.clone(), move |command| {
            self.platform.remember_target();
            self.emit(Event::Hotkey { id: command })
        });
        let hotkey_conflicts = parse_hotkey_conflicts(&bindings, &warnings);
        let shortcut_error = warnings
            .iter()
            .find(|w| toggle_keys.iter().any(|prefix| w.starts_with(prefix)))
            .cloned();
        if let Some(e) = watch_error {
            warnings.push(e);
        }
        let current = self.current_settings();
        let switcher_error = self
            .platform
            .configure_switcher(
                current.switcher_enabled(),
                current.switcher_window_pictures(),
                current.switcher_hide_apps(),
            )
            .err();
        let enabled = self.platform.capabilities().supports_island && current.island_media_keys();
        registration.switcher_error = switcher_error;
        registration.warnings = warnings;
        registration.hotkey_conflicts = hotkey_conflicts;
        registration.shortcut_error = shortcut_error;
        registration.needs_accessibility = enabled && !self.platform.full_access();
        registration.media_key_error = None;
        if !enabled || registration.needs_accessibility {
            registration.media_keys = None;
        } else if registration.media_keys.is_some() {
            registration.pause_if_conflicted(|| self.platform.check_media_key_conflicts());
        } else {
            match self.platform.watch_media_keys(move |kind, level, muted| {
                let percent = (level * 100.0).round() as u8;
                self.emit(Event::Level {
                    channel: kind.into(),
                    percent,
                    muted,
                });
            }) {
                Ok(guard) => registration.media_keys = Some(guard),
                Err(e) => registration.media_key_error = Some(e),
            }
        }
    }

    pub fn media_keys_visible(&self, visible: bool) {
        let mut registration = self.diagnostics.lock().unwrap();
        if registration.pause_if_conflicted(|| self.platform.check_media_key_conflicts()) {
            self.emit(Event::MediaKeys);
        } else if registration.media_keys.is_some() {
            self.platform.media_keys_visible(visible);
        }
    }

    pub fn update_apps(&self) {
        let installed = self.platform.bundles();
        let running = self.platform.running();
        self.catalog
            .write()
            .unwrap()
            .replace_apps(installed, running);
        self.icons.write().unwrap().clear();
    }

    fn apply_config(&'static self, config: Config, rescan_scripts: bool) -> Result<(), String> {
        let scripts = rescan_scripts.then(|| commands::rows(&self.platform, &self.config));
        let next = {
            let mut c = self.catalog.write().unwrap();
            match scripts {
                Some(cmds) => c.apply(&config, cmds)?,
                None => c.apply_config(&config)?,
            }
        };
        let mut filters = Filters::from_settings(&next.clipboard)?;
        *self.settings.write().unwrap() = next.clone();
        filters.enabled = next.clipboard_enabled();
        self.clipboard.set_filters(filters)?;
        self.headphones
            .set_enabled(next.audio.pause_on_disconnect)?;
        self.mixer
            .set_allow_excluded(next.mixer_allow_excluded().iter().cloned())?;
        self.power.refresh(self)
    }

    pub fn reload(&'static self) -> Result<(), String> {
        self.reload_theme();
        let config = self
            .catalog
            .read()
            .unwrap()
            .config()
            .inspect_err(|e| self.catalog.write().unwrap().warning = Some(e.clone()))?;
        self.apply_config(config, true)
            .inspect_err(|e| self.catalog.write().unwrap().warning = Some(e.clone()))
    }

    /// Edit a single setting in place and propagate it once across all kernel services.
    pub fn edit(&'static self, section: &str, key: &str, value: Value) -> Result<(), String> {
        let config = self
            .catalog
            .read()
            .unwrap()
            .write_setting(section, key, value)?;
        self.apply_config(config, false)
            .inspect_err(|e| self.catalog.write().unwrap().warning = Some(e.clone()))
    }

    pub fn settings(&self) -> Value {
        let c = self.catalog.read().unwrap();
        let mut sources = serde_json::Map::with_capacity(c.sources.len());
        for ((section, key), path) in &c.sources {
            sources.insert(
                format!("{section}.{key}"),
                json!(path.strip_prefix(&self.config).unwrap_or(path)),
            );
        }
        let sites: serde_json::Map<_, _> = crate::catalog::SITES
            .iter()
            .map(|(key, _, url)| (key.to_string(), json!(url)))
            .collect();
        let registration = self.diagnostics.lock().unwrap();
        let theme_overrides = self.theme.read().unwrap();
        let warning = c
            .warning
            .clone()
            .or_else(|| self.theme_warning.read().unwrap().clone());
        let caps = self.platform.capabilities();
        json!({
            "values": &c.settings, "sites": sites, "sources": sources, "warning": warning,
            "files": c.files.is_some(), "bindings": registration.warnings,
            "hotkeyConflicts": registration.hotkey_conflicts,
            "shortcutError": registration.shortcut_error, "currency": c.calc.currency,
            "needsAccessibility": registration.needs_accessibility,
            "mediaKeyError": registration.media_key_error,
            "switcherError": registration.switcher_error,
            "screenAccess": self.platform.screen_access(),
            "audioAccess": self.platform.recording_allowed().is_ok(),
            "reduceTransparency": self.platform.reduce_transparency(),
            "themeOverrides": &*theme_overrides,
            "headphones": self.headphones.status().ok(),
            "capabilities": {
                "os": caps.os,
                "configDisplayDir": caps.config_display_dir,
                "fileManagerName": caps.file_manager_name,
                "trashName": caps.trash_name,
                "settingsAppName": caps.settings_app_name,
                "modifierStyle": caps.modifier_style,
                "audioMaxVolume": caps.audio_max_volume,
                "supportsSwitcher": caps.supports_switcher,
                "supportsIsland": caps.supports_island,
                "supportsPermissionsPane": caps.supports_permissions_pane,
                "supportsAccessibilityPrompt": caps.supports_accessibility_prompt,
                "supportsScreenRecordingPrompt": caps.supports_screen_recording_prompt,
                "supportsAudioRecordingPrompt": caps.supports_audio_recording_prompt,
                "supportsPasteboardPermission": caps.supports_pasteboard_permission,
                "supportsQuickLook": caps.supports_quick_look,
                "supportsPackageContents": caps.supports_package_contents,
                "supportsHaptics": caps.supports_haptics,
                "supportsLidSetup": caps.supports_lid_setup,
                "supportsThermalGuard": caps.supports_thermal_guard,
                "supportsTranslation": caps.supports_translation,
            },
        })
    }

    pub fn search(&self, query: &str) -> Vec<Row> {
        let latin = self.platform.latin(query);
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
        let mut rows = source.query(query, self.platform.latin(query).as_deref(), browse, hidden)?;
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
        let row = self
            .catalog
            .read()
            .unwrap()
            .find(id)
            .filter(|r| r.actions.contains(&"run"))
            .ok_or("Command unavailable")?;
        let settings = self.current_settings();
        let active = std::cell::Cell::new(false);
        let started = || {
            if self.platform.capabilities().supports_island && settings.island_enabled() {
                let update = json!({"method":"island.push", "id":id, "title":row.label});
                active.set(api::dispatch(self, update).is_ok());
            }
        };
        let context = commands::Context {
            config_dir: &self.config,
            state_db: &self.state_db,
            settings: &settings,
            started: &started,
            confirmations: &self.confirmations,
        };
        let result = commands::run(&self.platform, context, &row.target, args, token, output);
        if active.get() {
            let status = if result.is_ok() { "Finished" } else { "Failed" };
            let _ = api::dispatch(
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
                return commands::open_with(
                    &self.platform,
                    &row.target.replace("{clipboard}", ""),
                    args,
                )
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
                if let Some(prompt) = self.confirmations.confirm(
                    &self.platform,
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
            "link" => self.platform.write(&[vec![(
                "public.utf8-plain-text".into(),
                row.target.into_bytes(),
            )]])?,
            "delete-link" => {
                let name = row.id.strip_prefix("link:").ok_or("Invalid quicklink")?;
                if let Some(prompt) = self.confirmations.confirm(
                    &self.platform,
                    token,
                    (action, name, &row.target),
                    format!("Remove the quicklink “{name}”?"),
                )? {
                    return Ok(Some(prompt));
                }
                let built_in = crate::catalog::SITES.iter().any(|s| s.0 == name);
                let mut catalog = self.catalog.write().unwrap();
                catalog.edit(
                    "quicklinks",
                    name,
                    if built_in { json!("") } else { Value::Null },
                )?;
                *self.settings.write().unwrap() = catalog.settings.clone();
            }
            "favorite" | "unfavorite" => {
                let mut catalog = self.catalog.write().unwrap();
                catalog.set_favorite(&row.id, action == "favorite")?;
                *self.settings.write().unwrap() = catalog.settings.clone();
            }
            "move-up" | "move-down" => {
                let mut catalog = self.catalog.write().unwrap();
                catalog.move_favorite(&row.id, if action == "move-up" { -1 } else { 1 })?;
                *self.settings.write().unwrap() = catalog.settings.clone();
            }
            "exclude" => {
                let mut catalog = self.catalog.write().unwrap();
                catalog.edit("hidden", &row.id, json!(true))?;
                *self.settings.write().unwrap() = catalog.settings.clone();
            }
            "forget" => self.catalog.write().unwrap().forget(&row.id)?,
            "hide" | "quit-app" | "force-quit" | "restart-app" => {
                self.platform.app_action(&row.id, action)?
            }
            "contents" => self
                .platform
                .open(&format!("{}/Contents", row.target), false)?,
            "open" | "reveal" => {
                self.platform.open(&row.target, action == "reveal")?;
                if row.id.starts_with("file:") {
                    let source = self.catalog.read().unwrap().files.clone();
                    if let Some(source) = source {
                        source.picked(&row.target, query)?;
                    }
                } else if row.kind != "Quicklink" {
                    self.catalog.write().unwrap().picked(&row.id, query)?;
                }
            }
            "open-with" => return commands::open_with(&self.platform, &row.target, args).map(Some),
            "edit" | "quick-look" | "duplicate" | "terminal" | "trash" | "info" | "uninstall"
            | "copy-file" | "paste-file" | "share" => {
                return commands::file_action(
                    &self.platform,
                    &self.confirmations,
                    action,
                    &row.target,
                    token,
                )
                .map(Some);
            }
            _ => return Err("Unknown action".into()),
        }
        Ok(None)
    }

    pub fn preview(&self, row: Row) -> Result<Value, String> {
        let path = Path::new(&row.target);
        let info = fs::metadata(path).map_err(|e| e.to_string())?;
        let kind = if info.is_dir() {
            "Folder"
        } else {
            path.extension().and_then(|e| e.to_str()).unwrap_or("File")
        };
        let zone = self.platform.zone();
        let date = |d: std::io::Result<std::time::SystemTime>| {
            let seconds = chrono::DateTime::<chrono::Utc>::from(d.ok()?).timestamp();
            bip_calc::local_date(seconds, &zone)
        };
        Ok(json!({
            "kind": kind,
            "size": (!info.is_dir()).then_some(info.len()),
            "created": date(info.created()),
            "modified": date(info.modified()),
            "icon": self.platform.icon(path),
        }))
    }

    pub fn icon(&self, id: &str) -> Option<String> {
        let path = self.catalog.read().unwrap().icon_path(id)?;
        if let Some(cached) = self.icons.read().unwrap().get(&path) {
            return cached.clone();
        }
        let rendered = if id.starts_with("cmd:") {
            encode_script_image_icon(&path).or_else(|| self.platform.icon(&path))
        } else {
            self.platform.icon(&path)
        };
        self.icons.write().unwrap().insert(path, rendered.clone());
        rendered
    }

    pub fn toggle_app(&self, id: &str) -> Result<(), String> {
        self.platform.app_action(id, "toggle")
    }

    pub fn open_provider(&self, name: &str) -> Result<(), String> {
        match name {
            "settings" => {
                let target = self.config.to_str().ok_or("Invalid directory")?;
                self.platform.open(target, false)
            }
            "accessibility" => self.platform.request_access(),
            "screen-recording" => {
                if !self.platform.screen_access() {
                    self.platform.request_screen_access();
                }
                self.platform.open_system_pane("screen-recording")
            }
            "reveal-bip" => self.platform.reveal_app(),
            other => self.platform.open_system_pane(other),
        }
    }

    pub fn widget(&self, source: &str) -> Result<Value, String> {
        if source == "media" {
            self.platform.media()
        } else {
            Err("Unknown widget".into())
        }
    }

    pub fn control_media(&self, action: &str) -> Result<(), String> {
        self.platform.control(action)
    }

    pub fn emoji(&self, query: &str) -> Result<Vec<(Row, Option<String>)>, String> {
        crate::emoji::search(&self.platform, &self.state_db, query)
    }

    pub fn customize_emoji(&self, symbol: &str, action: &str, text: &str) -> Result<(), String> {
        crate::emoji::customize(&self.state_db, symbol, action, text)
    }

    pub fn calculations(&self, query: &str) -> Result<Vec<Row>, String> {
        self.calculator.history(&self.data, query)
    }

    pub fn remember_calculation(&self, query: &str, answer: &str) -> Result<(), String> {
        self.calculator.record(&self.data, query, answer)
    }

    pub fn refresh_rates(&self, force: bool) -> Result<(), String> {
        let settings = self.settings.read().unwrap().clone();
        let rates = self.calculator.rates_with_sources(
            &self.platform,
            &self.data,
            force,
            settings.calculator.fiat_url.as_deref(),
            settings.calculator.crypto_url.as_deref(),
        )?;
        self.catalog.write().unwrap().calc.rates = rates;
        Ok(())
    }

    pub fn audio_action(&self, action: &str, id: &str, value: u16) -> Result<Value, String> {
        let device = || id.parse().map_err(|_| "Invalid output");
        match action {
            "adjusted" => return Ok(json!(self.mixer.adjusted()?)),
            "snapshot" => {}
            "output" => self.mixer.set_output(device()?)?,
            "volume" => self.mixer.set_volume(device()?, value)?,
            "mute" => self.mixer.set_muted(device()?, value != 0)?,
            "app-volume" => self.mixer.set_app_volume(id, value)?,
            "app-mute" => self.mixer.set_app_muted(id, value != 0)?,
            "reset" => self.mixer.reset_app(id)?,
            "restore-speakers" => {
                self.headphones.restore()?;
                self.emit(Event::Headphones);
                return Ok(Value::Null);
            }
            _ => return Err("Unknown volume action".into()),
        }
        if action != "snapshot" {
            self.emit(Event::Audio);
        }
        Ok(json!(self.mixer.snapshot()?))
    }

    pub fn write_text(&self, text: String, paste: bool) -> Result<String, String> {
        self.platform
            .write(&[vec![("public.utf8-plain-text".into(), text.into_bytes())]])?;
        Ok(if paste {
            self.platform.paste().err().unwrap_or_default()
        } else {
            self.emit(Event::Copied);
            String::new()
        })
    }

    pub fn clipboard_action(
        &'static self,
        action: &str,
        id: i64,
        query: &str,
        kind: &str,
    ) -> Result<Value, String> {
        let clip = &self.clipboard;
        match action {
            "status" => {
                let mut status = json!(clip.status()?);
                status["bytes"] = json!(clip.disk_usage()?);
                return Ok(status);
            }
            "search" => {
                return Ok(json!(clip.search(
                    query,
                    (!kind.is_empty()).then_some(kind),
                    100
                )?));
            }
            "enable" | "disable" => {
                let enabled = action == "enable";
                if !enabled {
                    clip.stop()?;
                }
                self.edit("clipboard", "enabled", json!(enabled))?;
                if enabled {
                    clip.start()?;
                }
            }
            "pin" | "unpin" => clip.pin(id, action == "pin")?,
            "request" => self.platform.request_pasteboard_access()?,
            "delete" => clip.delete(id)?,
            "delete-range" => {
                return Ok(json!(format!(
                    "Deleted {} items",
                    clip.delete_range(query)?
                )));
            }
            "edit" => clip.edit(id, query)?,
            "rename" => clip.rename(id, query)?,
            "text" => return Ok(json!(clip.text(id)?)),
            "paste-plain" => return Ok(json!(clip.paste_plain(id)?)),
            "paste-png" => return Ok(json!(clip.paste_png(id)?)),
            "copy-image-text" => return Ok(json!(clip.copy_image_text(id, &self.platform)?)),
            "open" | "reveal" | "quick-look" | "share" => {
                clip.open_entry(id, action, &self.platform)?
            }
            "copy" | "paste" => {
                let warning = clip.restore(id, action == "paste")?;
                if action == "copy" {
                    self.emit(Event::Copied);
                }
                return Ok(json!(warning));
            }
            "permissions" => self.platform.open_system_pane("pasteboard")?,
            _ => return Err("Unknown clipboard action".into()),
        }
        Ok(json!(""))
    }

    pub fn cleaning_action(&self, action: &str) -> Result<Value, String> {
        match action {
            "start" => {
                self.cleaning.start(self.platform.clone())?;
            }
            "stop" => self.cleaning.stop(),
            "status" => {}
            _ => return Err("Unknown cleaning action".into()),
        }
        Ok(json!(self.cleaning.status()))
    }

    pub fn login_status(&self) -> LoginStatus {
        self.platform.login_status()
    }

    pub fn pointer_location(&self) -> Option<(f64, f64)> {
        self.platform.pointer_location()
    }

    pub fn hotkey_conflicts(&self) -> Vec<HotkeyConflict> {
        self.diagnostics.lock().unwrap().hotkey_conflicts.clone()
    }

    pub fn set_hotkey_capture(&self, active: bool) {
        if !self.platform.interactive() {
            return;
        }
        if active {
            let sender = self.sender.clone();
            self.platform.set_hotkey_capture(
                true,
                Some(Box::new(move |chord| {
                    let _ = sender.try_send(Event::HotkeyCaptured { chord });
                })),
            );
        } else {
            self.platform.set_hotkey_capture(false, None);
        }
    }
}

/// Return the index of the display (`[x, y, width, height]` in top-left display points)
/// containing `point`, using half-open `[x, x + width) × [y, y + height)` bounds.
pub fn display_containing_point(displays: &[[f64; 4]], point: (f64, f64)) -> Option<usize> {
    let (px, py) = point;
    if !px.is_finite() || !py.is_finite() {
        return None;
    }
    displays.iter().position(|&[x, y, width, height]| {
        width > 0.0
            && height > 0.0
            && px >= x
            && px < x + width
            && py >= y
            && py < y + height
    })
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

    #[test]
    fn display_containing_point_selects_monitor_under_pointer() {
        let displays = [
            [0.0, 0.0, 1512.0, 982.0],      // primary built-in
            [-2560.0, -200.0, 2560.0, 1440.0], // external to the left and slightly above
            [1512.0, 0.0, 1920.0, 1080.0],  // external to the right
        ];
        assert_eq!(display_containing_point(&displays, (100.0, 100.0)), Some(0));
        assert_eq!(display_containing_point(&displays, (0.0, 0.0)), Some(0));
        assert_eq!(display_containing_point(&displays, (-1.0, 100.0)), Some(1));
        assert_eq!(display_containing_point(&displays, (-2560.0, -200.0)), Some(1));
        assert_eq!(display_containing_point(&displays, (1512.0, 0.0)), Some(2));
        assert_eq!(display_containing_point(&displays, (3431.9, 1079.9)), Some(2));
        assert_eq!(display_containing_point(&displays, (3432.0, 500.0)), None);
        assert_eq!(display_containing_point(&displays, (f64::NAN, 10.0)), None);
        assert_eq!(display_containing_point(&[], (10.0, 10.0)), None);
    }

    #[test]
    fn parse_hotkey_conflicts_maps_bindings_and_ignores_unstructured_messages() {
        let bindings = std::collections::BTreeMap::from([
            ("cmd+space".to_string(), "bip.toggle".to_string()),
            ("cmd+shift+c".to_string(), "clipboard.history".to_string()),
        ]);
        let warnings = vec![
            "cmd+space: already in use by another app or system shortcut".to_string(),
            "CMD+SHIFT+C: duplicate hotkey".to_string(),
            "unstructured watcher warning".to_string(),
        ];
        let conflicts = parse_hotkey_conflicts(&bindings, &warnings);
        assert_eq!(
            conflicts,
            vec![
                HotkeyConflict {
                    action: "bip.toggle".into(),
                    chord: "cmd+space".into(),
                    reason: "already in use by another app or system shortcut".into(),
                },
                HotkeyConflict {
                    action: "clipboard.history".into(),
                    chord: "CMD+SHIFT+C".into(),
                    reason: "duplicate hotkey".into(),
                },
            ]
        );
    }

    #[test]
    fn encodes_validated_script_image_icons_as_data_uris() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("icon.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n").unwrap();
        let uri = encode_script_image_icon(&png).expect("png data uri");
        assert!(uri.starts_with("data:image/png;base64,"));
        let svg = dir.path().join("badge.svg");
        std::fs::write(&svg, b"<svg/>").unwrap();
        assert_eq!(
            encode_script_image_icon(&svg).as_deref(),
            Some("data:image/svg+xml;base64,PHN2Zy8+")
        );
        let huge = dir.path().join("huge.png");
        std::fs::write(&huge, vec![0u8; 300 * 1024]).unwrap();
        assert!(encode_script_image_icon(&huge).is_none());
    }

    #[test]
    fn kernel_open_consumes_update_restart_snapshot_and_restores_saved_state() {
        use crate::updater::{KeepAwakeSnapshot, MixerAppSnapshot, MixerSnapshot, UpdateManager};
        use bip_platform::audio::{Audio, Output, Outputs, Process, Stream};
        use std::sync::{
            Arc,
            atomic::{AtomicU16, AtomicU32, Ordering},
        };

        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let data = dir.path().join("data");
        fs::create_dir_all(&data).unwrap();

        let mgr = UpdateManager::open(data.clone());
        mgr.prepare_restart(
            Some(KeepAwakeSnapshot {
                active: true,
                manual: true,
                until_epoch: Some(1_900_000_000),
                display_may_sleep: true,
                lid_closed: false,
                suppressed: false,
            }),
            Some(MixerSnapshot {
                output_id: Some(999_999),
                apps: vec![MixerAppSnapshot {
                    id: "com.example.gone".into(),
                    bundle: "com.example.gone".into(),
                    volume: 135,
                    muted: true,
                }],
            }),
        )
        .unwrap();
        assert!(data.join("update-restart.json").is_file());

        // Kernel::open consumes update-restart.json, ignores missing mixer apps,
        // and seeds power.json so Manager::start resumes the Keep Awake session.
        let _kernel = Kernel::open(bip_platform::Native, config, data.clone()).unwrap();
        assert!(!data.join("update-restart.json").exists());
        assert!(!crate::updater::for_data(&data).has_restart_snapshot());

        let power_json: Value =
            serde_json::from_slice(&fs::read(data.join("power.json")).unwrap()).unwrap();
        assert_eq!(power_json["manual"], json!(1_900_000_000));
        assert_eq!(power_json["until"], json!(1_900_000_000));
        assert_eq!(power_json["suppression"], Value::Null);
        assert_eq!(power_json["saw_power"], json!(false));
        assert_eq!(power_json["withheld"], json!(false));

        // Verify mixer restoration applies volume & mute to running apps while skipping gone apps.
        struct FakeStream(Arc<AtomicU16>);
        impl Stream for FakeStream {
            fn set_volume(&self, percent: u16) {
                self.0.store(percent, Ordering::Relaxed);
            }
            fn healthy(&mut self) -> bool {
                true
            }
        }
        #[derive(Clone)]
        struct FakeAudio {
            selected: Arc<AtomicU32>,
            streams: Arc<Mutex<HashMap<String, Arc<AtomicU16>>>>,
        }
        impl Audio for FakeAudio {
            fn outputs(&self) -> Result<Outputs, String> {
                Ok(Outputs {
                    devices: vec![Output {
                        id: 42,
                        name: "Speakers".into(),
                        bluetooth: false,
                        rate: 48_000.0,
                        mixable: true,
                    }],
                    selected: Some(self.selected.load(Ordering::Relaxed)),
                    volume: Some(50),
                    can_set_volume: true,
                    muted: Some(false),
                    can_mute: true,
                })
            }
            fn set_output(&self, id: u32) -> Result<(), String> {
                if id != 42 {
                    return Err("Unknown output".into());
                }
                self.selected.store(id, Ordering::Relaxed);
                Ok(())
            }
            fn set_volume(&self, _id: u32, _percent: u16) -> Result<(), String> {
                Ok(())
            }
            fn set_muted(&self, _id: u32, _muted: bool) -> Result<(), String> {
                Ok(())
            }
            fn processes(&self) -> Result<Vec<Process>, String> {
                Ok(vec![
                    Process {
                        id: "app:spotify".into(),
                        pid: 101,
                        name: "Spotify".into(),
                        bundle: "com.spotify.client".into(),
                        playing: true,
                        objects: vec![1],
                        mixable: true,
                    },
                    Process {
                        id: "app:music".into(),
                        pid: 102,
                        name: "Music".into(),
                        bundle: "com.apple.Music".into(),
                        playing: true,
                        objects: vec![2],
                        mixable: true,
                    },
                ])
            }
            fn alive(&self, _app: &Process) -> bool {
                true
            }
            fn recording_allowed(&self) -> Result<(), String> {
                Ok(())
            }
            fn start(
                &self,
                app: &Process,
                _device: &Output,
                percent: u16,
            ) -> Result<Box<dyn Stream>, String> {
                let vol = Arc::new(AtomicU16::new(percent));
                self.streams
                    .lock()
                    .unwrap()
                    .insert(app.id.clone(), vol.clone());
                Ok(Box::new(FakeStream(vol)))
            }
        }

        let audio = FakeAudio {
            selected: Arc::new(AtomicU32::new(42)),
            streams: Arc::new(Mutex::new(HashMap::new())),
        };
        let mixer = Mixer::new(audio.clone());
        let snapshot = crate::updater::RestartState {
            version: Some("0.2.0".into()),
            saved_at_epoch: 1_800_000_000,
            keep_awake: None,
            mixer: Some(MixerSnapshot {
                output_id: Some(42),
                apps: vec![
                    MixerAppSnapshot {
                        id: "app:gone".into(),
                        bundle: "com.example.gone".into(),
                        volume: 50,
                        muted: false,
                    },
                    MixerAppSnapshot {
                        id: "app:spotify".into(),
                        bundle: "com.spotify.client".into(),
                        volume: 140,
                        muted: false,
                    },
                    MixerAppSnapshot {
                        id: "app:music".into(),
                        bundle: "com.apple.Music".into(),
                        volume: 75,
                        muted: true,
                    },
                ],
            }),
        };
        restore_restart_snapshot(&data, &mixer, &snapshot);

        let snap = mixer.snapshot().unwrap();
        let spotify = snap.apps.iter().find(|a| a.id == "app:spotify").unwrap();
        assert_eq!(spotify.volume, 140);
        assert!(!spotify.muted);
        let music = snap.apps.iter().find(|a| a.id == "app:music").unwrap();
        assert_eq!(music.volume, 75);
        assert!(music.muted);
    }
}

fn restore_restart_snapshot(data: &Path, mixer: &Mixer, snapshot: &crate::updater::RestartState) {
    if let Some(keep_awake) = &snapshot.keep_awake
        && keep_awake.active
    {
        let power_path = data.join("power.json");
        let mut saved = fs::read(&power_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let manual = if keep_awake.manual {
            Some(keep_awake.until_epoch.filter(|&t| t > 0).unwrap_or(0))
        } else {
            keep_awake.until_epoch.filter(|&t| t > 0)
        };
        if let Some(target) = manual {
            saved.insert("manual".into(), json!(target));
            saved.insert("until".into(), json!((target > 0).then_some(target)));
        } else {
            saved.entry("manual").or_insert(Value::Null);
            saved.entry("until").or_insert(Value::Null);
        }
        saved.insert("suppression".into(), Value::Null);
        saved.entry("duration").or_insert(Value::Null);
        saved.entry("saw_power").or_insert(json!(false));
        saved.entry("withheld").or_insert(json!(false));
        if let Ok(bytes) = serde_json::to_vec(&Value::Object(saved)) {
            let _ = crate::store::write_atomic(&power_path, &bytes);
        }
    }
    if let Some(mixer_snap) = &snapshot.mixer {
        if let Some(output_id) = mixer_snap.output_id {
            let _ = mixer.set_output(output_id);
        }
        for app in &mixer_snap.apps {
            if app.volume != 100 {
                let _ = mixer.set_app_volume(&app.id, app.volume);
            }
            if app.muted {
                let _ = mixer.set_app_muted(&app.id, true);
            }
        }
    }
}

fn encode_script_image_icon(path: &Path) -> Option<String> {
    const MAX_BYTES: u64 = 256 * 1024;
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        _ => return None,
    };
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(format!("data:{mime};base64,{}", encode_base64(&bytes)))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 0x3f) as usize] as char } else { '=' });
    }
    out
}
