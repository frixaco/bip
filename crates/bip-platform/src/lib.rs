mod macos;

use std::path::{Path, PathBuf};

pub use macos::Mac;

pub struct Bundle {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub settings: bool,
}

pub trait Desktop {
    fn bundles(&self) -> Vec<Bundle>;
    fn icon(&self, path: &Path) -> Option<String>;
    fn open(&self, target: &str, reveal: bool) -> Result<(), String>;
}

pub trait Hotkeys {
    /// Register once on the application's main thread, independently of the UI.
    fn register_toggle(&self, notify: impl Fn() + Send + Sync + 'static) -> Result<(), String>;
}
