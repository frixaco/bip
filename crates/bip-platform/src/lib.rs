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
pub mod secrets;
pub mod shell_env;
pub mod switcher;
pub mod translation;
pub mod widgets;

use std::path::{Path, PathBuf};

pub use accessibility::Accessibility;
#[cfg(target_os = "macos")]
pub use macos::Mac;
#[cfg(target_os = "macos")]
pub type Native = Mac;

/// Complete OS capability surface injected into `bip-core`.
pub trait Platform:
    Clone
    + Send
    + Sync
    + 'static
    + Desktop
    + Region
    + Accessibility
    + launcher::Launcher
    + pasteboard::Pasteboard
    + pasteboard::ImageText
    + commands::Commands
    + commands::OpenWith
    + audio::Audio
    + audio::HeadphoneAudio
    + power::Power
    + lid::LidControl
    + cleaning::InputGuard
    + login::Login
    + island::IslandDisplay
    + island::MediaKeys
    + island::Agents
    + processes::LocalSocket
    + processes::Processes
    + rates::Rates
    + secrets::Secrets
    + switcher::Switcher
    + translation::Translation
    + widgets::Widgets
{
}

impl<T> Platform for T where
    T: Clone
        + Send
        + Sync
        + 'static
        + Desktop
        + Region
        + Accessibility
        + launcher::Launcher
        + pasteboard::Pasteboard
        + pasteboard::ImageText
        + commands::Commands
        + commands::OpenWith
        + audio::Audio
        + audio::HeadphoneAudio
        + power::Power
        + lid::LidControl
        + cleaning::InputGuard
        + login::Login
        + island::IslandDisplay
        + island::MediaKeys
        + island::Agents
        + processes::LocalSocket
        + processes::Processes
        + rates::Rates
        + secrets::Secrets
        + switcher::Switcher
        + translation::Translation
        + widgets::Widgets
{
}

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
    fn reduce_transparency(&self) -> bool {
        false
    }
    /// Global pointer position in top-left display points (matching `displays()`).
    fn pointer_location(&self) -> Option<(f64, f64)> {
        None
    }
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
