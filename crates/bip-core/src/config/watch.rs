use super::{Config, Layer, layers};
use notify::{EventKind, PathOp, RecommendedWatcher, Watcher};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

fn directories(path: &Path, files: &[Layer]) -> HashSet<PathBuf> {
    let root = path.parent().unwrap();
    let mut dirs = HashSet::new();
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
    if root.is_symlink() {
        add(root.parent().unwrap());
    }
    add(&root.join("config.d"));
    add(&root.join("commands"));
    for layer in files {
        add(layer.path.parent().unwrap());
        add(layer.target.parent().unwrap());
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
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String> {
        let path = std::path::absolute(&self.path).map_err(|e| e.to_string())?;
        let host = self.host.clone();
        let mut previous = layers(&path, &host);
        let mut commands = crate::commands::rows(path.parent().unwrap());
        let mut dirs = directories(&path, previous.as_deref().unwrap_or_default());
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
                    if let Ok(files) = &current {
                        let new_dirs = directories(&path, files);
                        if new_dirs != dirs
                            && let Ok(new) = listen(&new_dirs, tx.clone())
                        {
                            watcher = new;
                            dirs = new_dirs;
                            let _ = tx.try_send(());
                        }
                    }
                    let next = crate::commands::rows(path.parent().unwrap());
                    if (previous != current || commands != next) && !rx.is_closed() {
                        previous = current;
                        commands = next;
                        changed();
                    }
                }
                drop(watcher);
            })
            .map_err(|e| e.to_string())?;
        Ok(Box::new(stop))
    }
}
