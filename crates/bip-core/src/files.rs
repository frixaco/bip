use crate::{Row, api::Event, config::FilesSettings};
use fff_search::{FFFMode, FrecencyTracker, QueryTracker};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

mod index;
#[cfg(test)]
mod tests;

#[derive(serde::Serialize)]
pub(crate) struct TextPreview {
    pub text: String,
    pub truncated: bool,
}

/// Read only a selected regular file, never a directory, symlink or named pipe.
pub(crate) fn text_preview(path: &Path) -> Option<TextPreview> {
    const LIMIT: usize = 16 * 1024;
    if !path.is_absolute() || !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let truncated = bytes.len() > LIMIT;
    bytes.truncate(LIMIT);
    let text = match str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(e) if truncated && e.error_len().is_none() => {
            str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    if text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return None;
    }
    Some(TextPreview {
        text: text.trim_start_matches('\u{feff}').into(),
        truncated,
    })
}

trait FileSearch: Send + Sync {
    fn search(
        &self,
        query: &str,
        latin: Option<&str>,
        hidden: bool,
        limit: usize,
    ) -> Result<Vec<Hit>, String>;
    fn picked(&self, path: &Path, query: &str) -> Result<(), String>;
}

pub struct FileSource {
    roots: Vec<PathBuf>,
    data: Option<PathBuf>,
    open_first: bool,
    hidden: bool,
    updates: OnceLock<async_channel::Sender<Event>>,
    index: Mutex<Option<Arc<dyn FileSearch>>>,
}

impl FileSource {
    pub(crate) fn from_settings(s: &FilesSettings) -> Result<Option<Self>, String> {
        if s.enabled == Some(false) {
            return Ok(None);
        }
        let open_first = match s.enter.as_deref() {
            None | Some("reveal") => false,
            Some("open") => true,
            _ => return Err("File Enter must be open or reveal".into()),
        };
        let Some(roots) = s.roots.as_deref().filter(|r| !r.is_empty()) else {
            return Ok(None);
        };
        let mut paths = Vec::with_capacity(roots.len());
        for root in roots {
            let path = if root == "~"
                || (root.starts_with("~/") && !root.starts_with("~//"))
                || (root.starts_with("~\\") && !root.starts_with("~\\\\"))
            {
                std::env::home_dir()
                    .ok_or("Home folder unavailable")?
                    .join(
                        root.strip_prefix("~/")
                            .or_else(|| root.strip_prefix("~\\"))
                            .unwrap_or_default(),
                    )
            } else {
                PathBuf::from(root)
            };
            if !path.is_absolute()
                || path.parent().is_none()
                || path.components().any(|c| c == Component::ParentDir)
            {
                return Err("Use ~, ~/folder or an absolute folder path for file search".into());
            }
            paths.push(path);
        }
        Ok(Some(Self {
            roots: paths,
            data: None,
            open_first,
            hidden: s.hidden == Some(true),
            updates: OnceLock::new(),
            index: Mutex::new(None),
        }))
    }

    /// Use the caller's data profile, never the config or indexed folders, for machine state.
    pub(crate) fn with_data(mut self, data: &Path) -> Self {
        self.data = Some(data.join("files-v1"));
        self
    }

    pub(crate) fn subscribe(&self, updates: &async_channel::Sender<Event>) {
        self.updates.get_or_init(|| updates.clone());
    }

    fn engine(&self) -> Result<Arc<dyn FileSearch>, String> {
        let mut slot = self.index.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = slot.as_ref() {
            return Ok(existing.clone());
        }
        let data = self
            .data
            .as_deref()
            .ok_or("Missing file search data directory")?;
        // Do not cache transient init errors (e.g. an unmounted volume) permanently.
        let files: Arc<dyn FileSearch> =
            Arc::new(Files::new(&self.roots, data, self.updates.get())?);
        *slot = Some(files.clone());
        Ok(files)
    }

    /// Cold index construction runs on the calling search worker, never in configured().
    pub fn search(&self, input: &str) -> Result<Vec<Row>, String> {
        self.query(input, None, false, self.hidden)
    }

    pub fn browse(&self, query: &str, hidden: bool) -> Result<Vec<Row>, String> {
        self.query(query, None, true, hidden || self.hidden)
    }

    pub fn picked(&self, path: &str, query: &str) -> Result<(), String> {
        self.engine()?.picked(Path::new(path), query.trim())
    }

