use crate::{
    FileSource, commands,
    config::{Config, Settings},
    history::History,
    store::StateDb,
};
use bip_platform::{Bundle, Desktop};
use neo_frizbee::{CaseMatching, Matcher};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::SystemTime,
};

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Row {
    pub id: String,
    pub label: String,
    pub kind: &'static str,
    pub group: &'static str,
    pub actions: Vec<&'static str>,
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

pub struct Catalog {
    entries: Vec<Row>,
    entry_index: HashMap<String, usize>,
    search_names: Vec<String>,
    search_lower: Vec<String>,
    search_meta: Vec<(usize, bool)>,
    alternates: Vec<(usize, String)>,
    controls: Vec<(usize, String)>,
    commands: Vec<Row>,
    extensions: Vec<Row>,
    bundles: HashMap<String, PathBuf>,
    config: PathBuf,
    host: String,
    pub(crate) state_db: StateDb,
    history: History,
    data: PathBuf,
    favorites: Vec<String>,
    favorites_set: HashSet<String>,
    calc_currency: Option<String>,
    pub(crate) sources: HashMap<(String, String), PathBuf>,
    pub settings: Settings,
    pub files: Option<Arc<FileSource>>,
    pub warning: Option<String>,
    pub calc: bip_calc::Context,
    default_home_apps: &'static [&'static str],
}

pub(crate) fn typo_budget(query: &str) -> usize {
    (query.chars().count() / 5).min(2)
}

pub(crate) fn now() -> i64 {
    SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs() as i64
}

pub const SITES: &[(&str, &str, &str)] = &[
    ("g", "Google", "https://www.google.com/search?q={query}"),
    ("gh", "GitHub", "https://github.com/search?q={query}"),
    (
        "yt",
        "YouTube",
        "https://www.youtube.com/results?search_query={query}",
    ),
    (
        "tr",
        "Google Translate",
        "https://translate.google.com/?text={query}",
    ),
];

const TOOLS: &[(&str, &str)] = &[
    ("bip.settings", "Bip Settings"),
    ("files.search", "Search Files"),
    ("files.settings", "File Search Settings"),
    ("clipboard.history", "Clipboard History"),
    ("clipboard.settings", "Clipboard Settings"),
    ("web.search", "Search the Web"),
    ("emoji", "Search Emoji"),
    ("calc.history", "Calculator History"),
    ("widgets", "Customize Widgets"),
    ("links", "Manage Quicklinks"),
    ("hotkeys", "Manage Hotkeys"),
    ("extensions", "Manage Extensions"),
    ("island", "Dynamic Island"),
    ("switcher", "App Switcher"),
    ("keep-awake", "Keep Awake"),
    ("keep-awake.toggle", "Toggle Keep Awake"),
    ("keep-awake.stop", "Stop Keep Awake"),
    ("keep-awake.extend", "Extend Keep Awake by 30m"),
    ("keep-awake.settings", "Keep Awake Settings"),
    ("cleaning.start", "Cleaning Mode"),
    ("mixer", "Volume Mixer"),
    ("quit", "Quit Bip"),
];

// Only panes and controls may match a shortened query. In particular, never
// turn “lock screen settings” into a request for the Lock Screen action.
fn search_terms(text: &str) -> impl Iterator<Item = (&str, bool)> {
    let pane = text
        .strip_prefix("system settings ")
        .or_else(|| text.strip_prefix("settings "))
        .or_else(|| text.strip_suffix(" system settings"))
        .or_else(|| text.strip_suffix(" settings"));
    std::iter::once((text, false)).chain(pane.map(|name| (name.trim(), true)))
}

