mod accessibility;
pub mod audio;
pub mod cleaning;
pub mod commands;
pub mod island;
pub mod launcher;
pub mod lid;
pub mod login;
mod macos;
pub mod pasteboard;
pub mod power;
pub mod processes;
pub mod rates;
pub mod switcher;
pub mod translation;
pub mod widgets;

use std::path::{Path, PathBuf};

pub use accessibility::Accessibility;
pub use macos::Mac;

#[derive(Clone)]
pub struct Bundle {
    pub id: String,
    pub name: String,
    pub alternates: Vec<String>,
    pub controls: Vec<String>,
    pub path: PathBuf,
    pub settings: bool,
}

pub trait Desktop {
    fn bundles(&self) -> Vec<Bundle>;
    fn icon(&self, path: &Path) -> Option<String>;
    fn open(&self, target: &str, reveal: bool) -> Result<(), String>;
    fn hostname(&self) -> String {
        String::new()
    }
}

pub trait Hotkeys {
    /// Register once on the application's main thread, independently of the UI.
    fn register_toggle(&self, notify: impl Fn() + Send + Sync + 'static) -> Result<(), String>;
}

pub trait Region {
    fn zone(&self) -> String;
    fn currency(&self) -> String;
}

impl Region for Mac {
    fn zone(&self) -> String {
        objc2_foundation::NSTimeZone::localTimeZone()
            .name()
            .to_string()
    }

    fn currency(&self) -> String {
        objc2_foundation::NSLocale::currentLocale()
            .currencyCode()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "USD".into())
    }
}
