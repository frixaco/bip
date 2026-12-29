//! One instance per kernel, not per palette. Call its blocking methods off the UI thread.
mod filters;
mod format;
mod store;
#[cfg(test)]
mod tests;

use crate::catalog::now;
use bip_platform::{
    Desktop,
    commands::Commands,
    pasteboard::{ImageText, Pasteboard, recordable},
};
pub use filters::Filters;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, mpsc},
    thread,
    time::Duration,
};
use store::Store;

#[derive(Debug, serde::Serialize)]
pub struct Entry {
    pub id: i64,
    /// text, link, email, color, image, files
    pub kind: String,
    pub name: String,
    pub preview: String,
    pub image: Option<PathBuf>,
    pub has_png: bool,
    pub files: Vec<PathBuf>,
    pub missing: bool,
    pub pinned: bool,
    pub copied_at: i64,
    pub source: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct Status {
    pub enabled: bool,
    pub consented: bool,
    pub always_allowed: bool,
    pub running: bool,
    pub warning: Option<String>,
}

pub struct Clipboard(Arc<Mutex<State>>);

struct State {
    board: Box<dyn Pasteboard>,
    store: Store,
    filters: Filters,
    consented: bool,
    watcher: Option<mpsc::Sender<()>>,
    count: Option<isize>,
    warning: Option<String>,
}

fn message(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Clipboard {
    /// Only a previously opted-in profile resumes capture at launch.
    pub fn open(board: impl Pasteboard, data: &Path, filters: Filters) -> Result<Self, String> {
        let store = Store::open(data).map_err(message)?;
        if filters.enabled {
            store.expire(filters.keep_days, now()).map_err(message)?;
        }
        let consented = store.consented().map_err(message)?;
        let service = Self(Arc::new(Mutex::new(State {
            board: Box::new(board),
            store,
            filters,
            consented,
            watcher: None,
            count: None,
            warning: None,
        })));
        service.watch(&mut *service.lock()?)?;
        Ok(service)
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, String> {
        self.0
            .lock()
            .map_err(|_| "Clipboard service unavailable".into())
    }

    /// Query permission metadata when the user opens the history view.
    pub fn status(&self) -> Result<Status, String> {
        let mut state = self.lock()?;
        let always_allowed = state.allowed();
        Ok(Status {
            enabled: state.filters.enabled,
            consented: state.consented,
            always_allowed,
            running: state.watcher.is_some() && always_allowed,
            warning: state.warning.clone(),
        })
    }

    /// Only call in response to an explicit user opt-in. Never an access request.
    pub fn start(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if !state.filters.enabled {
            return Err("Clipboard history is disabled in config.toml".into());
        }
        if !state.allowed() {
            return Err(
                "Set Paste from Other Apps to Always Allow for bip in System Settings".into(),
            );
        }
        state.store.set_consent(true).map_err(message)?;
        state.consented = true;
        self.watch(&mut state)
    }

    /// Disable capture now and on relaunch. Existing history is kept.
    pub fn stop(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        state.watcher = None;
        state.consented = false;
        state.count = None;
        state.store.set_consent(false).map_err(message)
    }

    pub fn set_filters(&self, filters: Filters) -> Result<(), String> {
        let mut state = self.lock()?;
        state.filters = filters;
        self.watch(&mut state)?;
        if state.filters.enabled {
            state
                .store
                .expire(state.filters.keep_days, now())
                .map_err(message)?;
        }
        Ok(())
    }

    fn watch(&self, state: &mut State) -> Result<(), String> {
        if !state.consented || !state.filters.enabled {
            state.watcher = None;
            state.count = None;
        } else if state.watcher.is_none() {
            // Never import a pre-existing copy, including copies made while paused.
            state.count = state.current_count();
            let shared = Arc::downgrade(&self.0);
            let (stop, rx) = mpsc::channel();
            thread::Builder::new()
                .name("clipboard".into())
                .spawn(move || {
                    while rx.recv_timeout(Duration::from_millis(500))
                        == Err(mpsc::RecvTimeoutError::Timeout)
                    {
                        let Some(shared) = shared.upgrade() else {
                            break;
                        };
                        let Ok(mut state) = shared.lock() else { break };
                        // Stop may have won the lock after the timeout.
                        if rx.try_recv() != Err(mpsc::TryRecvError::Empty) {
                            break;
                        }
                        if let Err(error) = state.tick(now()) {
                            state.warning = Some(error);
                        }
                    }
                })
                .map_err(message)?;
            state.watcher = Some(stop);
        }
        Ok(())
    }

    /// Call only after confirmation. Bypass history, never permission or concealed-type checks.
    pub(crate) fn quicklink(&self, template: &str) -> Result<String, String> {
        let state = self.lock()?;
        if !state.board.always_allowed() {
            return Err("Allow clipboard access in System Settings first.".into());
        }
        let max = state.filters.max_item.min(8192);
        let items = state.board.read(max).filter(|items| recordable(items, max));
        let text = items
            .as_ref()
            .and_then(|items| items.first())
            .and_then(|item| item.iter().find(|(ty, _)| ty == "public.utf8-plain-text"))
            .and_then(|(_, bytes)| std::str::from_utf8(bytes).ok())
            .filter(|v| !v.is_empty())
            .ok_or("Copy a short, non-sensitive text value first.")?;
        let address = template.replace("{clipboard}", &crate::catalog::encode(text));
        let url = crate::catalog::quicklink_url(&address).ok_or("Invalid clipboard link")?;
        if url.as_str().len() > 8192 {
            return Err("Quicklink exceeds 8 KiB".into());
        }
        Ok(url.into())
    }

    pub fn search(
        &self,
        query: &str,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Entry>, String> {
        let mut entries = {
            self.lock()?
                .store
                .search_raw(query, kind, limit)
                .map_err(message)?
        };
        // Check filesystem existence outside the Clipboard mutex to avoid stalling on slow mounts.
        store::populate_missing(&mut entries);
        Ok(entries)
    }

    pub fn pin(&self, id: i64, pinned: bool) -> Result<(), String> {
        self.lock()?.store.pin(id, pinned, now()).map_err(message)
    }

    pub fn delete(&self, id: i64) -> Result<(), String> {
        self.lock()?.store.delete(id).map_err(message)
    }

    /// Only after explicit confirmation. Applies to all kinds, never pinned entries.
    pub fn delete_range(&self, range: &str) -> Result<usize, String> {
        self.lock()?
            .store
            .delete_range(range, now())
            .map_err(message)
    }

    pub fn rename(&self, id: i64, name: &str) -> Result<(), String> {
        self.lock()?.store.rename(id, name).map_err(message)
    }

    /// Full stored text, not the abbreviated search preview or a live pasteboard read.
    pub fn text(&self, id: i64) -> Result<String, String> {
        self.lock()?.store.text(id).map_err(message)
    }

    pub(crate) fn file_preview(&self, id: i64) -> Result<Option<crate::files::TextPreview>, String> {
        let paths = self.lock()?.store.files(id).map_err(message)?;
        Ok(match paths.as_slice() {
            [path] => crate::files::text_preview(path),
            _ => None,
        })
    }

    /// An explicit edit replaces the entry's formats with the new plain text.
    pub fn edit(&self, id: i64, text: &str) -> Result<(), String> {
        let mut state = self.lock()?;
        if text.is_empty() || text.len() > state.filters.max_item {
            return Err("Text is empty or exceeds the clipboard size limit".into());
        }
        state.store.edit(id, text).map_err(message)
    }

    pub fn paste_plain(&self, id: i64) -> Result<String, String> {
        let state = self.lock()?;
        let text = state.store.text(id).map_err(message)?;
        state.board.write(&[format::text_item(text)])?;
        Ok(state.board.paste().err().unwrap_or_default())
    }

    /// Use the source's PNG instead of pasting all its alternate representations.
    pub fn paste_png(&self, id: i64) -> Result<String, String> {
        let state = self.lock()?;
        let mut items = state.store.restore(id).map_err(message)?;
        for item in &mut items {
            let slot = item
                .iter()
                .position(|(ty, _)| matches!(ty.as_str(), "public.png" | "image/png"))
                .ok_or("This copy has no PNG representation")?;
            let (_, bytes) = item.swap_remove(slot);
            *item = vec![("public.png".into(), bytes)];
        }
        state.board.write(&items)?;
        Ok(state.board.paste().err().unwrap_or_default())
    }

    /// Run only on request. Neither history nor the view receives the recognized text.
    pub fn copy_image_text(&self, id: i64, reader: &impl ImageText) -> Result<String, String> {
        let image = self.lock()?.store.image_path(id).map_err(message)?;
        // Keep capture and search running while recognition works on this one file.
        let text = reader.recognize_text(&image)?;
        if text.trim().is_empty() {
            return Err("No text found in this image".into());
        }
        let state = self.lock()?;
        // An entry may have expired or been deleted while the lock was released.
        state.store.image_path(id).map_err(message)?;
        state.board.write(&[format::text_item(text)])?;
        Ok("Copied".into())
    }

    /// Resolve from the saved entry, never a path or URL sent by the view.
    pub fn open_entry(
        &self,
        id: i64,
        action: &str,
        desktop: &(impl Desktop + Commands),
    ) -> Result<(), String> {
        let target = self.lock()?.store.target(id).map_err(message)?;
        match action {
            "open" => desktop.open(&target, false),
            "reveal" if Path::new(&target).is_absolute() => desktop.open(&target, true),
            "quick-look" | "share" if Path::new(&target).is_absolute() => {
                desktop.file_action(action, Path::new(&target))
            }
            _ => Err("Unsupported clipboard action".into()),
        }
    }

    pub fn disk_usage(&self) -> Result<u64, String> {
        self.lock()?.store.disk_usage().map_err(message)
    }

    /// A successful paste returns an empty message. If only the write succeeds,
    /// keep the entry on the clipboard and explain why the paste was skipped.
    pub fn restore(&self, id: i64, paste: bool) -> Result<String, String> {
        let state = self.lock()?;
        let items = state.store.restore(id).map_err(message)?;
        state.board.write(&items)?;
        Ok(if paste {
            state.board.paste().err().unwrap_or_default()
        } else {
            "Copied".into()
        })
    }
}

impl State {
    fn allowed(&mut self) -> bool {
        let allowed = self.board.always_allowed();
        // A status check can see a revocation between polls. Require a fresh
        // baseline on re-grant, never a read of what was copied in between.
        if !allowed {
            self.count = None;
        }
        allowed
    }

    fn current_count(&mut self) -> Option<isize> {
        if self.consented && self.filters.enabled && self.allowed() {
            self.board.change_count()
        } else {
            None
        }
    }

    fn tick(&mut self, now: i64) -> Result<(), String> {
        self.store
            .expire(self.filters.keep_days, now)
            .map_err(message)?;
        let previous = self.count;
        self.count = self.current_count();
        if previous.is_none() || self.count.is_none() || previous == self.count {
            return Ok(());
        }
        // Consume rejected changes too: switching applications must not re-read them.
        let Some(app) = self.board.frontmost_bundle_id() else {
            return Ok(());
        };
        if self.filters.ignored(&app) {
            return Ok(());
        }
        let items = self.board.read(self.filters.max_item);
        let current = self.current_count();
        if current.is_none() {
            self.count = None;
        }
        let Some(items) = items else { return Ok(()) };
        if current.is_none()
            || current != self.count
            || self.board.frontmost_bundle_id().as_deref() != Some(app.as_str())
            || !recordable(&items, self.filters.max_item)
            || items.iter().flatten().any(|(ty, bytes)| {
                ty == "org.nspasteboard.source"
                    && self.filters.ignored(&String::from_utf8_lossy(bytes))
            })
        {
            return Ok(());
        }
        let source = items
            .iter()
            .flatten()
            .find_map(|(ty, bytes)| {
                (ty == "org.nspasteboard.source")
                    .then(|| std::str::from_utf8(bytes).ok())
                    .flatten()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or(app);
        self.store
            .capture_from(&items, now, Some(&source))
            .map_err(message)?;
        self.warning = None;
        Ok(())
    }
}