impl Catalog {
    pub fn load(platform: &impl Desktop, data: PathBuf, config: PathBuf) -> Result<Self, String> {
        crate::store::create_private_dir(&data).map_err(|e| e.to_string())?;
        let state_db = StateDb::open(&data).map_err(|e| e.to_string())?;
        let history = History::load(state_db.clone()).map_err(|e| e.to_string())?;
        let mut this = Self {
            entries: vec![],
            entry_index: HashMap::new(),
            search_names: vec![],
            search_lower: vec![],
            search_meta: vec![],
            alternates: vec![],
            controls: vec![],
            commands: vec![],
            extensions: vec![],
            bundles: HashMap::new(),
            config,
            host: platform.hostname(),
            state_db,
            history,
            data,
            favorites: vec![],
            favorites_set: HashSet::new(),
            calc_currency: None,
            sources: HashMap::new(),
            settings: Settings::default(),
            files: None,
            warning: None,
            calc: bip_calc::Context {
                unix_seconds: now(),
                time_zone: "UTC".into(),
                currency: "USD".into(),
                rates: HashMap::new(),
            },
            default_home_apps: platform.default_home_apps(),
        };
        this.replace_apps(platform.bundles(), vec![]);
        if let Err(e) = this.reload() {
            this.warning = Some(e);
        }
        Ok(this)
    }

    pub fn replace_apps(&mut self, installed: Vec<Bundle>, running: Vec<Bundle>) {
        let active: HashSet<_> = running.iter().map(|b| b.id.clone()).collect();
        self.entries.clear();
        self.alternates.clear();
        self.controls.clear();
        self.bundles.clear();
        for item in installed.into_iter().chain(running) {
            if self.bundles.contains_key(&item.id) {
                continue;
            }
            let (kind, target, mut actions) = if item.settings {
                (
                    "System Settings",
                    format!("x-apple.systempreferences:{}", item.id),
                    vec!["open", "name"],
                )
            } else {
                (
                    "Application",
                    item.path.to_string_lossy().into_owned(),
                    vec![
                        "open",
                        "reveal",
                        "path",
                        "bundle",
                        "name",
                        "info",
                        "contents",
                        "uninstall",
                    ],
                )
            };
            if active.contains(&item.id) && !item.settings {
                actions.extend(["hide", "quit-app", "force-quit", "restart-app"]);
            }
            self.bundles.insert(item.id.clone(), item.path);
            let index = self.entries.len();
            self.alternates
                .extend(item.alternates.into_iter().map(|name| (index, name)));
            self.controls
                .extend(item.controls.into_iter().map(|title| (index, title)));
            self.entries.push(Row {
                id: item.id,
                label: item.name,
                kind,
                group: "Results",
                actions,
                target,
                icon: None,
            });
        }
        for &(id, label) in TOOLS {
            let names: &[&str] = match id {
                "widgets" => &["Widget Settings", "Widgets Settings"],
                "links" => &["Quicklink Settings", "Quicklinks Settings"],
                "hotkeys" => &["Hotkey Settings", "Hotkeys Settings", "Hotkeys & Aliases"],
                "island" => &["Dynamic Island Settings"],
                "switcher" => &["App Switcher Settings"],
                _ => &[],
            };
            let index = self.entries.len();
            self.alternates
                .extend(names.iter().map(|name| (index, (*name).into())));
            self.entries.push(Row {
                id: id.into(),
                label: label.into(),
                kind: "Command",
                group: "Results",
                actions: vec![match id {
                    "quit" => "quit",
                    "keep-awake" => "start",
                    "keep-awake.toggle" => "toggle",
                    "keep-awake.stop" => "stop",
                    "keep-awake.extend" => "extend",
                    _ => "view",
                }],
                target: if id == "keep-awake.extend" {
                    "30m".into()
                } else {
                    String::new()
                },
                icon: None,
            });
        }
        self.refresh_commands();
    }

    fn refresh_commands(&mut self) {
        self.entries.truncate(self.bundles.len() + TOOLS.len());
        self.entries.extend_from_slice(&self.commands);
        self.entries.extend_from_slice(&self.extensions);
        let mut names = SITES.iter().map(|(key, _, _)| *key).collect::<Vec<_>>();
        names.extend(self.settings.quicklinks.keys().map(String::as_str));
        names.sort_unstable();
        names.dedup();
        for name in names {
            let Some(mut entry) = self.shortcut(name, "") else {
                continue;
            };
            entry.id = format!("link:{name}");
            entry.label = entry.label.trim_end_matches(": ").to_owned();
            entry.group = "Results";
            let template = self.settings.quicklinks.get(name).map(String::as_str);
            if template.is_none_or(|v| v.contains("{query}") || v.contains("{argument}")) {
                entry.actions = vec!["fill"];
            }
            entry
                .actions
                .extend(["edit-link", "duplicate-link", "delete-link"]);
            self.entries.push(entry);
        }
        self.rebuild_search_index();
    }

