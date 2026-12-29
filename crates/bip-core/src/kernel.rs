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
    island::Island,
    links::PendingLink,
    store::StateDb,
    updater::UpdateManager,
};
use async_channel::{Receiver, Sender};
use bip_platform::{Platform, login::LoginStatus};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

fn lock_or_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn read_or_recover<T>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(|e| e.into_inner())
}

fn write_or_recover<T>(l: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(|e| e.into_inner())
}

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
    pub activities: Island,
    pub confirmations: Confirmations,
    pub links: PendingLink,
    pub calculator: CalculatorService,
    pub updater: UpdateManager,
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
            ..Filters::with_default_ignore_apps(platform.default_clipboard_ignore_apps())
        };
        if let Ok(loaded) = loaded {
            if let Ok(next) = catalog.apply(&loaded, scripts) {
                filters = Filters::from_settings_with_defaults(
                    &next.clipboard,
                    platform.default_clipboard_ignore_apps(),
                )?;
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
        let mixer = Mixer::with_exclusions(
            platform.clone(),
            platform.hard_excluded_audio_apps(),
            platform.opt_in_excluded_audio_apps(),
            move || {
                let _ = audio_tx.try_send(Event::Audio);
            },
        );
        let _ = mixer.set_allow_excluded(initial_settings.mixer_allow_excluded().iter().cloned());
        let updater = UpdateManager::open(data.clone());
        if let Ok(Some(snapshot)) = updater.take_restart_snapshot() {
            crate::updater::restore_restart_snapshot(&data, &mixer, &snapshot);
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
            activities: Island::default(),
            confirmations: Confirmations::default(),
            links: PendingLink::default(),
            calculator: CalculatorService::default(),
            updater,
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
        read_or_recover(&self.settings).clone()
    }

    pub(crate) fn set_settings(&self, next: Settings) {
        *write_or_recover(&self.settings) = next;
    }

    pub fn theme_overrides(&self) -> ThemeOverrides {
        read_or_recover(&self.theme).clone()
    }

    fn reload_theme(&self) {
        match crate::config::load_theme(&self.config) {
            Ok(overrides) => {
                *write_or_recover(&self.theme) = overrides;
                *write_or_recover(&self.theme_warning) = None;
            }
            Err(error) => {
                *write_or_recover(&self.theme_warning) = Some(error);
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
        // Snapshot lightweight flags and drop every lock before calling slow platform I/O.
        let (apps_watched, had_media_keys) = {
            let reg = lock_or_recover(&self.diagnostics);
            (reg.apps_watched, reg.media_keys.is_some())
        };
        let mut watch_error = None;
        let mut new_apps_watched = apps_watched;
        if !apps_watched {
            match self.platform.watch_apps(move || self.emit(Event::Apps)) {
                Ok(guard) => {
                    lock_or_recover(&self.watchers).push(guard);
                    new_apps_watched = true;
                }
                Err(e) => watch_error = Some(e),
            }
        }
        let bindings = read_or_recover(&self.catalog).bindings();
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
        let needs_accessibility = enabled && !self.platform.full_access();
        let media_action = if !enabled || needs_accessibility {
            MediaAction::Disable
        } else if had_media_keys {
            match self.platform.check_media_key_conflicts() {
                Ok(()) => MediaAction::Keep,
                Err(reason) => MediaAction::Conflict(reason),
            }
        } else {
            match self.platform.watch_media_keys(move |kind, level, muted| {
                let percent = (level * 100.0).round() as u8;
                self.emit(Event::Level {
                    channel: kind.into(),
                    percent,
                    muted,
                });
            }) {
                Ok(guard) => MediaAction::Install(guard),
                Err(e) => MediaAction::Error(e),
            }
        };

        let mut registration = lock_or_recover(&self.diagnostics);
        registration.apps_watched = new_apps_watched;
        registration.switcher_error = switcher_error;
        registration.warnings = warnings;
        registration.hotkey_conflicts = hotkey_conflicts;
        registration.shortcut_error = shortcut_error;
        registration.needs_accessibility = needs_accessibility;
        registration.media_key_error = None;
        match media_action {
            MediaAction::Disable => {
                registration.media_keys = None;
            }
            MediaAction::Keep => {}
            MediaAction::Conflict(reason) => {
                registration.media_keys = None;
                registration.media_key_error = Some(reason.into());
            }
            MediaAction::Install(guard) => {
                registration.media_keys = Some(guard);
            }
            MediaAction::Error(e) => {
                registration.media_key_error = Some(e);
            }
        }
    }

    pub fn media_keys_visible(&self, visible: bool) {
        let has_media_keys = lock_or_recover(&self.diagnostics).media_keys.is_some();
        if !has_media_keys {
            return;
        }
        let conflict = self.platform.check_media_key_conflicts().err();
        let paused = {
            let mut registration = lock_or_recover(&self.diagnostics);
            match conflict {
                Some(reason) => registration.pause_if_conflicted(|| Err(reason)),
                None => false,
            }
        };
        if paused {
            self.emit(Event::MediaKeys);
        } else {
            self.platform.media_keys_visible(visible);
        }
    }

    pub fn update_apps(&self) {
        let installed = self.platform.bundles();
        let running = self.platform.running();
        write_or_recover(&self.catalog).replace_apps(installed, running);
        write_or_recover(&self.icons).clear();
    }

    fn apply_config(&self, config: Config, rescan_scripts: bool) -> Result<(), String> {
        let scripts = rescan_scripts.then(|| commands::rows(&self.platform, &self.config));
        let next = {
            let mut c = write_or_recover(&self.catalog);
            match scripts {
                Some(cmds) => c.apply(&config, cmds)?,
                None => c.apply_config(&config)?,
            }
        };
        let mut filters = Filters::from_settings_with_defaults(
            &next.clipboard,
            self.platform.default_clipboard_ignore_apps(),
        )?;
        self.set_settings(next.clone());
        filters.enabled = next.clipboard_enabled();
        self.clipboard.set_filters(filters)?;
        self.headphones
            .set_enabled(next.audio.pause_on_disconnect)?;
        self.mixer
            .set_allow_excluded(next.mixer_allow_excluded().iter().cloned())?;
        self.power.refresh(self)
    }

    pub fn reload(&self) -> Result<(), String> {
        self.reload_theme();
        // Release the catalog read lock before touching catalog.write() on error (prevents self-deadlock).
        let loaded = { read_or_recover(&self.catalog).config() };
        let config = loaded.inspect_err(|e| {
            write_or_recover(&self.catalog).warning = Some(e.clone());
        })?;
        self.apply_config(config, true).inspect_err(|e| {
            write_or_recover(&self.catalog).warning = Some(e.clone());
        })
    }

    /// Edit a single setting in place and propagate it once across all kernel services.
    pub fn edit(&self, section: &str, key: &str, value: Value) -> Result<(), String> {
        let config = { read_or_recover(&self.catalog).write_setting(section, key, value) }?;
        self.apply_config(config, false).inspect_err(|e| {
            write_or_recover(&self.catalog).warning = Some(e.clone());
        })
    }

    pub fn settings(&self) -> Value {
        // Acquire each lock independently in short critical sections, never across slow platform I/O.
        let (values, sources, has_files, currency, catalog_warning) = {
            let c = read_or_recover(&self.catalog);
            let mut sources = serde_json::Map::with_capacity(c.sources.len());
            for ((section, key), path) in &c.sources {
                sources.insert(
                    format!("{section}.{key}"),
                    json!(path.strip_prefix(&self.config).unwrap_or(path)),
                );
            }
            (
                c.settings.clone(),
                sources,
                c.files.is_some(),
                c.calc.currency.clone(),
                c.warning.clone(),
            )
        };
        let (
            warnings,
            hotkey_conflicts,
            shortcut_error,
            needs_accessibility,
            media_key_error,
            switcher_error,
        ) = {
            let registration = lock_or_recover(&self.diagnostics);
            (
                registration.warnings.clone(),
                registration.hotkey_conflicts.clone(),
                registration.shortcut_error.clone(),
                registration.needs_accessibility,
                registration.media_key_error.clone(),
                registration.switcher_error.clone(),
            )
        };
        let theme_overrides = read_or_recover(&self.theme).clone();
        let warning =
            catalog_warning.or_else(|| read_or_recover(&self.theme_warning).clone());

        let sites: serde_json::Map<_, _> = crate::catalog::SITES
            .iter()
            .map(|(key, _, url)| (key.to_string(), json!(url)))
            .collect();
        let screen_access = self.platform.screen_access();
        let audio_access = self.platform.recording_allowed().is_ok();
        let reduce_transparency = self.platform.reduce_transparency();
        let headphones = self.headphones.status().ok();
        let capabilities = self.platform.capabilities();

        json!({
            "values": values,
            "sites": sites,
            "sources": sources,
            "warning": warning,
            "files": has_files,
            "bindings": warnings,
            "hotkeyConflicts": hotkey_conflicts,
            "shortcutError": shortcut_error,
            "currency": currency,
            "needsAccessibility": needs_accessibility,
            "mediaKeyError": media_key_error,
            "switcherError": switcher_error,
            "screenAccess": screen_access,
            "audioAccess": audio_access,
            "reduceTransparency": reduce_transparency,
            "themeOverrides": theme_overrides,
            "headphones": headphones,
            "capabilities": capabilities,
        })
    }

    pub fn search(&self, query: &str) -> Vec<Row> {
        let latin = self.platform.latin(query);
        read_or_recover(&self.catalog).search_both(query, latin.as_deref())
    }

    pub fn files(&self, query: &str, browse: bool, hidden: bool) -> Result<Vec<Row>, String> {
        let Some(source) = read_or_recover(&self.catalog).files.clone() else {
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
            read_or_recover(&self.catalog).find(id)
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
        let row = read_or_recover(&self.catalog)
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
            write_or_recover(&self.catalog).picked(id, query)?;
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
                let next_settings = {
                    let mut catalog = write_or_recover(&self.catalog);
                    catalog.edit(
                        "quicklinks",
                        name,
                        if built_in { json!("") } else { Value::Null },
                    )?;
                    catalog.settings.clone()
                };
                self.set_settings(next_settings);
            }
            "favorite" | "unfavorite" => {
                let next_settings = {
                    let mut catalog = write_or_recover(&self.catalog);
                    catalog.set_favorite(&row.id, action == "favorite")?;
                    catalog.settings.clone()
                };
                self.set_settings(next_settings);
            }
            "move-up" | "move-down" => {
                let next_settings = {
                    let mut catalog = write_or_recover(&self.catalog);
                    catalog.move_favorite(&row.id, if action == "move-up" { -1 } else { 1 })?;
                    catalog.settings.clone()
                };
                self.set_settings(next_settings);
            }
            "exclude" => {
                let next_settings = {
                    let mut catalog = write_or_recover(&self.catalog);
                    catalog.edit("hidden", &row.id, json!(true))?;
                    catalog.settings.clone()
                };
                self.set_settings(next_settings);
            }
            "forget" => write_or_recover(&self.catalog).forget(&row.id)?,
            "hide" | "quit-app" | "force-quit" | "restart-app" => {
                self.platform.app_action(&row.id, action)?
            }
            "contents" => self
                .platform
                .open(&format!("{}/Contents", row.target), false)?,
            "open" | "reveal" => {
                self.platform.open(&row.target, action == "reveal")?;
                if row.id.starts_with("file:") {
                    let source = read_or_recover(&self.catalog).files.clone();
                    if let Some(source) = source {
                        source.picked(&row.target, query)?;
                    }
                } else if row.kind != "Quicklink" {
                    write_or_recover(&self.catalog).picked(&row.id, query)?;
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
        let content = if row.id.starts_with("file:") && info.is_file() {
            crate::files::text_preview(path)
        } else {
            None
        };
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
            "icon": if content.is_none() { self.platform.icon(path) } else { None },
            "content": content,
        }))
    }

    pub fn icon(&self, id: &str) -> Option<String> {
        let path = read_or_recover(&self.catalog).icon_path(id)?;
        if let Some(cached) = read_or_recover(&self.icons).get(&path) {
            return cached.clone();
        }
        let rendered = if id.starts_with("cmd:") {
            encode_script_image_icon(&path).or_else(|| self.platform.icon(&path))
        } else {
            self.platform.icon(&path)
        };
        write_or_recover(&self.icons).insert(path, rendered.clone());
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
        let settings = self.current_settings();
        let rates = self.calculator.rates_with_sources(
            &self.platform,
            &self.data,
            force,
            Some(settings.calculator_fiat_url()),
            Some(settings.calculator_crypto_url()),
        )?;
        write_or_recover(&self.catalog).calc.rates = rates;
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
        &self,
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
            "file-preview" => return Ok(json!(clip.file_preview(id)?)),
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
        lock_or_recover(&self.diagnostics).hotkey_conflicts.clone()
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

enum MediaAction {
    Disable,
    Keep,
    Conflict(&'static str),
    Install(Box<dyn Send>),
    Error(String),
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
    Some(format!(
        "data:{mime};base64,{}",
        bip_platform::util::base64_encode(&bytes)
    ))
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
        use crate::audio::mock::MockAudio;
        use crate::updater::{KeepAwakeSnapshot, MixerAppSnapshot, MixerSnapshot, UpdateManager};
        use bip_platform::audio::Process;
        use std::sync::atomic::Ordering;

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
        let kernel = Kernel::open(bip_platform::Native, config, data.clone()).unwrap();
        assert!(!data.join("update-restart.json").exists());
        assert!(!kernel.updater.has_restart_snapshot());

        let power_json: Value =
            serde_json::from_slice(&fs::read(data.join("power.json")).unwrap()).unwrap();
        assert_eq!(power_json["manual"], json!(1_900_000_000));
        assert_eq!(power_json["until"], json!(1_900_000_000));
        assert_eq!(power_json["suppression"], Value::Null);
        assert_eq!(power_json["saw_power"], json!(false));
        assert_eq!(power_json["withheld"], json!(false));

        // Verify mixer restoration applies volume & mute to running apps while skipping gone apps.
        let (audio, state) = MockAudio::with_processes(vec![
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
        ]);
        state.selected_output.store(42, Ordering::Relaxed);
        let mixer = Mixer::new(audio);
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
        crate::updater::restore_restart_snapshot(&data, &mixer, &snapshot);

        let snap = mixer.snapshot().unwrap();
        let spotify = snap.apps.iter().find(|a| a.id == "app:spotify").unwrap();
        assert_eq!(spotify.volume, 140);
        assert!(!spotify.muted);
        let music = snap.apps.iter().find(|a| a.id == "app:music").unwrap();
        assert_eq!(music.volume, 75);
        assert!(music.muted);
    }

    #[test]
    fn update_restart_preserves_custom_bindings_and_newer_power_choices() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let data = dir.path().join("data");
        let open = || Kernel::open(bip_platform::Native, config.clone(), data.clone()).unwrap();
        let kernel = open();
        kernel
            .edit("hotkeys", "ctrl+alt+space", json!("bip.toggle"))
            .unwrap();
        kernel.edit("keep_awake", "lid_closed", json!(false)).unwrap();
        kernel
            .edit("keep_awake", "stop_at_battery", json!(37))
            .unwrap();
        let profile = fs::read(config.join("config.toml")).unwrap();
        let snapshot = crate::updater::KeepAwakeSnapshot {
            active: true,
            manual: true,
            until_epoch: Some(1_900_000_000),
            lid_closed: true,
            ..Default::default()
        };
        kernel.updater.prepare_restart(Some(snapshot), None).unwrap();
        // A session stopped after the snapshot must not be resurrected on launch.
        let power = json!({
            "manual": null, "suppression": null, "duration": 1800,
            "until": null, "saw_power": false, "withheld": true
        });
        fs::write(data.join("power.json"), power.to_string()).unwrap();
        drop(kernel);
        let next = open();
        let settings = next.current_settings();
        assert_eq!(settings.hotkeys["ctrl+alt+space"], "bip.toggle");
        assert_eq!(settings.keep_awake.lid_closed, Some(false));
        assert_eq!(settings.keep_awake.stop_at_battery, Some(37));
        assert_eq!(fs::read(config.join("config.toml")).unwrap(), profile);
        let saved = fs::read(data.join("power.json")).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), power);
    }

    #[test]
    fn reload_with_broken_config_sets_warning_and_returns_err_without_deadlocking() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let data = dir.path().join("data");
        let kernel = Kernel::open(bip_platform::Native, config.clone(), data).unwrap();

        fs::write(config.join("config.toml"), "[broken\n").unwrap();
        let err = kernel.reload().unwrap_err();
        assert!(!err.is_empty());
        let settings = kernel.settings();
        assert_eq!(settings["warning"].as_str(), Some(err.as_str()));

        // Repairing config.toml clears the warning cleanly.
        fs::write(config.join("config.toml"), "[calculator]\nenabled = false\n").unwrap();
        kernel.reload().unwrap();
        assert!(kernel.settings()["warning"].is_null());
        assert!(!kernel.current_settings().calculator_enabled());
    }

    #[test]
    fn edit_settings_clipboard_action_and_register_work_without_deadlock() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let data = dir.path().join("data");
        let kernel = Kernel::open(bip_platform::Native, config, data).unwrap();

        kernel
            .edit("calculator", "currency", json!("EUR"))
            .unwrap();
        assert_eq!(
            kernel.current_settings().calculator.currency.as_deref(),
            Some("EUR")
        );
        let settings = kernel.settings();
        assert_eq!(settings["values"]["calculator"]["currency"], "EUR");
        assert!(settings["capabilities"]["os"].is_string());

        let status = kernel.clipboard_action("status", 0, "", "").unwrap();
        assert_eq!(status["enabled"], json!(false));
        assert!(status["bytes"].is_u64());
        let empty = kernel.clipboard_action("search", 0, "", "").unwrap();
        assert_eq!(empty, json!([]));
        assert!(kernel.clipboard_action("unknown", 0, "", "").is_err());

        // Non-interactive test process: register() returns cleanly without deadlock or OS side effects.
        let leaked: &'static Kernel<bip_platform::Native> = Box::leak(Box::new(kernel));
        leaked.register();
        assert!(leaked.settings()["bindings"].is_array());
    }
}
