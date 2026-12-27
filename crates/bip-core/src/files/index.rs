use super::Hit;
use crate::api::Event;
use fff_search::{
    Constraint, FilePicker, FilePickerOptions, FuzzySearchOptions, LayerSnapshot, PaginationArgs,
    QueryParser,
};
use neo_frizbee::{CaseMatching, Config, Matcher};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock, mpsc},
    thread,
    time::Duration,
};
use zlob::walk::{WalkBuilder, WalkFlags, WalkMetadata, WalkState};

#[cfg(test)]
mod tests;

pub(super) struct Root {
    index: Arc<RwLock<Arc<Index>>>,
    requested: mpsc::SyncSender<()>,
    _watcher: RecommendedWatcher,
}

struct Index {
    picker: FilePicker,
    folders: Vec<String>,
    hidden: Mutex<Option<Arc<Vec<Entry>>>>,
    walker: WalkBuilder,
}

struct Entry {
    relative: String,
    folder: bool,
    modified: i64,
}

impl AsRef<str> for Entry {
    fn as_ref(&self) -> &str {
        &self.relative
    }
}

// Component names and suffixes shared by the walker, hidden scan and watcher.
const EXCLUDES: &[&str] = &[
    "cache",
    "caches",
    ".cache",
    "__pycache__",
    "node_modules",
    ".git",
    ".trash",
    "*.app",
    "*.photoslibrary",
    "*.photolibrary",
];

// Additional macOS defaults adapted from fff-search 0.12.0 (src/ignore.rs).
// MIT License, Copyright (c) 2025 Dmitriy Kovalenko
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.
const NON_GIT_EXCLUDES: &[&str] = &[
    "venv",
    ".venv",
    "target/debug",
    "target/release",
    "target/rust-analyzer",
    "target/criterion",
    "go/pkg/mod",
    ".cargo/registry",
    ".rustup/toolchains",
    ".gradle/caches",
    ".m2/repository",
    ".npm/_cacache",
    ".pub-cache",
    ".local/state",
    "Library/Application Support",
    "Library/Containers",
    "Library/Group Containers",
    "Library/pnpm",
    "Library/Metadata",
    "Library/Developer/CoreSimulator",
    "Library/Android",
    "Library/Logs",
    "Library/Daemon Containers",
    "Library/Trial",
    "Library/Preferences",
    "Library/Messages",
    "Library/IdentityServices",
    "AppData/Local/Temp",
    "AppData/Local/Packages",
    "AppData/Local/Microsoft",
    "AppData/Local/Cache",
    "AppData/Roaming/npm-cache",
    "$RECYCLE.BIN",
    "System Volume Information",
];

fn normalize_hit_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(s) = path.to_str()
        && s.contains('/')
    {
        return PathBuf::from(s.replace('/', "\\"));
    }
    path
}

fn excluded(name: &str) -> bool {
    EXCLUDES.iter().any(|rule| match rule.strip_prefix('*') {
        Some(suffix) => {
            name.len() >= suffix.len()
                && name.is_char_boundary(name.len() - suffix.len())
                && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
        }
        None => name.eq_ignore_ascii_case(rule),
    })
}

fn walker_rules(root: &Path, state: Option<&Path>) -> Result<Vec<String>, String> {
    let mut rules = Vec::new();
    // Keep the pinned walker's extra protections for non-repository roots.
    if fff_search::git::backend_info(root).1.is_none() {
        rules.extend(NON_GIT_EXCLUDES.iter().map(|p| (*p).to_owned()));
    }
    // zlob's gitignore syntax matches case sensitively even on a Mac.
    for pattern in EXCLUDES {
        let mut rule = String::new();
        for ch in pattern.chars() {
            if ch.is_ascii_lowercase() {
                rule.extend(['[', ch, ch.to_ascii_uppercase(), ']']);
            } else {
                rule.push(ch);
            }
        }
        rules.push(rule);
    }
    if let Some(state) = state {
        // The profile path is literal, anchored to this root. Each newline
        // would start another rule, so never pass one to the walker.
        let mut rule = String::from("/");
        for ch in state.to_str().ok_or("Invalid UTF-8 profile path")?.chars() {
            match ch {
                '\r' | '\n' => return Err("Unexpected newline in profile path".into()),
                '\\' if cfg!(windows) => rule.push('/'),
                '\\' => rule.push_str("\\\\"),
                '*' => rule.push_str("[*]"),
                '?' => rule.push_str("[?]"),
                '[' => rule.push_str("[[]"),
                _ => rule.push(ch),
            }
        }
        rules.push(rule);
    }
    Ok(rules)
}