    fn rebuild_search_index(&mut self) {
        self.entry_index.clear();
        self.entry_index.reserve(self.entries.len());
        let total = self.entries.len() + self.alternates.len() + self.controls.len();
        self.search_names.clear();
        self.search_lower.clear();
        self.search_meta.clear();
        self.search_names.reserve(total);
        self.search_lower.reserve(total);
        self.search_meta.reserve(total);
        for (i, entry) in self.entries.iter().enumerate() {
            self.entry_index.entry(entry.id.clone()).or_insert(i);
            self.search_names.push(entry.label.clone());
            self.search_lower.push(entry.label.to_lowercase());
            self.search_meta.push((i, false));
        }
        for &(i, ref name) in &self.alternates {
            self.search_names.push(name.clone());
            self.search_lower.push(name.to_lowercase());
            self.search_meta.push((i, false));
        }
        for &(i, ref title) in &self.controls {
            self.search_names.push(title.clone());
            self.search_lower.push(title.to_lowercase());
            self.search_meta.push((i, true));
        }
    }

    pub fn set_extensions(&mut self, commands: Vec<(String, String, bool)>) {
        self.extensions = commands
            .into_iter()
            .map(|(id, label, action)| Row {
                id,
                label,
                kind: "Extension",
                group: "Results",
                actions: vec![if action { "extension" } else { "view" }],
                target: String::new(),
                icon: None,
            })
            .collect();
        self.refresh_commands();
    }

    pub fn replace_scripts(&mut self, scripts: Vec<Row>) {
        self.commands = scripts;
        self.refresh_commands();
    }

    pub fn bindable_targets(&self) -> Vec<Value> {
        let mut out = vec![json!({
            "id": "bip.toggle",
            "label": "Toggle Bip Launcher",
            "kind": "Command",
        })];
        let mut seen = HashSet::from(["bip.toggle".to_owned()]);
        for entry in &self.entries {
            if entry.id.starts_with("link:") || entry.kind == "System Settings" {
                continue;
            }
            let target_id = if entry.kind == "Application" {
                format!("app:{}", entry.id)
            } else {
                entry.id.clone()
            };
            if !seen.insert(target_id.clone()) {
                continue;
            }
            out.push(json!({
                "id": target_id,
                "label": entry.label,
                "kind": entry.kind,
                "icon": entry.icon,
            }));
        }
        out
    }

    pub fn config(&self) -> Result<Config, String> {
        Config::load(&self.config, &self.host)
    }

    pub(crate) fn apply(
        &mut self,
        config: &Config,
        commands: Vec<Row>,
    ) -> Result<Settings, String> {
        let next = Settings::from_doc(&config.doc)?;
        if self.settings.files != next.files {
            self.files = FileSource::from_settings(&next.files)?
                .map(|source| Arc::new(source.with_data(&self.data)));
        }
        self.favorites = next
            .favorites
            .iter()
            .filter(|&(_, &enabled)| enabled)
            .map(|(k, _)| k.clone())
            .collect();
        if !next.launcher.favorite_order.is_empty() {
            let order = &next.launcher.favorite_order;
            self.favorites.sort_by_cached_key(|id| {
                order
                    .iter()
                    .position(|item| item == id)
                    .unwrap_or(usize::MAX)
            });
        }
        self.favorites_set = self.favorites.iter().cloned().collect();
        self.calc_currency = next
            .calculator
            .currency
            .as_deref()
            .map(str::to_uppercase);
        self.sources = config.sources.clone();
        self.settings = next.clone();
        self.commands = commands;
        self.warning = None;
        self.refresh_commands();
        Ok(next)
    }

    pub(crate) fn apply_config(&mut self, config: &Config) -> Result<Settings, String> {
        let commands = if self.commands.is_empty() {
            commands::system_rows()
        } else {
            self.commands.clone()
        };
        self.apply(config, commands)
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let config = self.config()?;
        self.apply_config(&config).map(|_| ())
    }

