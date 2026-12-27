use super::{Config, Layer, layers};
use notify::{EventKind, PathOp, RecommendedWatcher, Watcher};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime},
};

// Only metadata is needed to detect manifest changes. The extension host
// validates each folder and reads the manifest with its own scoped handle.
type Manifests = HashMap<PathBuf, Option<SystemTime>>;

fn manifests(root: &Path) -> Manifests {
    fs::read_dir(root.join("extensions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let modified = fs::symlink_metadata(e.path().join("extension.toml"))
                .and_then(|m| m.modified())
                .ok();
            (e.path(), modified)
        })
        .collect()
}

fn directories(path: &Path, files: &[Layer], extensions: &Manifests) -> HashSet<PathBuf> {
    let mut dirs = HashSet::new();
    let Some(root) = path.parent() else {
        return dirs;
    };
    let mut add = |dir: &Path| {
        if let Some(parent) = dir.ancestors().find(|p| p.is_dir()) {
            dirs.insert(
                parent
                    .canonicalize()
                    .unwrap_or_else(|_| parent.to_path_buf()),
            );
        }
    };
    // Include empty config.d and the logical parents, not just the files in
    // the current merge. Editors and stow can replace either end of a link.
    add(root);
    if root.is_symlink()
        && let Some(parent) = root.parent()
    {
        add(parent);
    }
    add(&root.join("config.d"));
    add(&root.join("commands"));
    add(&root.join("extensions"));
    for dir in extensions.keys() {
        add(dir);
    }
    for layer in files {
        if let Some(parent) = layer.path.parent() {
            add(parent);
        }
        if let Some(parent) = layer.target.parent() {
            add(parent);
        }
    }
    dirs
}

struct Stop(async_channel::Sender<()>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.close();
    }
}

fn listen(
    dirs: &HashSet<PathBuf>,
    tx: async_channel::Sender<()>,
) -> Result<RecommendedWatcher, String> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if !event.is_ok_and(|e| matches!(e.kind, EventKind::Access(_))) {
            let _ = tx.try_send(());
        }
    })
    .map_err(|e| e.to_string())?;
    watcher
        .update_paths(dirs.iter().map(PathOp::watch_non_recursive).collect())
        .map_err(|e| e.to_string())?;
    Ok(watcher)
}

impl Config {
    /// Signal edits, including broken saves. The owner can report a failed
    /// `load` and keep its last good snapshot instead of installing defaults.
    pub fn watch(
        &self,
        platform: impl bip_platform::commands::Commands + Send + 'static,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String> {
        let path = std::path::absolute(&self.path).map_err(|e| e.to_string())?;
        let root = path
            .parent()
            .ok_or_else(|| "Expected a config.toml path with a parent directory".to_owned())?
            .to_path_buf();
        let host = self.host.clone();
        let mut previous = layers(&path, &host);
        let mut theme_layer = Layer::read(root.join("theme.toml"));
        let mut commands = crate::commands::rows(&platform, &root);
        let mut extensions = manifests(&root);
        let mut dirs = directories(&path, previous.as_deref().unwrap_or_default(), &extensions);
        let (tx, rx) = async_channel::bounded(1);
        let mut watcher = listen(&dirs, tx.clone())?;
        // Catch changes in the interval between reading and arming the watches.
        let _ = tx.try_send(());
        let stop = Stop(tx.clone());
        thread::Builder::new()
            .name("bip-config".into())
            .spawn(move || {
                while rx.recv_blocking().is_ok() {
                    // Coalesce rename pairs and ignore unrelated directory activity.
                    thread::sleep(Duration::from_millis(50));
                    let _ = rx.try_recv();
                    if rx.is_closed() {
                        break;
                    }
                    let current = layers(&path, &host);
                    let current_theme = Layer::read(root.join("theme.toml"));
                    let entries = manifests(&root);
                    if let Ok(files) = &current {
                        let mut watched = files.clone();
                        if let Ok(theme) = &current_theme {
                            watched.push(theme.clone());
                        }
                        let new_dirs = directories(&path, &watched, &entries);
                        if new_dirs != dirs
                            && let Ok(new) = listen(&new_dirs, tx.clone())
                        {
                            watcher = new;
                            dirs = new_dirs;
                            let _ = tx.try_send(());
                        }
                    }
                    let next = crate::commands::rows(&platform, &root);
                    if (previous != current
                        || theme_layer != current_theme
                        || commands != next
                        || extensions != entries)
                        && !rx.is_closed()
                    {
                        previous = current;
                        theme_layer = current_theme;
                        commands = next;
                        extensions = entries;
                        changed();
                    }
                }
                drop(watcher);
            })
            .map_err(|e| e.to_string())?;
        Ok(Box::new(stop))
    }
}