impl Root {
    pub(super) fn open(
        root: PathBuf,
        data: &Path,
        updates: Option<async_channel::Sender<Event>>,
    ) -> Result<Self, String> {
        if !root.is_dir() || root.parent().is_none() || root.starts_with(data) {
            return Err("File search needs a directory".into());
        }
        let rules = walker_rules(&root, data.strip_prefix(&root).ok())?;
        let mut walker = WalkBuilder::new(&root).map_err(|e| e.to_string())?;
        walker
            .options(WalkFlags::GITIGNORE | WalkFlags::SKIP_HIDDEN)
            .metadata(WalkMetadata::SIZE | WalkMetadata::MTIME)
            .extra_ignore(&rules)
            .map_err(|e| e.to_string())?;
        // Older snapshots still contain excluded directory records and paths.
        // A snapshot can only be reused under the rules that built it.
        let mut hasher = bip_platform::crypto::Sha256::new();
        hasher.update(root.to_string_lossy().as_bytes());
        hasher.update(&[0]);
        for rule in &rules {
            hasher.update(rule.as_bytes());
            hasher.update(&[0]);
        }
        let digest = hasher.finalize();
        let mut key_hex = String::with_capacity(16);
        for b in &digest[..8] {
            use std::fmt::Write as _;
            let _ = write!(&mut key_hex, "{b:02x}");
        }
        let snapshot = data.join(format!("{key_hex}.fff"));

        // Subscribe before loading or walking so changes during a scan queue another pass.
        // A single pending signal suffices, even for a whole tree moving in or out.
        let (changed, events) = mpsc::sync_channel(1);
        let watched = root.clone();
        let state = data.to_owned();
        let signal = changed.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let relevant = |p: &PathBuf| {
                    !p.starts_with(&state)
                        && p.strip_prefix(&watched)
                            .is_ok_and(|rel| !rel.iter().any(|c| c.to_str().is_none_or(excluded)))
                };
                if event.is_ok_and(|e| {
                    !e.need_rescan() && (e.kind.is_access() || !e.paths.iter().any(relevant))
                }) {
                    return;
                }
                let _ = signal.try_send(());
            })
            .map_err(|e| e.to_string())?;
        watcher
            .watch(&root, RecursiveMode::Recursive)
            .map_err(|e| e.to_string())?;
        let warm = LayerSnapshot::load(&snapshot).ok();
        if warm.is_some() {
            let _ = changed.try_send(());
        }
        let initial = Index::load(&root, &walker, &snapshot, warm)?;
        let index = Arc::new(RwLock::new(Arc::new(initial)));
        let current = Arc::downgrade(&index);
        // Home directories are never quiet. Coalesce further changes while nobody
        // is searching instead of continuously rebuilding a multi-million-file root.
        let (requested, demand) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("bip-files".into())
            .spawn(move || {
                while events.recv().is_ok() && demand.recv().is_ok() {
                    thread::sleep(Duration::from_millis(200));
                    let _ = events.try_recv();
                    if current.strong_count() == 0 {
                        break;
                    }
                    // Keep the current index available until the new walk finishes.
                    if let Ok(next) = Index::load(&root, &walker, &snapshot, None)
                        && let Some(current) = current.upgrade()
                    {
                        *current.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(next);
                        if let Some(tx) = &updates {
                            let _ = tx.try_send(Event::Files);
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            index,
            requested,
            _watcher: watcher,
        })
    }

    pub(super) fn search(&self, query: &str, hidden: bool, hits: &mut Vec<Hit>) {
        let _ = self.requested.try_send(());
        let index = self.index.read().unwrap_or_else(|e| e.into_inner()).clone();
        index.search(query, hidden, hits);
    }
}

impl Index {
    fn load(
        root: &Path,
        walker: &WalkBuilder,
        snapshot: &Path,
        warm: Option<LayerSnapshot>,
    ) -> Result<Self, String> {
        let expected = super::strip_verbatim(root);
        if super::canonical(root).as_deref().ok() != Some(expected.as_path()) {
            return Err("File search folder moved".into());
        }
        let options = FilePickerOptions {
            base_path: root.to_str().ok_or("Invalid UTF-8 root")?.to_owned(),
            enable_home_dir_scanning: true,
            watch: false,
            ..Default::default()
        };
        let mut picker = FilePicker::new(options).map_err(|e| e.to_string())?;
        let layer = if let Some(warm) = warm {
            warm
        } else {
            // Neither fff walk is metadata-only: both open .blp, and the
            // shared picker also sniffs documents even with indexing off.
            let layer = metadata::scan(walker)?;
            // A full disk must not turn a successful search into an error.
            let _ = layer.save(snapshot);
            layer
        };
        picker.import_base(layer, None).map_err(|e| e.to_string())?;
        let folders = picker
            .get_dirs()
            .iter()
            .map(|dir| dir.relative_path(&picker).trim_end_matches('/').to_owned())
            .filter(|dir| !dir.is_empty())
            .collect();
        Ok(Self {
            picker,
            folders,
            hidden: Mutex::new(None),
            walker: walker.clone(),
        })
    }

    fn search(&self, query: &str, hidden: bool, hits: &mut Vec<Hit>) {
        let root = self.picker.base_path();
        let mut parsed = QueryParser::default().parse(query);
        // fff treats a one-byte query as empty or allows two typos for a single
        // multibyte character. Require the character before taking its top-k.
        if query.chars().count() == 1 {
            parsed.constraints.push(Constraint::Text(query));
        }
        let results = self.picker.fuzzy_search(
            &parsed,
            None,
            FuzzySearchOptions {
                pagination: PaginationArgs {
                    offset: 0,
                    limit: 200,
                },
                ..Default::default()
            },
        );
        let typos = crate::catalog::typo_budget(query);
        let minimum = if query.len() > 1 && query.bytes().all(|b| b.is_ascii_alphanumeric()) {
            query.len() - typos
        } else {
            0
        };
        for ((file, score), ranges) in results
            .items
            .into_iter()
            .zip(results.scores)
            .zip(results.match_byte_offsets)
        {
            if ranges.iter().map(|(a, b)| (b - a) as usize).sum::<usize>() >= minimum {
                hits.push(Hit {
                    path: normalize_hit_path(file.absolute_path(&self.picker, root)),
                    folder: false,
                    score: if query.is_empty() {
                        file.modified as i64
                    } else {
                        i64::from(score.total)
                    },
                });
            }
        }

        let mut matcher = Matcher::from_query(
            query,
            &Config {
                max_typos: Some(typos as u16),
                casing: CaseMatching::Ignore,
                ..Default::default()
            },
        );
        if !query.is_empty() && !query.contains('*') {
            for m in matcher.match_list(&self.folders).into_iter().take(200) {
                hits.push(Hit {
                    path: normalize_hit_path(root.join(&self.folders[m.index as usize])),
                    folder: true,
                    score: i64::from(m.score),
                });
            }
        }
        if hidden {
            let entries = self.hidden_entries(root);
            if query.is_empty() || query.starts_with("*.") {
                for item in entries
                    .iter()
                    .filter(|item| {
                        !item.folder && item.relative.ends_with(query.trim_start_matches('*'))
                    })
                    .take(200)
                {
                    hits.push(Hit {
                        path: normalize_hit_path(root.join(&item.relative)),
                        folder: false,
                        score: if query.is_empty() { item.modified } else { 0 },
                    });
                }
            } else {
                for m in matcher.match_list(entries.as_slice()).into_iter().take(200) {
                    let item = &entries[m.index as usize];
                    hits.push(Hit {
                        path: normalize_hit_path(root.join(&item.relative)),
                        folder: item.folder,
                        score: i64::from(m.score),
                    });
                }
            }
        }
    }

    fn hidden_entries(&self, root: &Path) -> Arc<Vec<Entry>> {
        if let Some(cached) = self.hidden.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return cached.clone();
        }
        // Reuse all exclusions, including nested Git rules. Dot entries
        // live only in memory, and only after an explicit opt-in.
        let expected = super::strip_verbatim(root);
        if super::canonical(root).as_deref().ok() != Some(expected.as_path()) {
            return Arc::new(Vec::new());
        }
        let mut entries = Vec::new();
        let mut walker = self.walker.clone();
        let result = walker.options(WalkFlags::GITIGNORE).run_serial(|item| {
            if (item.is_file() || item.is_dir())
                && let Some(path) = item.relative_path().to_str()
                && (path.starts_with('.') || path.contains("/.") || path.contains("\\."))
            {
                entries.push(Entry {
                    relative: path.to_owned(),
                    folder: item.is_dir(),
                    modified: item.modified_ns().unwrap_or_default().max(0) / 1_000_000_000,
                });
            }
            WalkState::Continue
        });
        if result.is_err() {
            // Do not permanently cache an empty list after a transient walk error.
            return Arc::new(Vec::new());
        }
        entries.sort_unstable_by_key(|e| std::cmp::Reverse(e.modified));
        let arc = Arc::new(entries);
        *self.hidden.lock().unwrap_or_else(|e| e.into_inner()) = Some(arc.clone());
        arc
    }
}