    pub(crate) fn write_setting(
        &self,
        section: &str,
        key: &str,
        value: Value,
    ) -> Result<Config, String> {
        let value = if value.is_null() {
            None
        } else {
            Some(
                toml_edit::ser::to_document(&json!({"v":value})).map_err(|e| e.to_string())?["v"]
                    .as_value()
                    .ok_or("Expected a setting value")?
                    .clone(),
            )
        };
        Config::set_at(&self.config, &self.host, section, key, value)
    }

    pub fn edit(&mut self, section: &str, key: &str, value: Value) -> Result<(), String> {
        let config = self.write_setting(section, key, value)?;
        self.apply_config(&config).map(|_| ())
    }

    pub fn set_favorite(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        self.edit(
            "favorites",
            id,
            if enabled {
                Value::Bool(true)
            } else {
                Value::Null
            },
        )
    }

    pub fn move_favorite(&mut self, id: &str, offset: isize) -> Result<(), String> {
        let mut order = self.favorites.clone();
        let index = order.iter().position(|s| s == id).ok_or("Not a favorite")?;
        if let Some(next) = index
            .checked_add_signed(offset)
            .filter(|&i| i < order.len())
        {
            order.swap(index, next);
            self.edit("launcher", "favorite_order", json!(order))?;
        }
        Ok(())
    }

