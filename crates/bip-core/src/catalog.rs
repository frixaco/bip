use crate::{FileSource, commands, config::Config, history::History};
use bip_platform::{Bundle, Desktop};
use neo_frizbee::{CaseMatching, Matcher};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    fs,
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
}

pub struct Catalog {
    entries: Vec<Row>,
    alternates: Vec<(usize, String)>,
    controls: Vec<(usize, String)>,
    commands: Vec<Row>,
    extensions: Vec<Row>,
    bundles: HashMap<String, PathBuf>,
    config: PathBuf,
    host: String,
    history: History,
    database: PathBuf,
    favorites: Vec<String>,
    pub preferences: Value,
    pub files: Option<Arc<FileSource>>,
    pub warning: Option<String>,
    pub calc: bip_calc::Context,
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
        fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let database = data.join("usage.sqlite");
        let history = History::load(&database).map_err(|e| e.to_string())?;
        let mut this = Self {
            entries: vec![],
            alternates: vec![],
            controls: vec![],
            commands: vec![],
            extensions: vec![],
            bundles: HashMap::new(),
            config,
            host: platform.hostname(),
            database,
            history,
            favorites: vec![],
            preferences: json!({}),
            files: None,
            warning: None,
            calc: bip_calc::Context {
                unix_seconds: now(),
                time_zone: "UTC".into(),
                currency: "USD".into(),
                rates: HashMap::new(),
            },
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
            });
        }
        self.refresh_commands();
    }

    fn refresh_commands(&mut self) {
        self.entries.truncate(self.bundles.len() + TOOLS.len());
        self.entries.extend_from_slice(&self.commands);
        self.entries.extend_from_slice(&self.extensions);
        let mut names = SITES.iter().map(|(key, _, _)| *key).collect::<Vec<_>>();
        if let Some(links) = self.preferences["quicklinks"].as_object() {
            names.extend(links.keys().map(String::as_str));
        }
        names.sort_unstable();
        names.dedup();
        for name in names {
            let Some(mut entry) = self.shortcut(name, "") else {
                continue;
            };
            entry.id = format!("link:{name}");
            entry.label = entry.label.trim_end_matches(": ").to_owned();
            entry.group = "Results";
            let template = self.preferences["quicklinks"][name].as_str();
            if template.is_none_or(|v| v.contains("{query}") || v.contains("{argument}")) {
                entry.actions = vec!["fill"];
            }
            entry
                .actions
                .extend(["edit-link", "duplicate-link", "delete-link"]);
            self.entries.push(entry);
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
            })
            .collect();
        self.refresh_commands();
    }

    pub fn config(&self) -> Result<Config, String> {
        Config::load(&self.config, &self.host)
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let config = self.config()?;
        let commands = commands::rows(self.config.parent().unwrap());
        self.apply(&config.doc, commands)
    }

    pub(crate) fn apply(
        &mut self,
        doc: &toml_edit::DocumentMut,
        commands: Vec<Row>,
    ) -> Result<(), String> {
        let values: Value = toml_edit::de::from_document(doc.clone()).map_err(|e| e.to_string())?;
        if self.preferences["files"] != values["files"] {
            self.files = FileSource::configured(doc)?
                .map(|source| Arc::new(source.with_data(self.database.parent().unwrap())));
        }
        self.favorites = doc
            .get("favorites")
            .and_then(|t| t.as_table_like())
            .into_iter()
            .flat_map(|t| t.iter())
            .filter(|(_, v)| v.as_bool() == Some(true))
            .map(|(k, _)| k.into())
            .collect();
        if let Some(order) = values["launcher"]["favorite_order"].as_array() {
            self.favorites.sort_by_cached_key(|id| {
                order
                    .iter()
                    .position(|item| item == id)
                    .unwrap_or(usize::MAX)
            });
        }
        self.preferences = values;
        self.commands = commands;
        self.warning = None;
        self.refresh_commands();
        Ok(())
    }

    pub fn edit(&mut self, section: &str, key: &str, value: Value) -> Result<(), String> {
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
        self.config()?.set(section, key, value)?;
        self.reload()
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
        self.preferences["hotkeys"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
            .filter(|(_, id)| {
                !id.starts_with("ext:") || self.extensions.iter().any(|row| row.id == *id)
            })
            .collect()
    }

    pub fn picked(&mut self, id: &str, query: &str) -> Result<(), String> {
        self.history
            .record(&self.database, id, &query.trim().to_lowercase(), now())
            .map_err(|e| e.to_string())
    }

    pub fn forget(&mut self, id: &str) -> Result<(), String> {
        self.history
            .forget(&self.database, id)
            .map_err(|e| e.to_string())
    }

    pub fn icon_path(&self, id: &str) -> Option<PathBuf> {
        self.bundles.get(id).cloned()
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
            if self.favorites.contains(&row.id) {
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
        self.entries
            .iter()
            .find(|r| r.id == id)
            .map(|r| self.decorate(r, "Results"))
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
        if self.preferences["hidden"][id] == true {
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

    fn calculation_context(&self) -> bip_calc::Context {
        let mut context = self.calc.clone();
        context.unix_seconds = now();
        if let Some(currency) = self.preferences["calculator"]["currency"].as_str() {
            context.currency = currency.to_uppercase();
        }
        context
    }

    pub fn calculation_text(
        &self,
        query: &str,
        answer: &str,
        action: &str,
    ) -> Result<String, String> {
        match action {
            "unformatted" => Ok(bip_calc::unformatted(answer)),
            "swap" => bip_calc::swap_units(query, &self.calculation_context())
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
        let context = self.calculation_context();
        let enabled = self.preferences["calculator"]["enabled"] != false;
        let answer = if !enabled {
            Ok(None)
        } else {
            bip_calc::answer_with(input, &context)
        };
        match answer {
            Ok(Some(answer)) => {
                let mut actions = vec!["copy", "paste", "use", "unformatted", "equation"];
                if bip_calc::swap_units(input, &context).is_some() {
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
                }];
            }
            Ok(None) => {}
        }
        if enabled && let Some(row) = crate::translation::pending(input) {
            return vec![row];
        }
        if query.len() > 256 {
            return vec![];
        }
        let names: Vec<_> = self
            .entries
            .iter()
            .map(|e| e.label.as_str())
            .chain(self.alternates.iter().map(|(_, name)| name.as_str()))
            .chain(self.controls.iter().map(|(_, title)| title.as_str()))
            .collect();
        let controls_start = self.entries.len() + self.alternates.len();
        let mut scores = vec![None; self.entries.len()];
        let now = now();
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
            .match_list(&names);
            let short = term.chars().count() < 3;
            for m in matches {
                let matched = m.index as usize;
                let control = matched >= controls_start;
                let i = if control {
                    self.controls[matched - controls_start].0
                } else if matched < self.entries.len() {
                    matched
                } else {
                    self.alternates[matched - self.entries.len()].0
                };
                let entry = &self.entries[i];
                if pane_only && entry.kind != "System Settings" {
                    continue;
                }
                let name = names[matched].to_lowercase();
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
                scores[i] = scores[i].max(Some((rank, control.then_some(names[matched]))));
            }
            if !pane_only && let Some(aliases) = self.preferences["aliases"].as_object() {
                for (id, alias) in aliases {
                    if alias.as_str().is_some_and(|s| s.to_lowercase() == term)
                        && let Some(i) = self.entries.iter().position(|r| r.id == *id)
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
                (self.preferences["hidden"][&row.id] != true).then_some((Reverse(rank), row, title))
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
            .filter_map(|id| {
                self.entries
                    .iter()
                    .find(|e| e.id == *id && self.preferences["hidden"][id] != true)
            })
            .map(|e| self.decorate(e, "Favorites"))
            .collect();
        let first = [
            "com.apple.finder",
            "com.apple.Safari",
            "com.apple.Notes",
            "com.apple.iCal",
            "com.apple.calculator",
        ];
        let mut rest: Vec<_> = self
            .entries
            .iter()
            .filter(|e| {
                !self.favorites.contains(&e.id)
                    && self.preferences["hidden"][&e.id] != true
                    && (e.kind == "Application" || self.history.score(&e.id, "", now) > 0)
            })
            .collect();
        rest.sort_by_cached_key(|e| {
            (
                Reverse(self.history.score(&e.id, "", now)),
                first
                    .iter()
                    .position(|id| *id == e.id)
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
                match self.preferences["web_search"]["with"]
                    .as_str()
                    .unwrap_or("google")
                {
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
        let template = self.preferences["quicklinks"][alias]
            .as_str()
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