// fff 0.12 has no public layer builder from walk entries. Its validated
// LayerSnapshot::from_bytes is the metadata-only import boundary. Keep the
// pinned FFFRKYV4 wire layout here, not in the search or persistence paths.
mod metadata {
    use super::{LayerSnapshot, WalkBuilder};
    use fff_search::constants::{MAX_INDEXABLE_FILE_SIZE, PATH_BUF_SIZE};
    use rkyv::{Archive, Serialize};
    use std::{
        collections::HashMap,
        hash::{BuildHasherDefault, Hasher},
    };

    #[derive(Default)]
    struct BlockHasher(u64);

    impl Hasher for BlockHasher {
        fn finish(&self) -> u64 {
            self.0
        }
        fn write(&mut self, bytes: &[u8]) {
            let mut h = self.0;
            let (chunks, _) = bytes.as_chunks::<8>();
            for &chunk in chunks {
                let word = u64::from_ne_bytes(chunk);
                h = (h.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
            }
            self.0 = h;
        }
    }

    #[derive(Archive, Serialize)]
    struct Layer {
        version: [u8; 8],
        split: u32,
        blocks: Box<[[u8; 16]]>,
        offsets: Box<[u32]>,
        label: Box<str>,
        folders: Vec<Location>,
        files: Vec<Record>,
    }