    pub fn bindings(&self) -> BTreeMap<String, String> {
        self.settings
            .hotkeys
            .iter()
            .filter(|(_, id)| {
                !id.starts_with("ext:") || self.extensions.iter().any(|row| row.id == **id)
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn picked(&mut self, id: &str, query: &str) -> Result<(), String> {
        self.history
            .record(id, &query.trim().to_lowercase(), now())
            .map_err(|e| e.to_string())
    }

    pub fn forget(&mut self, id: &str) -> Result<(), String> {
        self.history.forget(id).map_err(|e| e.to_string())
    }

    pub fn icon_path(&self, id: &str) -> Option<PathBuf> {
        if let Some(path) = self.bundles.get(id) {
            return Some(path.clone());
        }
        if id.starts_with("cmd:") {
            return self
                .commands
                .iter()
                .find(|row| row.id == id)
                .and_then(|row| row.icon.as_deref())
                .filter(|icon| icon.starts_with('/'))
                .map(PathBuf::from);
        }
        None
    }

    fn decorate(&self, entry: &Row, group: &'static str) -> Row {
        let mut row = entry.clone();
        row.group = group;
        if let Some(key) = entry.id.strip_prefix("link:") {
            // Resolve the local date again after midnight without a config reload.
            if let Some(link) = self.shortcut(key, "") {
                row.target = link.target;
            }
        }
        if entry.id != "quit" {
            if self.favorites_set.contains(&row.id) {
                row.actions.extend(["unfavorite", "move-up", "move-down"]);
            } else {
                row.actions.push("favorite");
            }
            row.actions
                .extend(["assign", "deeplink", "exclude", "forget"]);
        }
        row
    }

    pub fn find(&self, id: &str) -> Option<Row> {
        self.entry_index
            .get(id)
            .map(|&i| self.decorate(&self.entries[i], "Results"))
    }

    fn power_command(&self, args: &str) -> Option<Row> {
        use crate::power::Length;
        let (id, arg) = match args {
            "stop" => ("keep-awake.stop", None),
            "toggle" => ("keep-awake.toggle", None),
            "extend" => ("keep-awake.extend", None),
            "settings" => ("keep-awake.settings", None),
            _ => match args.strip_prefix("extend ") {
                Some(value) => ("keep-awake.extend", Some(value.trim())),
                None => ("keep-awake", Some(args)),
            },
        };
        if self.settings.is_hidden(id) {
            return None;
        }
        let mut row = self.find(id)?;
        if let Some(value) = arg {
            let length = Length::parse(value).ok()?;
            row.label = match (id, length) {
                ("keep-awake", _) => format!("Keep Awake · {value}"),
                (_, Length::Seconds(_)) => format!("Extend Keep Awake by {value}"),
                _ => return None,
            };
            row.target = value.to_owned();
            row.actions.truncate(1);
        }
        Some(row)
    }

    pub fn search(&self, input: &str) -> Vec<Row> {
        self.search_both(input, None)
    }

    pub fn calculation_text(
        &self,
        query: &str,
        answer: &str,
        action: &str,
    ) -> Result<String, String> {
        match action {
            "unformatted" => Ok(bip_calc::unformatted(answer)),
            "swap" => bip_calc::swap_units_at(
                query,
                &self.calc,
                now(),
                self.calc_currency.as_deref(),
            )
            .ok_or_else(|| "This conversion cannot be reversed".into()),
            _ => Err("Unknown calculator action".into()),
        }
    }

    pub fn search_both(&self, input: &str, latin: Option<&str>) -> Vec<Row> {
        let query = input.trim().to_lowercase();
        if query.is_empty() {
            return self.home();
        }
        if let Some((alias, term)) = input.trim_start().split_once(' ')
            && let Some(row) = self.shortcut(&alias.to_lowercase(), term.trim())
        {
            return if term.trim().is_empty() {
                vec![]
            } else {
                vec![row]
            };
        }
        // Invalid timer arguments must not fuzzy-match a different power action.
        if let Some(args) = query
            .strip_prefix("keep awake ")
            .or_else(|| query.strip_prefix("keep-awake "))
            .map(str::trim_start)
            && (matches!(
                args.split(' ').next(),
                Some("stop" | "toggle" | "extend" | "settings" | "until" | "forever")
            ) || args.contains(|c: char| c.is_ascii_digit()))
        {
            return self.power_command(args).into_iter().collect();
        }
        let now = now();
        let enabled = self.settings.calculator_enabled();
        if enabled {
            let currency = self.calc_currency.as_deref();
            match bip_calc::answer_at(input, &self.calc, now, currency) {
                Ok(Some(answer)) => {
                    let mut actions = vec!["copy", "paste", "use", "unformatted", "equation"];
                    // Only unit/currency conversions can swap; every such answer includes a
                    // space-separated unit/currency suffix and no time colon.
                    if answer.contains(' ')
                        && !answer.contains(':')
                        && bip_calc::swap_units_at(input, &self.calc, now, currency).is_some()
                    {
                        actions.push("swap");
                    }
                    actions.extend(["history", "rates"]);
                    return vec![Row {
                        id: "calc".into(),
                        label: answer.clone(),
                        kind: "Answer",
                        group: "Calculator",
                        actions,
                        target: answer,
                        icon: None,
                    }];
                }
                Err(message) => {
                    return vec![Row {
                        id: "error".into(),
                        label: message,
                        kind: "Error",
                        group: "Calculator",
                        actions: vec![],
                        target: String::new(),
                        icon: None,
                    }];
                }
                Ok(None) => {}
            }
        }
        // Inline translation is independent of `[calculator].enabled`.
        if let Some(row) = crate::translation::pending(input) {
            return vec![row];
        }
        if query.len() > 256 {
            return vec![];
        }
        let mut scores = vec![None; self.entries.len()];
        let alternate = latin.map(|s| s.trim().to_lowercase());
        for (term, pane_only) in [Some(query.as_str()), alternate.as_deref()]
            .into_iter()
            .flatten()
            .flat_map(search_terms)
            .filter(|(q, _)| !q.is_empty())
        {
            let matches = Matcher::new(
                term,
                &neo_frizbee::Config {
                    max_typos: Some(typo_budget(term) as u16),
                    casing: CaseMatching::Ignore,
                    ..Default::default()
                },
            )
            .match_list(&self.search_names);
            let short = term.chars().count() < 3;
            for m in matches {
                let matched = m.index as usize;
                let (i, control) = self.search_meta[matched];
                let entry = &self.entries[i];
                if pane_only && entry.kind != "System Settings" {
                    continue;
                }
                let name = &self.search_lower[matched];
                let quality = if name == term {
                    4
                } else if name.starts_with(term) {
                    3
                } else if name
                    .match_indices(term)
                    .any(|(i, _)| name[..i].ends_with(char::is_whitespace))
                {
                    2
                } else if name.contains(term) {
                    1
                } else {
                    0
                };
                // Fuzzy matching entire sentences turns short app queries into unrelated panes.
                if control && (quality == 0 || short && quality < 4) {
                    continue;
                }
                let score = i64::from(m.score) + self.history.score(&entry.id, &query, now)
                    - i64::from(entry.kind == "System Settings") * 10;
                let rank = (quality, !control, score);
                scores[i] = scores[i].max(Some((
                    rank,
                    control.then_some(self.search_names[matched].as_str()),
                )));
            }
            if !pane_only {
                for (id, alias) in &self.settings.aliases {
                    if (alias.eq_ignore_ascii_case(term) || alias.to_lowercase() == term)
                        && let Some(&i) = self.entry_index.get(id)
                    {
                        scores[i] = Some(((5, true, 0), None));
                    }
                }
            }
        }
        let mut ranked: Vec<_> = scores
            .into_iter()
            .zip(&self.entries)
            .filter_map(|(score, row)| {
                let (rank, title) = score?;
                (!self.settings.is_hidden(&row.id)).then_some((Reverse(rank), row, title))
            })
            .collect();
        ranked.sort_by_key(|(score, _, _)| *score);
        ranked
            .into_iter()
            .take(40)
            .map(|(_, r, title)| {
                let mut row = self.decorate(r, "Results");
                if let Some(title) = title {
                    row.label = format!("{} › {title}", row.label);
                }
                row
            })
            .collect()
    }

    fn home(&self) -> Vec<Row> {
        let now = now();
        let mut rows: Vec<_> = self
            .favorites
            .iter()
            .filter(|id| !self.settings.is_hidden(id))
            .filter_map(|id| self.entry_index.get(id).map(|&i| &self.entries[i]))
            .map(|e| self.decorate(e, "Favorites"))
            .collect();
        let first = self.default_home_apps;
        let mut rest: Vec<_> = self
            .entries
            .iter()
            .filter(|e| {
                !self.favorites_set.contains(&e.id)
                    && !self.settings.is_hidden(&e.id)
                    && (e.kind == "Application" || self.history.score(&e.id, "", now) > 0)
            })
            .collect();
        rest.sort_by_cached_key(|e| {
            (
                Reverse(self.history.score(&e.id, "", now)),
                first
                    .iter()
                    .position(|id| id.eq_ignore_ascii_case(&e.id))
                    .unwrap_or(first.len()),
                &e.label,
            )
        });
        rows.extend(
            rest.into_iter()
                .take(5)
                .map(|e| self.decorate(e, "Suggestions")),
        );
        rows
    }

    pub fn shortcut(&self, alias: &str, term: &str) -> Option<Row> {
        let (site, base) = match alias {
            "web" => (
                "Search the Web",
                match self.settings.web_search_with() {
                    "chatgpt" => "https://chatgpt.com/?q={query}",
                    "claude" => "claude://claude.ai/new?q={query}",
                    "google" => "https://www.google.com/search?q={query}",
                    custom => custom,
                },
            ),
            _ => SITES
                .iter()
                .find(|(name, _, _)| *name == alias)
                .map(|(_, site, url)| (*site, *url))
                .unwrap_or((alias, "")),
        };
        let template = self
            .settings
            .quicklinks
            .get(alias)
            .map(String::as_str)
            .unwrap_or(base);
        if template.is_empty() {
            return None;
        }
        let encoded = encode(term);
        let target = template
            .replace(
                "{date}",
                &bip_calc::local_date(now(), &self.calc.time_zone)?,
            )
            .replace("{query}", &encoded)
            .replace("{argument}", &encoded);
        let address = quicklink_url(&target)?;
        Some(Row {
            id: format!("web:{alias}"),
            label: format!("{site}: {term}"),
            kind: "Quicklink",
            group: "Web",
            actions: vec!["open", "link", "open-with"],
            target: if target.contains("{clipboard}") {
                target
            } else {
                address.into()
            },
            icon: None,
        })
    }
}

pub(crate) fn encode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

pub(crate) fn quicklink_url(template: &str) -> Option<url::Url> {
    let address = url::Url::parse(template).ok()?;
    if !matches!(address.scheme(), "https" | "http" | "file" | "claude") {
        return None;
    }
    if template.contains("{clipboard}") {
        // The user must see the actual destination before authorizing a read.
        let probe = url::Url::parse(&template.replace("{clipboard}", "probe")).ok()?;
        if address.scheme() != "https"
            || address.origin() != probe.origin()
            || !address.username().is_empty()
            || address.password().is_some()
        {
            return None;
        }
    }
    Some(address)
}