    pub(crate) fn query(
        &self,
        input: &str,
        latin: Option<&str>,
        browse: bool,
        hidden: bool,
    ) -> Result<Vec<Row>, String> {
        let query = input.trim();
        if query.len() > 256 || (!browse && query.chars().nth(2).is_none()) {
            return Ok(Vec::new());
        }
        let limit = if !browse {
            5
        } else if query.is_empty() {
            20
        } else {
            100
        };
        Ok(self
            .engine()?
            .search(query, latin.map(str::trim), hidden, limit)?
            .into_iter()
            .filter_map(|hit| {
                let label = hit.path.file_name()?.to_str()?.to_owned();
                let target = hit.path.into_os_string().into_string().ok()?;
                let mut actions = vec!["reveal", "open", "path", "name"];
                if self.open_first {
                    actions.swap(0, 1);
                }
                Some(Row {
                    id: format!("file:{target}"),
                    label,
                    kind: if hit.folder { "Folder" } else { "File" },
                    group: "Files",
                    actions,
                    target,
                    icon: None,
                })
            })
            .collect())
    }
}

pub(super) fn strip_verbatim(path: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(raw) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
        && raw.as_bytes().get(1) == Some(&b':')
    {
        return PathBuf::from(raw);
    }
    path.to_path_buf()
}

pub(super) fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    Ok(strip_verbatim(&path.canonicalize()?))
}

struct Hit {
    path: PathBuf,
    folder: bool,
    score: i64,
}

struct Files {
    roots: Vec<index::Root>,
    frecency: FrecencyTracker,
    queries: Mutex<QueryTracker>,
}

impl Files {
    fn new(
        roots: &[PathBuf],
        data: &Path,
        updates: Option<&async_channel::Sender<Event>>,
    ) -> Result<Self, String> {
        let frecency = FrecencyTracker::open(data.join("frecency")).map_err(|e| e.to_string())?;
        let queries = QueryTracker::open(data.join("queries")).map_err(|e| e.to_string())?;
        let data = canonical(data).map_err(|e| e.to_string())?;
        let mut seen = HashSet::new();
        let mut indices = Vec::new();
        let mut error = None;
        for root in roots {
            let path = match canonical(root) {
                Ok(path) => path,
                Err(e) => {
                    error = Some(e.to_string());
                    continue;
                }
            };
            if !seen.insert(path.clone()) {
                continue;
            }
            // An unmounted drive must not disable other configured roots.
            match index::Root::open(path, &data, updates.cloned()) {
                Ok(root) => indices.push(root),
                Err(e) => error = Some(e),
            }
        }
        if indices.is_empty() {
            return Err(error.unwrap_or_else(|| "File search needs a directory".into()));
        }
        Ok(Self {
            roots: indices,
            frecency,
            queries: Mutex::new(queries),
        })
    }
}

impl FileSearch for Files {
    fn search(
        &self,
        query: &str,
        latin: Option<&str>,
        hidden: bool,
        limit: usize,
    ) -> Result<Vec<Hit>, String> {
        let mut hits = Vec::new();
        let terms = [Some(query), latin.filter(|s| !s.is_empty() && *s != query)];
        for root in &self.roots {
            for term in terms.into_iter().flatten() {
                root.search(term, hidden, &mut hits);
            }
        }
        if !query.is_empty() {
            // Use one query namespace across roots, including folder and hidden picks.
            let last = self
                .queries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_last_query_entry(&query.to_lowercase(), Path::new("/"), 1)
                .map_err(|e| e.to_string())?;
            for hit in &mut hits {
                let path = &hit.path;
                let exact = [path.file_name(), path.file_stem()]
                    .into_iter()
                    .flatten()
                    .any(|s| {
                        s.to_str().is_some_and(|name| {
                            terms.into_iter().flatten().any(|term| {
                                name.eq_ignore_ascii_case(term)
                                    || name
                                        .strip_prefix('.')
                                        .is_some_and(|n| n.eq_ignore_ascii_case(term))
                            })
                        })
                    });
                let location = if path.iter().any(|c| c == "Library") {
                    -20
                } else if path
                    .iter()
                    .any(|c| matches!(c.to_str(), Some("Documents" | "Desktop" | "Downloads")))
                {
                    15
                } else {
                    0
                };
                let kind = match path.extension().and_then(|e| e.to_str()) {
                    _ if hit.folder => 5,
                    Some("pdf" | "txt" | "md" | "docx" | "pages") => 10,
                    _ => 0,
                };
                let picked = last.as_ref().is_some_and(|entry| entry.file_path == *path);
                hit.score += 100 * i64::from(exact)
                    + location
                    + kind
                    + 15 * self.frecency.get_access_score(path, FFFMode::default())
                    + 200 * i64::from(picked);
            }
        }
        hits.sort_unstable_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
        let mut seen = HashSet::new();
        Ok(hits
            .into_iter()
            .filter(|h| seen.insert(h.path.clone()))
            .take(limit)
            .collect())
    }

    fn picked(&self, path: &Path, query: &str) -> Result<(), String> {
        self.frecency
            .track_access(path)
            .map_err(|e| e.to_string())?;
        if !query.is_empty() {
            self.queries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .track_query_completion(&query.to_lowercase(), Path::new("/"), path)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
