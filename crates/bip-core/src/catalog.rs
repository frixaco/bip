use crate::{FileSource, history::History};
use bip_platform::{Bundle, Desktop};
use neo_frizbee::{CaseMatching, Config, Matcher};
use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use toml_edit::{DocumentMut, value};

pub struct Row {
    pub id: String,
    pub label: String,
    pub kind: &'static str,
    pub group: &'static str,
    pub actions: Vec<&'static str>,
    pub target: String,
}

pub struct Catalog {
    entries: Vec<Bundle>,
    config: PathBuf,
    history: History,
    database: PathBuf,
    favorites: Vec<String>,
    pub files: Option<Arc<FileSource>>,
    pub warning: Option<String>,
}

pub(crate) fn typo_budget(query: &str) -> usize {
    (query.chars().count() / 5).min(2)
}

fn now() -> i64 {
    SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs() as i64
}

fn config(path: &Path) -> Result<DocumentMut, String> {
    match fs::read_to_string(path) {
        Ok(text) => text
            .parse()
            .map_err(|e: toml_edit::TomlError| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn favorites(doc: &DocumentMut) -> Result<Vec<String>, String> {
    let Some(list) = doc.get("favorites") else {
        return Ok(Vec::new());
    };
    let table = list.as_table_like().ok_or("Expected a [favorites] table")?;
    Ok(table
        .iter()
        .filter(|(_, v)| v.as_bool() == Some(true))
        .map(|(k, _)| k.to_owned())
        .collect())
}

impl Catalog {
    pub fn load(platform: &impl Desktop, data: PathBuf, config: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let database = data.join("usage.sqlite");
        let history = History::load(&database).map_err(|e| e.to_string())?;
        let doc = self::config(&config)?;
        let (files, warning) = match FileSource::configured(&doc) {
            Ok(source) => (source.map(Arc::new), None),
            Err(message) => (None, Some(message)),
        };
        Ok(Self {
            entries: platform.bundles(),
            config,
            database,
            history,
            favorites: favorites(&doc)?,
            files,
            warning,
        })
    }

    pub fn set_favorite(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let mut doc = config(&self.config)?;
        let mut list = favorites(&doc)?;
        let index = list.iter().position(|v| v == id);
        if index.is_some() == enabled {
            self.favorites = list;
            return Ok(());
        }
        if let Some(index) = index {
            list.remove(index);
            doc["favorites"].as_table_like_mut().unwrap().remove(id);
        } else {
            list.push(id.to_owned());
            if !doc.contains_key("favorites") {
                doc["favorites"] = toml_edit::Item::Table(toml_edit::Table::new());
            }
            doc["favorites"][id] = value(true);
        }
        fs::create_dir_all(self.config.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&self.config, doc.to_string()).map_err(|e| e.to_string())?;
        self.favorites = list;
        Ok(())
    }

    pub fn picked(&mut self, id: &str, query: &str) -> Result<(), String> {
        self.history
            .record(&self.database, id, &query.trim().to_lowercase(), now())
            .map_err(|e| e.to_string())
    }

    pub fn icon_path(&self, id: &str) -> Option<PathBuf> {
        self.entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.path.clone())
    }

    pub fn search(&self, input: &str) -> Vec<Row> {
        let query = input.trim().to_lowercase();
        if query.is_empty() {
            return self.home();
        }
        if let Some(row) = shortcut(&query, input.trim()) {
            return vec![row];
        }
        match bip_calc::answer(input) {
            Ok(Some(answer)) => {
                return vec![Row {
                    id: "calc".into(),
                    label: answer.clone(),
                    kind: "Answer",
                    group: "Calculator",
                    actions: vec!["copy", "use", "equation"],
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
        if query.len() > 256 {
            return vec![];
        }
        let names: Vec<_> = self.entries.iter().map(|e| e.name.as_str()).collect();
        let mut matches = Matcher::new(
            &query,
            &Config {
                max_typos: Some(typo_budget(&query) as u16),
                casing: CaseMatching::Ignore,
                ..Config::default()
            },
        )
        .match_list(&names);
        let now = now();
        matches.sort_by_cached_key(|m| {
            let entry = &self.entries[m.index as usize];
            let name = entry.name.to_lowercase();
            let quality = if name == query {
                4
            } else if name.starts_with(&query) {
                3
            } else if name.split_whitespace().any(|w| w.starts_with(&query)) {
                2
            } else if name.contains(&query) {
                1
            } else {
                0
            };
            let score = i64::from(m.score) + self.history.score(&entry.id, &query, now)
                - i64::from(entry.settings) * 10;
            Reverse((quality, score))
        });
        let mut rows: Vec<_> = matches
            .iter()
            .take(40)
            .map(|m| self.row(&self.entries[m.index as usize], "Results"))
            .collect();
        if "quit bip".starts_with(&query) {
            rows.push(Row {
                id: "quit".into(),
                label: "Quit Bip".into(),
                kind: "Command",
                group: "Results",
                actions: vec!["quit"],
                target: String::new(),
            });
        }
        rows
    }

    fn home(&self) -> Vec<Row> {
        let now = now();
        let mut rows: Vec<_> = self
            .favorites
            .iter()
            .filter_map(|id| self.entries.iter().find(|e| e.id == *id))
            .map(|e| self.row(e, "Favorites"))
            .collect();
        // On a new profile, start with common system tools that are actually installed.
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
                    && (!e.settings || self.history.score(&e.id, "", now) > 0)
            })
            .collect();
        rest.sort_by_cached_key(|e| {
            (
                Reverse(self.history.score(&e.id, "", now)),
                first
                    .iter()
                    .position(|id| *id == e.id)
                    .unwrap_or(first.len()),
                &e.name,
            )
        });
        rows.extend(rest.into_iter().take(5).map(|e| self.row(e, "Suggestions")));
        rows
    }

    fn row(&self, entry: &Bundle, group: &'static str) -> Row {
        let (kind, target, mut actions) = if entry.settings {
            (
                "System Settings",
                format!("x-apple.systempreferences:{}", entry.id),
                vec!["open"],
            )
        } else {
            (
                "Application",
                entry.path.to_string_lossy().into_owned(),
                vec!["open", "reveal", "path", "bundle"],
            )
        };
        actions.push("name");
        actions.push(if self.favorites.contains(&entry.id) {
            "unfavorite"
        } else {
            "favorite"
        });
        Row {
            id: entry.id.clone(),
            label: entry.name.clone(),
            kind,
            group,
            actions,
            target,
        }
    }
}

fn shortcut(query: &str, input: &str) -> Option<Row> {
    let (alias, _) = query.split_once(' ')?;
    let term = input.split_once(' ')?.1.trim();
    let (site, base, key) = match alias {
        "g" => ("Google", "https://www.google.com/search", "q"),
        "gh" => ("GitHub", "https://github.com/search", "q"),
        "yt" => ("YouTube", "https://www.youtube.com/results", "search_query"),
        "tr" => ("Google Translate", "https://translate.google.com/", "text"),
        _ => return None,
    };
    let url = url::Url::parse_with_params(base, [(key, term)]).ok()?;
    Some(Row {
        id: format!("web:{alias}"),
        label: format!("{site}: {term}"),
        kind: "Quicklink",
        group: "Web",
        actions: vec!["open", "link"],
        target: url.into(),
    })
}