    #[derive(Archive, Serialize)]
    struct Location {
        first: u32,
        bytes: u16,
        name: u16,
    }

    #[derive(Archive, Serialize)]
    struct Record {
        bytes: u64,
        timestamp: u64,
        directory: u32,
        location: Location,
        binary: bool,
        language: u8,
    }

    pub(super) fn scan(walker: &WalkBuilder) -> Result<LayerSnapshot, String> {
        let entries = walker.collect().map_err(|e| e.to_string())?;
        let mut dirs = vec![String::new()];
        let mut paths = Vec::with_capacity(entries.len());
        for item in entries.iter() {
            let Some(path) = item.relative_path().to_str() else {
                continue;
            };
            if path.len() + usize::from(item.is_dir()) >= PATH_BUF_SIZE {
                continue;
            }
            if item.is_dir() {
                dirs.push(format!("{path}/"));
            } else if item.is_file() {
                let parent = &path[..usize::from(item.basename_offset_in_relative())];
                let size = item.size().unwrap_or_default();
                let modified = item.modified_ns().unwrap_or_default().max(0) as u64 / 1_000_000_000;
                let binary = fff_search::is_known_binary_extension(item.relative_path());
                // fff validates two sorted partitions, even for filename search.
                let indexable = !binary && (1..=MAX_INDEXABLE_FILE_SIZE as u64).contains(&size);
                paths.push((!indexable, parent, path, size, modified, binary));
            }
        }
        dirs.sort_unstable();
        dirs.dedup();
        paths.sort_unstable();
        let split = paths.partition_point(|p| !p.0);

        // Each path is a run of references to shared, zero-padded 16-byte blocks.
        let mut blocks = Vec::with_capacity(paths.len());
        let mut offsets = Vec::with_capacity(paths.len() * 2);
        let mut seen = HashMap::<[u8; 16], u32, BuildHasherDefault<BlockHasher>>::with_capacity_and_hasher(
            paths.len(),
            Default::default(),
        );
        let mut store = |path: &str| {
            let first = offsets.len() as u32;
            for part in path.as_bytes().chunks(16) {
                let mut block = [0; 16];
                block[..part.len()].copy_from_slice(part);
                offsets.push(*seen.entry(block).or_insert_with(|| {
                    blocks.push(block);
                    (blocks.len() - 1) as u32
                }));
            }
            Location {
                first,
                bytes: path.len() as u16,
                name: path.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1) as u16,
            }
        };
        let folders: Vec<_> = dirs.iter().map(|dir| store(dir)).collect();
        let mut files = Vec::with_capacity(paths.len());
        for (_, parent, path, bytes, timestamp, binary) in paths {
            let directory = dirs
                .binary_search_by(|dir| dir.as_str().cmp(parent))
                .map_err(|_| "Missing directory during file scan")?;
            files.push(Record {
                bytes,
                timestamp,
                directory: directory as u32,
                location: store(path),
                binary,
                language: 0,
            });
        }
        drop(entries);
        drop(dirs);
        drop(seen);

        // Reject archives too large for rkyv's relative pointers (including alignment padding).
        if blocks.len() * 16
            + offsets.len() * 4
            + folders.len() * size_of::<ArchivedLocation>()
            + files.len() * size_of::<ArchivedRecord>()
            + size_of::<ArchivedLayer>()
            + 32
            > i32::MAX as usize
        {
            return Err("File index exceeds the snapshot format limit".into());
        }
        let layer = Layer {
            version: *b"FFFRKYV4",
            split: split as u32,
            blocks: blocks.into(),
            offsets: offsets.into(),
            label: Box::default(),
            folders,
            files,
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&layer).map_err(|e| e.to_string())?;
        drop(layer);
        LayerSnapshot::from_bytes(&bytes).map_err(|e| e.to_string())
    }
}
